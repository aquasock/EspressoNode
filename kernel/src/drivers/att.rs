#![allow(dead_code)]

//! ATT over L2CAP on an established BLE link, enough to drive a HID keyboard.
//!
//! ## What sits under this
//!
//! `ble_hci` gets a link up and hands out a connection handle. Above HCI, BLE
//! data travels as L2CAP frames inside ACL packets: a two-byte little-endian
//! length, a two-byte channel id, then the payload. ATT uses channel `0x0004`.
//! Everything in this file is therefore two headers wrapped around four to twenty
//! bytes of ATT PDU.
//!
//! ## The one rule that matters
//!
//! ATT has no transaction id. A response is matched to a request only by its
//! opcode -- a response is always the request's opcode plus one -- and by
//! position. That means **exactly one request may be in flight at a time**, and
//! this layer enforces it the same way `ble_hci` enforces one HCI command at a
//! time: a state machine that sends one request, returns, and advances only when
//! the matching response is observed on a later poll.
//!
//! ## What it discovers, and why that order
//!
//! The goal is the keyboard's Report characteristic so notifications can be
//! subscribed to. That needs, in order: an MTU (so a report is not truncated), a
//! primary-service search for the HID service `0x1812`, a characteristic search
//! within that service for the Report characteristic `0x2A4D`, the CCCD handle
//! that belongs to it, and a write of `0x0001` to that handle. Each step depends
//! on a handle the previous step returned, so the sequence cannot be reordered.
//!
//! The report format is not discovered at runtime. TinyTang's `bt-profiles`
//! capture of this exact keyboard records it: report `0x01`, eight bytes,
//! modifiers in byte 0, a constant byte 1, six keycodes in bytes 2 to 7. Reading
//! the report descriptor would duplicate knowledge already held, so it is not
//! done.

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bt_hci::data::{AclBroadcastFlag, AclPacket, AclPacketBoundary};
use bt_hci::param::ConnHandle;
use bt_hci::transport::WithIndicator;
use bt_hci::{HostToControllerPacket, WriteHci};

/// L2CAP channel for ATT.
const CID_ATT: u16 = 0x0004;

/// Largest ATT PDU this layer will send. The MTU starts at the BLE minimum of 23
/// minus a 3-byte notification header, and the exchange raises it; 128 is chosen
/// as the ceiling because a HID input report is eight bytes and nothing here is
/// large. Asking for more than the peer will grant is harmless -- it answers with
/// its own maximum.
const ATT_MTU_WANT: u16 = 128;

/// ATT opcodes. Requests are even, responses are one higher.
const ATT_ERROR_RSP: u8 = 0x01;
const ATT_MTU_REQ: u8 = 0x02;
const ATT_MTU_RSP: u8 = 0x03;
const ATT_READ_BY_TYPE_REQ: u8 = 0x08;
const ATT_READ_BY_TYPE_RSP: u8 = 0x09;
const ATT_READ_BY_GROUP_REQ: u8 = 0x10;
const ATT_READ_BY_GROUP_RSP: u8 = 0x11;
const ATT_WRITE_REQ: u8 = 0x12;
const ATT_WRITE_RSP: u8 = 0x13;
const ATT_HANDLE_VALUE_NTF: u8 = 0x1B;

/// UUIDs needed. 16-bit UUIDs are used directly in ATT PDUs.
const UUID_PRIMARY_SERVICE: u16 = 0x2800;
const UUID_CHARACTERISTIC: u16 = 0x2803;
const UUID_CCCD: u16 = 0x2902;
const UUID_HID_SERVICE: u16 = 0x1812;
const UUID_REPORT_CHAR: u16 = 0x2A4D;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Idle,
    /// MTU exchange sent, waiting for its response.
    MtuSent,
    /// Reading primary services.
    SvcSent,
    /// Reading characteristic declarations inside the HID service.
    CharSent,
    /// Reading descriptors to find the CCCD of the Report characteristic.
    CccdSent,
    /// CCCD write sent, waiting for its response.
    SubSent,
    /// Subscribed; notifications are being received.
    Ready,
}

static STEP: Mutex<Step> = Mutex::new(Step::Idle);

/// Negotiated MTU. 23 is the BLE minimum and the value in force until the
/// exchange completes.
static MTU: AtomicU32 = AtomicU32::new(23);

