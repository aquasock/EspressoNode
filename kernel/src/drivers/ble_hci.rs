#![allow(dead_code)]

//! A BLE central-role HCI layer over the controller esp-wifi already provides.
//!
//! ## What was there before this
//!
//! `drivers::ble` advertises by writing raw HCI command bytes by hand: LE Set
//! Advertising Parameters, LE Set Advertising Data, LE Set Advertising Enable.
//! That is the whole of BLE support in this kernel, and it is all peripheral
//! role. There is no host stack, so nothing above the controller exists to
//! drive a scan, a connection or any attribute traffic.
//!
//! ## Why this file is not `trouble`
//!
//! `trouble-host` is the obvious Rust BLE host stack, but the version that
//! speaks the `bt-hci 0.2` that esp-wifi 0.12 requires is 0.1.0, from March
//! 2025, and it is async throughout with `embassy-time` underneath. This kernel
//! is a preemptive scheduler with no executor. Rather than adopt a 21-month-old
//! host plus an async runtime, this file drives the controller directly and the
//! host logic above it is ours.
//!
//! ## The property that makes it work without an executor
//!
//! The controller is read with `bt_hci`'s own synchronous parser rather than
//! its `Transport::read` future. `esp_wifi::ble::have_hci_read_data()` is public,
//! so a poll becomes: if that is false, report `Busy` and let the caller come
//! back next tick; if it is true, a whole packet is already queued and
//! `ControllerToHostPacket::read_hci` returns without waiting. That is a
//! non-blocking read with no waker, no future and no unsafe, which is what a
//! preemptive scheduler can actually use.
//!
//! ## Locking
//!
//! `ble.rs` records the lesson the hard way: HCI writes performed while the
//! kernel `Mutex` is held hang the board, because that mutex masks interrupts
//! and the controller needs them to complete. Every operation here follows the
//! same shape -- take the connector out of the mutex, do the work with no lock
//! held, put it back.

use crate::prelude::*;
use bt_hci::cmd::le::{LeCreateConn, LeSetScanEnable, LeSetScanParams};
use bt_hci::cmd::Cmd;
use bt_hci::param::{
    AddrKind, BdAddr, ConnHandle, Duration, LeScanKind, ScanningFilterPolicy,
};
use bt_hci::transport::WithIndicator;
use bt_hci::{ControllerToHostPacket, ReadHci, WriteHci};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use esp_wifi::ble::controller::BleConnector;

use crate::arch::xtensa::sync::Mutex;

/// Largest HCI packet this driver will accept. `ControllerToHostPacket::MAX_LEN`
/// is 258, and the buffer must cover it or a full-length report is refused.
const HCI_BUF: usize = 258;

/// Advertising reports are the only event this layer interprets so far; the
/// rest are counted so an unexpected stream is visible rather than silent.
static SCANNING: AtomicBool = AtomicBool::new(false);
static REPORTS: AtomicU32 = AtomicU32::new(0);
static EVENTS_OTHER: AtomicU32 = AtomicU32::new(0);
static LAST_ADDR: Mutex<Option<([u8; 6], i8)>> = Mutex::new(None);

/// What the scan driver is waiting for.
///
/// The first version ran each command synchronously: write it, then spin until
/// its Command Complete appeared. That never worked, and the reason is worth
/// recording. Draining *queued* events works fine (advertising leaves three, and
/// they read back correctly), but a *reply to a command just written* does not
/// arrive while the caller spins, because event delivery needs the net task to
/// keep running. Spinning therefore starved the very thing it was waiting for,
/// and every scan attempt timed out with `WouldBlock` while the controller sat
/// idle and healthy.
///
/// So the scan is a state machine instead: issue one command, return, and let
/// `poll` observe the reply on a later iteration when the loop is free again.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Idle,
    ScanParamsPending,
    ScanEnablePending,
    Scanning,
    /// A connect was requested while scanning; the scan is being stopped first
    /// and LE Create Connection follows on the disable acknowledgement.
    ///
    /// Issuing both commands back to back would put two replies in the queue,
    /// and the state machine would have no way to tell which acknowledgement
    /// belonged to which command.
    ConnectPending,
    /// LE Create Connection issued; waiting for Connection Complete.
    Connecting,
    /// Connected; ATT traffic above this point is not implemented yet.
    Connected,
    /// Watching for a named device: idle between attempts, with a deadline so a
    /// device that is switched off does not spin the radio.
    WatchWait,
}

static STEP: Mutex<Step> = Mutex::new(Step::Idle);

