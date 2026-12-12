//! The status heartbeat on the RGB bead.
//!
//! Every 10 s the bead flashes one slot per status bit, in a fixed order from
//! the start of the beat, and stays dark for the rest of the period:
//!
//! | slot | time in beat     | colour | bit                              |
//! |------|------------------|--------|----------------------------------|
//! | 0    | 0.00 - 0.25 s    | white  | general status, reserved         |
//! | 1    | 0.50 - 0.75 s    | green  | Wi-Fi connected with an address  |
//! | 2    | 1.00 - 1.25 s    | blue   | Bluetooth radio on               |
//!
//! A bit that is clear leaves its slot dark rather than closing the gap, so a
//! colour always appears at the same offset into the beat and the beat reads by
//! position as well as by colour. The colours are the project palette in
//! `tools/led_palette.py` (core-log entry 77) and are copied here, so the two
//! must be kept in step.
//!
//! Bit 0 is lit on every beat until it is given a meaning, which makes it the
//! sign that the kernel is alive and this task is being scheduled. The operator
//! left it as it is on 2026-12-12 when the handoff asked what it should report.
//!
//! Bit 2 means the Bluetooth radio is on and nothing else: not connected, not
//! paired, not bonded. The handoff left that open too, and the operator settled
//! it on 2026-12-12 in favour of the radio alone, so a peer's state must never
//! feed this slot.
//!
//! ## Timing
//!
//! Beats are anchored to the start of the first one, not chained from the end
//! of the previous, so they do not drift by the time each frame and each wait
//! overshoots. A task that falls more than a period behind re-anchors at the
//! present instead of flashing the missed beats back to back. Waits yield to
//! the scheduler, as `sleep_ms` in `main.rs` does; there is no timed sleep in
//! this kernel to block on.
//!
//! ## Manual control
//!
//! A colour set through `/dev/rgb0` pauses the heartbeat, so a test colour is
//! not overwritten within one beat; `led heartbeat on` resumes it. The pause is
//! made race-free by `rgb::set_gated`: the heartbeat's own frames check the
//! enable flag after taking the RMT channel, and a manual set clears the flag
//! before taking it, so whichever frame goes second is the manual one.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use crate::drivers::rgb;

pub const PERIOD_MS: u64 = 10_000;
pub const SLOT_MS: u64 = 500;
pub const ON_MS: u64 = 250;

pub struct Slot {
    pub name: &'static str,
    pub colour: (u8, u8, u8),
    pub lit: fn() -> bool,
}

pub const SLOTS: [Slot; 3] = [
    Slot { name: "status", colour: (255, 255, 255), lit: general_ok },
    Slot { name: "wifi", colour: (0, 255, 0), lit: wifi_up },
    Slot { name: "bluetooth", colour: (0, 0, 255), lit: bluetooth_up },
];

const _: () = assert!(ON_MS < SLOT_MS);
const _: () = assert!(SLOTS.len() as u64 * SLOT_MS <= PERIOD_MS);
// The lit mask is a u8.
const _: () = assert!(SLOTS.len() <= 8);

/// Bit 0: reserved for a general status that is not defined yet. Lit on every
/// beat until then.
fn general_ok() -> bool {
    true
}

/// Bit 1: associated and holding a DHCP address, which is when `wifi::status`
/// reports `Connected`. Connecting, failed and down all leave the slot dark.
fn wifi_up() -> bool {
    crate::drivers::wifi::status() == crate::drivers::wifi::WifiStatus::Connected
}

/// Bit 2: the Bluetooth radio is on, i.e. `ble::init` has brought the
/// controller up (`ble::is_enabled`). Deliberately nothing about a peer:
/// connected, paired and bonded all leave this lit, and none of them is asked
/// for. The operator settled that on 2026-12-12.
fn bluetooth_up() -> bool {
    crate::drivers::ble::is_enabled()
}

const IDLE: u8 = 0xFF;

