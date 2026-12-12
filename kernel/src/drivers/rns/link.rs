//! Reticulum Link: handshake, proof and the encrypted channel.
//!
//! Cycle 3 of four. A Link is what Sideband uses to deliver a message: LXMF
//! defaults to DIRECT delivery and DIRECT travels over a link, so without this
//! layer a client can see the node and cannot send to it.
//!
//! ## The exchange, in order
//!
//! 1. An initiator broadcasts a `LINKREQUEST` to our destination carrying its
//!    ephemeral X25519 public key, an ephemeral Ed25519 public key, and three
//!    signalling octets that encode MTU and mode.
//! 2. The link id is the truncated hash of the packet's hashable part with the
//!    signalling octets stripped, so both sides compute it before any key
//!    exchange.
//! 3. Each side derives a 64-octet key from X25519 and HKDF, salted with the
//!    link id.
//! 4. The responder proves possession of the destination identity by signing
//!    the link id, its own ephemeral public key, its signing public key and the
//!    signalling octets, and returns that signature with its ephemeral public
//!    key in a `PROOF`/`LRPROOF` packet addressed to the link id.
//! 5. Everything after that is a Token: AES-256-CBC with PKCS7 padding, and an
//!    HMAC-SHA256 over the IV and ciphertext.
//!
//! ## Two things that are easy to get wrong
//!
//! The proof is addressed to the **link id**, not to the destination hash, and
//! its destination type is SINGLE. A responder that answers to its own
//! destination hash produces a proof the initiator never matches.
//!
//! The signing key in step 4 is the **destination identity's** Ed25519 key, not
//! the ephemeral one from step 1. The ephemeral signing key exists only so the
//! initiator can prove itself later; the responder proves the identity.

use core::sync::atomic::{AtomicU32, Ordering};

use alloc::vec::Vec;

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

use super::transport::UDP_PORT;

/// How many simultaneous links to hold. This is a choice, not a protocol limit:
/// a client needs one, and a few spare covers a reconnect racing a teardown.
const LINK_TABLE_LEN: usize = 4;

/// Reticulum's default link MTU. The initiator signals its own and the responder
/// echoes it back, so this only matters when a peer signals nothing usable.
pub const DEFAULT_MTU: u32 = 500;

/// Link mode. Reticulum enables AES-256-CBC only; AES-128 exists in the protocol
/// and is not offered by current implementations.
const MODE_AES256_CBC: u8 = 0x01;

const ECPUBSIZE: usize = 64; // two 32-octet ephemeral public keys
const LINK_MTU_SIZE: usize = 3;
const MTU_BYTEMASK: u32 = 0x1F_FFFF;
const MODE_BYTEMASK: u32 = 0xE0;

// Packet constants used by the link layer.
const TYPE_DATA: u8 = 0x00;
const TYPE_PROOF: u8 = 0x03;
const HEADER_1: u8 = 0x00;
const DEST_SINGLE: u8 = 0x00;
/// Anything addressed to a link id is destination type LINK, not SINGLE.
/// RNS's own `get_packed_flags` always uses LINK for a link packet, and its
/// inbound proof path attaches a proof to the link only when the destination
/// type says LINK. A proof sent as SINGLE is well formed, verifies, and is
/// dropped on arrival, so a client shows the message as sent but never
/// delivered -- which is exactly how this failed against Sideband.
const DEST_LINK: u8 = 0x03;
const CONTEXT_LRRTT: u8 = 0xFE;
const CONTEXT_KEEPALIVE: u8 = 0xFA;
const CONTEXT_LINKCLOSE: u8 = 0xFC;
/// A peer naming itself on a link. LXMF sends this immediately after it wires
/// its reply callback, so it marks the moment a reply becomes receivable.
const CONTEXT_LINKIDENTIFY: u8 = 0xFB;
/// Reticulum's Channel context. See `super::rnsh`.
const CONTEXT_CHANNEL: u8 = 0x0E;
const CONTEXT_LRPROOF: u8 = 0xFF;