/// Writes one command. Does not wait for its reply -- see `Step`.
///
/// The packet goes out wrapped in `WithIndicator`. That is not cosmetic and its
/// absence cost a debugging cycle: `Cmd::write_hci` emits only the opcode and
/// parameters, while the HCI wire format starts with a one-byte packet-kind
/// indicator (0x01 for a command). Writing the command bare put the opcode's low
/// byte where the indicator belongs, so the controller saw a packet type it does
/// not recognise and dropped it without error -- no reply, no error, and a state
/// machine that waited forever for an acknowledgement that was never coming.
///
/// The raw advertising path in `ble.rs` never hit this because it types the
/// leading 0x01 into its byte arrays by hand.
fn send<C: Cmd>(conn: &mut BleConnector<'static>, cmd: C) -> KResult<()> {
    WithIndicator::new(&cmd)
        .write_hci(&mut *conn)
        .map_err(|_| KError::IoError)
}

/// Asks for a scan. The first command goes out here; the rest follow in `poll`.
pub fn start_scan() -> KResult<()> {
    let mut conn = match take_connector() {
        Some(c) => c,
        None => return Err(KError::NotSupported),
    };
    let r = send(
        &mut conn,
        LeSetScanParams::new(
            LeScanKind::Passive,
            Duration::<10_000>::from_u16(0x0010), // 10 ms interval, 625 us units
            Duration::<10_000>::from_u16(0x0010), // 10 ms window: continuous
            AddrKind::PUBLIC,
            ScanningFilterPolicy::BasicUnfiltered,
        ),
    );
    put_connector(conn);

    if r.is_ok() {
        *STEP.lock() = Step::ScanParamsPending;
    }
    r
}

pub fn stop_scan() -> KResult<()> {
    let mut conn = match take_connector() {
        Some(c) => c,
        None => return Err(KError::NotSupported),
    };
    let r = send(&mut conn, LeSetScanEnable::new(false, false));
    put_connector(conn);
    if r.is_ok() {
        // The scan is over as soon as the disable is written; the reply only
        // confirms it. Waiting for that reply is what left `SCANNING` set
        // forever: `ble scanstop` reported success, `ble scanstat` still said
        // "scanning: yes", and the controller kept delivering reports at ~18 a
        // second, because the acknowledgement had already been consumed in an
        // earlier poll while the machine was still in `Scanning` (core-log
        // entry 79). A pending connect owns the next acknowledgement, so its
        // state is left alone.
        SCANNING.store(false, Ordering::Release);
        if *STEP.lock() != Step::ConnectPending {
            *STEP.lock() = if WATCH_ON.load(Ordering::Acquire) {
                Step::WatchWait
            } else {
                Step::Idle
            };
        }
    }
    r
}

