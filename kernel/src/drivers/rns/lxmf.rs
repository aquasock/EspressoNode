//! LXMF: the message layer Sideband speaks.
//!
//! Cycle 4 of four. A Reticulum link carries bytes; LXMF defines what those
//! bytes mean, and Sideband is an LXMF client with a graphical front end.
//!
//! ## The message
//!
//! An LXMF message is
//!
//! ```text
//! destination hash (16) ‖ source hash (16) ‖ signature (64) ‖ msgpack payload
//! ```
//!
//! and the payload is a four-element array: timestamp, title, content, fields.
//! Title and content are byte strings, not text, so a client that sends binary
//! there is not breaking the format. The signature is the source identity's
//! Ed25519 over
//!
//! ```text
//! destination ‖ source ‖ msgpack payload ‖ sha256(destination ‖ source ‖ payload)
//! ```
//!
//! which is worth reading twice: the message hash is appended to what gets
//! signed, so validation needs the same concatenation rather than the payload
//! alone.
//!
//! ## Two delivery methods, and which one this node can receive
//!
//! An OPPORTUNISTIC message is a single `DATA` packet addressed to the
//! destination, with the payload encrypted to the destination identity's X25519
//! key. A DIRECT message travels over a link and is already protected by the
//! link keys. This node handles the opportunistic form, which is what a reply
//! should use: it is one packet and needs no link back to a client that may have
//! announced once and gone quiet.
//!
//! For an opportunistic packet the destination hash is prepended to the
//! decrypted payload, so the plaintext of the packet is `source_hash ‖ signature
//! ‖ msgpack payload` and the message begins one field earlier.
//!
//! ## Destination
//!
//! The address a client sends to is `lxmf.delivery` under this node's identity.
//! It is a second destination sharing the same key pair, and it must be
//! announced or no client will know it exists.

use core::sync::atomic::{AtomicU32, Ordering};

use alloc::string::String;
use alloc::vec::Vec;

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

use super::msgpack::{self, Encoder, Value};

/// LXMF's own app name and delivery aspect. These are the protocol's, not this
/// project's: a client addresses `lxmf.delivery` by definition.
pub const APP_NAME: &str = "lxmf";
pub const ASPECTS: &str = "delivery";

const HASH_LEN: usize = 16;
const SIG_LEN: usize = 64;

// Packet constants.
const TYPE_DATA: u8 = 0x00;
const HEADER_1: u8 = 0x00;
const DEST_SINGLE: u8 = 0x00;
const CONTEXT_NONE: u8 = 0x00;

/// The name a client shows for this node. It travels in the announce app data,
/// which is signed, so a peer cannot be impersonated by claiming another name
/// without its key.
pub const DISPLAY_NAME: &str = "EspressoNode";

/// Re-announce interval. Reticulum's own default is an hour, which is unhurried
/// for a node that is expected to be found on a bench; this is a diagnostic
/// cadence chosen so a client started at any moment sees the node within a
/// couple of minutes, and it is not a protocol requirement.
const ANNOUNCE_INTERVAL_MS: u32 = 90_000;

static NEXT_ANNOUNCE_MS: AtomicU32 = AtomicU32::new(0);

/// How long a reply may be. An opportunistic message must fit one packet, and
/// Reticulum's MTU for this interface is 500 with 16 octets of header, 32 of
/// encryption overhead and 96 of LXMF envelope, which leaves well over what a
/// short text reply needs. The bound here is a sanity limit, not a protocol one.
const MAX_REPLY_BYTES: usize = 200;

/// Message ids already answered. A client retransmits when it has not seen a
/// delivery proof, and each copy would otherwise be parsed, verified and
/// answered again -- which a person sees as several identical replies.
const MSG_SEEN_LEN: usize = 16;