const HASH_LEN: usize = 16;
const SIG_LEN: usize = 64;

/// Reticulum's keepalive interval for a link. It drops a link it has not heard
/// from in `keepalive * 4`, which is generous; this node also sends its own so
/// the peer's timer stays fed.
const KEEPALIVE_MS: u32 = 360_000;

/// How long a link that completed its handshake but never carried a packet is
/// kept. Two minutes is Reticulum's own exchange timeout with room to spare: a
/// client that means to use a link sends on it within seconds, and one that does
/// not is holding a slot out of four.
const LINK_ORPHAN_MS: u32 = 120_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkStatus {
    Pending,
    Active,
    Closed,
}

#[derive(Clone, Copy)]
struct LinkEntry {
    link_id: [u8; HASH_LEN],
    /// 64 octets: 32 for the HMAC key, 32 for the AES key, in that order.
    derived_key: [u8; 64],
    peer_sig_pub: [u8; 32],
    mtu: u32,
    status: LinkStatus,
    created_ms: u32,
    last_rx_ms: u32,
    last_tx_ms: u32,
    rx_packets: u32,
    tx_packets: u32,
    /// Application payloads received on this link, which is every decrypted
    /// `0x00` packet and nothing else. Keepalives and identify packets are
    /// deliberately excluded: they are housekeeping a client sends whether or
    /// not it has anything to say, so counting them as use would keep an
    /// abandoned link alive for as long as the client's stack keeps pinging.
    data_in: u32,
    valid: bool,
}

const EMPTY_LINK: LinkEntry = LinkEntry {
    link_id: [0u8; HASH_LEN],
    derived_key: [0u8; 64],
    peer_sig_pub: [0u8; 32],
    mtu: DEFAULT_MTU,
    status: LinkStatus::Closed,
    created_ms: 0,
    last_rx_ms: 0,
    last_tx_ms: 0,
    rx_packets: 0,
    tx_packets: 0,
    data_in: 0,
    valid: false,
};

struct LinkTable {
    links: [LinkEntry; LINK_TABLE_LEN],
    requests_rx: u32,
    requests_bad: u32,
    proofs_tx: u32,
    bytes_in: u32,
    bytes_out: u32,
    decrypt_fail: u32,
    last_error: Option<alloc::string::String>,
}

impl LinkTable {
    const fn new() -> Self {
        Self {
            links: [EMPTY_LINK; LINK_TABLE_LEN],
            requests_rx: 0,
            requests_bad: 0,
            proofs_tx: 0,
            bytes_in: 0,
            bytes_out: 0,
            decrypt_fail: 0,
            last_error: None,
        }
    }
}

/// One guard, one update. This kernel's `Mutex` is not reentrant, and naming the
/// same lock twice in one expression reboots the board (`API-012`).
static LINKS: Mutex<LinkTable> = Mutex::new(LinkTable::new());

/// Keepalive scheduling, atomic so `pump` can read it without the table lock.
static NEXT_KEEPALIVE_MS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u32 {
    (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32
}

fn full_hash(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&h.finalize());
    out
}

fn hex(bytes: &[u8]) -> alloc::string::String {
    let mut s = alloc::string::String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&alloc::format!("{:02x}", b));
    }
    s
}

