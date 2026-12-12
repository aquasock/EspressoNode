//! Reticulum transport: announce exchange, path table and path requests.
//!
//! Cycle 2 of four. This is the layer the rest rides on: a foreign daemon has to
//! be able to take a path to this node before a Link or an LXMF message is worth
//! building. What it does not do yet is carry application data — that is the
//! Link cycle.
//!
//! ## Where the work happens, and why it is split
//!
//! Only the net task may touch the Wi-Fi blob (core-reference `API-003`), and
//! the socket set is reached under `NET_SOCKETS`, which masks interrupts for the
//! guard's lifetime (`API-001`). Signing an announce with Ed25519 takes
//! milliseconds. Doing that under the guard would hold every interrupt off for
//! that whole time, so the work is split:
//!
//! * `service_socket` runs inside the guard and does nothing but move bytes
//!   between smoltcp and two in-memory queues.
//! * `pump` runs with no lock held and does the parsing, the signature checks,
//!   the path-table updates and the packet construction.
//!
//! That is the same shape `wifi_queue.rs` uses for frames, applied one layer up.
//!
//! ## A note on `STATE`
//!
//! This kernel's `Mutex` is not reentrant: locking it while a guard is alive
//! panics with "Kernel Mutex deadlock detected" and reboots the board. Never
//! write `STATE.lock().field = STATE.lock()...` -- take one guard and use it.
//!
//! ## What accepts a packet
//!
//! An announce is only learned from if it parses, carries the destination hash
//! it claims, and its signature verifies against the public key it carries. The
//! path table is a cache of what a peer asserted, not a trust store: a forged
//! announce cannot be made to verify, but a stale one can outlive its author,
//! which is what the age column is for.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use alloc::vec::Vec;

use esp_println::println;

use rns_core::hash::AddressHash;
use rns_core::packet::Packet;

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

/// The interface every node listens on and broadcasts to. This is Reticulum's
/// own default for a UDP interface, not a choice of this project.
pub const UDP_PORT: u16 = 4242;
pub const BROADCAST: [u8; 4] = [255, 255, 255, 255];

/// Name of the destination a path request is addressed to. Reticulum registers
/// it as a PLAIN destination, which means it carries no identity and its address
/// is derived from the name alone.
const PATH_REQUEST_NAME: &str = "rnstransport.path.request";

/// Frames held between the socket and the parser. A full queue drops the newest
/// datagram rather than growing: this is packet transport, and a peer that
/// overruns it will retry.
const RX_DEPTH: usize = 8;
const TX_DEPTH: usize = 8;

/// Largest datagram accepted. Reticulum's own MTU for a UDP interface is far
/// smaller than this; the bound exists so a hostile datagram cannot force a
/// large allocation.
const MAX_DATAGRAM: usize = 1200;

/// How often the node re-announces itself. Reticulum's own default announce
/// period is an hour, which is useless for bringing a node up on a bench; this
/// is a diagnostic cadence, not a protocol requirement.
const ANNOUNCE_INTERVAL_MS: u32 = 120_000;

/// Paths older than this are reported as stale. Reticulum expires paths it has
/// not heard refreshed; the figure is this project's choice.
const PATH_TTL_MS: u32 = 600_000;

const PATH_TABLE_LEN: usize = 32;
/// Announcing identities whose public key is remembered. A reply is encrypted to
/// the sender's identity key, and an announce is the only place a Reticulum peer
/// publishes one, so the announce path is where it has to be captured.
const PEER_KEY_LEN: usize = 16;
const ANNOUNCE_SEEN_LEN: usize = 32;

// Reticulum packet constants (RNS/Packet.py).
const TYPE_DATA: u8 = 0x00;
const TYPE_LINKREQUEST: u8 = 0x02;
const TYPE_PROOF: u8 = 0x03;
const TYPE_ANNOUNCE: u8 = 0x01;
const HEADER_1: u8 = 0x00;
const HEADER_2: u8 = 0x01;
const DEST_SINGLE: u8 = 0x00;
const DEST_PLAIN: u8 = 0x02;
const CONTEXT_NONE: u8 = 0x00;

/// A destination hash is truncated to this many octets everywhere in Reticulum.
const HASH_LEN: usize = 16;
/// The name hash a destination carries inside its announce.
const NAME_HASH_LEN: usize = 10;

#[derive(Clone, Copy)]
struct PathEntry {
    hash: [u8; HASH_LEN],
    hops: u8,
    learned_ms: u32,
    valid: bool,
}

const EMPTY_PATH: PathEntry = PathEntry {
    hash: [0u8; HASH_LEN],
    hops: 0,
    learned_ms: 0,
    valid: false,
};

/// A public key learned from an announce, keyed by the **destination** that
/// announced it rather than by identity hash. An LXMF message names its source
/// by destination address, so that is the key a reply has to look up; the
/// identity hash for the HKDF salt is derived from the public key itself.
#[derive(Clone, Copy)]
struct PeerKey {
    destination: [u8; HASH_LEN],
    pubkey: [u8; 64],
    seen_ms: u32,
    valid: bool,
}

