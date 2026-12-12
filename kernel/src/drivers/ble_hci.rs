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
    ScanDisablePending,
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
        // Only demote to a plain disable if a connect is not already waiting on
        // this stop; otherwise the waiting state would be lost and the connect
        // would never be issued.
        if *STEP.lock() != Step::ConnectPending {
            *STEP.lock() = Step::ScanDisablePending;
        }
    }
    r
}

/// Drains queued HCI events, advances the scan state machine, and records any
/// advertising report. Called from the net task loop, where the esp-wifi runtime
/// is live and event delivery actually happens.
pub fn poll() -> usize {
    let step = *STEP.lock();
    if step == Step::Idle {
        return 0;
    }
    // A connected link must keep draining events even though no scan is running:
    // that is where notifications arrive from here on.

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
            Step::ScanDisablePending => {
                SCANNING.store(false, Ordering::Release);
                *STEP.lock() = Step::Idle;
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
                } else {
                    EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        Event::Le(LeEvent::LeConnectionComplete(cc)) => {
            if cc.status == bt_hci::param::Status::SUCCESS {
                *HANDLE.lock() = Some(cc.handle.into_inner());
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

/// 0 idle, 1 params pending, 2 enable pending, 3 scanning, 4 disable pending,
/// 5 connecting, 6 connected
pub fn step_number() -> usize {
    match *STEP.lock() {
        Step::Idle => 0,
        Step::ScanParamsPending => 1,
        Step::ScanEnablePending => 2,
        Step::Scanning => 3,
        Step::ScanDisablePending => 4,
        Step::ConnectPending => 5,
        Step::Connecting => 6,
        Step::Connected => 7,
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

pub fn is_scanning() -> bool {
    SCANNING.load(Ordering::Acquire)
}

pub fn report_count() -> u32 {
    REPORTS.load(Ordering::Relaxed)
}

pub fn other_event_count() -> u32 {
    EVENTS_OTHER.load(Ordering::Relaxed)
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
        "ble_central_scanning: {}\nble_adv_reports: {}\nble_events_other: {}\n",
        scanning,
        report_count(),
        other_event_count()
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