/// The HID service's handle range, filled in by service discovery.
static SVC_START: AtomicU32 = AtomicU32::new(0);
static SVC_END: AtomicU32 = AtomicU32::new(0);

/// The Report characteristic's declaration handle and its value handle.
static REPORT_DECL: AtomicU32 = AtomicU32::new(0);
static REPORT_VALUE: AtomicU32 = AtomicU32::new(0);

/// Every CCCD found inside the HID service, up to this many.
///
/// The K06 exposes four Report characteristics -- keyboard `0x01`, consumer
/// `0x02`, touchpad `0x03` and system `0x06` -- and the first version subscribed
/// to whichever one discovery happened to reach first, which produced 27
/// notifications on a handle that was not the keyboard's. Rather than identify
/// the right one, every CCCD in the service is subscribed to: the reports that
/// arrive are then all of them, and the keyboard's own eight-byte report is
/// recognised by its length and shape.
const CCCD_MAX: usize = 8;
static CCCDS: Mutex<[u16; CCCD_MAX]> = Mutex::new([0; CCCD_MAX]);
static CCCD_COUNT: AtomicU32 = AtomicU32::new(0);
/// Which collected CCCD the subscribe loop is writing to.
static CCCD_IDX: AtomicU32 = AtomicU32::new(0);
/// The first CCCD, kept for the status display.
static REPORT_CCCD: AtomicU32 = AtomicU32::new(0);

/// Counters, so a stalled discovery says where it stopped instead of nothing.
static NTFS: AtomicU32 = AtomicU32::new(0);
static ATTRS: AtomicU32 = AtomicU32::new(0);
static ERRS: AtomicU32 = AtomicU32::new(0);

/// ATT PDUs that arrived and matched no handler.
///
/// Every recognised opcode has a branch; anything landing here is either a
/// server request the keyboard is making of this host (a read, or a
/// confirmation) or an opcode this layer does not know. Silence was the
/// previous behaviour and it is the one thing that cannot be diagnosed, since
/// an unhandled request looks exactly like no request at all.
static UNHANDLED: AtomicU32 = AtomicU32::new(0);
static LAST_ERR: AtomicU32 = AtomicU32::new(0);

/// Raw bytes of the most recent notification on the Report characteristic.
///
/// Kept because the report layout is known from TinyTang's capture but the
/// *characteristic value* may or may not begin with a report-ID byte, and that
/// cannot be settled by reasoning. Nine bytes with a leading 0x01 means the id
/// is present and every field shifts by one; eight means it is not.
static LAST_NTF: Mutex<[u8; 16]> = Mutex::new([0; 16]);
static LAST_NTF_LEN: AtomicU32 = AtomicU32::new(0);
/// Where a multi-part response should resume.
static NEXT_HANDLE: AtomicU32 = AtomicU32::new(0);

pub fn step_number() -> usize {
    match *STEP.lock() {
        Step::Idle => 0,
        Step::MtuSent => 1,
        Step::SvcSent => 2,
        Step::CharSent => 3,
        Step::CccdSent => 4,
        Step::SubSent => 5,
        Step::Ready => 6,
    }
}

pub fn mtu() -> u16 {
    MTU.load(Ordering::Relaxed) as u16
}

pub fn is_ready() -> bool {
    *STEP.lock() == Step::Ready
}

pub fn notification_count() -> u32 {
    NTFS.load(Ordering::Relaxed)
}