/// Drains queued HCI events, advances the scan state machine, and records any
/// advertising report. Called from the net task loop, where the esp-wifi runtime
/// is live and event delivery actually happens.
pub fn poll() -> usize {
    let step = *STEP.lock();
    let watching = WATCH_ON.load(Ordering::Acquire);

    // While watching, the machine must keep ticking even when it has nothing to
    // read, because the decision to start the next scan is a timeout rather than
    // an event. Without this the watch would issue one scan, see nothing, and
    // stop forever.
    if watching && (step == Step::Idle || step == Step::WatchWait) {
        let now = now_ms();
        begin_watch_attempt(now);
        // Re-read the state: the attempt above issues a command and moves the
        // machine on. Carrying the value read before it is what stalled the
        // watch at "wait scan-params ack" forever -- the acknowledgement arrived,
        // but the `match step` below was still looking at Idle and no arm
        // matched. This is the second time a stale read of this variable has
        // silently dropped a transition; the state is re-read after anything
        // that can change it.
        let after = *STEP.lock();
        if after == Step::Idle || after == Step::WatchWait {
            return 0;
        }
    }

    let step = *STEP.lock();
    // Idle is only a reason to stop when there is also no link. A live link
    // outlives the scan state -- `Connected` is not the only way to have a
    // handle, and returning here on Idle stopped every ACL packet from being
    // read, so ATT notifications were never delivered while the link looked
    // healthy. The handle, not the scan state, decides whether there is traffic
    // to collect.
    if step == Step::Idle && handle().is_none() {
        return 0;
    }

    let mut conn = match take_connector() {
        Some(c) => c,
        None => return 0,
    };

    let mut consumed = 0usize;
    let mut command_complete = false;
    let mut buf = [0u8; HCI_BUF];
    // Bounded so a flooding device cannot hold the loop; the rest is picked up
    // next iteration.
    for _ in 0..16 {
        if !esp_wifi::ble::have_hci_read_data() {
            break;
        }
        match ControllerToHostPacket::read_hci(&mut conn, &mut buf) {
            Ok(ControllerToHostPacket::Event(ev)) => {
                consumed += 1;
                use bt_hci::event::Event;
                match &ev {
                    Event::CommandComplete(_) | Event::CommandStatus(_) => command_complete = true,
                    _ => {}
                }
                note_event(&ev);
            }
            Ok(ControllerToHostPacket::Acl(acl)) => {
                consumed += 1;
                // ATT traffic arrives here once a link is up. Anything that is not
                // ATT is counted rather than dropped silently, because a keyboard
                // may send other L2CAP channels and their absence would be
                // invisible otherwise.
                if crate::drivers::att::handle_acl(acl.data()) {
                    ACL_TO_ATT.fetch_add(1, Ordering::Relaxed);
                } else {
                    ACL_OTHER.fetch_add(1, Ordering::Relaxed);
                }
            }
            Ok(_) => {
                consumed += 1;
                EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => break,
        }
    }

    // Advance only on a reply, so a command is never issued twice because a
    // single poll saw no answer.
    if command_complete {
        match step {
            Step::Connecting => {
                // Connection Complete arrives as its own event, handled in
                // note_event; the command's own reply only confirms the attempt
                // started. If a handle appeared, the link is up.
                if HANDLE.lock().is_some() {
                    *STEP.lock() = Step::Connected;
                }
            }
            Step::ScanParamsPending => {
                if send(&mut conn, LeSetScanEnable::new(true, false)).is_ok() {
                    *STEP.lock() = Step::ScanEnablePending;
                }
            }
            Step::ScanEnablePending => {
                SCANNING.store(true, Ordering::Release);
                *STEP.lock() = Step::Scanning;
            }
            Step::ConnectPending => {
                // This acknowledgement is the scan-disable sent by `connect`.
                //
                // `connect` sets ConnectPending and then calls `stop_scan`, which
                // leaves the state alone so the pending connect is not lost --
                // but that meant the acknowledgement arrived while the machine
                // was in ConnectPending, so the ScanDisablePending arm above
                // never ran and the connect was never issued. A scan that stopped
                // successfully and then nothing happened was the symptom.
                SCANNING.store(false, Ordering::Release);
                if let Some((addr, _)) = peer() {
                    // The connector held here is the one to use; taking another
                    // would fail because this one is out of the mutex.
                    let _ = issue_connect(&mut conn, addr);
                }
                if *STEP.lock() != Step::Connecting {
                    *STEP.lock() = Step::Idle;
                }
            }
            _ => {}
        }
    }

    // ATT discovery for a link that just came up, then whatever the ATT state
    // machine asked for last time it advanced. Both need the connector this call
    // already holds.
    if PENDING_ATT_BEGIN.swap(false, Ordering::AcqRel) {
        if let Some(h) = handle() {
            let _ = crate::drivers::att::begin(&mut conn, h);
        }
    }
    if let Some(h) = handle() {
        crate::drivers::att::service(&mut conn, h);
    }

    // A watch that has found its device stops scanning and connects. Done after
    // the drain so the last reports of this pass are already accounted for.
    if WATCH_ON.load(Ordering::Acquire) && *STEP.lock() == Step::Scanning {
        let target = *TARGET.lock();
        if let Some(addr) = target {
            WATCH_CONNECTS.fetch_add(1, Ordering::Relaxed);
            *PEER.lock() = Some((addr, 0));
            // The disable goes out on the connector already held -- calling
            // `stop_scan` here would take it from the mutex a second time and get
            // None, which is the same double-take that stopped the first connect
            // from ever being written.
            if send(&mut conn, LeSetScanEnable::new(false, false)).is_ok() {
                *STEP.lock() = Step::ConnectPending;
            }
            put_connector(conn);
            return consumed;
        }

        // The attempt's window is over and nothing matched. Nothing used to end
        // it, so the first watch after boot scanned until a keyboard appeared --
        // for hours on a bench where it never did -- and every one of those
        // seconds came out of the Wi-Fi radio's airtime. Ending it here is the
        // other half of the fix; the shorter window above only reduces the cost
        // of a bug that never stopped scanning at all.
        let now = now_ms();
        if now >= NEXT_ATTEMPT_MS.load(Ordering::Acquire) {
            if send(&mut conn, LeSetScanEnable::new(false, false)).is_ok() {
                SCANNING.store(false, Ordering::Release);
                *STEP.lock() = Step::WatchWait;
                NEXT_ATTEMPT_MS.store(now.saturating_add(WATCH_RETRY_MS), Ordering::Release);
            }
        }
    }

    put_connector(conn);
    consumed
}

/// Records what an event says. Advertising reports are counted and the most
/// recent address kept; everything else is counted and otherwise ignored, which
/// is honest about how little of the event set this layer understands.
fn note_event(ev: &bt_hci::event::Event<'_>) {
    use bt_hci::event::le::LeEvent;
    use bt_hci::event::Event;

    match ev {
        Event::Le(LeEvent::LeAdvertisingReport(reports)) => {
            for r in reports.reports.iter() {
                // The iterator yields a Result per report, because each one is
                // length-prefixed and a truncated tail is possible. A report that
                // will not parse is skipped rather than aborting the batch: one
                // malformed entry should not cost the well-formed ones.
                if let Ok(rep) = r {
                    REPORTS.fetch_add(1, Ordering::Relaxed);
                    let addr: BdAddr = rep.addr;
                    let mut a = [0u8; 6];
                    let raw = addr.raw();
                    let n = core::cmp::min(raw.len(), 6);
                    a[..n].copy_from_slice(&raw[..n]);
                    *LAST_ADDR.lock() = Some((a, rep.rssi));
                    note_peer(a, rep.rssi, rep.data);
                    // A matching advertisement during a watch becomes the
                    // connection target, so the scan can be stopped as soon as
                    // the right device is seen rather than running its term.
                    if WATCH_ON.load(Ordering::Acquire) && TARGET.lock().is_none() {
                        if let Some(nm) = adv_name(rep.data) {
                            if name_matches(nm) {
                                *TARGET.lock() = Some(a);
                            }
                        }
                    }
                } else {
                    EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        Event::Le(LeEvent::LeConnectionComplete(cc)) => {
            if cc.status == bt_hci::param::Status::SUCCESS {
                *HANDLE.lock() = Some(cc.handle.into_inner());
                // Discovery begins here rather than from the caller: the link is
                // only usable for ATT once this event has arrived, and starting
                // it anywhere else would race the handle's existence.
                PENDING_ATT_BEGIN.store(true, Ordering::Release);
                // The peer address the controller reports is authoritative: it is
                // what the link is actually bound to, which for a random address
                // need not be byte-identical to what the scan saw if the device
                // rotated it between report and connect.
                let mut a = [0u8; 6];
                let n = core::cmp::min(cc.peer_addr.raw().len(), 6);
                a[..n].copy_from_slice(&cc.peer_addr.raw()[..n]);
                *PEER.lock() = Some((a, 0));
            } else {
                EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
            }
        }
        Event::DisconnectionComplete(dc) => {
            DISCONNECTS.fetch_add(1, Ordering::Relaxed);
            LAST_DISC_REASON.store(dc.reason.into_inner() as u32, Ordering::Relaxed);
            *HANDLE.lock() = None;
            crate::drivers::att::reset();
            if dc.status == bt_hci::param::Status::SUCCESS {
                // The keyboard went away or was hung up. Hand back to the watch,
                // which will resume scanning after its retry interval; if nothing
                // is watching, stop cleanly instead of pretending to be connected.
                if WATCH_ON.load(Ordering::Acquire) {
                    *STEP.lock() = Step::WatchWait;
                    NEXT_ATTEMPT_MS.store(now_ms().saturating_add(WATCH_RETRY_MS), Ordering::Release);
                } else {
                    *STEP.lock() = Step::Idle;
                }
            } else {
                EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
            }
        }
        Event::EncryptionChangeV1(ec) => {
            ENC_CHANGES.fetch_add(1, Ordering::Relaxed);
            LAST_ENC_STATUS.store(ec.status.into_inner() as u32, Ordering::Relaxed);
        }
        _ => {
            EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn take_connector() -> Option<BleConnector<'static>> {
    crate::drivers::ble::take_connector()
}

fn put_connector(c: BleConnector<'static>) {
    crate::drivers::ble::put_connector(c);
}

/// True when the controller has queued HCI data waiting to be read.
///
/// Exposed as a diagnostic because the first scan attempt returned `WouldBlock`
/// and there are two very different reasons that could be: the controller never
/// answered, or it answered and this driver fails to see it. Reporting the raw
/// availability separates them without guessing.
pub fn hci_data_pending() -> bool {
    esp_wifi::ble::have_hci_read_data()
}

/// Reads and discards everything queued, returning how many packets were there.
///
/// Used to prove the read path works at all: advertising commands each produce a
/// Command Complete, and if `ble advertise` leaves packets pending then the
/// controller does emit events and only the scan path is at fault.
pub fn drain_all() -> usize {
    let mut conn = match take_connector() {
        Some(c) => c,
        None => return 0,
    };
    let mut n = 0usize;
    let mut buf = [0u8; HCI_BUF];
    while esp_wifi::ble::have_hci_read_data() && n < 64 {
        match ControllerToHostPacket::read_hci(&mut conn, &mut buf) {
            Ok(_) => n += 1,
            Err(_) => break,
        }
    }
    put_connector(conn);
    n
}

/// Connection handle once established, and the peer it belongs to.
///
/// Eight-bit address and int8 RSSI, matching what an advertising report carries,
/// so a caller can scan, pick a report and connect to it without re-encoding.
static HANDLE: Mutex<Option<u16>> = Mutex::new(None);
static PEER: Mutex<Option<([u8; 6], u8)>> = Mutex::new(None);

/// Set when a connection completes, so ATT discovery starts on a poll where the
/// link exists rather than inside the event handler.
static PENDING_ATT_BEGIN: AtomicBool = AtomicBool::new(false);
/// ACL packets handed to ATT, and ACL packets that were not ATT.
///
/// These two are the difference between a transport fault and everything
/// downstream of it. If `acl_to_att` stays at zero while the link is up, no
/// inbound traffic is reaching the ATT layer at all and no amount of work on
/// notification decoding can matter.
static ACL_TO_ATT: AtomicU32 = AtomicU32::new(0);
static ACL_OTHER: AtomicU32 = AtomicU32::new(0);

/// Link teardowns, and the reason byte the controller gave for the last one.
///
/// A keyboard that links, completes discovery, and then vanishes is
/// indistinguishable from one that never sent anything unless the reason is
/// kept. `0x05` is authentication failure and `0x06` is PIN or key missing,
/// which is exactly what a peer holding a bond this host does not share would
/// produce -- so this counter is what will confirm or kill that hypothesis.
static DISCONNECTS: AtomicU32 = AtomicU32::new(0);
static LAST_DISC_REASON: AtomicU32 = AtomicU32::new(0);

/// Encryption Change events, and the last status one carried.
///
/// Nothing in this driver asks for encryption today. A non-zero count here
/// would mean the peer is requesting it, which changes the diagnosis from "no
/// security layer was needed" to "one is being asked for and ignored".
static ENC_CHANGES: AtomicU32 = AtomicU32::new(0);
static LAST_ENC_STATUS: AtomicU32 = AtomicU32::new(0);

/// Up to this many distinct advertisers are remembered, with the name from
/// their advertising data when one is present.
///
/// A list rather than only the most recent report, because the whole point is to
/// pick one device out of a crowd: a keyboard is identified by what it calls
/// itself, and a single "last seen" is whatever advertised most recently.
const SEEN_MAX: usize = 8;

struct Seen {
    addr: [u8; 6],
    rssi: i8,
    name: [u8; 20],
    name_len: usize,
}

static SEEN: Mutex<[Option<Seen>; SEEN_MAX]> = Mutex::new([const { None }; SEEN_MAX]);
static SEEN_COUNT: AtomicU32 = AtomicU32::new(0);

/// Automatic reconnection.
///
/// Driven by name, not address, because the K06's address rotates: it was
/// `D1:13:38:F6:3A:FF` before a reboot and `D1:12:38:F6:3A:FF` after, five of
/// six octets unchanged. A watch that matched on address would fail every time
/// the keyboard re-advertised, and watching by name is also what makes this
/// survive a reflash without anyone touching the keyboard.
///
/// The state machine is the same one manual use drives; the watch only decides
/// when to start a scan and when to give up and wait. That matters because it
/// means the automatic path exercises the code the manual path exercises, rather
/// than being a second implementation that can rot.
static WATCH_NAME: Mutex<[u8; 20]> = Mutex::new([0u8; 20]);
static WATCH_NAME_LEN: AtomicU32 = AtomicU32::new(0);
static WATCH_ON: AtomicBool = AtomicBool::new(false);
/// A device whose advertised name matched, waiting to be connected to.
static TARGET: Mutex<Option<[u8; 6]>> = Mutex::new(None);
/// When the next scan attempt may begin, in uptime milliseconds.
static NEXT_ATTEMPT_MS: AtomicU32 = AtomicU32::new(0);
static WATCH_SCANS: AtomicU32 = AtomicU32::new(0);
static WATCH_CONNECTS: AtomicU32 = AtomicU32::new(0);

/// How long one watch attempt scans, and how long it then stays off the air.
///
/// These are airtime figures, not politeness. Wi-Fi and BLE share this chip's
/// antenna, so every microsecond spent scanning is a microsecond the station is
/// not listening for its access point: with the old ten-second window that never
/// ended (nothing expired it), the board dropped 50 to 75 percent of the frames
/// sent to it and answered ICMP in 28 to 272 ms, and a Reticulum client could
/// only establish one link in six, because a lost LINKREQUEST is retried by
/// nobody (core-log entry 79). One second of scanning every fifteen is roughly
/// seven percent of the radio and still catches a keyboard advertising every
/// 100 ms; the keyboard is then connected, which is the point of the watch.
const WATCH_SCAN_MS: u32 = 1_000;
const WATCH_RETRY_MS: u32 = 15_000;

/// Finds the length-type entry for a device name in advertising data.
///
/// AD structures are a length byte, a type byte, then that many bytes minus one
/// of payload. Types 0x08 and 0x09 are shortened and complete local name; a
/// keyboard that is not connectable yet often sends the shortened form.
fn adv_name(data: &[u8]) -> Option<&[u8]> {
    let mut i = 0usize;
    while i < data.len() {
        let len = data[i] as usize;
        if len == 0 || i + 1 + len > data.len() {
            return None;
        }
        let ty = data[i + 1];
        if ty == 0x08 || ty == 0x09 {
            let start = i + 2;
            let end = i + 1 + len;
            if end > start {
                return Some(&data[start..end]);
            }
        }
        i += 1 + len;
    }
    None
}

/// Records or refreshes an advertiser.
fn note_peer(addr: [u8; 6], rssi: i8, data: &[u8]) {
    let mut seen = SEEN.lock();
    let mut free: Option<usize> = None;
    for i in 0..SEEN_MAX {
        match &mut seen[i] {
            Some(s) if s.addr == addr => {
                s.rssi = rssi;
                if let Some(found) = adv_name(data) {
                    let n = core::cmp::min(found.len(), s.name.len());
                    s.name[..n].copy_from_slice(&found[..n]);
                    s.name_len = n;
                }
                return;
            }
            Some(_) => {}
            None => {
                if free.is_none() {
                    free = Some(i);
                }
            }
        }
    }
    if let Some(i) = free {
        let mut name = [0u8; 20];
        let mut name_len = 0usize;
        if let Some(n) = adv_name(data) {
            name_len = core::cmp::min(n.len(), name.len());
            name[..name_len].copy_from_slice(&n[..name_len]);
        }
        seen[i] = Some(Seen { addr, rssi, name, name_len });
        SEEN_COUNT.fetch_add(1, Ordering::Relaxed);
    }
}

/// Address of the nth remembered advertiser, if present.
///
/// Exists because a six-byte address does not fit the single `usize` an ioctl
/// carries on this 32-bit target. The first version packed the address into that
/// word and the top two octets were silently dropped, so a request for
/// D1:13:38:F6:3A:FF became a connection attempt to FF:FB:F6:38:FF:FB -- an
/// address belonging to nothing. Passing an index avoids the encoding entirely.
pub fn seen_addr(index: usize) -> Option<[u8; 6]> {
    let seen = SEEN.lock();
    seen.get(index).and_then(|s| s.as_ref()).map(|s| s.addr)
}

/// Renders the remembered advertisers, newest slot first, for the console.
pub fn render_seen() -> alloc::string::String {
    let seen = SEEN.lock();
    let mut s = alloc::string::String::new();
    for i in 0..SEEN_MAX {
        if let Some(p) = &seen[i] {
            let a = p.addr;
            let mut line = alloc::format!(
                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}  {:4} dBm  ",
                a[5], a[4], a[3], a[2], a[1], a[0], p.rssi
            );
            if p.name_len > 0 {
                if let Ok(n) = core::str::from_utf8(&p.name[..p.name_len]) {
                    line.push_str(n);
                }
            }
            line.push('\n');
            s.push_str(&line);
        }
    }
    if s.is_empty() {
        s.push_str("(no advertisers seen)\n");
    }
    s
}

/// 0 idle, 1 params pending, 2 enable pending, 3 scanning, 5 connecting,
/// 6 connected, 8 watching. Four is unused: the disable-pending state is gone,
/// because the scan is over when the disable is written, not when its reply
/// arrives.
pub fn step_number() -> usize {
    match *STEP.lock() {
        Step::Idle => 0,
        Step::ScanParamsPending => 1,
        Step::ScanEnablePending => 2,
        Step::Scanning => 3,
        Step::ConnectPending => 5,
        Step::Connecting => 6,
        Step::Connected => 7,
        Step::WatchWait => 8,
    }
}

/// Connects to a peer found by scanning.
///
/// The address comes from an advertising report, so the caller passes what the
/// scan already saw rather than a value typed in: a K06 reports a random static
/// address, and two pairings of the same keyboard were recorded with different
/// addresses (DB:88:A7:81:DA:44 by the T-Watch and D1:0E:38:F6:3A:FF by the
/// Tang), so hard-coding one would be wrong the next time it is re-paired.
///
/// Scanning stops first. A controller that is scanning while asked to connect
/// either refuses the command or keeps reporting advertisements that the state
/// machine has to interleave with connection events, and neither is useful here.
pub fn connect(addr: [u8; 6]) -> KResult<()> {
    *PEER.lock() = Some((addr, 0));

    // Stop scanning first, and let the state machine issue the connection once
    // the disable has been acknowledged. `poll` does that from `ConnectPending`.
    if SCANNING.load(Ordering::Acquire) || *STEP.lock() == Step::Scanning {
        *STEP.lock() = Step::ConnectPending;
        return stop_scan();
    }

    let mut conn = match take_connector() {
        Some(c) => c,
        None => return Err(KError::NotSupported),
    };
    let r = issue_connect(&mut conn, addr);
    put_connector(conn);
    r
}

/// Writes LE Create Connection on a connector the caller already owns.
///
/// Taking the connector from the mutex inside here was a defect: `connect` calls
/// this after `stop_scan` has returned it, but `poll` calls it while it is still
/// holding one, so `take_connector` returned None and the connection was never
/// issued -- the state fell back to idle and the keyboard saw nothing.
fn issue_connect(conn: &mut BleConnector<'static>, addr: [u8; 6]) -> KResult<()> {
    let r = send(
        conn,
        LeCreateConn::new(
            Duration::<10_000>::from_u16(0x0060), // 60 ms scan interval
            Duration::<10_000>::from_u16(0x0030), // 30 ms scan window
            false,
            AddrKind::RANDOM, // a K06 reports a random static address
            BdAddr::new(addr),
            AddrKind::PUBLIC,
            Duration::<1_250>::from_u16(24),  // 30 ms min interval
            Duration::<1_250>::from_u16(40),  // 50 ms max interval
            0,                                 // no peripheral latency
            Duration::<10_000>::from_u16(400), // 4 s supervision timeout
            Duration::<625>::from_u16(0),
            Duration::<625>::from_u16(0),
        ),
    );

    if r.is_ok() {
        *STEP.lock() = Step::Connecting;
    }
    r
}

/// The connection handle, once a link is up.
pub fn handle() -> Option<u16> {
    *HANDLE.lock()
}

/// The peer this link belongs to, as scanned.
pub fn peer() -> Option<([u8; 6], u8)> {
    *PEER.lock()
}

pub fn disconnect() -> KResult<()> {
    let h = match handle() {
        Some(h) => h,
        None => return Err(KError::NotSupported),
    };
    let mut conn = match take_connector() {
        Some(c) => c,
        None => return Err(KError::NotSupported),
    };
    // Handle 0x0000 terminating a connection is not portable; ask for a
    // deliberate disconnect so the keyboard drops the link and can be reused.
    let cmd = bt_hci::cmd::link_control::Disconnect::new(
        ConnHandle::new(h),
        // No "local host terminated" variant exists in this enum; the remote
        // user-terminated reason is the closest that a keyboard will treat as
        // a deliberate hang-up rather than an error.
        bt_hci::param::DisconnectReason::RemoteUserTerminatedConn,
    );
    let r = send(&mut conn, cmd);
    put_connector(conn);
    if r.is_ok() {
        *HANDLE.lock() = None;
        *STEP.lock() = Step::Idle;
    }
    r
}

/// Starts watching for a device by advertised name.
///
/// Matching is a case-insensitive substring, so "K06" finds
/// "K06 BLE Keyboard" without the caller spelling the whole name. The first
/// attempt begins immediately; later attempts are paced by `WATCH_RETRY_MS`.
pub fn watch_start(name: &str) -> KResult<()> {
    let b = name.as_bytes();
    let n = core::cmp::min(b.len(), 20);
    {
        let mut w = WATCH_NAME.lock();
        w[..n].copy_from_slice(&b[..n]);
        WATCH_NAME_LEN.store(n as u32, Ordering::Release);
    }
    WATCH_ON.store(true, Ordering::Release);
    NEXT_ATTEMPT_MS.store(0, Ordering::Release);
    WATCH_SCANS.store(0, Ordering::Release);
    WATCH_CONNECTS.store(0, Ordering::Release);
    // The first attempt is not started from here. `NEXT_ATTEMPT_MS` is zero, so
    // the next `poll` begins one, a few milliseconds later at worst.
    //
    // Starting it eagerly was a defect: `watch_start` is reached from the shell's
    // `BLE_WATCH` ioctl, so this ran -- and wrote HCI commands through
    // `start_scan` -- on the caller's stack, outside the net task where the
    // esp-wifi runtime is live. `ble watch K06` did not return, the console went
    // silent, and the board reset (core-log entry 79, the same hazard as D-4).
    Ok(())
}

pub fn watch_stop() -> KResult<()> {
    WATCH_ON.store(false, Ordering::Release);
    *TARGET.lock() = None;
    WATCH_NAME_LEN.store(0, Ordering::Release);
    // Leave any live link up: stopping the watch is not the same as hanging up.
    Ok(())
}

pub fn is_watching() -> bool {
    WATCH_ON.load(Ordering::Acquire)
}

fn now_ms() -> u32 {
    crate::arch::xtensa::timer::uptime_ms() as u32
}

/// True when `name` contains the watch pattern, ignoring ASCII case.
fn name_matches(name: &[u8]) -> bool {
    let len = WATCH_NAME_LEN.load(Ordering::Acquire) as usize;
    if len == 0 || name.len() < len {
        return false;
    }
    let pat = WATCH_NAME.lock();
    let lower = |b: u8| if b.is_ascii_uppercase() { b + 32 } else { b };
    for start in 0..=(name.len() - len) {
        let mut hit = true;
        for i in 0..len {
            if lower(name[start + i]) != lower(pat[i]) {
                hit = false;
                break;
            }
        }
        if hit {
            return true;
        }
    }
    false
}

/// Starts a scan if the watch is on and the machine is free.
fn begin_watch_attempt(now: u32) {
    if !WATCH_ON.load(Ordering::Acquire) {
        return;
    }
    if *STEP.lock() != Step::WatchWait && *STEP.lock() != Step::Idle {
        return;
    }
    if now < NEXT_ATTEMPT_MS.load(Ordering::Acquire) {
        return;
    }
    *TARGET.lock() = None;
    if start_scan().is_ok() {
        WATCH_SCANS.fetch_add(1, Ordering::Relaxed);
        NEXT_ATTEMPT_MS.store(now.saturating_add(WATCH_SCAN_MS), Ordering::Release);
    } else {
        NEXT_ATTEMPT_MS.store(now.saturating_add(WATCH_RETRY_MS), Ordering::Release);
    }
}

pub fn is_scanning() -> bool {
    SCANNING.load(Ordering::Acquire)
}

pub fn report_count() -> u32 {
    REPORTS.load(Ordering::Relaxed)
}

pub fn other_event_count() -> u32 {
    EVENTS_OTHER.load(Ordering::Relaxed)
}

pub fn acl_to_att_count() -> u32 {
    ACL_TO_ATT.load(Ordering::Relaxed)
}

pub fn acl_other_count() -> u32 {
    ACL_OTHER.load(Ordering::Relaxed)
}

pub fn disconnect_count() -> u32 {
    DISCONNECTS.load(Ordering::Relaxed)
}

pub fn last_disconnect_reason() -> u8 {
    LAST_DISC_REASON.load(Ordering::Relaxed) as u8
}

pub fn encryption_change_count() -> u32 {
    ENC_CHANGES.load(Ordering::Relaxed)
}

pub fn last_encryption_status() -> u8 {
    LAST_ENC_STATUS.load(Ordering::Relaxed) as u8
}

/// Most recent advertising address and RSSI, if any report has arrived.
pub fn last_seen() -> Option<([u8; 6], i8)> {
    *LAST_ADDR.lock()
}

/// Human-readable status for the console.
pub fn render() -> alloc::string::String {
    let scanning = is_scanning();
    let last = last_seen();
    let mut s = alloc::format!(
        "ble_central_scanning: {}\nble_adv_reports: {}\nble_events_other: {}\n\
         ble_acl_to_att: {}\nble_acl_other: {}\n\
         ble_disconnects: {}\nble_last_disc_reason: 0x{:02x}\n\
         ble_enc_changes: {}\nble_last_enc_status: 0x{:02x}\n",
        scanning,
        report_count(),
        other_event_count(),
        acl_to_att_count(),
        acl_other_count(),
        disconnect_count(),
        last_disconnect_reason(),
        encryption_change_count(),
        last_encryption_status()
    );
    if let Some((a, rssi)) = last {
        s.push_str(&alloc::format!(
            "ble_last_addr: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\nble_last_rssi: {} dBm\n",
            a[5], a[4], a[3], a[2], a[1], a[0], rssi
        ));
    } else {
        s.push_str("ble_last_addr: none\n");
    }
    s
}