const EMPTY_PEER_KEY: PeerKey = PeerKey {
    destination: [0u8; HASH_LEN],
    pubkey: [0u8; 64],
    seen_ms: 0,
    valid: false,
};

struct TransportState {
    paths: [PathEntry; PATH_TABLE_LEN],
    /// Public keys learned from announces, keyed by identity hash.
    peer_keys: [PeerKey; PEER_KEY_LEN],
    /// Truncated announce hashes, so a flood of the same announce is not
    /// re-processed or re-broadcast.
    seen: [[u8; HASH_LEN]; ANNOUNCE_SEEN_LEN],
    seen_ms: [u32; ANNOUNCE_SEEN_LEN],
    seen_next: usize,

    rx: Vec<Vec<u8>>,
    tx: Vec<Vec<u8>>,

    last_announce_ms: u32,
    announces_rx: u32,
    announces_tx: u32,
    announces_bad: u32,
    paths_learned: u32,
    path_requests_rx: u32,
    path_requests_tx: u32,
    dropped: u32,
    /// Raw datagrams pulled off the socket, before any parsing. Distinguishes
    /// "nothing arrived" from "arrived and was rejected", which two cycles of
    /// diagnosis turned on.
    rx_datagrams: u32,
    last_error: Option<alloc::string::String>,
}

impl TransportState {
    const fn new() -> Self {
        Self {
            paths: [EMPTY_PATH; PATH_TABLE_LEN],
            peer_keys: [EMPTY_PEER_KEY; PEER_KEY_LEN],
            seen: [[0u8; HASH_LEN]; ANNOUNCE_SEEN_LEN],
            seen_ms: [0; ANNOUNCE_SEEN_LEN],
            seen_next: 0,
            rx: Vec::new(),
            tx: Vec::new(),
            last_announce_ms: 0,
            announces_rx: 0,
            announces_tx: 0,
            announces_bad: 0,
            paths_learned: 0,
            path_requests_rx: 0,
            path_requests_tx: 0,
            dropped: 0,
            rx_datagrams: 0,
            last_error: None,
        }
    }
}

static STATE: Mutex<TransportState> = Mutex::new(TransportState::new());

/// `true` once at least one announce has been put on the wire, so the node
/// knows its own path exists.
static ANNOUNCED: AtomicBool = AtomicBool::new(false);
static OUR_DEST: Mutex<[u8; HASH_LEN]> = Mutex::new([0u8; HASH_LEN]);

fn now_ms() -> u32 {
    (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32
}

pub fn full_hash_pub(data: &[u8]) -> [u8; 32] {
    full_hash(data)
}

fn full_hash(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let out = h.finalize();
    let mut a = [0u8; 32];
    a.copy_from_slice(&out);
    a
}

fn hex(bytes: &[u8]) -> alloc::string::String {
    use alloc::string::String;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&alloc::format!("{:02x}", b));
    }
    s
}

/// Address of the path request destination. PLAIN destinations carry no
/// identity, so the address is the full hash of the name hash and nothing else.
fn path_request_dest() -> [u8; HASH_LEN] {
    let name_hash = &full_hash(PATH_REQUEST_NAME.as_bytes())[..NAME_HASH_LEN];
    let h = full_hash(name_hash);
    let mut d = [0u8; HASH_LEN];
    d.copy_from_slice(&h[..HASH_LEN]);
    d
}

/// Publishes the destination this node answers for, so inbound traffic can be
/// matched. Called by `rns::init` once the identity exists.
pub fn set_own_destination(dest: &[u8; HASH_LEN]) {
    *OUR_DEST.lock() = *dest;
}

fn own_destination() -> [u8; HASH_LEN] {
    *OUR_DEST.lock()
}

/// Moves datagrams between smoltcp and the queues. **Runs inside `NET_SOCKETS`.**
///
/// Deliberately contains no parsing, no hashing and no logging: it must cost a
/// memcpy per packet so the interrupt-masked window stays short.
pub fn service_socket(sock: &mut smoltcp::socket::udp::Socket) {
    // Drain what arrived.
    for _ in 0..RX_DEPTH {
        if !sock.can_recv() {
            break;
        }
        let mut buf = [0u8; MAX_DATAGRAM];
        // smoltcp 0.12 returns the length together with the packet metadata.
        match sock.recv_slice(&mut buf) {
            Ok((n, _meta)) if n > 0 => {
                let mut st = STATE.lock();
                st.rx_datagrams = st.rx_datagrams.saturating_add(1);
                if st.rx.len() < RX_DEPTH {
                    st.rx.push(buf[..n].to_vec());
                } else {
                    st.dropped = st.dropped.saturating_add(1);
                }
            }
            _ => break,
        }
    }

    // Send what was queued. Popping before the send keeps the queue bounded even
    // if smoltcp reports a full buffer.
    let mut pending: Vec<Vec<u8>> = Vec::new();
    {
        let mut st = STATE.lock();
        while let Some(p) = st.tx.pop() {
            pending.push(p);
            if pending.len() >= TX_DEPTH {
                break;
            }
        }
    }
    for p in pending {
        let ep = smoltcp::wire::IpEndpoint::new(
            smoltcp::wire::IpAddress::Ipv4(smoltcp::wire::Ipv4Address::from_octets(BROADCAST)),
            UDP_PORT,
        );
        if sock.can_send() {
            if sock.send_slice(&p, ep).is_err() {
                // Put it back rather than silently losing the packet.
                let mut st = STATE.lock();
                if st.tx.len() < TX_DEPTH {
                    st.tx.push(p);
                }
                break;
            }
        } else {
            let mut st = STATE.lock();
            if st.tx.len() < TX_DEPTH {
                st.tx.push(p);
            }
            break;
        }
    }
}