/// Three octets encoding the link MTU in the low 21 bits and the mode in the
/// top three, big-endian and without the leading octet. Reticulum packs a u32
/// and drops the first byte because the value never reaches it.
fn signalling_bytes(mtu: u32, mode: u8) -> [u8; 3] {
    let v = (mtu & MTU_BYTEMASK) + ((((mode as u32) << 5) & MODE_BYTEMASK) << 16);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

fn mtu_from_signalling(sig: &[u8]) -> u32 {
    (((sig[0] as u32) << 16) | ((sig[1] as u32) << 8) | sig[2] as u32) & MTU_BYTEMASK
}

fn mode_from_signalling(sig: &[u8]) -> u8 {
    ((sig[0] & MODE_BYTEMASK as u8) >> 5) as u8
}

/// SHA-256 of the packet's hashable part with the signalling octets removed,
/// truncated to 16. The hashable part is the flags byte with the header type
/// cleared, then everything from the hops onward.
fn link_id_for(raw: &[u8], payload_len: usize) -> Option<[u8; HASH_LEN]> {
    // raw = flags(1) hops(1) dest(16) context(1) payload(payload_len)
    if raw.len() < 2 + HASH_LEN + 1 + payload_len {
        return None;
    }
    let sig_len = payload_len.saturating_sub(ECPUBSIZE);
    let end = 2 + HASH_LEN + 1 + payload_len - sig_len;
    let mut buf = Vec::with_capacity(end);
    buf.push(raw[0] & 0x0F);
    buf.extend_from_slice(&raw[2..end]);
    Some(full_hash(&buf)[..HASH_LEN].try_into().ok()?)
}

/// AES-256-CBC with PKCS7 padding, and an HMAC-SHA256 over IV and ciphertext.
/// This is Reticulum's Token, a Fernet variant with the version and timestamp
/// fields stripped.
pub(super) fn token_encrypt(key: &[u8; 64], plaintext: &[u8], rng: &mut impl rand_core::RngCore) -> Vec<u8> {
    use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
    use hmac::{Hmac, Mac};

    let (sign_key, enc_key) = key.split_at(32);

    let mut iv = [0u8; 16];
    rand_core::RngCore::fill_bytes(rng, &mut iv);

    // 16-octet block, one extra block for padding.
    let ct_len = ((plaintext.len() / 16) + 1) * 16;
    let mut buf = alloc::vec![0u8; ct_len];
    buf[..plaintext.len()].copy_from_slice(plaintext);

    let ct = match cbc::Encryptor::<aes::Aes256>::new(enc_key.into(), (&iv).into())
        .encrypt_padded_mut::<Pkcs7>(&mut buf, plaintext.len())
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let mut out = Vec::with_capacity(16 + ct.len() + 32);
    out.extend_from_slice(&iv);
    out.extend_from_slice(ct);

    let mut mac = match <Hmac<sha2::Sha256> as Mac>::new_from_slice(sign_key) {
        Ok(m) => m,
        Err(_) => return Vec::new(),
    };
    mac.update(&out);
    out.extend_from_slice(&mac.finalize().into_bytes());
    out
}

pub(super) fn token_decrypt(key: &[u8; 64], token: &[u8]) -> Option<Vec<u8>> {
    use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
    use hmac::{Hmac, Mac};

    if token.len() <= 32 + 16 || (token.len() - 32 - 16) % 16 != 0 {
        return None;
    }
    let (sign_key, enc_key) = key.split_at(32);
    let (signed, tag) = token.split_at(token.len() - 32);

    let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(sign_key).ok()?;
    mac.update(signed);
    if mac.verify_slice(tag).is_err() {
        return None;
    }

    let iv = &signed[..16];
    let ct = &signed[16..];
    let mut buf = ct.to_vec();
    let pt = cbc::Decryptor::<aes::Aes256>::new(enc_key.into(), iv.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .ok()?;
    Some(pt.to_vec())
}

fn ed25519_sign(signing_key: &[u8; 32], msg: &[u8]) -> Option<[u8; SIG_LEN]> {
    use ed25519_dalek::{Signer, SigningKey};
    let sk = SigningKey::from_bytes(signing_key);
    let sig = sk.sign(msg);
    Some(sig.to_bytes())
}

/// Handles a `LINKREQUEST` addressed to this node, and returns the proof packet
/// to put on the wire. **Runs with no kernel lock held**: it does ECDH, HKDF and
/// an Ed25519 signature.
pub fn handle_request(raw: &[u8], payload: &[u8], dest: &[u8; HASH_LEN]) -> Option<Vec<u8>> {
    // payload = initiator ephemeral pub (32) + initiator signing pub (32) + signalling (3)
    if payload.len() < ECPUBSIZE + LINK_MTU_SIZE {
        let mut t = LINKS.lock();
        t.requests_bad = t.requests_bad.saturating_add(1);
        t.last_error = Some(alloc::string::String::from("link request too short"));
        return None;
    }

    let sig_octets = &payload[ECPUBSIZE..ECPUBSIZE + LINK_MTU_SIZE];
    let mode = mode_from_signalling(sig_octets);
    if mode != MODE_AES256_CBC {
        let mut t = LINKS.lock();
        t.requests_bad = t.requests_bad.saturating_add(1);
        t.last_error = Some(alloc::format!("unsupported link mode {}", mode));
        return None;
    }

    let mtu = mtu_from_signalling(sig_octets);
    let link_id = link_id_for(raw, payload.len())?;

    // Our ephemeral key pair for this link, distinct from the identity's static
    // X25519 key: the link key derives from ephemerals so it is forward-secret.
    let mut rng = super::hw_rng();
    let our_secret = x25519_dalek::EphemeralSecret::random_from_rng(&mut rng);
    let our_public = x25519_dalek::PublicKey::from(&our_secret);

    let mut peer_pub = [0u8; 32];
    peer_pub.copy_from_slice(&payload[..32]);
    let shared = our_secret.diffie_hellman(&x25519_dalek::PublicKey::from(peer_pub));

    // HKDF-SHA256, salt = link id, no info, 64 octets out.
    let mut derived = [0u8; 64];
    let hk = hkdf::Hkdf::<sha2::Sha256>::new(Some(&link_id), shared.as_bytes());
    if hk.expand(&[], &mut derived).is_err() {
        return None;
    }

    // The proof signs the link id, our ephemeral public key, our identity's
    // signing public key and the signalling octets, with the destination
    // identity's Ed25519 key.
    let identity = super::identity_key()?;
    let signing_key: [u8; 32] = identity[32..64].try_into().ok()?;
    let signing_pub = {
        use ed25519_dalek::SigningKey;
        SigningKey::from_bytes(&signing_key).verifying_key().to_bytes()
    };

    let mut signed = Vec::with_capacity(HASH_LEN + ECPUBSIZE + LINK_MTU_SIZE);
    signed.extend_from_slice(&link_id);
    signed.extend_from_slice(our_public.as_bytes());
    signed.extend_from_slice(&signing_pub);
    signed.extend_from_slice(sig_octets);

    let signature = ed25519_sign(&signing_key, &signed)?;

    // proof payload = signature (64) + our ephemeral public key (32) + signalling (3)
    let mut proof_payload = Vec::with_capacity(SIG_LEN + 32 + LINK_MTU_SIZE);
    proof_payload.extend_from_slice(&signature);
    proof_payload.extend_from_slice(our_public.as_bytes());
    proof_payload.extend_from_slice(sig_octets);

    // The proof is addressed to the link id, so its destination type is LINK.
    let flags = (HEADER_1 << 6) | (DEST_LINK << 2) | TYPE_PROOF;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1 + proof_payload.len());
    pkt.push(flags);
    pkt.push(0);
    pkt.extend_from_slice(&link_id);
    pkt.push(CONTEXT_LRPROOF);
    pkt.extend_from_slice(&proof_payload);

    // Publish the link before the proof goes out, so an inbound packet that
    // arrives immediately after establishment finds it.
    {
        let mut t = LINKS.lock();
        t.requests_rx = t.requests_rx.saturating_add(1);
        t.proofs_tx = t.proofs_tx.saturating_add(1);
        t.last_error = None;

        let mut peer_sig = [0u8; 32];
        peer_sig.copy_from_slice(&payload[32..64]);

        // Free slot, else the oldest active one, else slot 0. The last resort
        // used to be slot 0 blindly, which is the wrong victim: with four live
        // links it overwrote whichever peer happened to be there first rather
        // than the one most likely to be abandoned.
        let slot = t
            .links
            .iter()
            .position(|l| !l.valid || l.status == LinkStatus::Closed)
            .or_else(|| t.links.iter().position(|l| l.status != LinkStatus::Active))
            .or_else(|| {
                t.links
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, l)| l.last_rx_ms)
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);

        let now = now_ms();
        t.links[slot] = LinkEntry {
            link_id,
            derived_key: derived,
            peer_sig_pub: peer_sig,
            mtu,
            status: LinkStatus::Active,
            created_ms: now,
            last_rx_ms: now,
            last_tx_ms: now,
            rx_packets: 0,
            tx_packets: 1,
            data_in: 0,
            valid: true,
        };
    }

    println!(
        "[rns] link {} established with peer, mtu {}",
        hex(&link_id),
        mtu
    );

    // A link to the `rnsh` destination is a remote-command session. The session
    // is created here rather than on the first channel packet so that a client
    // that opens a link and then says nothing still has somewhere for its
    // version message to land.
    if super::rnsh::is_our_destination(dest) {
        super::rnsh::link_opened(&link_id);
    }

    Some(pkt)
}