static ENABLED: AtomicBool = AtomicBool::new(true);
static RUNNING: AtomicBool = AtomicBool::new(false);
static SLOT_NOW: AtomicU8 = AtomicU8::new(IDLE);
static LAST_MASK: AtomicU8 = AtomicU8::new(0);
static BEATS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u64 {
    crate::arch::xtensa::timer::uptime_ms()
}

fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
}

/// Called before a manual colour is sent, so the heartbeat cannot overwrite it.
pub fn pause() {
    set_enabled(false);
}

/// Yields until `t`. Returns false if the heartbeat was paused meanwhile.
fn wait_until(t: u64) -> bool {
    while now_ms() < t {
        if !enabled() {
            return false;
        }
        crate::scheduler::yield_now();
    }
    enabled()
}

/// One beat starting at `base`. Returns early, with the bead left to whoever
/// paused it, if the heartbeat is paused part-way through.
fn beat(base: u64) {
    BEATS.fetch_add(1, Ordering::Relaxed);
    let mut mask = 0u8;
    for (i, slot) in SLOTS.iter().enumerate() {
        let on_at = base + i as u64 * SLOT_MS;
        if !wait_until(on_at) {
            break;
        }
        SLOT_NOW.store(i as u8, Ordering::Relaxed);
        let lit = (slot.lit)();
        if lit {
            mask |= 1 << i;
            let (r, g, b) = slot.colour;
            let _ = rgb::set_gated(r, g, b, enabled);
        }
        let ok = wait_until(on_at + ON_MS);
        if lit && ok {
            let _ = rgb::set_gated(0, 0, 0, enabled);
        }
        SLOT_NOW.store(IDLE, Ordering::Relaxed);
        if !ok {
            break;
        }
    }
    LAST_MASK.store(mask, Ordering::Relaxed);
}

pub fn task(_arg: usize) {
    RUNNING.store(true, Ordering::Release);
    let mut start = now_ms();
    loop {
        if !enabled() {
            SLOT_NOW.store(IDLE, Ordering::Relaxed);
            let t = now_ms() + 50;
            while now_ms() < t {
                crate::scheduler::yield_now();
            }
            // Resume with a beat as soon as it is re-enabled, not up to a
            // period later.
            start = now_ms();
            continue;
        }
        beat(start);
        start += PERIOD_MS;
        let now = now_ms();
        if start < now {
            start = now;
        }
        wait_until(start);
    }
}

/// Lines for the `/dev/rgb0` status readout.
pub fn render() -> alloc::string::String {
    use core::fmt::Write;
    let mut s = alloc::string::String::new();
    let state = if !RUNNING.load(Ordering::Acquire) {
        "not started"
    } else if enabled() {
        "running"
    } else {
        "paused (led heartbeat on to resume)"
    };
    let _ = writeln!(s, "heartbeat: {}", state);
    let _ = writeln!(
        s,
        "heartbeat timing: period {} ms, slot {} ms, lit {} ms",
        PERIOD_MS, SLOT_MS, ON_MS
    );
    let slot = SLOT_NOW.load(Ordering::Relaxed);
    let mask = LAST_MASK.load(Ordering::Relaxed);
    let _ = write!(s, "heartbeat beats: {}, slot now: ", BEATS.load(Ordering::Relaxed));
    match SLOTS.get(slot as usize) {
        Some(sl) => {
            let _ = writeln!(s, "{} ({})", slot, sl.name);
        }
        None => {
            let _ = writeln!(s, "none");
        }
    }
    // `now` is the bit as its source reads at this moment, `last` is whether
    // the slot was lit in the most recent beat.
    for (i, sl) in SLOTS.iter().enumerate() {
        let _ = writeln!(
            s,
            "heartbeat bit {}: {:9} now={} last={}",
            i,
            sl.name,
            (sl.lit)() as u8,
            (mask >> i) & 1
        );
    }
    s
}