/// Queues a packet built elsewhere. Used by the LXMF layer, which owns its own
/// packet construction.
pub fn send_raw(bytes: Vec<u8>) -> KResult<()> {
    let mut st = STATE.lock();
    if st.tx.len() < TX_DEPTH {
        st.tx.push(bytes);
        Ok(())
    } else {
        st.dropped = st.dropped.saturating_add(1);
        Err(KError::WouldBlock)
    }
}

fn queue_tx(bytes: Vec<u8>) {
    let mut st = STATE.lock();
    if st.tx.len() < TX_DEPTH {
        st.tx.push(bytes);
    } else {
        st.dropped = st.dropped.saturating_add(1);
    }
}

// ---------------------------------------------------------------------------
// Parsed view of an inbound packet
// ---------------------------------------------------------------------------

struct Header {
    packet_type: u8,
    dest_type: u8,
    header_type: u8,
    hops: u8,
    destination: [u8; HASH_LEN],
    context: u8,
    payload_off: usize,
}

fn parse_header(b: &[u8]) -> Option<Header> {
    if b.len() < 2 + HASH_LEN + 1 {
        return None;
    }
    let flags = b[0];
    let header_type = flags >> 6;
    let dest_type = (flags >> 2) & 0x03;
    let packet_type = flags & 0x03;
    let hops = b[1];

    // HEADER_2 carries an additional transport id between the hops and the
    // destination, which this node does not yet use for forwarding but must
    // still parse so a relayed announce is not misread.
    let (dest_off, ctx_off) = if header_type == HEADER_2 {
        if b.len() < 2 + HASH_LEN + HASH_LEN + 1 {
            return None;
        }
        (2 + HASH_LEN, 2 + HASH_LEN + HASH_LEN)
    } else {
        (2, 2 + HASH_LEN)
    };

    let mut destination = [0u8; HASH_LEN];
    destination.copy_from_slice(&b[dest_off..dest_off + HASH_LEN]);

    Some(Header {
        packet_type,
        dest_type,
        header_type,
        hops,
        destination,
        context: b[ctx_off],
        payload_off: ctx_off + 1,
    })
}

/// An announce is accepted only if it parses, names the destination it claims,
/// and verifies. Returns the learned hops.
/// Offsets inside an announce payload. Named rather than added inline because
/// the first version of this function sliced the signature ten octets early and
/// every announce was silently rejected; the constants make the layout checkable
/// against `RNS-003` at a glance.
const ANN_PUBKEY: usize = 0;
const ANN_PUBKEY_LEN: usize = 64;
const ANN_NAME_HASH: usize = ANN_PUBKEY + ANN_PUBKEY_LEN; // 64
const ANN_RANDOM: usize = ANN_NAME_HASH + NAME_HASH_LEN; // 74
const ANN_RANDOM_LEN: usize = 10;
const ANN_SIG: usize = ANN_RANDOM + ANN_RANDOM_LEN; // 84
const ANN_SIG_LEN: usize = 64;
const ANN_MIN_LEN: usize = ANN_SIG + ANN_SIG_LEN; // 148
/// A peer that has ratchets enabled inserts a 32-octet ratchet between the
/// random blob and the signature, and signs over it. LXMF clients keep ratchets
/// on by default, so an announce from one is 180 octets and the signature does
/// not start at 84. Assuming it does rejects every announce from such a peer
/// with "signature invalid", which is what happened here before this existed.
const ANN_RATCHET_LEN: usize = 32;

enum AnnErr {
    Short,
    WrongDestination,
    BadSignature,
}