struct LxmfState {
    seen: [[u8; 32]; MSG_SEEN_LEN],
    seen_next: usize,
    /// Address of this node's `lxmf.delivery` destination.
    delivery: [u8; HASH_LEN],
    have_delivery: bool,
    /// Address of the last peer that messaged us, so `rns reply` has a target.
    last_peer: [u8; HASH_LEN],
    last_peer_delivery: [u8; HASH_LEN],
    have_last_peer: bool,

    messages_rx: u32,
    messages_rx_bad: u32,
    duplicates: u32,
    replies_tx: u32,
    last_title: String,
    last_content: String,
    last_error: Option<String>,
}

impl LxmfState {
    const fn new() -> Self {
        Self {
            seen: [[0u8; 32]; MSG_SEEN_LEN],
            seen_next: 0,
            delivery: [0u8; HASH_LEN],
            have_delivery: false,
            last_peer: [0u8; HASH_LEN],
            last_peer_delivery: [0u8; HASH_LEN],
            have_last_peer: false,
            messages_rx: 0,
            messages_rx_bad: 0,
            duplicates: 0,
            replies_tx: 0,
            last_title: String::new(),
            last_content: String::new(),
            last_error: None,
        }
    }
}

static STATE: Mutex<LxmfState> = Mutex::new(LxmfState::new());

/// Set once the delivery destination has been announced.
static ANNOUNCED: AtomicU32 = AtomicU32::new(0);

fn full_hash(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&h.finalize());
    out
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&alloc::format!("{:02x}", b));
    }
    s
}

/// Address of the `lxmf.delivery` destination for a given identity hash. This is
/// computable by anyone holding the identity's public key, which is how a client
/// addresses a node it has only heard announce.
pub fn delivery_address(identity: &[u8; HASH_LEN]) -> [u8; HASH_LEN] {
    let name_hash = &full_hash(alloc::format!("{}.{}", APP_NAME, ASPECTS).as_bytes())[..10];
    let mut material = Vec::with_capacity(26);
    material.extend_from_slice(name_hash);
    material.extend_from_slice(identity);
    let h = full_hash(&material);
    let mut out = [0u8; HASH_LEN];
    out.copy_from_slice(&h[..HASH_LEN]);
    out
}

/// Called once at boot, after the identity exists. Registers the delivery
/// address so inbound packets can be matched.
pub fn init() {
    let Some(ident) = super::ident_hash() else {
        return;
    };
    let addr = delivery_address(&ident);
    let mut st = STATE.lock();
    st.delivery = addr;
    st.have_delivery = true;
    drop(st);
    println!("[lxmf] delivery destination {}", hex(&addr));
}

/// The delivery address, or all zeros if `init` has not run.
pub fn address() -> [u8; HASH_LEN] {
    STATE.lock().delivery
}

pub fn is_our_delivery(dest: &[u8; HASH_LEN]) -> bool {
    let st = STATE.lock();
    st.have_delivery && st.delivery == *dest
}

// ---------------------------------------------------------------------------
// Message parsing
// ---------------------------------------------------------------------------

pub struct Message {
    pub destination: [u8; HASH_LEN],
    pub source: [u8; HASH_LEN],
    pub timestamp: f64,
    pub title: Vec<u8>,
    pub content: Vec<u8>,
    pub fields: Value,
    /// `true` once the source identity's signature over the message verified.
    pub verified: bool,
    /// The LXMF message hash: sha256 of destination, source and payload. Used to
    /// recognise a retransmission.
    pub id: [u8; 32],
}

#[derive(Debug)]
pub enum LxmfError {
    Short,
    Msgpack,
    MissingField,
    BadField,
}

