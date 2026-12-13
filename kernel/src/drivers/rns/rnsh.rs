//! `rnsh`: a remote command channel over a Reticulum link.
//!
//! `rnsh` is a client that opens a link to a `rnsh` destination, agrees a
//! protocol version, sends one command line and prints what it produces. This
//! module is the server half: it answers that link request, runs the command
//! and streams the output back.
//!
//! ## What had to exist first
//!
//! The client's transport is not plain encrypted payloads. It is Reticulum's
//! **Channel**: a reliable, ordered, bidirectional message stream on top of a
//! Link, where every message is one encrypted link packet carrying an envelope
//! and every packet is proved. The kernel had Links (handshake, proof, token
//! encryption) and LXMF on top of them, but no Channel, so `rnsh` could not even
//! complete its version handshake. `channel` below is that layer, scoped to what
//! one peer talking to one node needs.
//!
//! ## Wire format
//!
//! An envelope is `>u16 msgtype, >u16 sequence, >u16 length` then the message
//! body (`RNS/Channel.py`, `Envelope.pack`). It is sent as a link DATA packet
//! with context `0x0E` and encrypted with the link's derived key. Messages are
//! msgpack or fixed binary, per `RNS/Utilities/rnsh/protocol.py`:
//!
//! | id     | message          | body                                     |
//! |--------|------------------|------------------------------------------|
//! | 0xAC00 | Noop             | empty                                    |
//! | 0xAC02 | WindowSize       | `[rows, cols, hpix, vpix]`               |
//! | 0xAC03 | ExecuteCommand   | 10-element array, element 0 is argv       |
//! | 0xAC04 | StreamData       | `>u16 header` (id, eof, compressed) + data |
//! | 0xAC05 | VersionInfo      | `[sw_version, protocol_version]`         |
//! | 0xAC06 | Error            | `[msg, fatal, data]`                     |
//! | 0xAC07 | CommandExited    | `return_code`                            |
//!
//! ## Interactive sessions
//!
//! A `rnsh` that asks for a command with no argv gets an interactive shell on a
//! pseudoterminal, which is what `rnsh` without `--` means on a machine with a
//! terminal. The terminal belongs to the session channel rather than to a task:
//! `start_command` attaches a pair, and the channel's `read`, `write`, `push_input`
//! and `take_output` reach the pair instead of their byte rings. Nothing above the
//! channel -- the fd table, the ELF loader, the shell -- had to learn about ptys,
//! which is why the feature is a delegation rather than a second session type.
//!
//! The shell that runs is `/bin/sh`, the same one the panel runs, and not the kernel
//! shell: the kernel shell has its own line editor and would echo on top of the
//! discipline, making every keystroke appear twice. It is started without a command
//! and reads lines from the slave, so `^C`, `^Z` and the arrows all work, and the
//! window size comes from whatever the client reported in its `ExecuteCommand`.
//!
//! A one-shot command still runs on the plain byte rings with no pty, because it has
//! no terminal to need one.
//!
//! ## What this still does not do
//!
//! stdout and stderr are merged, because a session channel here has one output ring;
//! a client cannot tell the two apart. A client that asks for a command but not a
//! terminal gets the merged form.
//!
//! ## Sequence and ownership
//!
//! One session per link, two links at a time. The shell runs in its own task
//! with a session channel as its stdio, exactly as the SSH channel does, because
//! running a command inside the net task would take wi-fi and SSH down with it
//! (`API-001`). The net task only moves bytes.

use core::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use alloc::string::String;
use alloc::vec::Vec;

use esp_println::println;

use rns_core::destination::DestinationName;

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

/// App name of the destination. `rnsh` is a single-aspect application, so the
/// name is the whole name: `rnsh`, not `rnsh.something`.
pub const APP_NAME: &str = "rnsh";

/// Link packet context that carries a channel envelope.
const CONTEXT_CHANNEL: u8 = 0x0E;