/// An announce is accepted only if it parses, names the destination it claims,
/// and verifies. Returns the learned hops or why it was refused.
fn validate_announce(hdr: &Header, b: &[u8]) -> Result<u8, AnnErr> {
    let payload = &b[hdr.payload_off..];
    if payload.len() < ANN_MIN_LEN {
        return Err(AnnErr::Short);
    }

    let pubkey = &payload[ANN_PUBKEY..ANN_PUBKEY + ANN_PUBKEY_LEN];
    let name_hash = &payload[ANN_NAME_HASH..ANN_NAME_HASH + NAME_HASH_LEN];
    let random = &payload[ANN_RANDOM..ANN_RANDOM + ANN_RANDOM_LEN];

    // Optional ratchet shifts everything after it.
    let has_ratchet = payload.len() >= ANN_MIN_LEN + ANN_RATCHET_LEN;
    let (ratchet, sig_off) = if has_ratchet {
        (
            Some(&payload[ANN_SIG..ANN_SIG + ANN_RATCHET_LEN]),
            ANN_SIG + ANN_RATCHET_LEN,
        )
    } else {
        (None, ANN_SIG)
    };
    if payload.len() < sig_off + ANN_SIG_LEN {
        return Err(AnnErr::Short);
    }
    let sig = &payload[sig_off..sig_off + ANN_SIG_LEN];
    // Anything after the signature is the application data, and it is signed
    // too. Omitting it rejects every announce that carries one -- which is every
    // announce from an LXMF router, because the display name travels there.
    let app_data = &payload[sig_off + ANN_SIG_LEN..];

    // The name hash and the identity hash must reproduce the address the packet
    // was sent to, or this is not an announce for that destination.
    let identity_hash = &full_hash(pubkey)[..HASH_LEN];
    let mut material = Vec::with_capacity(NAME_HASH_LEN + HASH_LEN);
    material.extend_from_slice(name_hash);
    material.extend_from_slice(identity_hash);
    let derived = &full_hash(&material)[..HASH_LEN];

    if derived != hdr.destination {
        return Err(AnnErr::WrongDestination);
    }

    // Signature covers destination + pubkey + name hash + random. The signing
    // key is the second half of the 64-octet public key.
    let mut signed = Vec::with_capacity(HASH_LEN + ANN_PUBKEY_LEN + NAME_HASH_LEN + ANN_RANDOM_LEN + ANN_RATCHET_LEN);
    signed.extend_from_slice(&hdr.destination);
    signed.extend_from_slice(pubkey);
    signed.extend_from_slice(name_hash);
    signed.extend_from_slice(random);
    if let Some(r) = ratchet {
        signed.extend_from_slice(r);
    }
    signed.extend_from_slice(app_data);

    if !verify_ed25519(&pubkey[32..], &signed, sig) {
        return Err(AnnErr::BadSignature);
    }

    Ok(hdr.hops)
}

fn verify_ed25519(pubkey: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let mut pk = [0u8; 32];
    if pubkey.len() != 32 || sig.len() != 64 {
        return false;
    }
    pk.copy_from_slice(pubkey);
    let key = match VerifyingKey::from_bytes(&pk) {
        Ok(k) => k,
        Err(_) => return false,
    };
    let mut s = [0u8; 64];
    s.copy_from_slice(sig);
    key.verify(msg, &Signature::from_bytes(&s)).is_ok()
}

/// Number of octets in one stored peer key: the destination it was announced
/// for, then the 64-octet identity key itself.
const PEER_REC_LEN: usize = HASH_LEN + 64;
const PEER_REC_HDR: usize = 8;

/// Sector 4 of the NVS partition, the first one nothing else claims: sector 0
/// (0x9000) holds Wi-Fi credentials, sector 1 (0xA000) the SSH host key seed,
/// sector 2 (0xB000) the Reticulum identity and sector 3 (0xC000) the allow
/// list, which leaves sector 5 (0xE000) spare. The project divides this
/// partition by hand, so a new record takes a free sector rather than growing
/// an existing one -- and this list is the map.
const PEERS_OFFSET: u32 = layout::NVS_OFFSET + 0x4000; // 0x0000_D000
const PEERS_MAGIC: &[u8; 4] = b"ERPK";
const PEERS_VERSION: u8 = 1;

/// Set when a key is new or has changed, cleared when it has been written.
/// Persisting is deliberately not done where the key is learned: that runs
/// inside the announce handler in the net task, and a flash erase there would
/// stall the radio for tens of milliseconds under no lock at all. The flush
/// happens in `pump`, which already runs loose in the net loop.
static PEERS_DIRTY: AtomicBool = AtomicBool::new(false);
static PEERS_LOADED: Mutex<bool> = Mutex::new(false);

fn peers_checksum(bytes: &[u8]) -> u32 {
    let mut s: u32 = 0x811C_9DC5;
    for &b in bytes {
        s = s.rotate_left(7) ^ (b as u32);
    }
    s
}

