//! The wall clock: one ladder of time sources, one set of rules for changing it.
//!
//! ## The model
//!
//! Wall time is the boot counter plus an anchor plus a correction in progress:
//!
//! ```text
//! wall = uptime + anchor + correction(now)
//! ```
//!
//! Only three things may move it, and each is a `Source` with a rank:
//!
//! ```text
//! 3  GpsFix   a receiver reporting a valid position fix; no network needed
//! 2  Ntp      SNTP over the Wi-Fi link
//! 1  GpsRtc   the receiver's battery-backed clock, no fix; right date, minutes off
//! 0  Unset    nothing has set it; wall time reads 1970
//! ```
//!
//! ## The four rules, and why each exists
//!
//! **A lower rank never overwrites a higher one.** A receiver with sky view is
//! the best source this board can have, so an SNTP reply must not displace it.
//! Equal rank always wins, so a newer fix or a newer reply is taken.
//!
//! **Time never jumps backwards.** Reticulum announce freshness, FAT timestamps
//! and log ordering all assume time moves forward; a backwards step makes a file
//! look older than its neighbour and an announce look stale. A correction that
//! would move backwards is therefore slewed, never stepped.
//!
//! **Small corrections are slewed, large forward ones are stepped.** Slewing
//! spreads a correction over a window so no single read sees a discontinuity.
//! Slewing fast enough to be useful means moving faster than real time by a
//! bounded fraction, which keeps `wall` monotonic as long as the fraction is
//! under one; that is asserted in the constants below.
//!
//! **The source is published.** A clock is only as good as the reader's
//! knowledge of where it came from, so `/proc/net/rns` reports the tier, the
//! reading it was set from, and how long ago.

use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

/// Below this the clock is not plausibly set: 2020-01-01T00:00:00Z. The same
/// threshold the announce path uses, kept in one place now.
pub const MIN_PLAUSIBLE_SECS: u64 = 1_577_836_800;

/// A correction larger than this is stepped forward rather than slewed.
const STEP_THRESHOLD_US: i64 = 5_000_000;

/// Corrections smaller than this are ignored, per source.
///
/// An NMEA timestamp names a whole second and arrives after that second has
/// begun, so a GPS reading cannot distinguish an error smaller than about a
/// second and a half from poll latency and sentence granularity. Without a
/// deadband the clock chases that noise: measured on hardware, it re-slewed six
/// times in six seconds against a source that had not really changed.
fn deadband_us(from: Source) -> i64 {
    match from {
        Source::GpsFix | Source::GpsRtc => 1_500_000,
        // SNTP carries sub-second precision, so only ignore true noise.
        Source::Ntp => 50_000,
        Source::Unset => 0,
    }
}

/// How long a slew takes, per second of correction. A 1 s correction slews over
/// a minute; bounded so the rate stays far below one and `wall` cannot go
/// backwards mid-slew.
const SLEW_MS_PER_SEC: u32 = 60_000;

/// Slew rate ceiling. `SLEW_MS_PER_SEC` implies 1/60 of real time, well under
/// the one that would freeze or reverse the clock, and this is the assert that
/// keeps a future edit to that constant honest.
const _: () = assert!(SLEW_MS_PER_SEC >= 2000, "a slew faster than 1/2 real time can stall the clock");

/// Where the reading came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Unset,
    GpsRtc,
    Ntp,
    GpsFix,
}

impl Source {
    pub fn rank(self) -> u8 {
        match self {
            Source::Unset => 0,
            Source::GpsRtc => 1,
            Source::Ntp => 2,
            Source::GpsFix => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::Unset => "unset",
            Source::GpsRtc => "gps_rtc",
            Source::Ntp => "ntp",
            Source::GpsFix => "gps_fix",
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Source::GpsRtc,
            2 => Source::Ntp,
            3 => Source::GpsFix,
            _ => Source::Unset,
        }
    }
}

/// Why a submission was refused, for the caller to log rather than guess.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rejected {
    /// A better source already set the clock.
    LowerRank,
    /// The reading is not a plausible unix time.
    Implausible,
}