impl Message {
    /// Parses and verifies an LXMF message. `bytes` is the whole message
    /// including the leading destination hash.
    ///
    /// Verification needs the source's public key, which arrives by announce;
    /// without it the message still parses but is reported unverified rather
    /// than discarded, so an operator can see that a peer spoke without being
    /// able to prove who it was.
    pub fn unpack(bytes: &[u8]) -> Result<Message, LxmfError> {
        if bytes.len() < 2 * HASH_LEN + SIG_LEN + 1 {
            return Err(LxmfError::Short);
        }

        let mut destination = [0u8; HASH_LEN];
        destination.copy_from_slice(&bytes[..HASH_LEN]);
        let mut source = [0u8; HASH_LEN];
        source.copy_from_slice(&bytes[HASH_LEN..2 * HASH_LEN]);
        let signature = &bytes[2 * HASH_LEN..2 * HASH_LEN + SIG_LEN];
        let packed = &bytes[2 * HASH_LEN + SIG_LEN..];

        let payload = msgpack::decode_exact(packed).map_err(|_| LxmfError::Msgpack)?;
        let arr = payload.as_array().ok_or(LxmfError::BadField)?;
        if arr.len() < 4 {
            return Err(LxmfError::MissingField);
        }

        let timestamp = arr[0].as_f64().ok_or(LxmfError::BadField)?;
        let title = arr[1]
            .as_bytes()
            .ok_or(LxmfError::BadField)?
            .to_vec();
        let content = arr[2]
            .as_bytes()
            .ok_or(LxmfError::BadField)?
            .to_vec();
        let fields = arr[3].clone();

        // A stamp, if a client attached one, is a fifth element and is not part
        // of the signed payload: the hash is taken over the four-element form.
        let signed_payload = if arr.len() > 4 {
            let mut e = Encoder::with_capacity(packed.len());
            e.array_len(4);
            e.f64(timestamp);
            e.bin(&title);
            e.bin(&content);
            if let Value::Map(m) = &fields {
                e.map_len(m.len());
                for (k, v) in m {
                    encode_value(&mut e, k);
                    encode_value(&mut e, v);
                }
            } else {
                e.map_len(0);
            }
            e.finish()
        } else {
            packed.to_vec()
        };

        // signed = dest ‖ source ‖ payload ‖ sha256(dest ‖ source ‖ payload)
        let mut hashed = Vec::with_capacity(2 * HASH_LEN + signed_payload.len());
        hashed.extend_from_slice(&destination);
        hashed.extend_from_slice(&source);
        hashed.extend_from_slice(&signed_payload);
        let message_hash = full_hash(&hashed);

        let mut signed = Vec::with_capacity(hashed.len() + 32);
        signed.extend_from_slice(&hashed);
        signed.extend_from_slice(&message_hash);

        let verified = super::transport::peer_pubkey(&source)
            .map(|pk| verify_ed25519(&pk[32..], &signed, signature))
            .unwrap_or(false);

        Ok(Message {
            destination,
            source,
            timestamp,
            title,
            content,
            fields,
            verified,
            id: message_hash,
        })
    }
}

fn encode_value(e: &mut Encoder, v: &Value) {
    match v {
        Value::Nil => e.nil(),
        Value::Bool(b) => e.bool(*b),
        Value::UInt(u) => e.uint(*u),
        Value::Int(i) => e.int(*i),
        Value::F32(f) => e.f64(*f as f64),
        Value::F64(f) => e.f64(*f),
        Value::Bin(b) => e.bin(b),
        Value::Str(s) => e.str(s),
        Value::Array(a) => {
            e.array_len(a.len());
            for x in a {
                encode_value(e, x);
            }
        }
        Value::Map(m) => {
            e.map_len(m.len());
            for (k, v) in m {
                encode_value(e, k);
                encode_value(e, v);
            }
        }
    }
}

fn verify_ed25519(pubkey: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    if pubkey.len() != 32 || sig.len() != 32 + 32 {
        return false;
    }
    let mut pk = [0u8; 32];
    pk.copy_from_slice(pubkey);
    let key = match VerifyingKey::from_bytes(&pk) {
        Ok(k) => k,
        Err(_) => return false,
    };
    let mut s = [0u8; 64];
    s.copy_from_slice(sig);
    key.verify(msg, &Signature::from_bytes(&s)).is_ok()
}