/// Handles a packet addressed to one of our link ids. Decrypts it and acts on
/// the context. Returns an optional reply to queue. **No kernel lock held.**
/// Hashable part of a received packet: the flags byte with the header type
/// cleared, then the hops onward. A delivery proof signs the hash of this.
fn packet_hashable(raw: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(raw.len());
    if raw.is_empty() {
        return v;
    }
    v.push(raw[0] & 0x0F);
    v.extend_from_slice(&raw[2..]);
    v
}

/// The hash a delivery proof is made over: the flags byte with its header type
/// cleared, then the hops byte and everything after it. A peer signs this same
/// value for the packets it receives from us, so a proof we accept and a proof we
/// send agree by construction.
pub fn packet_hash(raw: &[u8]) -> [u8; 32] {
    super::transport::full_hash_pub(&packet_hashable(raw))
}

/// Tells a link's peer that this node is done with it.
pub fn close_link(link_id: &[u8; HASH_LEN]) {
    let mut t = LINKS.lock();
    if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *link_id) {
        l.status = LinkStatus::Closed;
        l.valid = false;
    }
}

/// A delivery proof: PROOF, context NONE, addressed to the link id, carrying the
/// packet hash and our signature over it. Unencrypted, and it is what a client
/// shows as "Delivered". It proves acceptance, not that anything acted on the
/// message.
fn delivery_proof(raw: &[u8], link_id: &[u8; HASH_LEN]) -> Option<Vec<u8>> {
    let identity = super::identity_key()?;
    let signing_key: [u8; 32] = identity[32..64].try_into().ok()?;

    let packet_hash = super::transport::full_hash_pub(&packet_hashable(raw));
    let sig = ed25519_sign(&signing_key, &packet_hash)?;

    let mut payload = Vec::with_capacity(32 + SIG_LEN);
    payload.extend_from_slice(&packet_hash);
    payload.extend_from_slice(&sig);

    let flags = (HEADER_1 << 6) | (DEST_LINK << 2) | TYPE_PROOF;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1 + payload.len());
    pkt.push(flags);
    pkt.push(0);
    pkt.extend_from_slice(link_id);
    pkt.push(0x00); // context NONE
    pkt.extend_from_slice(&payload);
    Some(pkt)
}

