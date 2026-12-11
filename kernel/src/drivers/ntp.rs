//! Boot-time clock acquisition over SNTP.
//!
//! The board has no RTC. Every wall-clock value it knows after a power cycle is
//! derived from `SYSTEM_TIME_OFFSET_US`, which starts at zero, so "now" reads as
//! 1970 until something sets it. That matters here rather than being cosmetic:
//! a Reticulum announce carries a timestamp, and this project refuses to publish
//! one it knows to be wrong, so without a clock the node is silent and a client
//! cannot find it. That is exactly how it failed on the bench -- after a reboot
//! `/proc/net/rns` read `announces_built: 0` and `last_error: clock unset`, and
//! nothing was wrong with the network.
//!
//! So the node sets its own clock once, as soon as DHCP gives it an address.
//! The request is the plain 48-octet SNTP client packet from RFC 4330 and the
//! reply's transmit-timestamp is interpreted as seconds since 1900, which is
//! what the protocol transmits.
//!
//! ## Why an address and not a name
//!
//! This kernel has no resolver in the net path, so the server is an address.
//! It is a compile-time constant with a comment naming it, not a value buried
//! in a call, so changing it is a one-line edit rather than a hunt.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use esp_println::println;

use crate::prelude::*;

/// `time.google.com`. Chosen because it is anycast, reachable from a plain
/// UDP/123 path, and needs no account. Any RFC 4330 server works: change this
/// line.
pub const SERVER: [u8; 4] = [216, 239, 35, 0];
pub const SERVER_PORT: u16 = 123;

/// Seconds between 1900-01-01 and 1970-01-01, the epoch shift NTP transmits.
const NTP_UNIX_DELTA: u64 = 2_208_988_800;

/// Below this the clock is not plausibly set (2020-01-01T00:00:00Z). The same
/// threshold the announce path uses.
const MIN_PLAUSIBLE: u64 = 1_577_836_800;

const ATTEMPT_INTERVAL_MS: u32 = 10_000;
const MAX_ATTEMPTS: u32 = 12;

/// How often to re-check once the clock is set. Thirty minutes keeps drift in
/// the low milliseconds without waking the radio often.
const RESYNC_INTERVAL_MS: u32 = 30 * 60 * 1000;

/// Set once the clock has been applied, so the net task stops asking.
static SYNCED: AtomicBool = AtomicBool::new(false);
static ATTEMPTS: AtomicU32 = AtomicU32::new(0);
static NEXT_ATTEMPT_MS: AtomicU32 = AtomicU32::new(0);
/// When a reading was last accepted, so resync age is measured from success.
static LAST_OK_MS: AtomicU32 = AtomicU32::new(0);

/// Unix seconds handed back by the service path, waiting to be applied outside
/// the `NET_SOCKETS` guard. Zero means nothing pending. This target is 32-bit
/// and has no `AtomicI64`; a unix timestamp fits a `u32` until 2106, so the
/// sentinel costs nothing here.
static PENDING_SECS: AtomicU32 = AtomicU32::new(0);
static LAST_RESULT: AtomicU32 = AtomicU32::new(0);

/// True once the clock has been set by SNTP in this boot.
pub fn synced() -> bool {
    SYNCED.load(Ordering::Relaxed)
}

/// Human-readable state for `/proc/net/rns`. The last result is a small code so
/// a reader can tell "not tried yet" from "tried and got nothing".
pub fn render() -> alloc::string::String {
    let attempts = ATTEMPTS.load(Ordering::Relaxed);
    let last = LAST_RESULT.load(Ordering::Relaxed);
    let state = if synced() {
        "synced"
    } else if attempts == 0 {
        "pending"
    } else if attempts >= MAX_ATTEMPTS {
        "gave up"
    } else {
        "retrying"
    };
    let last = match last {
        0 => "none".into(),
        1 => "applied".into(),
        2 => "short reply".into(),
        4 => "send refused".into(),
        5 => "socket busy".into(),
        6 => "refused by clock (better source)".into(),
        3 => "implausible time".into(),
        n => alloc::format!("code {}", n),
    };
    alloc::format!(
        "clock_sntp: {}\nclock_sntp_attempts: {}\nclock_sntp_last: {}\n",
        state,
        attempts,
        last
    )
}