/// Reads the stored peer keys into the live table, once.
///
/// A record that will not verify is ignored rather than fatal: the cost of not
/// knowing a peer's key is a refusal for that peer until it announces again,
/// which is exactly the state a fresh node is in anyway.
fn load_peer_keys() {
    {
        let mut already = PEERS_LOADED.lock();
        if *already {
            return;
        }
        *already = true;
    }

    let total = PEER_REC_HDR + PEER_KEY_LEN * PEER_REC_LEN + 4;
    let mut rec = alloc::vec![0u8; total];
    if crate::drivers::flash::read(PEERS_OFFSET, &mut rec).is_err() {
        return;
    }
    if &rec[0..4] != PEERS_MAGIC || rec[4] != PEERS_VERSION {
        return;
    }
    let count = rec[5] as usize;
    if count > PEER_KEY_LEN {
        println!("[rns] stored peer count {} exceeds {}, ignoring record", count, PEER_KEY_LEN);
        return;
    }
    let body_end = PEER_REC_HDR + count * PEER_REC_LEN;
    let stored = u32::from_le_bytes([rec[body_end], rec[body_end + 1], rec[body_end + 2], rec[body_end + 3]]);
    if stored != peers_checksum(&rec[..body_end]) {
        println!("[rns] peer key record checksum mismatch; ignored");
        return;
    }

    // Merged rather than overwritten: an announce can be heard before the first
    // message asks for a key, so the live table may already hold entries this
    // record does not. Stored entries fill what is free, and a destination
    // already known keeps what it has, because the announce was the newer
    // evidence and it validated.
    let mut merged = 0usize;
    {
        let mut st = STATE.lock();
        for i in 0..count {
            let off = PEER_REC_HDR + i * PEER_REC_LEN;
            let mut destination = [0u8; HASH_LEN];
            destination.copy_from_slice(&rec[off..off + HASH_LEN]);
            if st
                .peer_keys
                .iter()
                .any(|e| e.valid && e.destination == destination)
            {
                continue;
            }
            let mut pubkey = [0u8; 64];
            pubkey.copy_from_slice(&rec[off + HASH_LEN..off + PEER_REC_LEN]);
            if let Some(slot) = st.peer_keys.iter_mut().find(|e| !e.valid) {
                *slot = PeerKey { destination, pubkey, seen_ms: 0, valid: true };
                merged += 1;
            }
        }
    }
    if merged > 0 {
        println!(
            "[rns] loaded {} peer key{} from flash",
            merged,
            if merged == 1 { "" } else { "s" }
        );
    }
}

/// Writes the live table to flash. Takes a snapshot under the lock and does the
/// erase and write with no lock held, for the reason in `API-001`.
fn save_peer_keys() {
    // Same reason as in `remember_peer_key`: a save must never be the first thing
    // that touches the table, or it writes an empty record over a good one.
    load_peer_keys();

    let mut rec = alloc::vec![0u8; PEER_REC_HDR + PEER_KEY_LEN * PEER_REC_LEN + 4];
    let count = {
        let st = STATE.lock();
        let mut n = 0usize;
        for e in st.peer_keys.iter().filter(|e| e.valid) {
            let off = PEER_REC_HDR + n * PEER_REC_LEN;
            rec[off..off + HASH_LEN].copy_from_slice(&e.destination);
            rec[off + HASH_LEN..off + PEER_REC_LEN].copy_from_slice(&e.pubkey);
            n += 1;
        }
        n
    };

    rec[0..4].copy_from_slice(PEERS_MAGIC);
    rec[4] = PEERS_VERSION;
    rec[5] = count as u8;
    let body_end = PEER_REC_HDR + count * PEER_REC_LEN;
    let sum = peers_checksum(&rec[..body_end]);
    rec[body_end..body_end + 4].copy_from_slice(&sum.to_le_bytes());

    if crate::drivers::flash::erase_sector(PEERS_OFFSET).is_err() {
        return;
    }
    if crate::drivers::flash::write(PEERS_OFFSET, &rec[..body_end + 4]).is_err() {
        // Out of flash space or a bad sector: leave the flag set so the next
        // pump tries once more, and say so rather than failing silently.
        PEERS_DIRTY.store(true, Ordering::Release);
        println!("[rns] could not persist peer keys");
    }
}

/// Writes the peer keys out if learning has marked them dirty. Called from the
/// transport pump, which holds no lock.
fn flush_peer_keys() {
    if PEERS_DIRTY.swap(false, Ordering::AcqRel) {
        save_peer_keys();
    }
}

/// Records the announcing identity's public key, derived from the announce
/// payload that was just validated. The identity hash is the first half of the
/// hash of the 64-octet public key, the same derivation used everywhere else.
fn remember_peer_key(raw: &[u8], payload_off: usize, destination: &[u8; HASH_LEN], now: u32) {
    let payload = &raw[payload_off..];
    if payload.len() < 64 {
        return;
    }
    let pubkey: [u8; 64] = match payload[..64].try_into() {
        Ok(k) => k,
        Err(_) => return,
    };
    let dest = *destination;

    // Merge what flash holds into the live table before touching it.
    //
    // Without this, the first announce after a boot writes a record containing
    // only the peers heard since that boot: `flush_peer_keys` runs in `pump`
    // whether or not anything has been loaded, so the save that follows a single
    // announce overwrote the stored table with the live one and silently dropped
    // every key learned before the reboot. The symptom was an allowlisted client
    // going quiet after a restart even though its key had been persisted, which
    // is exactly what this mechanism was added to prevent.
    load_peer_keys();

    // One lock, one scope, and the dirty flag set after it is released. The
    // flag is a store of `changed` rather than a `drop` in each arm because a
    // guard cannot be dropped while the iterator that borrows it is alive.
    let mut changed = false;
    {
        let mut st = STATE.lock();
        if let Some(e) = st.peer_keys.iter_mut().find(|e| e.valid && e.destination == dest) {
            if e.pubkey != pubkey {
                // A re-announce of the same key is not news and must not cost a
                // flash erase: a client on a busy LAN announces every few
                // seconds, and a write per announce would wear the sector out
                // for nothing.
                e.pubkey = pubkey;
                changed = true;
            }
            e.seen_ms = now;
        } else if let Some(e) = st.peer_keys.iter_mut().find(|e| !e.valid) {
            *e = PeerKey { destination: dest, pubkey, seen_ms: now, valid: true };
            changed = true;
        } else if let Some(oldest) = st.peer_keys.iter_mut().min_by_key(|e| e.seen_ms) {
            // Full: replace the oldest.
            *oldest = PeerKey { destination: dest, pubkey, seen_ms: now, valid: true };
            changed = true;
        }
    }
    if changed {
        PEERS_DIRTY.store(true, Ordering::Release);
    }
}