pub fn handle_link_packet(
    dest: &[u8; HASH_LEN],
    context: u8,
    payload: &[u8],
    raw: &[u8],
) -> Option<Vec<u8>> {
    let (key, peer_sig) = {
        let t = LINKS.lock();
        let entry = t
            .links
            .iter()
            .find(|l| l.valid && l.status == LinkStatus::Active && l.link_id == *dest)?;
        (entry.derived_key, entry.peer_sig_pub)
    };

    // Keepalive carries no payload and is not encrypted. It only proves the peer
    // is alive, which matters because a client sends them and drops a link it
    // hears nothing from.
    if context == CONTEXT_KEEPALIVE {
        touch_rx(dest);
        return None;
    }

    // The peer naming itself. Its content is not needed: the signal matters,
    // because it arrives exactly when the peer's reply callback is wired.
    if context == CONTEXT_LINKIDENTIFY {
        touch_rx(dest);
        super::lxmf::peer_identified(dest);
        return None;
    }

    if context == CONTEXT_LINKCLOSE {
        {
            let mut t = LINKS.lock();
            if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *dest) {
                l.status = LinkStatus::Closed;
                l.valid = false;
            }
        }
        super::rnsh::link_closed(dest);
        println!("[rns] link {} closed by peer", hex(dest));
        return None;
    }

    let plaintext = match token_decrypt(&key, payload) {
        Some(p) => p,
        None => {
            let mut t = LINKS.lock();
            t.decrypt_fail = t.decrypt_fail.saturating_add(1);
            t.last_error = Some(alloc::format!("link {} payload failed to decrypt", hex(dest)));
            return None;
        }
    };

    touch_rx(dest);

    // Reticulum's Channel. `rnsh` is built on it, and it is the one context that
    // carries a framed, ordered message stream rather than one payload.
    //
    // The proof is not optional here. A Channel packet keeps its window slot
    // until the sender sees a delivery proof, so a peer whose packets are never
    // proved retries five times and then tears the link down -- which is exactly
    // what happened before this line existed: the node ran the command three
    // times and the client reported "retry count exceeded" and never showed the
    // output.
    if context == CONTEXT_CHANNEL {
        {
            let mut t = LINKS.lock();
            t.bytes_in = t.bytes_in.saturating_add(plaintext.len() as u32);
            if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *dest) {
                l.data_in = l.data_in.saturating_add(1);
            }
        }
        if let Some(p) = delivery_proof(raw, dest) {
            super::transport::send_raw(p).ok();
        }
        super::rnsh::handle_channel(dest, &plaintext);
        return None;
    }

    match context {
        // The initiator reports its measured RTT immediately after the link
        // goes active. Nothing here consumes it yet; accepting it is what keeps
        // the peer from treating the link as unhealthy.
        CONTEXT_LRRTT => {
            let mut t = LINKS.lock();
            t.bytes_in = t.bytes_in.saturating_add(plaintext.len() as u32);
            None
        }
        // Application data. Over a link the decrypted payload is the whole LXMF
        // message, destination hash included, because LXMF packs it that way for
        // DIRECT delivery.
        0x00 => {
            {
                let mut t = LINKS.lock();
                t.bytes_in = t.bytes_in.saturating_add(plaintext.len() as u32);
                if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *dest) {
                    l.data_in = l.data_in.saturating_add(1);
                }
            }
            let _ = peer_sig;
            // Proof first, then the reply. A client shows the message as
            // delivered on the proof, and queueing the reply ahead of it makes
            // the acknowledgement wait behind application work for no reason.
            if let Some(p) = delivery_proof(raw, dest) {
                let mut t = LINKS.lock();
                t.bytes_out = t.bytes_out.saturating_add(p.len() as u32);
                drop(t);
                super::transport::send_raw(p).ok();
            }

            if let Some(r) = super::lxmf::handle_link_message(&plaintext, dest) {
                let mut t = LINKS.lock();
                t.bytes_out = t.bytes_out.saturating_add(r.len() as u32);
                drop(t);
                super::transport::send_raw(r).ok();
            }
            None
        }

        other => {
            let mut t = LINKS.lock();
            t.bytes_in = t.bytes_in.saturating_add(plaintext.len() as u32);
            t.last_error = Some(alloc::format!(
                "link payload context {:#04x} of {} bytes not handled",
                other,
                plaintext.len()
            ));
            None
        }
    }
}