fn now_ms() -> u32 {
    (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32
}

/// The 48-octet client request: first byte is LI 0, version 3, mode 3 (client);
/// everything else may be zero for a plain SNTP query.
fn request_bytes() -> [u8; 48] {
    let mut p = [0u8; 48];
    p[0] = 0x1B;
    p
}

/// Extracts the transmit timestamp from a reply. Bytes 40..44 are seconds since
/// 1900, big-endian.
fn parse_reply(buf: &[u8]) -> Option<u64> {
    if buf.len() < 48 {
        return None;
    }
    // Mode must say server (4) in the low three bits of the first octet.
    if buf[0] & 0x07 != 4 {
        return None;
    }
    let secs1900 = u32::from_be_bytes([buf[40], buf[41], buf[42], buf[43]]) as u64;
    if secs1900 <= NTP_UNIX_DELTA {
        return None;
    }
    Some(secs1900 - NTP_UNIX_DELTA)
}

/// Runs inside the `NET_SOCKETS` guard: sends a request on schedule and takes
/// one reply. It does not touch the clock -- it parks the value in an atomic so
/// the assignment happens with no socket lock held.
pub fn service(sock: &mut smoltcp::socket::udp::Socket) {
    let now = now_ms();
    let attempts = ATTEMPTS.load(Ordering::Relaxed);

    // Resync on a schedule rather than once. A one-shot sync free-runs
    // afterwards, so drift accumulates without bound over a long uptime; this
    // keeps it bounded at the cost of one small UDP exchange per interval.
    //
    // The age is taken from the last SUCCESS, not from the next attempt. An
    // earlier version subtracted a timestamp that sat in the future, so the
    // wrapping difference was enormous and the clock was declared stale on every
    // pass -- it re-requested every ten seconds instead of every thirty minutes.
    let resync_due =
        now.wrapping_sub(LAST_OK_MS.load(Ordering::Relaxed)) > RESYNC_INTERVAL_MS;
    if synced() && resync_due {
        ATTEMPTS.store(0, Ordering::Relaxed);
        NEXT_ATTEMPT_MS.store(0, Ordering::Relaxed);
        SYNCED.store(false, Ordering::Relaxed);
    }

    // Take whatever has arrived first: a reply may land after a later send.
    if sock.can_recv() {
        let mut buf = [0u8; 64];
        if let Ok((n, _meta)) = sock.recv_slice(&mut buf) {
            match parse_reply(&buf[..n]) {
                Some(secs) if secs >= MIN_PLAUSIBLE => {
                    PENDING_SECS.store(secs as u32, Ordering::Release);
                    LAST_RESULT.store(1, Ordering::Relaxed);
                }
                Some(_) => {
                    LAST_RESULT.store(3, Ordering::Relaxed);
                }
                None => {
                    LAST_RESULT.store(2, Ordering::Relaxed);
                }
            }
        }
    }

    // Do not send while the clock is settled. Without this the schedule below
    // re-sends every ten seconds forever, because a synced clock never fails and
    // so never exhausts its attempts -- measured on hardware as four corrections
    // in half a minute, where the design intends one per half hour.
    if synced() && !resync_due {
        return;
    }
    if attempts >= MAX_ATTEMPTS {
        return;
    }
    if now < NEXT_ATTEMPT_MS.load(Ordering::Relaxed) {
        return;
    }
    NEXT_ATTEMPT_MS.store(now.wrapping_add(ATTEMPT_INTERVAL_MS), Ordering::Relaxed);
    ATTEMPTS.store(attempts + 1, Ordering::Relaxed);

    let ep = smoltcp::wire::IpEndpoint::new(
        smoltcp::wire::IpAddress::Ipv4(smoltcp::wire::Ipv4Address::from_octets(SERVER)),
        SERVER_PORT,
    );
    if sock.can_send() {
        if sock.send_slice(&request_bytes(), ep).is_err() {
            // A refused send is worth counting: it means the request never left,
            // which is a different fault from a server that stayed quiet.
            LAST_RESULT.store(4, Ordering::Relaxed);
        }
    } else {
        LAST_RESULT.store(5, Ordering::Relaxed);
    }
}

/// Applies a parked SNTP result to the system clock. Must run with no kernel
/// lock held other than the one it takes itself.
pub fn apply_pending() {
    let secs = PENDING_SECS.swap(0, Ordering::AcqRel);
    if secs == 0 {
        return;
    }
    let secs = secs as u64;

    // Offered to the clock ladder, which decides whether to take it. A GPS fix
    // outranks this and will refuse it; anything lower is displaced.
    match crate::drivers::clock::submit(crate::drivers::clock::Source::Ntp, secs) {
        Ok(()) => {
            SYNCED.store(true, Ordering::Relaxed);
            LAST_OK_MS.store(now_ms(), Ordering::Relaxed);
            LAST_RESULT.store(1, Ordering::Relaxed);
            println!("[ntp] offered {} (unix) to the clock", secs);
        }
        Err(_) => {
            // Refused for rank or plausibility; keep asking, the clock simply
            // already has something better.
            LAST_RESULT.store(6, Ordering::Relaxed);
        }
    }
}

/// Resets the attempt counter when the link comes back, so a DHCP re-acquire
/// after an outage retries rather than inheriting "gave up".
pub fn on_link_up() {
    if !synced() {
        ATTEMPTS.store(0, Ordering::Relaxed);
        NEXT_ATTEMPT_MS.store(0, Ordering::Relaxed);
    }
}