/// Public key previously announced for a destination, if one was heard.
///
/// Reads through the persisted table first, so a key learned before the last
/// reboot still authorises its peer. Without that, an allowlisted client was
/// refused after every restart until it happened to announce again, and the
/// refusal is silent: it is counted in `lxmf_refused` rather than
/// `allow_refusals`, because the allow list is never reached when the key is
/// missing (core-log entry 81).
pub fn peer_pubkey(destination: &[u8; HASH_LEN]) -> Option<[u8; 64]> {
    load_peer_keys();
    let st = STATE.lock();
    st.peer_keys
        .iter()
        .find(|e| e.valid && e.destination == *destination)
        .map(|e| e.pubkey)
}

/// Number of known peer keys, for `/proc/net/rns`.
pub fn peer_key_count() -> usize {
    STATE.lock().peer_keys.iter().filter(|e| e.valid).count()
}

fn path_learn(dest: [u8; HASH_LEN], hops: u8, now: u32) {
    let mut st = STATE.lock();
    // Update in place when the destination is already known.
    for e in st.paths.iter_mut() {
        if e.valid && e.hash == dest {
            e.hops = hops;
            e.learned_ms = now;
            return;
        }
    }
    for e in st.paths.iter_mut() {
        if !e.valid {
            *e = PathEntry {
                hash: dest,
                hops,
                learned_ms: now,
                valid: true,
            };
            st.paths_learned = st.paths_learned.saturating_add(1);
            return;
        }
    }
    // Full: replace the oldest entry rather than refusing new paths.
    if let Some(oldest) = st
        .paths
        .iter_mut()
        .min_by_key(|e| if e.valid { e.learned_ms } else { 0 })
    {
        *oldest = PathEntry {
            hash: dest,
            hops,
            learned_ms: now,
            valid: true,
        };
        st.paths_learned = st.paths_learned.saturating_add(1);
    }
}

/// `true` if this announce hash was already handled recently.
fn announce_is_duplicate(pkt_hash: [u8; HASH_LEN], now: u32) -> bool {
    let mut st = STATE.lock();
    for (i, h) in st.seen.iter().enumerate() {
        if *h == pkt_hash && now.wrapping_sub(st.seen_ms[i]) < PATH_TTL_MS {
            return true;
        }
    }
    let idx = st.seen_next;
    st.seen[idx] = pkt_hash;
    st.seen_ms[idx] = now;
    st.seen_next = (idx + 1) % ANNOUNCE_SEEN_LEN;
    false
}

/// Processes everything received and, on schedule, emits an announce.
/// **Runs with no kernel lock held.**
pub fn pump() {
    let now = now_ms();

    // Take the queue out from under the lock so parsing and crypto run outside.
    let inbound: Vec<Vec<u8>> = {
        let mut st = STATE.lock();
        core::mem::take(&mut st.rx)
    };

    for datagram in inbound {
        if let Some(reply) = handle_inbound(&datagram, now) {
            super::link::note_tx(reply.len());
            queue_tx(reply);
        }
    }

    for pkt in super::link::pump() {
        queue_tx(pkt);
    }

    for pkt in super::lxmf::pump() {
        queue_tx(pkt);
    }

    for pkt in super::rnsh::pump() {
        queue_tx(pkt);
    }

    // Persist any peer key learned since the last pass. Here rather than in the
    // announce handler because this is outside every lock and a flash erase is
    // tens of milliseconds; `API-001` is the rule and this is the reason.
    flush_peer_keys();

    // The receiver's clock is NOT offered here any more. This pump only runs
    // when the radio is associated with an address, so offering time from here
    // meant a node with no credentials never read its own GNSS clock and sat at
    // 1970. Worse, the net task spins waiting for association before it reaches
    // this loop at all, so there is no unassociated case in which this could
    // have run. The offer now lives in heartbeat_task, which always runs.

    // Periodic announce, but only once the identity exists.
    let ours = own_destination();
    if ours != [0u8; HASH_LEN] {
        let due = {
            let st = STATE.lock();
            st.last_announce_ms == 0
                || now.wrapping_sub(st.last_announce_ms) >= ANNOUNCE_INTERVAL_MS
        };
        if due {
            let _ = announce_now();
        }
    }
}