// ---------------------------------------------------------------------------
// Destination packet encryption
// ---------------------------------------------------------------------------

/// Encrypts to a destination identity: an ephemeral X25519 key pair, HKDF salted
/// with the destination's identity hash, and a Token. This is a different
/// construction from the link Token, which salts with the link id.
fn encrypt_to(pubkey: &[u8; 64], identity_hash: &[u8; HASH_LEN], plaintext: &[u8]) -> Option<Vec<u8>> {
    let mut rng = super::hw_rng();
    let eph = x25519_dalek::EphemeralSecret::random_from_rng(&mut rng);
    let eph_pub = x25519_dalek::PublicKey::from(&eph);

    let mut recipient = [0u8; 32];
    recipient.copy_from_slice(&pubkey[..32]);
    let shared = eph.diffie_hellman(&x25519_dalek::PublicKey::from(recipient));

    let mut key = [0u8; 64];
    let hk = hkdf::Hkdf::<sha2::Sha256>::new(Some(identity_hash), shared.as_bytes());
    hk.expand(&[], &mut key).ok()?;

    let token = super::link::token_encrypt(&key, plaintext, &mut rng);
    if token.is_empty() {
        return None;
    }

    let mut out = Vec::with_capacity(32 + token.len());
    out.extend_from_slice(eph_pub.as_bytes());
    out.extend_from_slice(&token);
    Some(out)
}

/// Decrypts a destination packet addressed to this node's identity.
fn decrypt_from(our_key: &[u8; 64], our_identity_hash: &[u8; HASH_LEN], ciphertext: &[u8]) -> Option<Vec<u8>> {
    if ciphertext.len() < 32 + 16 + 32 {
        return None;
    }
    let mut peer = [0u8; 32];
    peer.copy_from_slice(&ciphertext[..32]);

    let mut secret = [0u8; 32];
    secret.copy_from_slice(&our_key[..32]);
    let ours = x25519_dalek::StaticSecret::from(secret);
    let shared = ours.diffie_hellman(&x25519_dalek::PublicKey::from(peer));

    let mut key = [0u8; 64];
    let hk = hkdf::Hkdf::<sha2::Sha256>::new(Some(our_identity_hash), shared.as_bytes());
    hk.expand(&[], &mut key).ok()?;

    super::link::token_decrypt(&key, &ciphertext[32..])
}

// ---------------------------------------------------------------------------
// Inbound
// ---------------------------------------------------------------------------

/// Handles an opportunistic message addressed to our delivery destination.
/// Returns a reply packet to queue, if one was produced. **No kernel lock held.**
pub fn handle_opportunistic(payload: &[u8]) -> Option<Vec<u8>> {
    let Some(our_key) = super::identity_key() else {
        return None;
    };
    let Some(our_ident) = super::ident_hash() else {
        return None;
    };

    let plaintext = match decrypt_from(&our_key, &our_ident, payload) {
        Some(p) => p,
        None => {
            let mut st = STATE.lock();
            st.messages_rx_bad = st.messages_rx_bad.saturating_add(1);
            st.last_error = Some(String::from("message did not decrypt"));
            return None;
        }
    };

    // The packet's plaintext is source_hash ‖ signature ‖ payload; the message
    // itself starts one field earlier, with the destination hash.
    let our_delivery = address();
    let mut full = Vec::with_capacity(HASH_LEN + plaintext.len());
    full.extend_from_slice(&our_delivery);
    full.extend_from_slice(&plaintext);

    let msg = match Message::unpack(&full) {
        Ok(m) => m,
        Err(e) => {
            let mut st = STATE.lock();
            st.messages_rx_bad = st.messages_rx_bad.saturating_add(1);
            st.last_error = Some(alloc::format!("message parse: {:?}", e));
            return None;
        }
    };

    let id = msg.id;
    finish_message(msg, id)
}