// Message types, `(0xAC << 8) | n`, from protocol.py's `_make_MSGTYPE`.
const MSG_NOOP: u16 = 0xAC00;
const MSG_WINDOW_SIZE: u16 = 0xAC02;
const MSG_EXEC: u16 = 0xAC03;
const MSG_STREAM_DATA: u16 = 0xAC04;
const MSG_VERSION: u16 = 0xAC05;
const MSG_ERROR: u16 = 0xAC06;
const MSG_EXITED: u16 = 0xAC07;

/// Protocol version this server speaks. A client that sends a different one is
/// refused rather than guessed at.
const PROTOCOL_VERSION: u64 = 1;
const SW_VERSION: &str = "EspressoOS rnsh 0.1";

const STREAM_STDIN: u16 = 0;
const STREAM_STDOUT: u16 = 1;
const STREAM_STDERR: u16 = 2;
const STREAM_EOF: u16 = 0x8000;
const STREAM_COMPRESSED: u16 = 0x4000;
const STREAM_ID_MASK: u16 = 0x3FFF;

/// Envelope header: msgtype, sequence, body length.
const ENV_HDR: usize = 6;

/// How far ahead of the expected sequence an inbound envelope may arrive and
/// still be held. Reticulum's own RX window guard is 48; this is smaller
/// because a node answering one client never needs the room.
const RX_HOLD: u16 = 32;

/// Envelopes in flight before another is sent. Reticulum starts a channel at a
/// window of 2 and grows it, so staying at 2 is always inside the peer's
/// allowance and costs nothing but throughput the link does not have anyway.
const TX_WINDOW: usize = 2;

/// Retransmissions before the link is abandoned. Reticulum's own default.
const MAX_TRIES: u8 = 5;
const RETRY_MS: u32 = 1_500;

/// Outbound envelopes waiting for window room.
const PENDING_MAX: usize = 8;
/// Bytes drained from the command's output ring per pump pass.
const DRAIN_BYTES: usize = 400;

/// How often the `rnsh` destination re-announces. Slower than LXMF's, because
/// this destination only needs to be discovered by someone about to use it.
const ANNOUNCE_INTERVAL_MS: u32 = 300_000;

const MAX_SESSIONS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessState {
    /// The link is ours but nothing has arrived on it.
    WaitVers,
    /// Version agreed; waiting for the command.
    WaitCmd,
    /// A command is running and its output is being streamed back.
    Running,
    /// The command finished and everything has been sent.
    Done,
    /// Abandoned by the peer or by a retry failure.
    Closed,
}

struct Out {
    hash: [u8; 32],
    packet: Vec<u8>,
    sent_ms: u32,
    tries: u8,
}

struct Session {
    link_id: [u8; 16],
    state: SessState,
    /// Next inbound sequence expected. Everything below it has been delivered.
    rx_next: u16,
    /// Envelopes that arrived out of order, held until their turn.
    hold: Vec<(u16, Vec<u8>)>,
    tx_next: u16,
    out: Vec<Out>,
    pending: Vec<(u16, Vec<u8>)>,
    /// The command's session channel, once one is running.
    chan: Option<u32>,
    /// Set by the shell task when it returns.
    exit_code: Option<i32>,
    exit_sent: bool,
    task_live: bool,
}

impl Session {
    const fn new(link_id: [u8; 16]) -> Self {
        Self {
            link_id,
            state: SessState::WaitVers,
            rx_next: 0,
            hold: Vec::new(),
            tx_next: 0,
            out: Vec::new(),
            pending: Vec::new(),
            chan: None,
            exit_code: None,
            exit_sent: false,
            task_live: false,
        }
    }
}

static SESSIONS: Mutex<Vec<Session>> = Mutex::new(Vec::new());
static NEXT_ANNOUNCE_MS: AtomicU32 = AtomicU32::new(0);

static LINKS_OPENED: AtomicU32 = AtomicU32::new(0);
static VERSIONS: AtomicU32 = AtomicU32::new(0);
static COMMANDS: AtomicU32 = AtomicU32::new(0);
static EXITS: AtomicU32 = AtomicU32::new(0);
static ENVELOPES_RX: AtomicU32 = AtomicU32::new(0);
static ENVELOPES_BAD: AtomicU32 = AtomicU32::new(0);
static BYTES_OUT: AtomicU32 = AtomicU32::new(0);
static RETRANSMITS: AtomicU32 = AtomicU32::new(0);