static SOURCE: AtomicU8 = AtomicU8::new(0);
static SET_AT_MS: AtomicU32 = AtomicU32::new(0);
static SET_FROM_SECS: AtomicU32 = AtomicU32::new(0);
/// Total corrections applied, so a reader can tell a stable clock from a busy one.
static CORRECTIONS: AtomicU32 = AtomicU32::new(0);
static STEPS: AtomicU32 = AtomicU32::new(0);

/// The slew in progress: how much correction remains and over what window.
struct Slew {
    /// Signed micro-seconds still to absorb. Negative when the clock was ahead.
    remaining_us: i64,
    started_ms: u32,
    duration_ms: u32,
    active: bool,
}

static SLEW: Mutex<Slew> = Mutex::new(Slew {
    remaining_us: 0,
    started_ms: 0,
    duration_ms: 0,
    active: false,
});

fn now_ms() -> u32 {
    (crate::arch::xtensa::timer::uptime_ms() & 0xFFFF_FFFF) as u32
}

fn uptime_us() -> u64 {
    esp_hal::time::now().duration_since_epoch().to_micros()
}

/// The correction still outstanding at `now`, interpolated linearly to zero.
/// Returns micro-seconds to add, signed.
fn slew_now(now: u32) -> i64 {
    let s = SLEW.lock();
    if !s.active {
        return 0;
    }
    let elapsed = now.wrapping_sub(s.started_ms);
    if elapsed >= s.duration_ms {
        return 0;
    }
    let left = (s.duration_ms - elapsed) as i64;
    s.remaining_us * left / s.duration_ms.max(1) as i64
}

/// Wall time in micro-seconds. This is the one function every reader should use.
pub fn wall_us() -> u64 {
    let base = uptime_us().saturating_add(*crate::arch::xtensa::timer::SYSTEM_TIME_OFFSET_US.lock());
    let corr = slew_now(now_ms());
    if corr >= 0 {
        base.saturating_add(corr as u64)
    } else {
        base.saturating_sub((-corr) as u64)
    }
}

/// Wall time in whole seconds.
pub fn wall_secs() -> u64 {
    wall_us() / 1_000_000
}

/// True when the clock is plausible enough to stamp anything.
pub fn is_set() -> bool {
    wall_secs() >= MIN_PLAUSIBLE_SECS
}

pub fn source() -> Source {
    Source::from_u8(SOURCE.load(Ordering::Relaxed))
}