/// `true` if this message id was already handled. The id is the LXMF message
/// hash, which covers destination, source and payload, so two different
/// messages cannot collide on it.
fn message_is_duplicate(id: [u8; 32]) -> bool {
    let mut st = STATE.lock();
    if st.seen.iter().any(|s| *s == id) {
        return true;
    }
    let idx = st.seen_next;
    st.seen[idx] = id;
    st.seen_next = (idx + 1) % MSG_SEEN_LEN;
    false
}

/// Records an accepted message, then builds a reply to its sender.
fn finish_message(msg: Message, id: [u8; 32]) -> Option<Vec<u8>> {
    if message_is_duplicate(id) {
        let mut st = STATE.lock();
        st.duplicates = st.duplicates.saturating_add(1);
        return None;
    }

    let title = String::from_utf8_lossy(&msg.title).into_owned();
    let content = String::from_utf8_lossy(&msg.content).into_owned();

    println!(
        "[lxmf] message from {} verified={} content={:?}",
        hex(&msg.source),
        msg.verified,
        content
    );

    let reply_text = reply_to(&title, &content);

    {
        let mut st = STATE.lock();
        st.messages_rx = st.messages_rx.saturating_add(1);
        st.last_title = title;
        st.last_content = content;
        if !msg.verified {
            st.last_error = Some(String::from("message signature unverified"));
        } else {
            st.last_error = None;
        }
        // An LXMF message names its source by destination address, so the reply
        // goes straight back to it. The identity hash that salts the encryption
        // is derived from the public key instead.
        st.last_peer = msg.source;
        st.last_peer_delivery = msg.source;
        st.have_last_peer = true;
    }

    // Answer the sender. A reply goes to the peer's delivery destination,
    // encrypted to the peer's identity, as a single opportunistic packet.
    let Some(peer_key) = super::transport::peer_pubkey(&msg.source) else {
        let mut st = STATE.lock();
        st.last_error = Some(String::from("no public key for sender; reply skipped"));
        return None;
    };

    match build_opportunistic(&peer_key, &msg.source, &reply_text) {
        Some(pkt) => {
            let mut st = STATE.lock();
            st.replies_tx = st.replies_tx.saturating_add(1);
            Some(pkt)
        }
        None => None,
    }
}

/// Handles an LXMF message that arrived decrypted over a link. Unlike the
/// opportunistic form the destination hash is already at the front, because
/// LXMF packs the whole message for DIRECT delivery.
pub fn handle_link_message(bytes: &[u8]) -> Option<Vec<u8>> {
    let msg = match Message::unpack(bytes) {
        Ok(m) => m,
        Err(e) => {
            let mut st = STATE.lock();
            st.messages_rx_bad = st.messages_rx_bad.saturating_add(1);
            st.last_error = Some(alloc::format!("link message parse: {:?}", e));
            return None;
        }
    };
    let id = msg.id;
    finish_message(msg, id)
}

/// What to say back. The content carries whatever the peer typed, so a node that
/// only answered commands would ignore an ordinary chat message -- which reads
/// to an operator as the node being offline.
fn reply_to(title: &str, content: &str) -> String {
    let body = content.trim();
    let t = title.trim();

    let answer = if body.is_empty() {
        String::from("espressonode here; empty message received")
    } else if body.eq_ignore_ascii_case("ping") {
        String::from("pong")
    } else if body.eq_ignore_ascii_case("id") {
        let d = hex(&address());
        alloc::format!("espressonode lxmf {}", d)
    } else {
        alloc::format!("espressonode received: {}", body)
    };

    if t.is_empty() {
        answer
    } else {
        alloc::format!("{} (re: {})", answer, t)
    }
}

