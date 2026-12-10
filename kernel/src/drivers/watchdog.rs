//! Hardware watchdog: the RTC watchdog (RWDT) on stage 0 with a reset-system action.
//!
//! Until this driver existed the node counted its own feeds and nothing else: a
//! board frozen with interrupts masked -- the esp-wifi deadlock recorded in
//! `.ai/core-reference.md` API-003 -- stayed frozen until a human pressed reset,
//! and `/proc/interrupts` reported `RTC_WDT` traffic that never happened. What
//! follows is the timer itself, so the next freeze recovers on its own.
//!
//! Why RWDT and not a timer-group watchdog: RWDT counts on the RTC slow clock in
//! the low-power domain. It keeps counting while `PS.INTLEVEL` is 15 and the CPU
//! spins, which is exactly the failure being guarded against, and it survives a
//! disabled instruction cache, which is what a flash erase looks like. Its reset
//! arrives as reason 0x10, which `ResetReason` already decodes, so the recovery is
//! visible on the next boot with no extra bookkeeping.
//!
//! `esp_hal::init` disables RWDT (and SWD and both TIMG watchdogs) before `main`
//! runs, so nothing here fights an arm that was already set. The timer is armed
//! here, and `feed` is called by the heartbeat task and by the boot sequence at
//! each step whose duration is bounded.

use crate::prelude::*;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use esp_hal::rtc_cntl::{Rwdt, RwdtStage, RwdtStageAction};
use esp_hal::time::Duration;

/// `esp_hal::time::Duration` is `fugit::Duration<u64, 1, 1_000_000>`, so one
/// tick is one microsecond and `from_ticks` needs no trait import.
fn micros(secs: u32) -> Duration {
    Duration::from_ticks(secs as u64 * 1_000_000)
}