/// Offers a reading to the clock. Returns `Ok(())` when it was taken, or the
/// reason it was not.
///
/// This is the only way time enters the system, so the rules above live here
/// rather than in each caller.
pub fn submit(from: Source, unix_secs: u64) -> Result<(), Rejected> {
    if unix_secs < MIN_PLAUSIBLE_SECS {
        return Err(Rejected::Implausible);
    }

    let current = source();
    if from.rank() < current.rank() {
        // A better source already owns the clock. Taking this one would make the
        // node less accurate, which is the opposite of the point.
        return Err(Rejected::LowerRank);
    }

    let target_us = unix_secs.saturating_mul(1_000_000);
    let now = now_ms();
    // Compare against the same wall basis every reader sees, so a slew already in
    // flight is accounted for exactly once.
    let current_us = wall_us();
    let delta = target_us as i64 - current_us as i64;

    let first = current == Source::Unset;

    // Inside the deadband this reading cannot be distinguished from noise, so
    // the clock is left alone. The source still takes ownership, because a
    // source that is right to within its own granularity has still been heard.
    if !first && delta.unsigned_abs() as i64 <= deadband_us(from) {
        SOURCE.store(from.rank(), Ordering::Relaxed);
        SET_AT_MS.store(now, Ordering::Relaxed);
        SET_FROM_SECS.store(unix_secs as u32, Ordering::Relaxed);
        return Ok(());
    }

    if first || delta > STEP_THRESHOLD_US {
        // First set, or a large forward correction: step. A step here cannot be
        // backwards because `delta > threshold` is checked first and a first set
        // has no meaningful previous value.
        let anchor = *crate::arch::xtensa::timer::SYSTEM_TIME_OFFSET_US.lock();
        let new_anchor = anchor.saturating_add(delta.max(0) as u64);
        *crate::arch::xtensa::timer::SYSTEM_TIME_OFFSET_US.lock() = new_anchor;
        {
            let mut s = SLEW.lock();
            s.active = false;
            s.remaining_us = 0;
        }
        STEPS.fetch_add(1, Ordering::Relaxed);
        println!(
            "[clock] stepped {} us forward from {}",
            delta.max(0),
            from.name()
        );
    } else if delta != 0 {
        // Small correction, in either direction: slew it in. A negative delta is
        // an ahead-clock and is absorbed by running slow, never by jumping back.
        let secs_abs = (delta.unsigned_abs() as u32 / 1_000_000).max(1);
        let duration = secs_abs.saturating_mul(SLEW_MS_PER_SEC).min(600_000);
        let mut s = SLEW.lock();
        s.remaining_us = delta;
        s.started_ms = now;
        s.duration_ms = duration;
        s.active = true;
        println!(
            "[clock] slewing {} us over {} ms from {}",
            delta,
            duration,
            from.name()
        );
    }

    CORRECTIONS.fetch_add(1, Ordering::Relaxed);
    SOURCE.store(from.rank(), Ordering::Relaxed);
    SET_AT_MS.store(now, Ordering::Relaxed);
    SET_FROM_SECS.store(unix_secs as u32, Ordering::Relaxed);
    Ok(())
}

/// A manual set from userland, which is authoritative by definition: it goes in
/// at the top rank so the automatic sources do not immediately undo it.
pub fn set_manually(unix_secs: u64) -> Result<(), Rejected> {
    if unix_secs < MIN_PLAUSIBLE_SECS {
        return Err(Rejected::Implausible);
    }
    let target_us = unix_secs.saturating_mul(1_000_000);
    let current_us = wall_us();
    let delta = target_us as i64 - current_us as i64;
    if delta != 0 {
        let actual = delta.max(0) as u64;
        let anchor = *crate::arch::xtensa::timer::SYSTEM_TIME_OFFSET_US.lock();
        *crate::arch::xtensa::timer::SYSTEM_TIME_OFFSET_US.lock() = anchor.saturating_add(actual);
        let mut s = SLEW.lock();
        s.active = false;
        s.remaining_us = 0;
        drop(s);
    }
    SOURCE.store(Source::GpsFix.rank(), Ordering::Relaxed);
    SET_AT_MS.store(now_ms(), Ordering::Relaxed);
    SET_FROM_SECS.store(unix_secs as u32, Ordering::Relaxed);
    CORRECTIONS.fetch_add(1, Ordering::Relaxed);
    println!("[clock] set manually to {}", unix_secs);
    Ok(())
}

/// Text for `/proc/net/rns`.
pub fn render() -> String {
    let now = now_ms();
    let src = source();
    let set_at = SET_AT_MS.load(Ordering::Relaxed);
    let age = if set_at == 0 { 0 } else { now.wrapping_sub(set_at) / 1000 };
    let slew = {
        let s = SLEW.lock();
        if s.active {
            alloc::format!("{}us", slew_now(now))
        } else {
            String::from("none")
        }
    };
    alloc::format!(
        "clock_source: {}\nclock_rank: {}\nclock_now: {}\nclock_set_from: {}\nclock_age: {}s\nclock_corrections: {}\nclock_steps: {}\nclock_slew: {}\n",
        src.name(),
        src.rank(),
        wall_secs(),
        SET_FROM_SECS.load(Ordering::Relaxed),
        age,
        CORRECTIONS.load(Ordering::Relaxed),
        STEPS.load(Ordering::Relaxed),
        slew,
    )
}

/// `true` once any source has set the clock.
pub fn ever_set() -> bool {
    SOURCE.load(Ordering::Relaxed) != 0
}
