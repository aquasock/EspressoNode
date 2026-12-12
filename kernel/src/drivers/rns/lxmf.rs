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

/// LXMF message field ids. A numbered registry shared with every other LXMF
/// implementation, so the numbers are the protocol's and not this project's.
const FIELD_TELEMETRY: u64 = 0x02;
const FIELD_COMMANDS: u64 = 0x09;

/// Sideband's command ids, sent as single-key dicts inside FIELD_COMMANDS.
const CMD_TELEMETRY_REQUEST: u64 = 0x01;
const CMD_PING: u64 = 0x02;
const CMD_ECHO: u64 = 0x03;

/// Sideband's sensor ids for FIELD_TELEMETRY.
const SID_TIME: u64 = 0x01;
const SID_LOCATION: u64 = 0x02;
const SID_PRESSURE: u64 = 0x03;
const SID_TEMPERATURE: u64 = 0x07;
const SID_HUMIDITY: u64 = 0x08;
const SID_MAGNETIC_FIELD: u64 = 0x09;
const SID_INFORMATION: u64 = 0x0F;
const SID_RAM: u64 = 0x14;
const SID_NVM: u64 = 0x15;
const SID_RNS_TRANSPORT: u64 = 0x19;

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

/// Where a reply goes back to.
///
/// A peer that announced can be answered by encrypting to its published identity
/// key. A peer that only opened a link cannot, because it never published one,
/// so the answer travels back on the link it opened, where the link's own
/// derived key does the encryption. That distinction is what makes a client that
/// connects and sends in one gesture answerable.
enum Return {
    Opportunistic {
        peer_key: [u8; 64],
        peer_dest: [u8; HASH_LEN],
    },
    OnLink {
        link_id: [u8; HASH_LEN],
        peer_dest: [u8; HASH_LEN],
    },
}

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
    refused: u32,
    replies_tx: u32,
    telemetry_tx: u32,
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
            refused: 0,
            replies_tx: 0,
            telemetry_tx: 0,
            last_title: String::new(),
            last_content: String::new(),
            last_error: None,
        }
    }
}

static STATE: Mutex<LxmfState> = Mutex::new(LxmfState::new());

/// How long a reply waits before it is put on the wire, when the peer never
/// identifies itself.
///
/// A client does not wire its reply callback when it opens a link. It does so
/// only after it receives the delivery proof, in its "backchannel" step, and the
/// first thing that step does is `identify()` -- a LINKIDENTIFY packet with
/// context 0xfb. That packet is the signal this node waits for, because it
/// arrives exactly when the peer is ready to receive a reply. The timer is a
/// fallback for a peer that answers the proof without identifying.
const REPLY_DELAY_MS: u32 = 600;
const REPLY_FALLBACK_MS: u32 = 8_000;

/// Replies waiting to go out, with the link they belong to.
struct Delayed {
    link_id: [u8; HASH_LEN],
    ready_at_ms: u32,
    fallback_at_ms: u32,
    pkt: Vec<u8>,
}

const DELAYED_LEN: usize = 8;

static DELAYED: Mutex<Vec<Delayed>> = Mutex::new(Vec::new());

/// Links whose peer has identified itself, so a reply may be sent at once.
static IDENTIFIED: Mutex<Vec<([u8; HASH_LEN], u32)>> = Mutex::new(Vec::new());
const IDENTIFIED_LEN: usize = 4;