extern "C" {
    fn rtc_get_reset_reason(cpu_no: u32) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetReason {
    PowerOn,
    SoftwareReset,
    DeepSleep,
    WatchdogRtc,
    WatchdogTimerGroup0,
    WatchdogTimerGroup1,
    BrownOut,
    Other(u32),
}

impl ResetReason {
    pub fn from_raw(code: u32) -> Self {
        match code {
            1 => ResetReason::PowerOn,
            3 => ResetReason::SoftwareReset,
            4 | 9 | 13 | 16 => ResetReason::WatchdogRtc,
            5 => ResetReason::DeepSleep,
            7 | 11 => ResetReason::WatchdogTimerGroup0,
            8 => ResetReason::WatchdogTimerGroup1,
            15 => ResetReason::BrownOut,
            other => ResetReason::Other(other),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ResetReason::PowerOn => "Power-on Reset",
            ResetReason::SoftwareReset => "Software Reset",
            ResetReason::DeepSleep => "Deep Sleep Wakeup",
            ResetReason::WatchdogRtc => "RTC Watchdog Reset",
            ResetReason::WatchdogTimerGroup0 => "Timer Group 0 Watchdog Reset",
            ResetReason::WatchdogTimerGroup1 => "Timer Group 1 Watchdog Reset",
            ResetReason::BrownOut => "Brown-out Detector Reset",
            ResetReason::Other(_) => "Other / Unknown Reset",
        }
    }
}

static FEEDS_COUNT: AtomicU32 = AtomicU32::new(0);
static WDT_ENABLED: AtomicBool = AtomicBool::new(true);
static WDT_TIMEOUT_SECS: AtomicU32 = AtomicU32::new(10);

/// Position the RTC watchdog at stage 0 = reset the system, with stage 1..3 off.
///
/// `enable()` also sets `wdt_pause_in_slp`, so `drivers::power::enter_deep_sleep`
/// is not reset on the way into sleep, and writes `wdt_flashboot_mod_en = false`
/// so a reset is not gated by the flash boot-protection state.
fn arm(rwdt: &mut Rwdt, secs: u32) {
    rwdt.disable();
    // unlisten() also sets stage0's action back to ResetSystem and clears the
    // interrupt enable, so a pending WDT interrupt from a previous boot's
    // second-stage loader cannot be mistaken for a live one.
    rwdt.unlisten();
    rwdt.clear_interrupt();
    rwdt.set_timeout(RwdtStage::Stage0, micros(secs));
    rwdt.set_stage_action(RwdtStage::Stage0, RwdtStageAction::ResetSystem);
    rwdt.enable();
    rwdt.feed();
}

pub fn init() {
    let reason = get_reset_reason();
    let secs = timeout_secs();
    arm(&mut Rwdt::new(), secs);
    esp_println::println!(
        "[watchdog] rwdt armed: stage0 = reset system after {}s (paused in sleep). Boot reset reason: {}",
        secs,
        reason.as_str()
    );
}

pub fn get_reset_reason() -> ResetReason {
    let raw = unsafe { rtc_get_reset_reason(0) };
    ResetReason::from_raw(raw)
}

/// Feed the hardware timer and count the feed.
///
/// The counter exists only for `/proc/watchdog` and `/proc/interrupts`; the
/// hardware write is the part that keeps the board alive. A feed while disabled
/// does nothing at all, because the caller then believes it is keeping something
/// alive that is not armed.
pub fn feed() {
    if WDT_ENABLED.load(Ordering::Relaxed) {
        Rwdt::new().feed();
        FEEDS_COUNT.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn feeds_count() -> u32 {
    FEEDS_COUNT.load(Ordering::Relaxed)
}

pub fn is_enabled() -> bool {
    WDT_ENABLED.load(Ordering::Relaxed)
}

/// Disarm or re-arm the hardware timer, not just the flag.
pub fn set_enabled(enabled: bool) {
    WDT_ENABLED.store(enabled, Ordering::Relaxed);
    let mut rwdt = Rwdt::new();
    if enabled {
        arm(&mut rwdt, timeout_secs());
    } else {
        rwdt.disable();
    }
}

pub fn timeout_secs() -> u32 {
    WDT_TIMEOUT_SECS.load(Ordering::Relaxed)
}

/// Retime stage 0 and feed immediately.
///
/// The feed is not cosmetic: the hold register is compared against a counter
/// that is already running, so shortening the timeout without a fresh feed can
/// fire the reset against time the caller already spent.
pub fn set_timeout(secs: u32) {
    WDT_TIMEOUT_SECS.store(secs, Ordering::Relaxed);
    let mut rwdt = Rwdt::new();
    rwdt.set_timeout(RwdtStage::Stage0, micros(secs));
    rwdt.feed();
}

/// Hardware line for the status readers.
pub fn hardware_desc() -> &'static str {
    if is_enabled() {
        "rwdt stage0=reset-system"
    } else {
        "rwdt disarmed"
    }
}

// IOCTL command codes for /dev/watchdog
pub const WDT_IOC_FEED: u32 = 0x5701;
pub const WDT_IOC_GET_STATUS: u32 = 0x5702;
pub const WDT_IOC_SET_TIMEOUT: u32 = 0x5703;
pub const WDT_IOC_ENABLE: u32 = 0x5704;
/// Root-only test hook: mask interrupts and spin so the armed timer can be seen
/// recovering a frozen board. Deliberately does not return.
pub const WDT_IOC_SELFTEST: u32 = 0x5705;

fn is_root() -> bool {
    crate::scheduler::process::caller_creds().0 == 0
}

/// Freeze the board the way the esp-wifi deadlock did.
///
/// A tight loop with interrupts enabled would be preempted by the scheduler tick
/// and the heartbeat would keep feeding, so the test has to take interrupts away
/// to reproduce the failure it is meant to prove recoverable.
fn selftest_hang() -> ! {
    esp_println::println!(
        "[watchdog] selftest: interrupts masked, spinning. Reset expected in ~{}s.",
        timeout_secs()
    );
    let _ = crate::arch::xtensa::interrupts::disable();
    loop {
        core::hint::spin_loop();
    }
}

pub struct WatchdogDevice;

impl crate::vfs::devfs::Device for WatchdogDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let reason = get_reset_reason();
        let status = alloc::format!(
            "watchdog: {}\nhardware: {}\ntimeout: {}s\nfeeds: {}\nreset_reason: {}\n",
            if is_enabled() { "enabled" } else { "disabled" },
            hardware_desc(),
            timeout_secs(),
            feeds_count(),
            reason.as_str()
        );
        let bytes = status.as_bytes();
        let off = off as usize;
        if off >= bytes.len() {
            return Ok(0);
        }
        let avail = &bytes[off..];
        let n = buf.len().min(avail.len());
        buf[..n].copy_from_slice(&avail[..n]);
        Ok(n)
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        // Writing any byte to /dev/watchdog feeds ("pings") the watchdog. Root
        // only: keeping the timer alive is not a right any caller gets, and a
        // non-root task that can feed it can also hide its own stall.
        if !is_root() {
            return Err(KError::PermissionDenied);
        }
        feed();
        Ok(buf.len())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            WDT_IOC_FEED => {
                if !is_root() {
                    return Err(KError::PermissionDenied);
                }
                feed();
                Ok(0)
            }
            WDT_IOC_GET_STATUS => {
                Ok(if is_enabled() { 1 } else { 0 })
            }
            WDT_IOC_SET_TIMEOUT => {
                if !is_root() {
                    return Err(KError::PermissionDenied);
                }
                if arg == 0 || arg > 3600 {
                    return Err(KError::InvalidArgument);
                }
                set_timeout(arg as u32);
                Ok(0)
            }
            WDT_IOC_ENABLE => {
                if !is_root() {
                    return Err(KError::PermissionDenied);
                }
                set_enabled(arg != 0);
                Ok(0)
            }
            WDT_IOC_SELFTEST => {
                if !is_root() {
                    return Err(KError::PermissionDenied);
                }
                selftest_hang()
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(WatchdogDevice)
}