pub fn render() -> alloc::string::String {
    let mut out = alloc::format!(
        "att_step: {}\natt_mtu: {}\natt_notifications: {}\natt_unhandled: {}\natt_attributes: {}\natt_errors: {}\natt_last_error: 0x{:02x}\nhid_svc: 0x{:04x}..0x{:04x}\nhid_cccd_count: {}\nhid_cccd_first: 0x{:04x}\n",
        step_number(),
        mtu(),
        notification_count(),
        UNHANDLED.load(Ordering::Relaxed),
        ATTRS.load(Ordering::Relaxed),
        ERRS.load(Ordering::Relaxed),
        LAST_ERR.load(Ordering::Relaxed),
        SVC_START.load(Ordering::Relaxed),
        SVC_END.load(Ordering::Relaxed),
        CCCD_COUNT.load(Ordering::Relaxed),
        REPORT_CCCD.load(Ordering::Relaxed),
    );
    // The key ring, which had no line here at all: a full ring dropped
    // keystrokes and nothing anywhere said so.
    out.push_str(&alloc::format!(
        "hid_keys_pending: {}\nhid_keys_taken: {}\nhid_keys_dropped: {}\nhid_key_ring: {}\nhid_keys_escaped: {}\nhid_keys_control: {}\n",
        keys_pending(),
        keys_taken(),
        key_drops(),
        KEY_RING,
        escapes(),
        controls(),
    ));
    // Raw last notification, so the layout can be confirmed by eye.
    let n = LAST_NTF_LEN.load(Ordering::Relaxed) as usize;
    if n > 0 {
        let s = LAST_NTF.lock();
        out.push_str("hid_last_ntf:");
        for i in 0..n {
            out.push_str(&alloc::format!(" {:02x}", s[i]));
        }
        out.push_str(&alloc::format!("  ({} bytes)\n", n));
    }
    out
}

/// Sends one ATT PDU over L2CAP on `handle`.
///
/// Takes the connector because the caller already owns it, which is the lesson
/// from `ble_hci`: a helper that reaches for the mutex a second time gets None
/// and the write silently never happens.
fn send_att(
    conn: &mut esp_wifi::ble::controller::BleConnector<'static>,
    handle: u16,
    pdu: &[u8],
) -> KResult<()> {
    // L2CAP header then the ATT PDU. Two bytes of length, two of channel id.
    let mut frame = [0u8; 32];
    let n = pdu.len();
    if n + 4 > frame.len() {
        return Err(KError::InvalidArgument);
    }
    let len = n as u16;
    frame[0] = len as u8;
    frame[1] = (len >> 8) as u8;
    frame[2] = CID_ATT as u8;
    frame[3] = (CID_ATT >> 8) as u8;
    frame[4..4 + n].copy_from_slice(pdu);

    let pkt = AclPacket::new(
        ConnHandle::new(handle),
        AclPacketBoundary::FirstFlushable,
        AclBroadcastFlag::PointToPoint,
        &frame[..4 + n],
    );
    WithIndicator::new(&pkt)
        .write_hci(&mut *conn)
        .map_err(|_| KError::IoError)
}

/// Kicks off discovery on a freshly established link.
pub fn begin(conn: &mut esp_wifi::ble::controller::BleConnector<'static>, handle: u16) -> KResult<()> {
    *STEP.lock() = Step::Idle;
    MTU.store(23, Ordering::Relaxed);
    SVC_START.store(0, Ordering::Relaxed);
    SVC_END.store(0, Ordering::Relaxed);
    REPORT_DECL.store(0, Ordering::Relaxed);
    REPORT_VALUE.store(0, Ordering::Relaxed);
    REPORT_CCCD.store(0, Ordering::Relaxed);
    NTFS.store(0, Ordering::Relaxed);
    ATTRS.store(0, Ordering::Relaxed);
    ERRS.store(0, Ordering::Relaxed);
    LAST_ERR.store(0, Ordering::Relaxed);

    let m = ATT_MTU_WANT;
    let req = [ATT_MTU_REQ, m as u8, (m >> 8) as u8];
    send_att(conn, handle, &req)?;
    *STEP.lock() = Step::MtuSent;
    Ok(())
}

/// Abandons discovery. The link itself is left alone.
pub fn reset() {
    *STEP.lock() = Step::Idle;
}