/// Parses one datagram and acts on it. Returns a packet to queue, if the
/// handling produced one -- a link proof, for instance.
fn handle_inbound(b: &[u8], now: u32) -> Option<Vec<u8>> {
    let hdr = match parse_header(b) {
        Some(h) => h,
        None => {
            let mut st = STATE.lock();
            st.announces_bad = st.announces_bad.saturating_add(1);
            return None;
        }
    };

    // Anything addressed to a live link id is link traffic, whatever its packet
    // type. Checked before the type dispatch because a link carries DATA and
    // PROOF with the link id in the destination field, where a destination hash
    // would normally be.
    if super::link::is_link(&hdr.destination) {
        // Proofs on a link answer packets we sent. LXMF does not ask for proofs,
        // so for a long time these were dropped wholesale; a Channel does, because
        // an unproved packet keeps its window slot and is retransmitted until the
        // peer gives up on the link. The payload is the proven packet's hash and
        // the peer's signature over it.
        if hdr.packet_type == TYPE_PROOF {
            let payload = &b[hdr.payload_off..];
            if payload.len() >= 32 {
                let mut h = [0u8; 32];
                h.copy_from_slice(&payload[..32]);
                super::rnsh::note_proof(&hdr.destination, &h);
            }
            return None;
        }
        let payload = &b[hdr.payload_off..];
        return super::link::handle_link_packet(&hdr.destination, hdr.context, payload, b);
    }

    match hdr.packet_type {
        TYPE_ANNOUNCE => {
            let hops = match validate_announce(&hdr, b) {
                Ok(h) => h,
                Err(e) => {
                    let why = match e {
                        AnnErr::Short => "announce too short",
                        AnnErr::WrongDestination => "announce destination mismatch",
                        AnnErr::BadSignature => "announce signature invalid",
                    };
                    let mut st = STATE.lock();
                    st.announces_bad = st.announces_bad.saturating_add(1);
                    st.last_error = Some(alloc::string::String::from(why));
                    return None;
                }
            };

            // Dedup on the announce's own hash, which covers its contents.
            let ph = &full_hash(b)[..HASH_LEN];
            let mut phv = [0u8; HASH_LEN];
            phv.copy_from_slice(ph);
            if announce_is_duplicate(phv, now) {
                return None;
            }

            {
                let mut st = STATE.lock();
                st.announces_rx = st.announces_rx.saturating_add(1);
            }
            remember_peer_key(b, hdr.payload_off, &hdr.destination, now);
            path_learn(hdr.destination, hops, now);
        }

        TYPE_DATA => {
            let pr_dest = path_request_dest();
            if hdr.destination == pr_dest && hdr.dest_type == DEST_PLAIN {
                handle_path_request(b, &hdr, now);
            } else if hdr.dest_type == DEST_SINGLE && super::lxmf::is_our_delivery(&hdr.destination) {
                // An opportunistic LXMF message is one DATA packet addressed to
                // the lxmf.delivery destination, encrypted to our identity.
                let payload = &b[hdr.payload_off..];
                return super::lxmf::handle_opportunistic(payload);
            }
        }

        TYPE_LINKREQUEST => {
            // A link request names a destination, not a link id, so it reaches
            // here rather than the link branch above.
            // A client opens a link to whichever destination it is talking to:
            // the node itself, or its lxmf.delivery address. Both are ours, so
            // both must answer.
            if hdr.destination == own_destination()
                || super::lxmf::is_our_delivery(&hdr.destination)
                || super::rnsh::is_our_destination(&hdr.destination)
            {
                let payload = &b[hdr.payload_off..];
                return super::link::handle_request(b, payload, &hdr.destination);
            }
        }

        TYPE_PROOF => {
            // A proof to one of our own outstanding requests. This node does not
            // initiate links yet, so it is counted and ignored rather than
            // mistaken for an error.
            let mut st = STATE.lock();
            st.last_error = Some(alloc::string::String::from("proof for an unknown request"));
        }

        _ => {}
    }

    None
}

fn handle_path_request(b: &[u8], hdr: &Header, _now: u32) {
    let payload = &b[hdr.payload_off..];
    // A client sends destination hash + request tag; a transport node prepends
    // its own identity hash. Either way the first field is what is being asked
    // for.
    if payload.len() < HASH_LEN {
        return;
    }
    let mut wanted = [0u8; HASH_LEN];
    wanted.copy_from_slice(&payload[..HASH_LEN]);

    {
        let mut st = STATE.lock();
        st.path_requests_rx = st.path_requests_rx.saturating_add(1);
    }

    // Somebody is looking for us: answer with an announce rather than staying
    // quiet because the periodic timer has not elapsed.
    if wanted == own_destination() {
        let _ = announce_now();
    } else if super::rnsh::is_our_destination(&wanted) || super::lxmf::is_our_delivery(&wanted) {
        // A client that already knows this node's identity asks for the path to
        // one of its other destinations. Answering here is what makes the first
        // `rnsh` to a node that has not announced that destination yet work
        // instead of waiting out the announce interval.
        if let Ok(bytes) = super::announce_for_destination(&wanted) {
            queue_tx(bytes);
        }
    }
}