/// Last command line accepted, for `/proc/net/rns`. Bounded by the parser.
static LAST_CMD: Mutex<Option<String>> = Mutex::new(None);

fn now_ms() -> u32 {
    (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32
}

/// The name hash of `rnsh`, which is `SHA256("rnsh")` truncated to ten octets.
///
/// Computed here rather than through `DestinationName::new(app, aspects)` because
/// this application has no aspects: that constructor hashes `"app.aspects"`, so
/// passing an empty aspect would hash `"rnsh."` and produce an address no client
/// would ever use. `rnsh` in RNS is built as `Destination(..., "rnsh")`.
fn name_hash() -> [u8; 10] {
    let h = super::transport::full_hash_pub(APP_NAME.as_bytes());
    let mut out = [0u8; 10];
    out.copy_from_slice(&h[..10]);
    out
}

pub(crate) fn destination_name() -> DestinationName {
    DestinationName::new_from_hash_slice(&name_hash())
}

/// This node's `rnsh` address, or `None` before the identity is loaded.
pub fn destination() -> Option<[u8; 16]> {
    super::address_with_name(destination_name())
}

/// Whether `dest` is this node's `rnsh` destination.
pub fn is_our_destination(dest: &[u8; 16]) -> bool {
    match destination() {
        Some(d) => d == *dest,
        None => false,
    }
}

/// Records a link that was established to this destination. Called from the link
/// layer once the proof is on its way.
pub fn link_opened(link_id: &[u8; 16]) {
    let mut s = SESSIONS.lock();
    if s.iter().any(|x| x.link_id == *link_id && x.state != SessState::Closed) {
        return;
    }
    if s.len() >= MAX_SESSIONS {
        // Oldest finished session makes way. A live one is never dropped here:
        // the link table has its own expiry and a retry failure is what closes a
        // link this module cannot serve.
        match s.iter().position(|x| x.state == SessState::Done || x.state == SessState::Closed) {
            Some(i) => {
                s.remove(i);
            }
            None => return,
        }
    }
    s.push(Session::new(*link_id));
    drop(s);
    LINKS_OPENED.fetch_add(1, Ordering::Relaxed);
    println!("[rnsh] link opened");
}

/// Drops the session for a link the peer closed.
pub fn link_closed(link_id: &[u8; 16]) {
    let mut s = SESSIONS.lock();
    if let Some(i) = s.iter().position(|x| x.link_id == *link_id) {
        let mut sess = s.remove(i);
        if let Some(id) = sess.chan.take() {
            crate::session::destroy(id);
        }
        println!("[rnsh] link closed");
    }
}

/// Marks the packet bearing `hash` as delivered, which frees its window slot.
pub fn note_proof(link_id: &[u8; 16], hash: &[u8; 32]) {
    let mut s = SESSIONS.lock();
    if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
        sess.out.retain(|o| o.hash != *hash);
    }
}

/// Called by the command's task when it returns.
pub fn note_exit(link_id: &[u8; 16], code: i32) {
    let mut s = SESSIONS.lock();
    if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
        sess.exit_code = Some(code);
        sess.task_live = false;
    }
}

// ---------------------------------------------------------------------------
// Channel: framing, order and delivery
// ---------------------------------------------------------------------------

/// Enqueues one message body. The sequence number is assigned when the envelope
/// is actually built, in `flush_one`, so a body that never gets window room does
/// not leave a hole in the peer's expected sequence.
fn queue_body(sess: &mut Session, msgtype: u16, body: Vec<u8>) {
    if sess.pending.len() >= PENDING_MAX {
        return;
    }
    sess.pending.push((msgtype, body));
}

fn queue_noop(sess: &mut Session) {
    queue_body(sess, MSG_NOOP, Vec::new());
}

fn queue_version(sess: &mut Session) {
    let mut e = super::msgpack::Encoder::with_capacity(48);
    e.array_len(2);
    e.str(SW_VERSION);
    e.uint(PROTOCOL_VERSION);
    queue_body(sess, MSG_VERSION, e.finish());
}