fn touch_rx(link_id: &[u8; HASH_LEN]) {
    let now = now_ms();
    let mut t = LINKS.lock();
    if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *link_id) {
        l.last_rx_ms = now;
        l.rx_packets = l.rx_packets.saturating_add(1);
    }
}

/// True if `dest` names a live link rather than a destination.
pub fn is_link(dest: &[u8; HASH_LEN]) -> bool {
    let t = LINKS.lock();
    t.links
        .iter()
        .any(|l| l.valid && l.status == LinkStatus::Active && l.link_id == *dest)
}

/// Encrypts `plaintext` with a link's derived key and wraps it as a DATA packet
/// addressed to that link. This is the return path for a peer that opened a link
/// and sent without ever announcing: the link key is already agreed, so no
/// identity public key is needed to answer.
pub fn send_encrypted(link_id: &[u8; HASH_LEN], plaintext: &[u8]) -> Option<Vec<u8>> {
    send_encrypted_ctx(link_id, 0x00, plaintext)
}

/// As `send_encrypted`, but with an explicit link context.
///
/// The context byte is what tells the peer's link layer where a payload belongs.
/// `0x00` is application data, which is what LXMF uses; `0x0E` is Reticulum's
/// Channel, which is what `rnsh` speaks. Sending channel data under `0x00`
/// arrives intact and is discarded, because the peer routes it to the LXMF
/// handler instead of the channel.
pub fn send_encrypted_ctx(link_id: &[u8; HASH_LEN], context: u8, plaintext: &[u8]) -> Option<Vec<u8>> {
    let key = {
        let t = LINKS.lock();
        let e = t
            .links
            .iter()
            .find(|l| l.valid && l.status == LinkStatus::Active && l.link_id == *link_id)?;
        e.derived_key
    };

    let mut rng = super::hw_rng();
    let token = token_encrypt(&key, plaintext, &mut rng);
    if token.is_empty() {
        return None;
    }

    let flags = (HEADER_1 << 6) | (DEST_LINK << 2) | TYPE_DATA;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1 + token.len());
    pkt.push(flags);
    pkt.push(0);
    pkt.extend_from_slice(link_id);
    pkt.push(context);
    pkt.extend_from_slice(&token);

    {
        let mut t = LINKS.lock();
        if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *link_id) {
            l.last_tx_ms = now_ms();
            l.tx_packets = l.tx_packets.saturating_add(1);
        }
        t.bytes_out = t.bytes_out.saturating_add(pkt.len() as u32);
    }
    Some(pkt)
}