/// Handles one inbound ACL packet, if it carries ATT.
///
/// Returns `true` when the packet was consumed here, so a caller counting
/// traffic can tell ATT from other L2CAP channels.
pub fn handle_acl(data: &[u8]) -> bool {
    if data.len() < 4 {
        return false;
    }
    let len = u16::from_le_bytes([data[0], data[1]]) as usize;
    let cid = u16::from_le_bytes([data[2], data[3]]);
    if cid != CID_ATT || data.len() < 4 + len || len == 0 {
        return false;
    }
    let pdu = &data[4..4 + len];

    // A notification is the whole point of this layer; count it whether or not
    // discovery has finished, so an early one is visible rather than dropped.
    if pdu[0] == ATT_HANDLE_VALUE_NTF && pdu.len() >= 3 {
        NTFS.fetch_add(1, Ordering::Relaxed);
        let val = &pdu[3..];
        // Every subscribed report arrives here. The keyboard's is recognised by
        // shape rather than by handle: eight bytes is the boot layout, and nine
        // bytes beginning 0x01 is the same layout behind a report id. Anything
        // else is a consumer or touchpad report and is counted but not decoded.
        {
            let mut s = LAST_NTF.lock();
            let n = core::cmp::min(val.len(), s.len());
            s[..n].copy_from_slice(&val[..n]);
            LAST_NTF_LEN.store(n as u32, Ordering::Relaxed);
        }
        if val.len() == 8 {
            note_report(val);
        } else if val.len() == 9 && val[0] == 0x01 {
            note_report(&val[1..]);
        }
        return true;
    }

    if pdu[0] == ATT_ERROR_RSP && pdu.len() >= 5 {
        ERRS.fetch_add(1, Ordering::Relaxed);
        LAST_ERR.store(pdu[4] as u32, Ordering::Relaxed);
        advance_after_error(pdu[1]);
        return true;
    }

    match pdu[0] {
        ATT_MTU_RSP => handle_mtu_rsp(pdu),
        ATT_READ_BY_GROUP_RSP => handle_group_rsp(pdu),
        ATT_READ_BY_TYPE_RSP => handle_type_rsp(pdu),
        ATT_WRITE_RSP => {
            if *STEP.lock() == Step::SubSent {
                let i = CCCD_IDX.load(Ordering::Relaxed) + 1;
                CCCD_IDX.store(i, Ordering::Relaxed);
                if i < CCCD_COUNT.load(Ordering::Relaxed) {
                    ISSUE.store(Step::SubSent as u8, Ordering::Release);
                } else {
                    *STEP.lock() = Step::Ready;
                }
            }
        }
        _ => {
            UNHANDLED.fetch_add(1, Ordering::Relaxed);
        }
    }
    true
}

fn handle_mtu_rsp(pdu: &[u8]) {
    if pdu.len() >= 3 {
        let m = u16::from_le_bytes([pdu[1], pdu[2]]);
        // Take the smaller of the two: an MTU is what both sides can accept.
        let agreed = core::cmp::min(m, ATT_MTU_WANT);
        MTU.store(agreed as u32, Ordering::Relaxed);
    }
    if *STEP.lock() == Step::MtuSent {
        NEXT_HANDLE.store(0x0001, Ordering::Relaxed);
        *STEP.lock() = Step::SvcSent;
        ISSUE.store(Step::SvcSent as u8, Ordering::Release);
    }
}

fn handle_group_rsp(pdu: &[u8]) {
    if pdu.len() < 2 {
        return;
    }
    let elen = pdu[1] as usize;
    if elen < 6 {
        return;
    }
    let mut last_end: u16 = NEXT_HANDLE.load(Ordering::Relaxed) as u16;
    let mut i = 2usize;
    while i + elen <= pdu.len() {
        let e = &pdu[i..i + elen];
        let start = u16::from_le_bytes([e[0], e[1]]);
        let end = u16::from_le_bytes([e[2], e[3]]);
        let uuid = u16::from_le_bytes([e[4], e[5]]);
        ATTRS.fetch_add(1, Ordering::Relaxed);
        if uuid == UUID_HID_SERVICE {
            SVC_START.store(start as u32, Ordering::Relaxed);
            SVC_END.store(end as u32, Ordering::Relaxed);
        }
        last_end = end;
        i += elen;
    }
    if SVC_START.load(Ordering::Relaxed) != 0 {
        // Found the HID service. Read its descriptors directly: every CCCD in
        // the range in one request is simpler than walking characteristics and
        // guessing which Report characteristic matters.
        NEXT_HANDLE.store(SVC_START.load(Ordering::Relaxed), Ordering::Relaxed);
        *STEP.lock() = Step::CccdSent;
        ISSUE.store(Step::CccdSent as u8, Ordering::Release);
    } else if last_end != 0 && last_end < 0xFFFF {
        // Keep going from the next handle.
        NEXT_HANDLE.store(last_end as u32 + 1, Ordering::Relaxed);
        ISSUE.store(Step::SvcSent as u8, Ordering::Release);
    } else {
        *STEP.lock() = Step::Idle;
    }
}