/// Builds a complete opportunistic packet: the LXMF message, signed with this
/// node's identity, then encrypted to the peer.
/// `peer_dest` is the peer's delivery destination, which is what the packet is
/// addressed to; the identity hash used as the HKDF salt is derived from
/// `peer_key`, because encryption targets the identity rather than the address.
fn build_opportunistic(peer_key: &[u8; 64], peer_dest: &[u8; HASH_LEN], text: &str) -> Option<Vec<u8>> {
    let Some(our_key) = super::identity_key() else {
        return None;
    };
    let Some(our_ident) = super::ident_hash() else {
        return None;
    };

    let mut content = text;
    if content.len() > MAX_REPLY_BYTES {
        content = &text[..MAX_REPLY_BYTES];
    }

    let dest = *peer_dest;
    let peer_identity = {
        let mut h = [0u8; HASH_LEN];
        h.copy_from_slice(&full_hash(peer_key)[..HASH_LEN]);
        h
    };

    // Payload: [timestamp, title, content, fields]
    let now = super::wall_secs_pub();
    if now < 1_577_836_800 {
        let mut st = STATE.lock();
        st.last_error = Some(String::from("clock unset; reply not sent"));
        return None;
    }

    let mut enc = Encoder::with_capacity(128);
    enc.array_len(4);
    enc.f64(now as f64);
    enc.bin(b"");
    enc.bin(content.as_bytes());
    enc.map_len(0);
    let packed = enc.finish();

    // signed = dest ‖ source ‖ payload ‖ sha256(dest ‖ source ‖ payload)
    let mut hashed = Vec::with_capacity(2 * HASH_LEN + packed.len());
    hashed.extend_from_slice(&dest);
    hashed.extend_from_slice(&our_ident);
    hashed.extend_from_slice(&packed);
    let message_hash = full_hash(&hashed);

    let mut to_sign = Vec::with_capacity(hashed.len() + 32);
    to_sign.extend_from_slice(&hashed);
    to_sign.extend_from_slice(&message_hash);

    let signing_key: [u8; 32] = our_key[32..64].try_into().ok()?;
    let sig = {
        use ed25519_dalek::{Signer, SigningKey};
        SigningKey::from_bytes(&signing_key).sign(&to_sign)
    };

    // Message = dest ‖ source ‖ signature ‖ payload. The packet carries
    // source ‖ signature ‖ payload, with the destination prepended on receipt.
    let mut inside = Vec::with_capacity(HASH_LEN + SIG_LEN + packed.len());
    inside.extend_from_slice(&our_ident);
    inside.extend_from_slice(&sig.to_bytes());
    inside.extend_from_slice(&packed);

    let ciphertext = encrypt_to(peer_key, &peer_identity, &inside)?;

    // DATA packet to the peer's delivery destination, destination type SINGLE.
    let flags = (HEADER_1 << 6) | (DEST_SINGLE << 2) | TYPE_DATA;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1 + ciphertext.len());
    pkt.push(flags);
    pkt.push(0);
    pkt.extend_from_slice(&dest);
    pkt.push(CONTEXT_NONE);
    pkt.extend_from_slice(&ciphertext);
    Some(pkt)
}

/// Sends a reply to the last peer that messaged this node, on demand from
/// userland. Returns the number of packets queued.
pub fn reply_last(text: &str) -> KResult<usize> {
    let (peer, peer_delivery) = {
        let st = STATE.lock();
        if !st.have_last_peer {
            return Err(KError::NotFound);
        }
        (st.last_peer, st.last_peer_delivery)
    };
    let _ = peer_delivery;

    let key = super::transport::peer_pubkey(&peer).ok_or(KError::NotFound)?;
    let pkt = build_opportunistic(&key, &peer, text).ok_or(KError::IoError)?;
    super::transport::send_raw(pkt)?;
    let mut st = STATE.lock();
    st.replies_tx = st.replies_tx.saturating_add(1);
    Ok(1)
}