/// Whether a link id names a live link, so a caller can choose it as a return
/// path before building anything.
pub fn is_active(link_id: &[u8; HASH_LEN]) -> bool {
    let t = LINKS.lock();
    t.links
        .iter()
        .any(|l| l.valid && l.status == LinkStatus::Active && l.link_id == *link_id)
}

/// Sends a keepalive on a link so the peer's inactivity timer stays fed.
fn send_keepalive(link_id: &[u8; HASH_LEN]) -> Option<Vec<u8>> {
    let flags = (HEADER_1 << 6) | (DEST_LINK << 2) | TYPE_DATA;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1);
    pkt.push(flags);
    pkt.push(0);
    pkt.extend_from_slice(link_id);
    pkt.push(CONTEXT_KEEPALIVE);
    {
        let mut t = LINKS.lock();
        if let Some(l) = t.links.iter_mut().find(|l| l.valid && l.link_id == *link_id) {
            l.last_tx_ms = now_ms();
            l.tx_packets = l.tx_packets.saturating_add(1);
        }
    }
    Some(pkt)
}

/// Schedules keepalives and expires links. Called from the transport pump, with
/// no lock held; returns packets for the transport to queue.
pub fn pump() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let now = now_ms();

    if now >= NEXT_KEEPALIVE_MS.load(Ordering::Relaxed) {
        NEXT_KEEPALIVE_MS.store(now.wrapping_add(KEEPALIVE_MS), Ordering::Relaxed);
        let ids: Vec<[u8; HASH_LEN]> = {
            let t = LINKS.lock();
            t.links
                .iter()
                .filter(|l| l.valid && l.status == LinkStatus::Active)
                .map(|l| l.link_id)
                .collect()
        };
        for id in ids {
            if let Some(p) = send_keepalive(&id) {
                out.push(p);
            }
        }
    }

    // Expire links the peer has abandoned.
    //
    // Two limits, because there are two ways a link stops being wanted. One that
    // carried traffic is dropped after four keepalive intervals of silence, as
    // Reticulum does. One that completed its handshake and then carried nothing
    // -- a client that opened a link, changed its mind, and closed its socket
    // without a LINKCLOSE -- is dropped far sooner, because nothing about it will
    // ever change on its own: the old test also required `rx_packets > 0`, so
    // exactly those links were the ones that never expired. Four slots with
    // zombies in them is a table that overwrites a live peer's link (core-log
    // entry 81).
    //
    // Silence is measured from the later of the two directions, so a link this
    // node is actively answering on is not reaped mid-conversation.
    {
        let mut t = LINKS.lock();
        for l in t.links.iter_mut() {
            if !l.valid || l.status != LinkStatus::Active {
                continue;
            }
            let last = core::cmp::max(l.last_rx_ms, l.last_tx_ms);
            let idle = now.wrapping_sub(last);
            // "Carried" means an application payload moved, not that housekeeping
            // did. An earlier version of this test asked `rx_packets > 0`, which
            // counted the peer's keepalive as use, so a link abandoned a second
            // after it opened was indistinguishable from one in service and sat
            // in the table for the full keepalive window (core-log entry 81).
            let limit = if l.data_in > 0 {
                KEEPALIVE_MS.saturating_mul(4)
            } else {
                LINK_ORPHAN_MS
            };
            if idle > limit {
                l.status = LinkStatus::Closed;
                l.valid = false;
            }
        }
    }

    out
}