fn handle_type_rsp(pdu: &[u8]) {
    if pdu.len() < 2 {
        return;
    }
    let elen = pdu[1] as usize;
    let step = *STEP.lock();
    let mut last: u32 = NEXT_HANDLE.load(Ordering::Relaxed);
    let mut i = 2usize;
    while elen > 0 && i + elen <= pdu.len() {
        let e = &pdu[i..i + elen];
        ATTRS.fetch_add(1, Ordering::Relaxed);
        if step == Step::CharSent && elen >= 7 {
            // declaration handle, properties, value handle, then the UUID
            let decl = u16::from_le_bytes([e[0], e[1]]);
            let value = u16::from_le_bytes([e[3], e[4]]);
            let uuid = u16::from_le_bytes([e[5], e[6]]);
            if uuid == UUID_REPORT_CHAR && REPORT_DECL.load(Ordering::Relaxed) == 0 {
                REPORT_DECL.store(decl as u32, Ordering::Relaxed);
                REPORT_VALUE.store(value as u32, Ordering::Relaxed);
            }
            last = decl as u32;
        } else if step == Step::CccdSent && elen >= 4 {
            let d = u16::from_le_bytes([e[0], e[1]]);
            let n = CCCD_COUNT.load(Ordering::Relaxed) as usize;
            if n < CCCD_MAX {
                let mut c = CCCDS.lock();
                c[n] = d;
                CCCD_COUNT.store(n as u32 + 1, Ordering::Relaxed);
                if REPORT_CCCD.load(Ordering::Relaxed) == 0 {
                    REPORT_CCCD.store(d as u32, Ordering::Relaxed);
                }
            }
            last = d as u32;
        }
        i += elen;
    }

    if step == Step::CharSent {
        if REPORT_VALUE.load(Ordering::Relaxed) != 0 {
            // Search descriptors just above the value handle for the CCCD.
            let v = REPORT_VALUE.load(Ordering::Relaxed);
            NEXT_HANDLE.store(v + 1, Ordering::Relaxed);
            *STEP.lock() = Step::CccdSent;
            ISSUE.store(Step::CccdSent as u8, Ordering::Release);
        } else if last != 0 && last < SVC_END.load(Ordering::Relaxed) {
            NEXT_HANDLE.store(last + 1, Ordering::Relaxed);
            ISSUE.store(Step::CharSent as u8, Ordering::Release);
        } else {
            *STEP.lock() = Step::Idle;
        }
    } else if step == Step::CccdSent {
        if CCCD_COUNT.load(Ordering::Relaxed) != 0 {
            CCCD_IDX.store(0, Ordering::Relaxed);
            *STEP.lock() = Step::SubSent;
            ISSUE.store(Step::SubSent as u8, Ordering::Release);
        } else if last != 0 && last < SVC_END.load(Ordering::Relaxed) {
            NEXT_HANDLE.store(last + 1, Ordering::Relaxed);
            ISSUE.store(Step::CccdSent as u8, Ordering::Release);
        } else {
            *STEP.lock() = Step::Idle;
        }
    }
}

/// Any error response ends the current request. Discovery cannot continue past a
/// refused step because every later step depends on a handle it would have
/// returned, so the machine stops and the error is left in the counters.
fn advance_after_error(_req: u8) {
    *STEP.lock() = Step::Idle;
}

