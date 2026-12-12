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
use bt_hci::cmd::le::{LeSetScanEnable, LeSetScanParams};
use bt_hci::cmd::Cmd;
use bt_hci::param::{AddrKind, BdAddr, Duration, LeScanKind, ScanningFilterPolicy};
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
        *STEP.lock() = Step::ScanDisablePending;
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
                } else {
                    EVENTS_OTHER.fetch_add(1, Ordering::Relaxed);
                }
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

/// 0 idle, 1 params pending, 2 enable pending, 3 scanning, 4 disable pending
pub fn step_number() -> usize {
    match *STEP.lock() {
        Step::Idle => 0,
        Step::ScanParamsPending => 1,
        Step::ScanEnablePending => 2,
        Step::Scanning => 3,
        Step::ScanDisablePending => 4,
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