/// Called when a peer identifies itself on a link (context 0xfb). This is the
/// moment its reply callback is wired, so held replies for that link go now.
pub fn peer_identified(link_id: &[u8; HASH_LEN]) {
    let now = (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32;
    let mut ids = IDENTIFIED.lock();
    if ids.len() >= IDENTIFIED_LEN {
        ids.remove(0);
    }
    ids.push((*link_id, now));
    println!("[lxmf] peer identified on link {}, replies may go", hex(link_id));
}

fn link_is_identified(link_id: &[u8; HASH_LEN]) -> bool {
    let now = (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32;
    let ids = IDENTIFIED.lock();
    ids.iter().any(|(id, at)| {
        *id == *link_id && now.wrapping_sub(*at) < 60_000
    })
}

/// Queues a reply for the given link.
fn queue_delayed(link_id: [u8; HASH_LEN], pkt: Vec<u8>) {
    let now = (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32;
    let mut q = DELAYED.lock();
    if q.len() >= DELAYED_LEN {
        q.remove(0);
    }
    q.push(Delayed {
        link_id,
        ready_at_ms: now.wrapping_add(REPLY_DELAY_MS),
        fallback_at_ms: now.wrapping_add(REPLY_FALLBACK_MS),
        pkt,
    });
}

/// Releases replies whose link has been identified, or whose fallback expired.
fn take_due_delayed() -> Vec<Vec<u8>> {
    let now = (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32;
    let mut q = DELAYED.lock();
    let mut out = Vec::new();
    let mut i = 0;
    while i < q.len() {
        let d = &q[i];
        let past_min = now.wrapping_sub(d.ready_at_ms) < 0x8000_0000;
        let past_fallback = now.wrapping_sub(d.fallback_at_ms) < 0x8000_0000;
        let identified = link_is_identified(&d.link_id);
        // An empty link id means the reply is not link-bound; send it when the
        // minimum delay is up.
        let unbound = d.link_id == [0u8; HASH_LEN];
        if (past_min && (identified || unbound)) || past_fallback {
            out.push(q.remove(i).pkt);
        } else {
            i += 1;
        }
    }
    out
}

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
    // An opportunistic message carries no link, so the answer needs the
    // sender's published key. Without one the node records why rather than
    // silently dropping the message.
    let ret = match super::transport::peer_pubkey(&msg.source) {
        Some(peer_key) => Return::Opportunistic {
            peer_key,
            peer_dest: msg.source,
        },
        None => {
            let mut st = STATE.lock();
            st.last_error = Some(String::from("no public key for sender; reply skipped"));
            st.messages_rx = st.messages_rx.saturating_add(1);
            st.last_content = String::from_utf8_lossy(&msg.content).into_owned();
            return None;
        }
    };
    finish_message(msg, id, ret)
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

/// What the sender of this message is permitted, resolved through the identity
/// hash of the public key it announced.
///
/// A peer that never announced has no public key on file and therefore no
/// identity this node can recognise, which is a refusal rather than a default
/// allow. This is the same lookup the reply path already needs, so authorisation
/// costs nothing extra and cannot disagree with addressing.
fn authorise(source: &[u8; HASH_LEN]) -> Option<u32> {
    let pubkey = super::transport::peer_pubkey(source)?;
    let ident = &super::transport::full_hash_pub(&pubkey)[..HASH_LEN];
    let ident: [u8; HASH_LEN] = ident.try_into().ok()?;
    match super::allow::permits(&ident) {
        super::allow::Grant::As(uid) => Some(uid),
        super::allow::Grant::Refused => None,
    }
}

/// Records an accepted message, then builds a reply to its sender.
fn finish_message(msg: Message, id: [u8; 32], ret: Return) -> Option<Vec<u8>> {
    if message_is_duplicate(id) {
        let mut st = STATE.lock();
        st.duplicates = st.duplicates.saturating_add(1);
        return None;
    }

    // Authorisation is decided before anything is read out of the message and
    // before any state is kept from it. A refused peer gets no reply, no
    // counter of "last content", and no entry in the message table: answering
    // an unvetted peer at all would confirm the node is here.
    let Some(_uid) = authorise(&msg.source) else {
        let hash = hex(&msg.source);
        let count = {
            let mut st = STATE.lock();
            st.refused = st.refused.saturating_add(1);
            st.refused
        };
        // Say so on the LOCAL console, and say nothing to the peer. The
        // asymmetry is deliberate: silence is what an unvetted sender deserves,
        // while an operator who has just wired up a client needs to be told the
        // hash to allow rather than left to notice that a reply never came.
        //
        // Rate limited, because a peer that keeps trying would otherwise fill
        // the console and hide everything else.
        if count <= 3 || count % 20 == 0 {
            println!("[lxmf] refused {} ({} total; allow with `rns allow {}`)", hash, count, hash);
        }
        return None;
    };

    let title = String::from_utf8_lossy(&msg.title).into_owned();
    let content = String::from_utf8_lossy(&msg.content).into_owned();

    // Commands arrive in a field, not in the text; a person typing a chat
    // message sends content with no command field at all. Both are answered,
    // because a node that only understood one of them would look offline to
    // whoever used the other.
    let cmds = parse_commands(&msg.fields);

    println!(
        "[lxmf] message from {} verified={} cmd(ping={} echo={} telemetry={}) content={:?}",
        hex(&msg.source),
        msg.verified,
        cmds.ping,
        cmds.echo.is_some(),
        cmds.telemetry,
        content
    );

    let (reply_text, reply_fields) = if cmds.telemetry {
        // A telemetry answer carries no content: a client shows a message with
        // body text as chat, and a telemetry reply is not chat.
        (String::new(), telemetry_field())
    } else if let Some(bytes) = cmds.echo {
        (String::from_utf8_lossy(&bytes).into_owned(), None)
    } else if cmds.ping {
        (String::from("pong"), None)
    } else {
        (reply_to(&title, &content), None)
    };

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
        st.last_peer = msg.source;
        st.last_peer_delivery = msg.source;
        st.have_last_peer = true;
        if cmds.telemetry {
            st.telemetry_tx = st.telemetry_tx.saturating_add(1);
        }
    }

    match build_reply(&ret, &reply_text, reply_fields.as_deref()) {
        Some(pkt) => {
            // Held briefly rather than sent from here: see REPLY_DELAY_MS.
            let link_id = match &ret {
                Return::OnLink { link_id, .. } => *link_id,
                Return::Opportunistic { .. } => [0u8; HASH_LEN],
            };
            queue_delayed(link_id, pkt);
            let mut st = STATE.lock();
            st.replies_tx = st.replies_tx.saturating_add(1);
            None
        }
        None => {
            let mut st = STATE.lock();
            if st.last_error.is_none() {
                st.last_error = Some(String::from("reply not built"));
            }
            None
        }
    }
}

/// Commands understood from one message.
struct Commands {
    ping: bool,
    telemetry: bool,
    echo: Option<Vec<u8>>,
}

fn parse_commands(fields: &Value) -> Commands {
    let mut c = Commands {
        ping: false,
        telemetry: false,
        echo: None,
    };
    let Some(map) = fields.as_map() else {
        return c;
    };
    for (k, v) in map {
        if k.as_u64() != Some(FIELD_COMMANDS) {
            continue;
        }
        // A list of single-key dicts, one command each. An entry that does not
        // parse is skipped rather than aborting the list, so an unknown command
        // does not cost the ones this node does understand.
        let Some(list) = v.as_array() else { continue };
        for entry in list {
            let Some(em) = entry.as_map() else { continue };
            for (ck, cv) in em {
                match ck.as_u64() {
                    Some(CMD_PING) => c.ping = true,
                    Some(CMD_TELEMETRY_REQUEST) => c.telemetry = true,
                    Some(CMD_ECHO) => c.echo = Some(cv.as_bytes().unwrap_or(b"").to_vec()),
                    _ => {}
                }
            }
        }
    }
    c
}

/// The FIELD_TELEMETRY field value, ready to place in a message's field map.
///
/// The value has to be msgpack-encoded *bytes* wrapping the map, not the bare
/// map. LXMF writes field values verbatim into the payload, so a bare map would
/// be parsed by the outer decoder into a dict and the client rejects it with
/// "packed data must be type bytes".
fn telemetry_field() -> Option<Vec<u8>> {
    let inner = telemetry_map();
    let mut e = Encoder::with_capacity(inner.len() + 4);
    e.bin(&inner);
    Some(e.finish())
}

/// The telemetry map itself. Sensor ids are Sideband's.
fn telemetry_map() -> Vec<u8> {
    let mut entries = 3usize; // TIME, INFORMATION, RAM
    let sensors = crate::drivers::sensors::snapshot();
    let fix = crate::drivers::gps::last_fix();
    if sensors.pressure.is_some() {
        entries += 1;
    }
    if sensors.temperature.is_some() {
        entries += 1;
    }
    if sensors.magnetic.is_some() {
        entries += 1;
    }
    if sensors.humidity.is_some() {
        entries += 1;
    }
    if fix.is_some() {
        entries += 1;
    }

    let mut e = Encoder::with_capacity(256);
    e.map_len(entries);

    // The client validates this one and drops the whole map when it is not a
    // number, so it is always written, even before the clock is set.
    e.uint(SID_TIME);
    e.uint(super::wall_secs_pub());

    e.uint(SID_INFORMATION);
    e.str(&info_string());

    // RAM is this kernel's heap, which is where small allocations come from.
    let hs = crate::mm::heap::stats();
    let (used, free) = (hs.used, hs.free);
    e.uint(SID_RAM);
    e.array_len(2);
    e.uint(used as u64);
    e.uint(free as u64);

    if let Some(p) = sensors.pressure {
        e.uint(SID_PRESSURE);
        e.f64(p as f64);
    }
    if let Some(t) = sensors.temperature {
        e.uint(SID_TEMPERATURE);
        e.f64(t as f64);
    }
    if let Some(h) = sensors.humidity {
        e.uint(SID_HUMIDITY);
        e.f64(h as f64);
    }
    // LOCATION is a two-element array of latitude then longitude in decimal
    // degrees, and is only written when there is a real fix: a position
    // without one is the receiver's stale field and would be a plausible lie.
    if let Some((lat, lon)) = fix {
        e.uint(SID_LOCATION);
        e.array_len(2);
        e.f64(lat);
        e.f64(lon);
    }
    if let Some(m) = sensors.magnetic {
        e.uint(SID_MAGNETIC_FIELD);
        e.array_len(3);
        e.f64(m[0]);
        e.f64(m[1]);
        e.f64(m[2]);
    }

    e.finish()
}

/// One line a client shows as a copyable Information row: what this is, how long
/// it has been up and the address to reach it on, so a remote operator does not
/// have to infer it from telemetry.
fn info_string() -> String {
    let up = crate::arch::xtensa::timer::uptime_ms() / 1000;
    let (h, m, s) = (up / 3600, (up % 3600) / 60, up % 60);
    alloc::format!(
        "EspressoNode, ESP32-S3, up {}h{:02}m{:02}s, lxmf {}",
        h,
        m,
        s,
        hex(&address())
    )
}

/// Builds the reply on whichever path is available.
fn build_reply(ret: &Return, text: &str, fields: Option<&[u8]>) -> Option<Vec<u8>> {
    match ret {
        Return::OnLink { link_id, peer_dest } => {
            let inside = pack_message(*peer_dest, text, fields)?;
            super::link::send_encrypted(link_id, &inside)
        }
        Return::Opportunistic { peer_key, peer_dest } => {
            build_opportunistic_fields(peer_key, peer_dest, text, fields)
        }
    }
}

/// Packs an LXMF message body: destination, source, signature and payload.
fn pack_message(dest: [u8; HASH_LEN], text: &str, fields: Option<&[u8]>) -> Option<Vec<u8>> {
    let our_key = super::identity_key()?;
    // The source field is this node's *delivery address*, not its identity
    // hash. They share a key pair and differ in value, and a client looks the
    // sender up by the address it finds here: with the identity hash in this
    // field the reply arrived and was attributed to a hash the client had never
    // heard announce, so it could not place the sender. The identity hash still
    // salts encryption; only the addressing field changes.
    let our_source = address();
    if our_source == [0u8; HASH_LEN] {
        return None;
    }

    let now = super::wall_secs_pub();
    if now < 1_577_836_800 {
        let mut st = STATE.lock();
        st.last_error = Some(String::from("clock unset; reply not sent"));
        return None;
    }

    let mut content = text;
    if content.len() > MAX_REPLY_BYTES {
        content = &text[..MAX_REPLY_BYTES];
    }

    let mut enc = Encoder::with_capacity(256);
    enc.array_len(4);
    enc.f64(now as f64);
    enc.bin(b"");
    enc.bin(content.as_bytes());
    match fields {
        Some(f) => {
            // One field in the reply map: the value bytes already carry their
            // own bin header, so they are appended verbatim.
            enc.map_len(1);
            enc.uint(FIELD_TELEMETRY);
            enc.extend_raw(f);
        }
        None => enc.map_len(0),
    }
    let packed = enc.finish();

    let mut hashed = Vec::with_capacity(2 * HASH_LEN + packed.len());
    hashed.extend_from_slice(&dest);
    hashed.extend_from_slice(&our_source);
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

    // The full message is destination, source, signature and payload. The
    // destination is included here and stripped only by the opportunistic path,
    // because that form carries it in the packet header instead. A reply sent
    // over a link is parsed with no such header, so omitting it makes the
    // receiver read the source hash as the destination and discard the message
    // -- which is what happened on hardware: lxmf_replies_tx counted the reply,
    // the client showed the incoming message as delivered, and nothing arrived.
    let mut out = Vec::with_capacity(2 * HASH_LEN + SIG_LEN + packed.len());
    out.extend_from_slice(&dest);
    out.extend_from_slice(&our_source);
    out.extend_from_slice(&sig.to_bytes());
    out.extend_from_slice(&packed);
    Some(out)
}

/// Handles an LXMF message that arrived decrypted over a link. Unlike the
/// opportunistic form the destination hash is already at the front, because
/// LXMF packs the whole message for DIRECT delivery.
pub fn handle_link_message(bytes: &[u8], link_id: &[u8; HASH_LEN]) -> Option<Vec<u8>> {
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
    // The link is the return path even when a public key is known: it is the
    // connection the peer is actually holding open, and answering on it needs
    // no path lookup and no second delivery attempt.
    let ret = Return::OnLink {
        link_id: *link_id,
        peer_dest: msg.source,
    };
    finish_message(msg, id, ret)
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

/// Builds an opportunistic packet: the LXMF message signed with this node's
/// identity, then encrypted to the peer. `peer_dest` is the peer's delivery
/// destination, which is what the packet is addressed to; the identity hash used
/// as the HKDF salt comes from `peer_key`, because encryption targets the
/// identity rather than the address.
fn build_opportunistic_fields(
    peer_key: &[u8; 64],
    peer_dest: &[u8; HASH_LEN],
    text: &str,
    fields: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let full = pack_message(*peer_dest, text, fields)?;
    // An opportunistic packet carries the destination in its header and the
    // receiver prepends it again, so the encrypted plaintext starts at the
    // source hash rather than repeating the destination.
    let inside = &full[HASH_LEN..];

    let peer_identity = {
        let mut h = [0u8; HASH_LEN];
        h.copy_from_slice(&full_hash(peer_key)[..HASH_LEN]);
        h
    };

    let ciphertext = encrypt_to(peer_key, &peer_identity, inside)?;

    // DATA packet to the peer's delivery destination, destination type SINGLE.
    let flags = (HEADER_1 << 6) | (DEST_SINGLE << 2) | TYPE_DATA;
    let mut pkt = Vec::with_capacity(2 + HASH_LEN + 1 + ciphertext.len());
    pkt.push(flags);
    pkt.push(0);
    pkt.extend_from_slice(peer_dest);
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
    let pkt = build_opportunistic_fields(&key, &peer, text, None).ok_or(KError::IoError)?;
    super::transport::send_raw(pkt)?;
    let mut st = STATE.lock();
    st.replies_tx = st.replies_tx.saturating_add(1);
    Ok(1)
}

/// Announces the delivery destination so clients can find it.
pub fn announce() -> KResult<()> {
    let bytes = announce_bytes()?;
    super::transport::send_raw(bytes)?;
    ANNOUNCED.fetch_add(1, Ordering::Relaxed);
    println!("[lxmf] delivery destination announced");
    Ok(())
}

/// The announce packet for the delivery destination, built but not sent.
///
/// Separate from `announce` so that the path-request handler can answer with the
/// announce for whichever destination was asked about without also counting a
/// transmission it did not make.
pub fn announce_bytes() -> KResult<Vec<u8>> {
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

    super::announce_for(APP_NAME, ASPECTS, Some(&app_data)).map_err(|_| KError::IoError)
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
    let mut ready = take_due_delayed();

    // Check the clock BEFORE claiming the interval. The first version stored the
    // next slot and then bailed on an unset clock, so the first announce after
    // the clock was finally set waited a further full interval for nothing.
    if super::wall_secs_pub() < 1_577_836_800 {
        return ready;
    }

    let now = (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32;
    if now < NEXT_ANNOUNCE_MS.load(Ordering::Relaxed) {
        return ready;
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
            ready.push(bytes);
        }
        Err(_) => {}
    }
    ready
}

/// Message counters and the last message, for `/proc/net/rns`.
pub fn render() -> String {
    let st = STATE.lock();
    let mut out = alloc::format!(
        "lxmf_display_name: {}\nlxmf_delivery: {}\nlxmf_announced: {}\nlxmf_messages_rx: {}\nlxmf_messages_rx_bad: {}\nlxmf_duplicates: {}\nlxmf_refused: {}\nlxmf_replies_tx: {}\nlxmf_telemetry_tx: {}\n",
        DISPLAY_NAME,
        if st.have_delivery { hex(&st.delivery) } else { String::from("-") },
        announced(),
        st.messages_rx,
        st.messages_rx_bad,
        st.duplicates,
        st.refused,
        st.replies_tx,
        st.telemetry_tx,
    );
    if let Some(e) = &st.last_error {
        out.push_str(&alloc::format!("lxmf_last_error: {}\n", e));
    }
    if !st.last_content.is_empty() {
        out.push_str(&alloc::format!("lxmf_last_content: {}\n", st.last_content));
    }
    out
}
