//! The GNSS receiver at I2C 0x10: NMEA parsing, position fix and clock.
//!
//! ## What it gives the system
//!
//! Two things, and the second is the reason this module exists before any
//! position work. An RMC sentence carries a UTC time and a date, plus a status
//! flag: `A` means the position is valid, `V` means it is not. Measured on this
//! bench, this receiver emits
//!
//! ```text
//! $GNRMC,221802.822,V,,,,,0.00,0.00,111226,,,N*57
//! ```
//!
//! with zero satellites in view — so its **battery-backed clock is holding time
//! across power cycles** and reporting the right date with no fix at all. That
//! makes it the one time source this node has when there is no network, and it
//! ranks below a fix and below SNTP because its time is only as good as its last
//! correction. An early reading on this bench appeared 8m54s slow, but a later
//! one tracked SNTP to within two seconds, so the first reading was most likely
//! stale octets buffered from before a power cycle rather than genuine drift --
//! which is itself the argument for ranking it below sources that can prove
//! themselves.
//!
//! ## Why the sentence is not a precision source
//!
//! An NMEA sentence identifies the second it describes but arrives after that
//! second has begun, so it times nothing. True sub-second accuracy needs a PPS
//! edge, which was a separate pin on the carrier this project was forked from.
//! On this board GPIO 7 is the microSD select, and whether a PPS line is wired
//! at all is unverified, so this module claims coarse accuracy only.
//!
//! ## Parsing notes
//!
//! Reads come back padded: an idle read returns `0x0A` bytes, which are also the
//! terminator of a real sentence, so a parser must not treat padding as the end
//! of one. This one assembles on `$`, terminates on `\n`, and validates the
//! `*CS` checksum before believing anything — a half-read sentence is common
//! because the poll can land mid-sentence.

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::{clock, i2c};
use crate::prelude::*;

pub const GNSS_ADDR: u8 = 0x10;

/// Longest sentence kept. A VTG or GSV runs to about 80 octets; anything longer
/// is a corrupt buffer rather than a sentence.
const SENTENCE_MAX: usize = 128;

/// A parsed time reading from RMC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeReading {
    /// Unix seconds, UTC.
    pub unix_secs: u64,
    /// True when the receiver reports a valid fix.
    pub fix: bool,
}

/// Converts a `ddmmyy` date and `hhmmss.sss` time to unix seconds.
///
/// Days are counted from the civil date rather than from a table, using Howard
/// Hinnant's algorithm, which is exact for every Gregorian date and avoids a
/// month-length table that could carry a leap-year mistake.
pub fn to_unix(date: &str, time: &str) -> Option<u64> {
    if date.len() < 6 || time.len() < 6 {
        return None;
    }
    let day: u32 = date.get(0..2)?.parse().ok()?;
    let month: u32 = date.get(2..4)?.parse().ok()?;
    let yy: u32 = date.get(4..6)?.parse().ok()?;
    let year = 2000 + yy;

    let hh: u32 = time.get(0..2)?.parse().ok()?;
    let mm: u32 = time.get(2..4)?.parse().ok()?;
    let ss: u32 = time.get(4..6)?.parse().ok()?;

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }

    // days_from_civil, with the year shifted so March is the first month.
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as i64;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;

    if days < 0 {
        return None;
    }
    let secs = days as u64 * 86400 + hh as u64 * 3600 + mm as u64 * 60 + ss as u64;
    Some(secs)
}

/// Validates an NMEA checksum: XOR of everything between `$` and `*`.
pub fn checksum_ok(sentence: &str) -> bool {
    let s = match sentence.strip_prefix('$') {
        Some(s) => s,
        None => return false,
    };
    let star = match s.rfind('*') {
        Some(i) => i,
        None => return false,
    };
    let body = &s[..star];
    let want = match u8::from_str_radix(s.get(star + 1..).unwrap_or("").trim(), 16) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let mut got = 0u8;
    for b in body.bytes() {
        got ^= b;
    }
    got == want
}

/// Parses an RMC sentence, returning the time and whether the fix is valid.
///
/// Field layout: `$xxRMC,hhmmss.sss,A|V,lat,N/S,lon,E/W,speed,course,ddmmyy,...`
pub fn parse_rmc(sentence: &str) -> Option<TimeReading> {
    if !checksum_ok(sentence) {
        return None;
    }
    // The talker is two characters (GP, GN, GL); the sentence id follows.
    let body = sentence.strip_prefix('$')?;
    let (body, _) = body.split_once('*')?;
    let mut parts = body.split(',');
    let head = parts.next()?;
    if head.len() < 5 || !head.ends_with("RMC") {
        return None;
    }
    let time = parts.next()?;
    let status = parts.next()?;
    // lat, N/S, lon, E/W, speed, course
    for _ in 0..6 {
        parts.next()?;
    }
    let date = parts.next()?;

    let unix_secs = to_unix(date, time)?;
    let fix = status == "A";
    Some(TimeReading { unix_secs, fix })
}