/// Set when a request must be issued on the next poll.
static ISSUE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Issues whatever the state machine asked for. Called from the net task after
/// inbound packets have been handled.
pub fn service(conn: &mut esp_wifi::ble::controller::BleConnector<'static>, handle: u16) {
    let want = ISSUE.swap(0, Ordering::AcqRel);
    if want == 0 {
        return;
    }
    let step = *STEP.lock();
    match step {
        Step::SvcSent => {
            let start = NEXT_HANDLE.load(Ordering::Relaxed) as u16;
            let mut req = [0u8; 7];
            req[0] = ATT_READ_BY_GROUP_REQ;
            req[1..3].copy_from_slice(&start.to_le_bytes());
            req[3..5].copy_from_slice(&0xFFFFu16.to_le_bytes());
            req[5..7].copy_from_slice(&UUID_PRIMARY_SERVICE.to_le_bytes());
            let _ = send_att(conn, handle, &req);
        }
        Step::CharSent => {
            let start = NEXT_HANDLE.load(Ordering::Relaxed) as u16;
            let end = SVC_END.load(Ordering::Relaxed) as u16;
            let mut req = [0u8; 7];
            req[0] = ATT_READ_BY_TYPE_REQ;
            req[1..3].copy_from_slice(&start.to_le_bytes());
            req[3..5].copy_from_slice(&end.to_le_bytes());
            req[5..7].copy_from_slice(&UUID_CHARACTERISTIC.to_le_bytes());
            let _ = send_att(conn, handle, &req);
        }
        Step::CccdSent => {
            let start = NEXT_HANDLE.load(Ordering::Relaxed) as u16;
            let end = SVC_END.load(Ordering::Relaxed) as u16;
            let mut req = [0u8; 7];
            req[0] = ATT_READ_BY_TYPE_REQ;
            req[1..3].copy_from_slice(&start.to_le_bytes());
            req[3..5].copy_from_slice(&end.to_le_bytes());
            req[5..7].copy_from_slice(&UUID_CCCD.to_le_bytes());
            let _ = send_att(conn, handle, &req);
        }
        Step::SubSent => {
            let i = CCCD_IDX.load(Ordering::Relaxed) as usize;
            if i < CCCD_COUNT.load(Ordering::Relaxed) as usize {
                let h = CCCDS.lock()[i];
                let mut req = [0u8; 5];
                req[0] = ATT_WRITE_REQ;
                req[1..3].copy_from_slice(&h.to_le_bytes());
                req[3..5].copy_from_slice(&0x0001u16.to_le_bytes());
                let _ = send_att(conn, handle, &req);
            }
        }
        _ => {}
    }
}

// --- key reports -----------------------------------------------------------
//
// Report 0x01 is the boot keyboard layout; this keyboard's profile confirms it,
// so bytes 2 to 7 are six concurrently-held keycodes and byte 0 is the modifier
// bitmask. A press is reported by a keycode appearing where there was none, and
// a release by it disappearing, which is why the previous report is kept.

static PREV_KEYS: Mutex<[u8; 6]> = Mutex::new([0; 6]);

/// Keystrokes waiting for a consumer.
///
/// 32 was the original depth and it is 32 keystrokes: a burst faster than the
/// consumer drains lost the tail with no record of it. The depth is now 128,
/// which covers a fast typist between two passes of the panel loop, and the two
/// counters below are the part that matters more -- a full ring is a fact an
/// operator can read rather than a reason a character quietly vanished.
const KEY_RING: usize = 128;

// The slot is `counter % KEY_RING` while the counters wrap at 2^32, which stays
// aligned only when KEY_RING divides 2^32. 128 does. 100 would not: the slot
// sequence would jump once every four billion keystrokes and the ring would hand
// out a stale byte, which is a bug nobody would ever reproduce or explain. A
// power of two is the condition that makes the wrap invisible, so it is asserted
// rather than left as a comment for the next person to change the number.
const _: () = assert!(KEY_RING.is_power_of_two());

struct KeyRing {
    buf: [u8; KEY_RING],
    /// Monotonic counters, so modulo `KEY_RING` is the slot. Separate from the
    /// array only because a wrapping index pair is easier to reason about than a
    /// pair of slot numbers.
    head: u32,
    tail: u32,
}

impl KeyRing {
    const fn new() -> Self {
        Self { buf: [0; KEY_RING], head: 0, tail: 0 }
    }

    fn len(&self) -> usize {
        // The counters wrap, so the difference is the occupancy only when read
        // as an unsigned subtraction. A dropped character never leaves `head`
        // more than `KEY_RING` ahead of `tail`, which is what keeps this exact.
        self.head.wrapping_sub(self.tail) as usize
    }
}