fn queue_error(sess: &mut Session, msg: &str, fatal: bool) {
    let mut e = super::msgpack::Encoder::with_capacity(64);
    e.array_len(3);
    e.str(msg);
    e.bool(fatal);
    e.nil();
    queue_body(sess, MSG_ERROR, e.finish());
}

fn queue_stream(sess: &mut Session, stream: u16, data: &[u8]) {
    let mut body = Vec::with_capacity(2 + data.len());
    body.extend_from_slice(&stream.to_be_bytes());
    body.extend_from_slice(data);
    queue_body(sess, MSG_STREAM_DATA, body);
}

fn queue_exit(sess: &mut Session, code: i32) {
    let mut e = super::msgpack::Encoder::with_capacity(16);
    e.int(code as i64);
    queue_body(sess, MSG_EXITED, e.finish());
}

/// Sends one queued envelope if the window allows, and returns the packet.
fn flush_one(link_id: &[u8; 16]) -> Option<Vec<u8>> {
    let (msgtype, body, seq) = {
        let mut s = SESSIONS.lock();
        let sess = s.iter_mut().find(|x| x.link_id == *link_id)?;
        if sess.out.len() >= TX_WINDOW || sess.pending.is_empty() {
            return None;
        }
        let (msgtype, body) = sess.pending.remove(0);
        let seq = sess.tx_next;
        sess.tx_next = sess.tx_next.wrapping_add(1);
        (msgtype, body, seq)
    };

    let mut env = Vec::with_capacity(ENV_HDR + body.len());
    env.extend_from_slice(&msgtype.to_be_bytes());
    env.extend_from_slice(&seq.to_be_bytes());
    env.extend_from_slice(&(body.len() as u16).to_be_bytes());
    env.extend_from_slice(&body);

    let packet = match super::link::send_encrypted_ctx(link_id, CONTEXT_CHANNEL, &env) {
        Some(p) => p,
        None => {
            // No link, or no key: put the body back so a link that comes back
            // does not silently lose a message.
            let mut s = SESSIONS.lock();
            if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
                sess.pending.insert(0, (msgtype, body));
                sess.tx_next = sess.tx_next.wrapping_sub(1);
            }
            return None;
        }
    };

    let hash = super::link::packet_hash(&packet);
    {
        let mut s = SESSIONS.lock();
        if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
            sess.out.push(Out { hash, packet: packet.clone(), sent_ms: now_ms(), tries: 1 });
        }
    }
    BYTES_OUT.fetch_add(packet.len() as u32, Ordering::Relaxed);
    // Returned, not queued here: `pump`'s caller puts everything it returns on
    // the wire, and sending in both places put every envelope on the link twice.
    // The peer saw the duplicate and logged an invalid sequence, then treated the
    // channel as broken.
    Some(packet)
}

fn flush_all(link_id: &[u8; 16], out: &mut Vec<Vec<u8>>) {
    while let Some(p) = flush_one(link_id) {
        out.push(p);
    }
}

/// Resends envelopes whose proof has not arrived, and gives up on the link when
/// a message has been tried too many times.
fn retransmit(link_id: &[u8; 16], out: &mut Vec<Vec<u8>>) {
    let now = now_ms();
    let mut resend: Vec<Vec<u8>> = Vec::new();
    let mut abandon = false;
    {
        let mut s = SESSIONS.lock();
        let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) else { return };
        for o in sess.out.iter_mut() {
            let due = now.wrapping_sub(o.sent_ms) >= RETRY_MS.saturating_mul(o.tries as u32);
            if !due {
                continue;
            }
            if o.tries >= MAX_TRIES {
                abandon = true;
                break;
            }
            o.tries += 1;
            o.sent_ms = now;
            resend.push(o.packet.clone());
        }
        if abandon {
            sess.state = SessState::Closed;
            sess.out.clear();
            sess.pending.clear();
        }
    }
    if abandon {
        RETRANSMITS.fetch_add(1, Ordering::Relaxed);
        println!("[rnsh] peer stopped proving packets; closing link");
        super::link::close_link(link_id);
        return;
    }
    for p in resend {
        RETRANSMITS.fetch_add(1, Ordering::Relaxed);
        out.push(p);
    }
}