/// Announces the delivery destination so clients can find it.
pub fn announce() -> KResult<()> {
    if super::wall_secs_pub() < 1_577_836_800 {
        return Err(KError::WouldBlock);
    }

    // Announce app data is the three-element array
    // `[display_name, stamp_cost, [supported_functionality]]`. A client renders
    // element 0 as the contact name and reads element 1 as the stamp cost it
    // must pay; omitting the whole blob leaves a peer with no name, and a
    // client that rejects an unparseable blob would not list the node at all.
    // SF_COMPRESSION is 0x00 in LXMF 1.2.1 and is the only flag defined.
    let app_data = {
        let mut e = super::msgpack::Encoder::with_capacity(48);
        e.array_len(3);
        e.bin(DISPLAY_NAME.as_bytes());
        e.nil(); // stamp cost: none required
        e.array_len(1);
        e.uint(0x00); // SF_COMPRESSION
        e.finish()
    };

    let bytes = super::announce_for(APP_NAME, ASPECTS, Some(&app_data)).map_err(|_| KError::IoError)?;
    super::transport::send_raw(bytes)?;
    ANNOUNCED.fetch_add(1, Ordering::Relaxed);
    println!("[lxmf] delivery destination announced");
    Ok(())
}

/// `true` if the delivery destination has been announced at least once.
pub fn announced() -> bool {
    ANNOUNCED.load(Ordering::Relaxed) > 0
}

/// Re-announces the delivery destination on a timer, and returns packets for the
/// transport to queue. **No kernel lock held.**
///
/// Without this a node is only discoverable in the window right after someone
/// asks it to announce, which for a client started later is never. It is also
/// why losing the clock matters twice: the guard inside `announce()` refuses
/// below 2020, so the timer is harmless before `sntp`.
pub fn pump() -> Vec<Vec<u8>> {
    // Check the clock BEFORE claiming the interval. The first version stored the
    // next slot and then bailed on an unset clock, so the first announce after
    // the clock was finally set waited a further full interval for nothing.
    if super::wall_secs_pub() < 1_577_836_800 {
        return Vec::new();
    }

    let now = (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32;
    if now < NEXT_ANNOUNCE_MS.load(Ordering::Relaxed) {
        return Vec::new();
    }
    NEXT_ANNOUNCE_MS.store(now.wrapping_add(ANNOUNCE_INTERVAL_MS), Ordering::Relaxed);


    let app_data = {
        let mut e = super::msgpack::Encoder::with_capacity(48);
        e.array_len(3);
        e.bin(DISPLAY_NAME.as_bytes());
        e.nil();
        e.array_len(1);
        e.uint(0x00);
        e.finish()
    };

    match super::announce_for(APP_NAME, ASPECTS, Some(&app_data)) {
        Ok(bytes) => {
            ANNOUNCED.fetch_add(1, Ordering::Relaxed);
            alloc::vec![bytes]
        }
        Err(_) => Vec::new(),
    }
}

/// Message counters and the last message, for `/proc/net/rns`.
pub fn render() -> String {
    let st = STATE.lock();
    let mut out = alloc::format!(
        "lxmf_display_name: {}\nlxmf_delivery: {}\nlxmf_announced: {}\nlxmf_messages_rx: {}\nlxmf_messages_rx_bad: {}\nlxmf_duplicates: {}\nlxmf_replies_tx: {}\n",
        DISPLAY_NAME,
        if st.have_delivery { hex(&st.delivery) } else { String::from("-") },
        announced(),
        st.messages_rx,
        st.messages_rx_bad,
        st.duplicates,
        st.replies_tx,
    );
    if let Some(e) = &st.last_error {
        out.push_str(&alloc::format!("lxmf_last_error: {}\n", e));
    }
    if !st.last_content.is_empty() {
        out.push_str(&alloc::format!("lxmf_last_content: {}\n", st.last_content));
    }
    out
}