/// One lock around the data *and* both indices.
///
/// The first version kept `head` and `tail` in atomics outside the array's lock,
/// which is two bugs rather than one optimisation. `push_char` loaded both,
/// checked fullness outside the lock and then wrote inside it -- a check-then-act
/// window. `read_char` loaded `tail`, and only then locked to read the slot, so
/// two consumers asking at the same moment both saw the same `tail`, both read
/// the same byte and both stored `tail + 1`: the same keystroke delivered twice
/// and the following one still pending. The panel session and the `BLE_KEY_READ`
/// ioctl are exactly two consumers, so that window is reachable; on a keyboard it
/// presents as a doubled character (core-log entry 85).
static KEYS: Mutex<KeyRing> = Mutex::new(KeyRing::new());

/// Keystrokes discarded because the ring was full. Read under the same lock as
/// the ring so a report cannot disagree with itself.
static KEY_DROPS: AtomicU32 = AtomicU32::new(0);
/// Keystrokes handed to a consumer.
static KEY_TAKEN: AtomicU32 = AtomicU32::new(0);
/// Keys decoded into an escape sequence rather than a character, so an arrow
/// that arrives but is dropped downstream can be told apart from one that never
/// arrived at all.
static ESCAPES: AtomicU32 = AtomicU32::new(0);
/// Keys decoded into an ASCII control code by a modifier, since boot.
///
/// A separate count from escaped keys because the two failures look identical from
/// the outside: if Ctrl+C does nothing, either the keyboard never sent it or the
/// signal path dropped it. This number says which.
static CONTROLS: AtomicU32 = AtomicU32::new(0);

fn note_report(payload: &[u8]) {
    if payload.len() < 8 {
        return;
    }
    let mods = payload[0];
    let keys = &payload[2..8];

    let mut prev = PREV_KEYS.lock();
    for (i, &k) in keys.iter().enumerate() {
        if k == 0 || prev[i] == k {
            continue;
        }
        // Only presses are queued. A release contributes nothing to a line
        // editor that has no notion of holding a key down.
        if let Some(seq) = hid_escape(k) {
            push_bytes(seq);
            ESCAPES.fetch_add(1, Ordering::Relaxed);
        } else if let Some(c) = hid_to_ascii(k, mods) {
            if c < 0x20 && c != b'\n' && c != b'\t' && c != 0x08 {
                // Arrived by modifier rather than as itself: a control code the
                // keyboard produced, which is what `^C` is.
                CONTROLS.fetch_add(1, Ordering::Relaxed);
            }
            push_char(c);
        }
    }
    prev.copy_from_slice(keys);
}

fn push_char(c: u8) {
    push_bytes(&[c]);
}

/// Pushes several bytes as one unit.
///
/// Atomic on purpose, and that is what makes arrow keys work. A key that carries
/// an escape sequence is three bytes, and the shell reads them as three
/// characters with a 20 ms window per byte; if the ring let a consumer take the
/// `ESC` before the rest arrived, the shell would see a bare escape, time out
/// and swallow the following bytes as ordinary text. Whole-or-nothing keeps the
/// sequence contiguous for whoever reads it next.
fn push_bytes(seq: &[u8]) {
    if seq.is_empty() {
        return;
    }
    let mut q = KEYS.lock();
    if q.len() + seq.len() > KEY_RING {
        // Full. Drop rather than block the net task -- but count it. This is the
        // line whose absence made a lost keystroke invisible: the only evidence
        // was a character that never appeared.
        drop(q);
        KEY_DROPS.fetch_add(seq.len() as u32, Ordering::Relaxed);
        return;
    }
    for &c in seq {
        let slot = (q.head % KEY_RING as u32) as usize;
        q.buf[slot] = c;
        q.head = q.head.wrapping_add(1);
    }
}

/// Pops one decoded character, if any.
pub fn read_char() -> Option<u8> {
    let mut q = KEYS.lock();
    if q.head == q.tail {
        return None;
    }
    let slot = (q.tail % KEY_RING as u32) as usize;
    let c = q.buf[slot];
    q.tail = q.tail.wrapping_add(1);
    drop(q);
    KEY_TAKEN.fetch_add(1, Ordering::Relaxed);
    Some(c)
}

/// Characters waiting to be read, for the readout and for a wakeup decision.
pub fn keys_pending() -> usize {
    KEYS.lock().len()
}

/// Characters discarded because the ring was full, since boot.
pub fn key_drops() -> u32 {
    KEY_DROPS.load(Ordering::Relaxed)
}