/// Handles one decrypted channel envelope. Called from the link layer, which
/// sends the delivery proof for the packet this came in on.
pub fn handle_channel(link_id: &[u8; 16], plaintext: &[u8]) {
    if plaintext.len() < ENV_HDR {
        ENVELOPES_BAD.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let msgtype = u16::from_be_bytes([plaintext[0], plaintext[1]]);
    let seq = u16::from_be_bytes([plaintext[2], plaintext[3]]);
    let len = u16::from_be_bytes([plaintext[4], plaintext[5]]) as usize;
    if plaintext.len() != ENV_HDR + len {
        ENVELOPES_BAD.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let body = plaintext[ENV_HDR..].to_vec();
    ENVELOPES_RX.fetch_add(1, Ordering::Relaxed);

    // Gather what became deliverable, then act on it outside the lock: handling
    // a message can create a session channel and spawn a task, and neither may
    // happen with this lock held.
    let mut ready: Vec<(u16, Vec<u8>)> = Vec::new();
    {
        let mut s = SESSIONS.lock();
        let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) else { return };

        if seq != sess.rx_next {
            // Future or duplicate. A duplicate is dropped; a future envelope is
            // held only if it is inside the window, because anything further
            // ahead is a peer error rather than reordering.
            let ahead = seq.wrapping_sub(sess.rx_next);
            if ahead == 0 || ahead > 0x8000 {
                return;
            }
            if ahead > RX_HOLD || sess.hold.len() >= RX_HOLD as usize {
                ENVELOPES_BAD.fetch_add(1, Ordering::Relaxed);
                return;
            }
            if sess.hold.iter().any(|(q, _)| *q == seq) {
                return;
            }
            sess.hold.push((seq, plaintext.to_vec()));
            return;
        }

        ready.push((msgtype, body));
        sess.rx_next = sess.rx_next.wrapping_add(1);
        loop {
            let next = sess.rx_next;
            let Some(pos) = sess.hold.iter().position(|(q, _)| *q == next) else { break };
            let (_, env) = sess.hold.remove(pos);
            if env.len() >= ENV_HDR {
                let mt = u16::from_be_bytes([env[0], env[1]]);
                let ln = u16::from_be_bytes([env[4], env[5]]) as usize;
                if env.len() == ENV_HDR + ln {
                    ready.push((mt, env[ENV_HDR..].to_vec()));
                }
            }
            sess.rx_next = sess.rx_next.wrapping_add(1);
        }
    }

    for (mt, body) in ready {
        dispatch(link_id, mt, &body);
    }
}

/// Acts on one delivered message.
fn dispatch(link_id: &[u8; 16], msgtype: u16, body: &[u8]) {
    match msgtype {
        MSG_VERSION => {
            let ok = {
                let s = SESSIONS.lock();
                match s.iter().find(|x| x.link_id == *link_id) {
                    Some(sess) => sess.state == SessState::WaitVers,
                    None => false,
                }
            };
            if !ok {
                return;
            }
            if !super::msgpack::decode_exact(body).is_ok() {
                ENVELOPES_BAD.fetch_add(1, Ordering::Relaxed);
            }
            {
                let mut s = SESSIONS.lock();
                if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
                    queue_version(sess);
                    sess.state = SessState::WaitCmd;
                }
            }
            VERSIONS.fetch_add(1, Ordering::Relaxed);
        }

        MSG_EXEC => {
            let cmd = match parse_exec(body) {
                Some(c) => c,
                None => {
                    let mut s = SESSIONS.lock();
                    if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
                        queue_error(sess, "unparseable ExecuteCommand message", true);
                    }
                    return;
                }
            };
            start_command(link_id, cmd, parse_exec_size(body));
        }

        MSG_NOOP => {
            let mut s = SESSIONS.lock();
            if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
                queue_noop(sess);
            }
        }

        // Stdin now reaches the session. For an interactive session that is the
        // terminal's input, and the discipline edits it; for a one-shot command the
        // channel has no pty and `push_input` puts it on the ring where the program's
        // stdin reads it, so a piped input works too.
        MSG_STREAM_DATA => {
            let body = body;
            if body.len() > 2 {
                let data = &body[2..];
                if let Some(chan) = session_chan(link_id) {
                    chan.push_input(data);
                }
            }
        }

        // The size the client's terminal reports. Stored on the pair so a program
        // asking `TC_WINSIZE` gets the truth rather than zero.
        MSG_WINDOW_SIZE => {
            let body = body;
            if let Ok(v) = super::msgpack::decode_exact(body) {
                if let Some(arr) = v.as_array() {
                    let rows = arr.first().and_then(|x| x.as_u64()).unwrap_or(0);
                    let cols = arr.get(1).and_then(|x| x.as_u64()).unwrap_or(0);
                    if let Some(idx) = session_pty(link_id) {
                        crate::drivers::pty::channel_set_winsize(
                            idx,
                            cols.max(0) as u16,
                            rows.max(0) as u16,
                        );
                    }
                }
            }
        }

        _ => {}
    }
}