/// Live links and counters for `/proc/net/rns`.
pub fn render() -> alloc::string::String {
    let now = now_ms();
    let t = LINKS.lock();
    let live = t
        .links
        .iter()
        .filter(|l| l.valid && l.status == LinkStatus::Active)
        .count();

    let mut out = alloc::format!(
        "links_live: {}\nlink_requests_rx: {}\nlink_requests_bad: {}\nlink_proofs_tx: {}\nlink_bytes_in: {}\nlink_bytes_out: {}\nlink_decrypt_fail: {}\n",
        live,
        t.requests_rx,
        t.requests_bad,
        t.proofs_tx,
        t.bytes_in,
        t.bytes_out,
        t.decrypt_fail,
    );
    if let Some(e) = &t.last_error {
        out.push_str(&alloc::format!("link_last_error: {}\n", e));
    }
    for l in t
        .links
        .iter()
        .filter(|l| l.valid && l.status == LinkStatus::Active)
    {
        out.push_str(&alloc::format!(
            "link {} mtu {} age {}s rx {} tx {} data {}\n",
            hex(&l.link_id),
            l.mtu,
            now.wrapping_sub(l.created_ms) / 1000,
            l.rx_packets,
            l.tx_packets,
            l.data_in,
        ));
    }
    out
}

/// Bytes out accounting, called by the transport when it queues a link packet.
pub fn note_tx(len: usize) {
    let mut t = LINKS.lock();
    t.bytes_out = t.bytes_out.saturating_add(len as u32);
}

/// Number of live links, for the procfs summary.
pub fn live_count() -> usize {
    LINKS
        .lock()
        .links
        .iter()
        .filter(|l| l.valid && l.status == LinkStatus::Active)
        .count()
}

/// Port used by the UDP interface; re-exported so this module is self-contained
/// for readers who start here.
pub const _PORT: u16 = UDP_PORT;