/// Characters handed to a consumer, since boot.
pub fn keys_taken() -> u32 {
    KEY_TAKEN.load(Ordering::Relaxed)
}

/// Keys decoded as escape sequences, since boot.
pub fn escapes() -> u32 {
    ESCAPES.load(Ordering::Relaxed)
}

/// Keys decoded as ASCII control codes by a modifier, since boot.
pub fn controls() -> u32 {
    CONTROLS.load(Ordering::Relaxed)
}

/// Keys whose meaning is an ANSI escape sequence rather than a character.
///
/// The arrows were absent from this driver entirely, which is why they did
/// nothing on the glass: `hid_to_ascii` returns `None` for usage 0x4F to 0x52,
/// so the keycode was dropped before it reached the ring. The shell's line
/// editor has understood `ESC [ A` through `ESC [ D` all along -- it is how
/// history recall, cursor movement and the down arrow back to the draft are
/// implemented in `userland/apps/src/bin/sh.rs` -- and nothing ever sent them
/// (core-log entry 86).
///
/// Usages are HID keyboard page 0x07: 0x4F right, 0x50 left, 0x51 down, 0x52 up.
/// The mapping is to the standard cursor sequences and not to the application
/// ones, because the shell matches the standard form and a terminal in cursor
/// mode would send the other.
fn hid_escape(code: u8) -> Option<&'static [u8]> {
    Some(match code {
        0x52 => b"\x1b[A", // up
        0x51 => b"\x1b[B", // down
        0x4F => b"\x1b[C", // right
        0x50 => b"\x1b[D", // left
        _ => return None,
    })
}

/// Maps a boot-protocol keycode to ASCII, honouring shift.
///
/// The table is the standard HID usage page 0x07 mapping for the printable keys
/// and the handful of control characters a shell needs. Anything absent returns
/// None and is dropped rather than guessed at.
fn hid_to_ascii(code: u8, mods: u8) -> Option<u8> {
    let shift = mods & 0x22 != 0; // left or right shift
    let ctrl = mods & 0x11 != 0; // left or right control

    // Letters: usage 0x04..0x1D are a..z
    if (0x04..=0x1D).contains(&code) {
        let base = b'a' + (code - 0x04);
        // Control is a mask, not a modifier that produces a character: `ctrl`+`c`
        // has to arrive as 0x03, which is what a terminal reads as an interrupt.
        // This was missing entirely -- only shift was decoded -- so Ctrl+C from the
        // keyboard sent a plain 'c' and the panel could not interrupt anything. It
        // looked like the signal path was broken, and the signal path was fine.
        //
        // The mapping is `ctrl` + letter -> 0x01..0x1A, the ASCII control block, in
        // alphabet order. Applied before shift because a control code has no case.
        if ctrl {
            return Some(base - b'a' + 1);
        }
        return Some(if shift { base - 32 } else { base });
    }
    // Digits 1..9 then 0, with their shifted symbols.
    let digits: [(u8, u8); 10] = [
        (b'1', b'!'), (b'2', b'@'), (b'3', b'#'), (b'4', b'$'), (b'5', b'%'),
        (b'6', b'^'), (b'7', b'&'), (b'8', b'*'), (b'9', b'('), (b'0', b')'),
    ];
    if (0x1E..=0x27).contains(&code) {
        let (n, s) = digits[(code - 0x1E) as usize];
        return Some(if shift { s } else { n });
    }
    Some(match code {
        0x28 => b'\n',                       // enter
        0x29 => 0x1B,                        // escape
        0x2A => 0x08,                        // backspace
        0x2B => b'\t',                       // tab
        0x2C => b' ',                        // space
        0x2D => if shift { b'_' } else { b'-' },
        0x2E => if shift { b'+' } else { b'=' },
        0x2F => if shift { b'{' } else { b'[' },
        0x30 => if shift { b'}' } else { b']' },
        0x31 => if shift { b'|' } else { b'\\' },
        0x33 => if shift { b':' } else { b';' },
        0x34 => if shift { b'"' } else { b'\'' },
        0x35 => if shift { b'~' } else { b'`' },
        0x36 => if shift { b'<' } else { b',' },
        0x37 => if shift { b'>' } else { b'.' },
        0x38 => if shift { b'?' } else { b'/' },
        _ => return None,
    })
}