/// Accumulates octets from the receiver into whole sentences.
pub struct NmeaBuffer {
    buf: [u8; SENTENCE_MAX],
    len: usize,
    /// Set when a `$` overflowed the buffer, so the rest of that sentence is
    /// dropped instead of being parsed from its middle.
    discarding: bool,
}

impl NmeaBuffer {
    pub const fn new() -> Self {
        Self {
            buf: [0u8; SENTENCE_MAX],
            len: 0,
            discarding: false,
        }
    }

    /// Feeds octets and returns any complete sentences. Sentences are returned
    /// as owned strings because the caller parses them after the next read.
    pub fn push(&mut self, data: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &b in data {
            match b {
                b'$' => {
                    self.len = 0;
                    self.discarding = false;
                    self.buf[0] = b'$';
                    self.len = 1;
                }
                b'\n' => {
                    if self.len > 6 && !self.discarding {
                        if let Ok(s) = core::str::from_utf8(&self.buf[..self.len]) {
                            out.push(alloc::string::String::from(s.trim_end_matches('\r')));
                        }
                    }
                    self.len = 0;
                    self.discarding = false;
                }
                _ => {
                    if self.len == 0 {
                        // Octets before any `$` are padding.
                        continue;
                    }
                    if self.len < SENTENCE_MAX {
                        self.buf[self.len] = b;
                        self.len += 1;
                    } else {
                        self.discarding = true;
                    }
                }
            }
        }
        out
    }
}

/// Persistent receive buffer, so a sentence split across two reads still parses.
static RX: Mutex<NmeaBuffer> = Mutex::new(NmeaBuffer::new());

/// Reads what the receiver has and returns the best time reading in it.
///
/// Called from the net task's pump, which runs with no kernel lock held. Returns
/// `None` when no complete, checksum-valid RMC has arrived yet.
pub fn poll_time() -> Option<TimeReading> {
    if !i2c::is_ready() {
        return None;
    }

    let mut chunk = [0u8; 32];
    // Keep the LAST RMC seen, not the best-ranked one. The receiver queues
    // sentences between polls, so an earlier one in the batch is older; taking
    // the newest is the only way to read a time that is not already stale.
    let mut newest: Option<TimeReading> = None;
    let mut any = false;

    // Drain until the receiver has nothing left. A fixed read count was the bug
    // behind a sawtooth in the clock: 128 octets per pump is less than a second
    // of output, so the queue grew and every reading was progressively older,
    // which alternated the measured error between roughly two and five seconds.
    for _ in 0..32 {
        if i2c::read(GNSS_ADDR, &mut chunk).is_err() {
            break;
        }
        any = true;
        let sentences = {
            let mut rx = RX.lock();
            rx.push(&chunk)
        };
        for s in sentences {
            if let Some(r) = parse_rmc(&s) {
                newest = Some(r);
            }
        }
        // An idle receiver pads with 0x0A; if nothing but padding came back this
        // round, there is nothing further to drain.
        if chunk.iter().all(|&b| b == 0x0A || b == 0xFF) {
            break;
        }
    }

    if !any {
        return None;
    }
    newest
}

/// Offers the receiver's time to the clock at the rank its status deserves.
///
/// A fix is the best source this board has; a no-fix reading is the right date
/// with a drifting time, which is still worth having when nothing else is. The
/// clock ladder decides whether to take it.
pub fn submit_time() -> Option<clock::Source> {
    let r = poll_time()?;
    *LAST.lock() = Some(r);

    // The pump runs on every net iteration, so a reading is offered far more
    // often than the receiver produces a new one. Offering the same second
    // repeatedly restarts the slew against a moving target, which is what made
    // the correction oscillate; a second is offered once.
    {
        let mut last = LAST_SUBMITTED.lock();
        if *last == Some(r.unix_secs) {
            return None;
        }
        *last = Some(r.unix_secs);
    }

    let src = if r.fix {
        clock::Source::GpsFix
    } else {
        clock::Source::GpsRtc
    };
    match clock::submit(src, r.unix_secs) {
        Ok(()) => Some(src),
        Err(_) => None,
    }
}

/// The second last offered, so a repeated reading is not re-submitted.
static LAST_SUBMITTED: Mutex<Option<u64>> = Mutex::new(None);

/// Last reading seen by the pump, so a proc read reports rather than probes.
/// Reading the bus from a proc handler would put I2C traffic on a read path and
/// race the pump, and it showed up as `gnss_fix: unknown` while the clock had in
/// fact just been set from it.
static LAST: Mutex<Option<TimeReading>> = Mutex::new(None);

/// State for `/proc/net/rns`.
pub fn render() -> String {
    match *LAST.lock() {
        Some(r) => alloc::format!(
            "gnss_fix: {}\ngnss_time: {}\n",
            if r.fix { "yes" } else { "no" },
            r.unix_secs
        ),
        None => String::from("gnss_fix: unknown\ngnss_time: -\n"),
    }
}