/// Terminal geometry from the command array, when the client sent one.
///
/// The size travels *inside* ExecuteCommand and not as a separate WindowSize
/// message, which is why the first version of this answered zero: the fields were
/// there and nothing read them. Layout is `[argv, pipe_stdin, pipe_stdout,
/// pipe_stderr, tcflags, term, rows, cols, hpix, vpix]`, so the size is at 6 and 7.
fn parse_exec_size(body: &[u8]) -> Option<(u16, u16)> {
    let v = super::msgpack::decode_exact(body).ok()?;
    let arr = v.as_array()?;
    let rows = arr.get(6).and_then(|x| x.as_u64()).unwrap_or(0);
    let cols = arr.get(7).and_then(|x| x.as_u64()).unwrap_or(0);
    if rows == 0 || cols == 0 {
        return None;
    }
    Some((cols as u16, rows as u16))
}

/// Element 0 of the command array, joined into one line.
fn parse_exec(body: &[u8]) -> Option<Option<String>> {
    let v = super::msgpack::decode_exact(body).ok()?;
    let arr = v.as_array()?;
    let first = arr.first()?;
    match first.as_array() {
        Some(argv) => {
            let mut line = String::new();
            for a in argv {
                let s = core::str::from_utf8(a.as_bytes()?).ok()?;
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(s);
            }
            Some(Some(line))
        }
        // `nil` means "run your default command", which for a node with no PTY
        // would be an interactive shell nobody can drive.
        None => Some(None),
    }
}

// ---------------------------------------------------------------------------
// Running the command
// ---------------------------------------------------------------------------

/// The session channel behind a link, if the session has one yet.
fn session_chan(link_id: &[u8; 16]) -> Option<alloc::sync::Arc<crate::session::SessionChannel>> {
    let id = {
        let s = SESSIONS.lock();
        s.iter().find(|x| x.link_id == *link_id).and_then(|x| x.chan)
    };
    id.and_then(crate::session::get)
}

/// The pty pair attached to a link's session, when it is interactive.
fn session_pty(link_id: &[u8; 16]) -> Option<usize> {
    session_chan(link_id).and_then(|c| c.pty_index())
}

