#![allow(dead_code)]

//! The onboard BOOT button as an input device.
//!
//! The button is GPIO 0, the ESP32-S3's boot-mode strapping pin. The ROM
//! samples it at reset and nothing reads it again afterwards, so from the first
//! instruction of `main` it is an ordinary input with a pull-up holding it high
//! and the switch pulling it to ground when pressed. That is why it is usable
//! here at all: the pin is only special during reset.
//!
//! The one constraint that follows is worth stating where the pin is named:
//! holding this button while power is applied or the chip is reset keeps it in
//! ROM download mode, so the system does not start. Nothing in software can
//! prevent that, and it is a reason not to bind anything destructive to it.
//!
//! ## Sampling
//!
//! A press measured on this board was as short as 90 ms, so a poll at the
//! heartbeat's own 500 ms period would miss real presses outright. `poll()` is
//! therefore cheap enough to call from the yield loop inside `sleep_ms`, which
//! runs continuously while the heartbeat task sleeps, and that gives sampling
//! at whatever rate the scheduler yields at rather than at the sleep period.
//! Reading the pin is one register read; the debounce below is arithmetic.
//!
//! Edges are counted rather than a level reported, because a caller that reads
//! only when it feels like it cannot be relied on to observe a level that has
//! already gone. A count cannot miss a press it was not watching for.

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

/// GPIO 0 as fitted on the Waveshare ESP32-S3-LCD-1.47B, silkscreened BOOT.
pub const BTN_GPIO: u8 = 0;

/// How long the level must hold before it is believed.
///
/// The press measured shortest on this board was 90 ms, so this is well below
/// anything a person would call a press while still rejecting contact bounce,
/// which on a tactile switch settles in single-digit milliseconds.
const DEBOUNCE_MS: u64 = 20;

/// The button is active low: the switch pulls the pin to ground.
const PRESSED_LEVEL: bool = false;

struct BtnState {
    /// Debounced level, in the same sense as `PRESSED_LEVEL`.
    stable_raw: bool,
    /// When `stable_raw` was last seen to differ from what is stored.
    candidate_since_ms: u64,
    /// Presses since the counters were last cleared.
    presses: u32,
    /// Releases since the counters were last cleared.
    releases: u32,
    /// Uptime of the most recent accepted press, for a caller that wants
    /// "was it pressed recently" without keeping its own clock.
    last_press_ms: u64,
    /// True once `poll` has run at least once, so a zero timestamp means
    /// "never" rather than "at boot".
    primed: bool,
}

static STATE: Mutex<BtnState> = Mutex::new(BtnState {
    stable_raw: !PRESSED_LEVEL,
    candidate_since_ms: 0,
    presses: 0,
    releases: 0,
    last_press_ms: 0,
    primed: false,
});

/// Configures the pin as an input and takes a first sample, so the counters
/// start from a known level rather than from whatever `poll` happens to see.
pub fn init() -> KResult<()> {
    crate::drivers::gpio::configure(BTN_GPIO, crate::drivers::gpio::PinMode::Input)?;
    let raw = crate::drivers::gpio::read(BTN_GPIO)?;
    let mut st = STATE.lock();
    st.stable_raw = raw;
    st.candidate_since_ms = crate::arch::xtensa::timer::uptime_ms();
    st.primed = true;
    Ok(())
}

/// Samples the pin and counts a press or release once the level has held for
/// `DEBOUNCE_MS`. Cheap: call it as often as convenient.
pub fn poll() {
    let raw = match crate::drivers::gpio::read(BTN_GPIO) {
        Ok(v) => v,
        Err(_) => return,
    };
    let now = crate::arch::xtensa::timer::uptime_ms();

    let mut st = STATE.lock();
    if !st.primed {
        // First sample after a reset with nobody having called `init`: treat
        // the current level as settled rather than inventing an edge.
        st.stable_raw = raw;
        st.candidate_since_ms = now;
        st.primed = true;
        return;
    }

    if raw == st.stable_raw {
        // Level matches what is believed; any pending candidate is stale.
        st.candidate_since_ms = now;
        return;
    }

    // The level differs from the believed one. Only accept it once it has held
    // long enough, which is what rejects bounce without a history buffer.
    if now.wrapping_sub(st.candidate_since_ms) < DEBOUNCE_MS {
        return;
    }

    st.stable_raw = raw;
    st.candidate_since_ms = now;
    if raw == PRESSED_LEVEL {
        st.presses = st.presses.saturating_add(1);
        st.last_press_ms = now;
    } else {
        st.releases = st.releases.saturating_add(1);
    }
}

/// True while the button is held, as last debounced by `poll`.
pub fn is_pressed() -> bool {
    STATE.lock().stable_raw == PRESSED_LEVEL
}

/// Presses counted since boot or the last `clear`.
pub fn press_count() -> u32 {
    STATE.lock().presses
}

/// Forget the counters, keeping the current level as the baseline so clearing
/// while the button is held does not immediately count a press.
pub fn clear() {
    let mut st = STATE.lock();
    st.presses = 0;
    st.releases = 0;
    st.last_press_ms = 0;
}

pub const BTN_IOC_READ: u32 = 0x4201;
pub const BTN_IOC_PRESSES: u32 = 0x4202;
pub const BTN_IOC_STATUS: u32 = 0x4203;
pub const BTN_IOC_CLEAR: u32 = 0x4204;

/// `BTN_IOC_STATUS` packs the debounced level in bit 0 and the press count in
/// bits 8 and above, so one ioctl answers both questions without a race
/// between two calls.
fn pack_status(pressed: bool, presses: u32) -> usize {
    ((presses as usize) << 8) | (pressed as usize)
}

pub struct ButtonDevice;

impl crate::vfs::devfs::Device for ButtonDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        poll();
        let (pressed, presses, releases, last) = {
            let st = STATE.lock();
            (st.stable_raw == PRESSED_LEVEL, st.presses, st.releases, st.last_press_ms)
        };
        let s = alloc::format!(
            "button: BOOT on GPIO{}\n\
             state: {}\n\
             presses: {}\n\
             releases: {}\n\
             last press: {}\n",
            BTN_GPIO,
            if pressed { "pressed" } else { "released" },
            presses,
            releases,
            if last == 0 {
                alloc::string::String::from("never")
            } else {
                alloc::format!("{} ms uptime", last)
            },
        );
        let bytes = s.as_bytes();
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
        if let Ok(cmd_str) = core::str::from_utf8(buf) {
            match cmd_str.trim() {
                "clear" => clear(),
                _ => {}
            }
        }
        // Like the other device nodes, an unrecognised command is not an error:
        // the text path carries verbs, and a caller that mistypes should not
        // have to distinguish that from a device fault.
        Ok(buf.len())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        let _ = arg;
        match cmd {
            BTN_IOC_READ => {
                poll();
                Ok(is_pressed() as usize)
            }
            BTN_IOC_PRESSES => {
                poll();
                Ok(press_count() as usize)
            }
            BTN_IOC_STATUS => {
                poll();
                Ok(pack_status(is_pressed(), press_count()))
            }
            BTN_IOC_CLEAR => {
                clear();
                Ok(0)
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(ButtonDevice)
}