/// Builds and queues an announce for this node. Safe to call from any task; the
/// packet is queued and the net task puts it on the wire. Returns the number of
/// octets queued, or `None` if the build was refused.
///
/// The caller gets the length back so that the one path a person can invoke by
/// hand -- `rns announce`, through `trigger_announce` -- can report what it put
/// on the wire instead of claiming success unconditionally. That path used to
/// build the packet and drop it on the floor: it never called anything that
/// queued, so the command printed "announce rebuilt, 167 bytes" and nothing
/// left the board (core-log entry 81).
pub fn announce_now() -> Option<usize> {
    // Build outside every lock: `announce_packet` signs.
    match super::announce_packet() {
        Ok(bytes) => {
            let len = bytes.len();
            let now = now_ms();
            {
                let mut st = STATE.lock();
                st.last_announce_ms = if now == 0 { 1 } else { now };
                st.announces_tx = st.announces_tx.saturating_add(1);
            }
            queue_tx(bytes);
            ANNOUNCED.store(true, Ordering::Relaxed);
            Some(len)
        }
        Err(e) => {
            let mut st = STATE.lock();
            st.last_error = Some(alloc::format!("announce build: {:?}", e));
            None
        }
    }
}

/// Asks the network for a path to `dest`. Unused until the Link cycle needs it,
/// but exercised now so a malformed path request cannot be introduced later
/// without noticing.
pub fn request_path(dest: &[u8; HASH_LEN]) {
    let pr = path_request_dest();
    // flags: HEADER_1, context flag clear, propagation clear, PLAIN, DATA
    let flags = (HEADER_1 << 6) | (DEST_PLAIN << 2) | TYPE_DATA;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1 + HASH_LEN * 2);
    pkt.push(flags);
    pkt.push(0); // hops
    pkt.extend_from_slice(&pr);
    pkt.push(CONTEXT_NONE);
    pkt.extend_from_slice(dest);
    // Request tag: 16 random octets. This node is not a transport node, so the
    // payload is destination plus tag, with no identity hash in between.
    let mut rng = super::hw_rng();
    let mut tag = [0u8; HASH_LEN];
    rand_core::RngCore::fill_bytes(&mut rng, &mut tag);
    pkt.extend_from_slice(&tag);

    {
        let mut st = STATE.lock();
        st.path_requests_tx = st.path_requests_tx.saturating_add(1);
    }
    queue_tx(pkt);
}

/// Number of live paths, for `/proc/net/rns`.
pub fn path_count() -> usize {
    STATE.lock().paths.iter().filter(|e| e.valid).count()
}

/// The path table as text for `/proc/net/rns`.
pub fn render_paths() -> alloc::string::String {
    use alloc::string::String;
    let now = now_ms();
    let st = STATE.lock();
    let mut out = String::new();
    for e in st.paths.iter().filter(|e| e.valid) {
        let age = now.wrapping_sub(e.learned_ms) / 1000;
        out.push_str(&alloc::format!(
            "{} hops {} age {}s{}\n",
            hex(&e.hash),
            e.hops,
            age,
            if now.wrapping_sub(e.learned_ms) > PATH_TTL_MS {
                " stale"
            } else {
                ""
            }
        ));
    }
    if out.is_empty() {
        out.push_str("(none)\n");
    }
    out
}

/// Transport counters for `/proc/net/rns`.
pub fn render_stats() -> alloc::string::String {
    let st = STATE.lock();
    alloc::format!(
        "announces_rx: {}\nannounces_tx: {}\nannounces_bad: {}\nrx_datagrams: {}\npaths_learned: {}\npaths_live: {}\npath_requests_rx: {}\npath_requests_tx: {}\ndropped: {}\nannounced: {}\n",
        st.announces_rx,
        st.announces_tx,
        st.announces_bad,
        st.rx_datagrams,
        st.paths_learned,
        st.paths.iter().filter(|e| e.valid).count(),
        st.path_requests_rx,
        st.path_requests_tx,
        st.dropped,
        ANNOUNCED.load(Ordering::Relaxed),
    )
}

/// Last transport-level error, if any.
pub fn last_error() -> Option<alloc::string::String> {
    STATE.lock().last_error.clone()
}

/// Logs the path request address once at boot, because a mismatch here is
/// invisible on the wire and total in effect.
pub fn log_addresses() {
    let pr = path_request_dest();
    println!("[rns] path-request dest {}", hex(&pr));
}

/// Guard against an unused-import warning while `Packet` is only used by the
/// type signature above in future cycles.
#[allow(dead_code)]
fn _assert_packet_type(_p: Packet, _a: AddressHash, _u: AtomicU32) {}