/// Starts the command for a session, in its own task on its own session
/// channel. Runs outside the session lock: it spawns a task, and the task will
/// want that lock as soon as it exits.
fn start_command(link_id: &[u8; 16], cmd: Option<String>, exec_size: Option<(u16, u16)>) {
    {
        let mut s = SESSIONS.lock();
        let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) else { return };
        if sess.state != SessState::WaitCmd {
            return;
        }
        // An empty command is an interactive session, which is what a pty is for.
        // It used to be an error, because there was no terminal to serve one on; now
        // the channel itself becomes one.
        let line = match &cmd {
            Some(l) if !l.trim().is_empty() => Some(l.clone()),
            _ => None,
        };
        *LAST_CMD.lock() = line.clone();
        sess.state = SessState::Running;
        sess.task_live = true;
    }

    let line = match &cmd {
        Some(l) if !l.trim().is_empty() => Some(l.clone()),
        _ => None,
    };

    let chan = crate::session::create(crate::session::ChannelKind::Rnsh { link_id: *link_id }, None);
    // Interactive sessions run under a pseudoterminal, so the shell on the other end
    // has a terminal: it can check `isatty`, put it in raw mode while it edits, and
    // take a window size from whatever the client reported. A one-shot command does
    // not need one and is left on the plain byte rings.
    if line.is_none() {
        let Some(idx) = chan.attach_pty() else {
            let mut s = SESSIONS.lock();
            if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
                queue_error(sess, "no free pty: four interactive sessions are already open", true);
                sess.state = SessState::Done;
                sess.task_live = false;
            }
            crate::session::destroy(chan.id);
            return;
        };
        // The client's size, if it sent one. Zero stays zero: a client that did not
        // report a geometry gets `unknown` rather than an invented 80x24.
        if let Some((cols, rows)) = exec_size {
            crate::drivers::pty::channel_set_winsize(idx, cols, rows);
        }
    }
    // Only a one-shot command is set. An interactive session leaves `exec` empty,
    // which is how `command_task` tells the two apart.
    if let Some(l) = line {
        chan.set_exec(l);
    }
    let tid = match crate::scheduler::spawn_blocked(
        "rnsh-cmd",
        command_task,
        chan.id as usize,
        crate::layout::DEFAULT_STACK_SIZE,
        crate::scheduler::PRIO_DEFAULT,
        false,
    ) {
        Ok(t) => t,
        Err(e) => {
            crate::session::destroy(chan.id);
            let mut s = SESSIONS.lock();
            if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
                queue_error(sess, "could not start a task for the command", true);
                sess.state = SessState::Done;
                sess.task_live = false;
            }
            println!("[rnsh] could not spawn the command: {:?}", e);
            return;
        }
    };

    let pid = crate::scheduler::process::register_process("rnsh-cmd", tid, false, None);
    crate::scheduler::process::set_process_session(pid, chan.id);
    if let Err(e) = crate::vfs::seed_fd_table(pid, crate::session::SessionConsole::new(chan.clone())) {
        crate::scheduler::process::reap(pid);
        crate::session::destroy(chan.id);
        let mut s = SESSIONS.lock();
        if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
            queue_error(sess, "could not attach the command's standard streams", true);
            sess.state = SessState::Done;
            sess.task_live = false;
        }
        println!("[rnsh] fd table: {:?}", e);
        return;
    }

    {
        let mut s = SESSIONS.lock();
        if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
            sess.chan = Some(chan.id);
        }
    }
    crate::scheduler::unblock_task(tid);
    COMMANDS.fetch_add(1, Ordering::Relaxed);
    println!("[rnsh] running a command");
}

/// The command's task: one line through the shell, then the exit code.
fn command_task(arg: usize) {
    let chan_id = arg as u32;
    let cmd = crate::session::get(chan_id).and_then(|c| c.exec_command());
    let code = match cmd {
        // The account is root: the allow list gates who may ask, and a node with
        // a single account has no other identity to run as.
        Some(line) => crate::shell::run_userland_exec(&line, None, None),
        // No command means an interactive shell reading lines from the pty.
        //
        // The userland shell and not `run_session`: that runs the *kernel* shell,
        // which has its own line editor and knows nothing about termios, so it
        // echoed on top of the discipline and every keystroke appeared twice. The
        // panel has always run `sh` this way, and an interactive session should be
        // the same shell as the local console rather than a different one that
        // happens to be reachable over radio.
        None => crate::shell::run_userland_at("sh", None, None),
    };
    note_exit_by_chan(chan_id, code);
}

fn note_exit_by_chan(chan_id: u32, code: i32) {
    let mut s = SESSIONS.lock();
    if let Some(sess) = s.iter_mut().find(|x| x.chan == Some(chan_id)) {
        sess.exit_code = Some(code);
        sess.task_live = false;
    }
}

// ---------------------------------------------------------------------------
// The net task's half
// ---------------------------------------------------------------------------

/// Packets for the net task to put on the wire: the periodic announce, any
/// command output, the exit status, and retransmissions.
pub fn pump() -> Vec<Vec<u8>> {
    let mut out = Vec::new();

    if super::wall_secs_pub() >= 1_577_836_800 {
        let now = now_ms();
        if now >= NEXT_ANNOUNCE_MS.load(Ordering::Relaxed) {
            NEXT_ANNOUNCE_MS.store(now.wrapping_add(ANNOUNCE_INTERVAL_MS), Ordering::Relaxed);
            if let Ok(bytes) = super::announce_with_name(destination_name()) {
                out.push(bytes);
            }
        }
    }

    let links: Vec<[u8; 16]> = {
        let s = SESSIONS.lock();
        s.iter()
            .filter(|x| x.state != SessState::Closed)
            .map(|x| x.link_id)
            .collect()
    };

    for link_id in links {
        // Output first: draining before the retransmit pass means this pass's
        // bytes go out in this pass.
        drain_output(&link_id);
        retransmit(&link_id, &mut out);
        flush_all(&link_id, &mut out);
        maybe_exit(&link_id);
        flush_all(&link_id, &mut out);
    }

    out
}

/// Moves the command's output ring onto the channel, a bounded slice at a time.
fn drain_output(link_id: &[u8; 16]) {
    loop {
        let (chan, room) = {
            let s = SESSIONS.lock();
            match s.iter().find(|x| x.link_id == *link_id) {
                Some(sess) if sess.state == SessState::Running => match sess.chan {
                    Some(c) => (c, PENDING_MAX.saturating_sub(sess.pending.len())),
                    None => return,
                },
                _ => return,
            }
        };
        if room == 0 {
            return;
        }

        // `take_output`, not `read`: a session has two rings, and the command's
        // stdout lands in the one the writer fills. `read` drains the *input*
        // ring, which for this session is empty by design, so reading here
        // looked exactly like a command that produced nothing.
        let Some(sess) = crate::session::get(chan) else { return };
        let bytes = sess.take_output(DRAIN_BYTES);
        if bytes.is_empty() {
            return;
        }
        let mut s = SESSIONS.lock();
        if let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) {
            queue_stream(sess, STREAM_STDOUT, &bytes);
        }
    }
}

/// Sends the exit status once there is no output left behind it.
fn maybe_exit(link_id: &[u8; 16]) {
    let mut s = SESSIONS.lock();
    let Some(sess) = s.iter_mut().find(|x| x.link_id == *link_id) else { return };
    if sess.state != SessState::Running || sess.exit_sent {
        return;
    }
    let Some(code) = sess.exit_code else { return };
    // Nothing may sit in the output ring, or the client would print the exit
    // status before the last line of output.
    if let Some(chan) = sess.chan {
        if let Some(c) = crate::session::get(chan) {
            if c.has_output() {
                return;
            }
        }
    }
    queue_exit(sess, code);
    sess.exit_sent = true;
    sess.state = SessState::Done;
    EXITS.fetch_add(1, Ordering::Relaxed);
}

/// `rnsh` counters for `/proc/net/rns`.
pub fn render() -> String {
    let (open, sessions) = {
        let s = SESSIONS.lock();
        let live = s.iter().filter(|x| x.state == SessState::Running).count();
        (s.len(), live)
    };
    let last = LAST_CMD.lock().clone().unwrap_or_default();
    alloc::format!(
        "rnsh_links_opened: {}\nrnsh_sessions: {}\nrnsh_running: {}\nrnsh_versions: {}\nrnsh_commands: {}\nrnsh_exits: {}\nrnsh_envelopes_rx: {}\nrnsh_envelopes_bad: {}\nrnsh_retransmits: {}\nrnsh_bytes_out: {}\nrnsh_last_command: {}\n",
        LINKS_OPENED.load(Ordering::Relaxed),
        open,
        sessions,
        VERSIONS.load(Ordering::Relaxed),
        COMMANDS.load(Ordering::Relaxed),
        EXITS.load(Ordering::Relaxed),
        ENVELOPES_RX.load(Ordering::Relaxed),
        ENVELOPES_BAD.load(Ordering::Relaxed),
        RETRANSMITS.load(Ordering::Relaxed),
        BYTES_OUT.load(Ordering::Relaxed),
        if last.is_empty() { String::from("-") } else { last },
    )
}
