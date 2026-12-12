#![allow(dead_code)]

//! The onboard RGB bead, driven over RMT.
//!
//! The bead is a single WS2812B-class pixel on GPIO 38, fed from 3V3 with a
//! 10 kOhm pull-up on its data input (`.ai/core-reference.md` BRD-006). It takes
//! a 24-bit frame, red then green then blue with the most significant bit first,
//! where each bit is a high pulse whose width encodes the value, and it latches
//! the frame once the line has been low for more than 280 us.
//!
//! The byte order is not the datasheet's. Worldsemi's V5 sheet and Espressif's
//! led_strip WS2812 model both send green first, but on this board a frame of
//! `00 FF 00` lit the bead green and `FF 00 00` lit it red, so the fitted bead
//! reads red first (core-log entry 76). The order is the [`ORDER`] constant.
//!
//! PWM cannot produce that at any duty cycle, because the pulse width changes
//! from bit to bit; RMT plays back a list of (level, length) pairs from its own
//! RAM, so one frame is 26 entries and the CPU only has to hand them over.
//!
//! ## Timing
//!
//! The RMT runs from the 80 MHz APB clock with a channel divider of 1, so one
//! tick is 12.5 ns. Every interval is placed at the middle of the Worldsemi V5
//! window rather than at an edge, because the bead runs at 3.3 V, below the
//! minimum supply either datasheet gives, and the windows are a target to sit
//! inside, not a margin to spend:
//!
//! | interval | V5 window      | used   | ticks |
//! |----------|----------------|--------|-------|
//! | T0H      | 220 - 380 ns   | 300 ns | 24    |
//! | T0L      | 580 ns - 1 us  | 800 ns | 64    |
//! | T1H      | 580 ns - 1 us  | 800 ns | 64    |
//! | T1L      | 580 ns - 1 us  | 800 ns | 64    |
//! | RES      | > 280 us       | 350 us | 28000 |
//!
//! Waveshare's own example is deliberately not copied: its 1-code low time is
//! 300 ns, outside the V5 window.
//!
//! ## Frame boundaries
//!
//! R21 holds the data line high from reset until the RMT claims it, so the bead
//! may already have seen an edge before this driver ran. Every frame therefore
//! starts with 350 us of low as well as ending with it, which puts the bead at a
//! frame boundary whatever the line did before, and the channel idles low
//! between frames.
//!
//! ## Ownership and blocking
//!
//! The channel lives in a `Mutex<Option<_>>` and is taken out for the length of
//! one frame, then put back. The lock is held only to take and return it,
//! because this kernel's Mutex masks interrupts for the life of the guard
//! (API-001) and a frame takes about 740 us. A second caller arriving
//! mid-frame gets `Busy` rather than waiting, except a manual colour from
//! `/dev/rgb0`, which retries briefly so it is not lost to a heartbeat frame
//! (`drivers::statusled`).
//!
//! esp-hal's `SingleShotTxTransaction::wait` spins on the channel's done flag
//! with no timeout. A frame that never completed would hang the caller until
//! the RTC watchdog reset the board; that is the only failure mode with no
//! counter, and it is why the status readout below exists.

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

use esp_hal::peripherals::RMT;
use esp_hal::rmt::{Channel, PulseCode, Rmt, TxChannel, TxChannelConfig, TxChannelCreator};
use esp_hal::Blocking;

/// GPIO 38 as fitted on the Waveshare ESP32-S3-LCD-1.47B, net RGB_IO.
pub const RGB_GPIO: u8 = 38;

/// RMT channel 0's output in the ESP32-S3 GPIO matrix: `RMT_SIG_0` in
/// esp-hal 0.23.1 `src/soc/esp32s3/gpio.rs`. Printed by the status readout as
/// the value `GPIO_FUNC38_OUT_SEL_CFG` must hold.
const RMT_SIG_0: u16 = 81;

const RMT_HZ: u32 = 80_000_000;
const CLK_DIV: u8 = 1;

const T0H: u16 = 24;
const T0L: u16 = 64;
const T1H: u16 = 64;
const T1L: u16 = 64;
const RESET_TICKS: u16 = 28_000;

// A pulse length is a 15-bit field.
const _: () = assert!(RESET_TICKS <= 0x7FFF);
// 12.5 ns per tick: 280 us is 22400 ticks.
const _: () = assert!(RESET_TICKS > 22_400);

/// Leading reset, 24 bits, trailing reset that doubles as the end marker.
const FRAME_LEN: usize = 26;
// One channel's RAM block on the ESP32-S3 is 48 words, and a frame that fits
// in it is played without esp-hal having to refill the RAM mid-frame.
const _: () = assert!(FRAME_LEN <= 48);

struct RgbState {
    ready: bool,
    /// Last colour sent successfully, as 0x00RRGGBB.
    colour: u32,
    frames: u32,
    errors: u32,
    busy: u32,
    last_error: &'static str,
}

static STATE: Mutex<RgbState> = Mutex::new(RgbState {
    ready: false,
    colour: 0,
    frames: 0,
    errors: 0,
    busy: 0,
    last_error: "none",
});

static CHANNEL: Mutex<Option<Channel<Blocking, 0>>> = Mutex::new(None);

/// The order in which the bead takes the three colour bytes off the wire.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ByteOrder {
    /// Green, red, blue: the Worldsemi WS2812B V5 datasheet order.
    Grb,
    /// Red, green, blue.
    Rgb,
}

impl ByteOrder {
    const fn bytes(self, r: u8, g: u8, b: u8) -> [u8; 3] {
        match self {
            ByteOrder::Grb => [g, r, b],
            ByteOrder::Rgb => [r, g, b],
        }
    }

    const fn name(self) -> &'static str {
        match self {
            ByteOrder::Grb => "GRB",
            ByteOrder::Rgb => "RGB",
        }
    }
}

/// The fitted bead's order, measured on this board, not taken from a datasheet:
/// see the module comment.
pub const ORDER: ByteOrder = ByteOrder::Rgb;

/// Builds the frame for one colour. Kept free of state so it can be checked by
/// reading it, and so the status path can show what a frame looks like.
fn frame(r: u8, g: u8, b: u8) -> [u32; FRAME_LEN] {
    let mut f = [0u32; FRAME_LEN];
    // Both halves non-zero: a zero length anywhere is an end marker, and this
    // entry must not end the frame before the data.
    f[0] = PulseCode::new(false, RESET_TICKS / 2, false, RESET_TICKS / 2);
    let mut i = 1;
    for byte in ORDER.bytes(r, g, b) {
        for bit in (0..8).rev() {
            f[i] = if byte & (1 << bit) != 0 {
                PulseCode::new(true, T1H, false, T1L)
            } else {
                PulseCode::new(true, T0H, false, T0L)
            };
            i += 1;
        }
    }
    // Low for the latch time, then a zero length, which is what stops the
    // transmitter.
    f[i] = PulseCode::new(false, RESET_TICKS, false, 0);
    f
}

/// Takes RMT and the bead's pin, configures channel 0 to idle low, and sends a
/// first frame of black. The bead is dark at power-up already; the frame is
/// sent so that the channel's configuration is latched and exercised once at
/// boot rather than on the first user command.
pub fn init<P>(rmt: RMT, pin: P) -> KResult<()>
where
    P: esp_hal::peripheral::Peripheral + 'static,
    P::P: esp_hal::gpio::interconnect::PeripheralOutput,
{
    let rmt = Rmt::new(rmt, fugit::HertzU32::Hz(RMT_HZ)).map_err(|_| KError::IoError)?;
    let channel = rmt
        .channel0
        .configure(
            pin,
            TxChannelConfig {
                clk_divider: CLK_DIV,
                idle_output_level: false,
                idle_output: true,
                carrier_modulation: false,
                carrier_high: 0,
                carrier_low: 0,
                carrier_level: false,
            },
        )
        .map_err(|_| KError::IoError)?;
    *CHANNEL.lock() = Some(channel);
    STATE.lock().ready = true;
    set(0, 0, 0)
}

fn note_error(what: &'static str) {
    let mut st = STATE.lock();
    st.errors = st.errors.saturating_add(1);
    st.last_error = what;
}

pub fn is_ready() -> bool {
    STATE.lock().ready
}

/// Sends one frame. Returns `Busy` if another frame is in flight and
/// `NotSupported` if `init` never succeeded.
pub fn set(r: u8, g: u8, b: u8) -> KResult<()> {
    send(r, g, b, None).map(|_| ())
}

/// Sends one frame only if `gate` still holds once the channel is in hand.
/// Returns whether the frame was sent.
///
/// The status heartbeat sends through this with its enable flag as the gate,
/// and `set_manual` clears that flag before it takes the channel. A heartbeat
/// frame that took the channel first is sent and then overwritten by the manual
/// one; a heartbeat frame that took it second sees the flag clear and is
/// dropped. Either way the manual colour is what stays on the bead.
pub fn set_gated(r: u8, g: u8, b: u8, gate: fn() -> bool) -> KResult<bool> {
    send(r, g, b, Some(gate))
}

/// A colour chosen by a person rather than by the heartbeat: pauses the
/// heartbeat, then sends. A heartbeat frame can hold the channel for about a
/// millisecond, so `Busy` is retried for up to 10 ms rather than returned.
pub fn set_manual(r: u8, g: u8, b: u8) -> KResult<()> {
    crate::drivers::statusled::pause();
    let deadline = crate::arch::xtensa::timer::uptime_ms() + 10;
    loop {
        match set(r, g, b) {
            Err(KError::Busy) if crate::arch::xtensa::timer::uptime_ms() < deadline => {
                core::hint::spin_loop();
            }
            other => return other,
        }
    }
}

fn send(r: u8, g: u8, b: u8, gate: Option<fn() -> bool>) -> KResult<bool> {
    if !STATE.lock().ready {
        return Err(KError::NotSupported);
    }
    let channel = { CHANNEL.lock().take() };
    let channel = match channel {
        Some(c) => c,
        None => {
            let mut st = STATE.lock();
            st.busy = st.busy.saturating_add(1);
            return Err(KError::Busy);
        }
    };
    if let Some(gate) = gate {
        if !gate() {
            *CHANNEL.lock() = Some(channel);
            return Ok(false);
        }
    }

    let data = frame(r, g, b);
    match channel.transmit(&data) {
        Ok(tx) => match tx.wait() {
            Ok(channel) => {
                *CHANNEL.lock() = Some(channel);
                let mut st = STATE.lock();
                st.colour = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
                st.frames = st.frames.saturating_add(1);
                Ok(true)
            }
            Err((_, channel)) => {
                *CHANNEL.lock() = Some(channel);
                note_error("transmission error");
                Err(KError::IoError)
            }
        },
        Err(_) => {
            // `transmit` consumes the channel and only fails on a frame it
            // rejects before starting -- an empty one or one with no end
            // marker -- which `frame` cannot produce. If it ever does, the
            // channel is gone and the driver says so rather than pretending.
            STATE.lock().ready = false;
            note_error("frame rejected; channel lost");
            Err(KError::IoError)
        }
    }
}

pub fn colour() -> u32 {
    STATE.lock().colour
}

/// Register readback for the bead's whole path: the peripheral's clock and
/// reset, its clock source, channel 0's configuration and state, the GPIO
/// matrix routing for pin 38, its IO_MUX function and the pad level.
///
/// Every field is read through the esp32s3 PAC rather than at a hand-written
/// address, because entry 74 lost cycles to two offsets written from memory.
/// Each line names the value it should hold, so a wrong one stands out.
fn render_status() -> String {
    let (ready, colour, frames, errors, busy, last_error) = {
        let st = STATE.lock();
        (st.ready, st.colour, st.frames, st.errors, st.busy, st.last_error)
    };
    // esp-hal keeps its GPIO peripheral private, so all four blocks are read
    // through the PAC it is built on, which kernel/Cargo.toml pins to the same
    // version.
    let rmt = unsafe { &*esp32s3::RMT::PTR };
    let system = unsafe { &*esp32s3::SYSTEM::PTR };
    let gpio = unsafe { &*esp32s3::GPIO::PTR };
    let io_mux = unsafe { &*esp32s3::IO_MUX::PTR };

    let clk_en = system.perip_clk_en0().read().rmt_clk_en().bit();
    let rst = system.perip_rst_en0().read().rmt_rst().bit();
    let sys = rmt.sys_conf().read();
    let conf0 = rmt.ch_tx_conf0(0).read();
    let status = rmt.ch_tx_status(0).read();
    let int_raw = rmt.int_raw().read().bits();
    let out_sel = gpio.func_out_sel_cfg(RGB_GPIO as usize).read();
    let mux = io_mux.gpio(RGB_GPIO as usize).read();
    let shift = RGB_GPIO as u32 - 32;
    let oe = (gpio.enable1().read().data().bits() >> shift) & 1;
    let pad = (gpio.in1().read().data_next().bits() >> shift) & 1;

    alloc::format!(
        "rgb: WS2812B-class bead on GPIO{} via RMT channel 0\n\
         state: {}\n\
         colour: #{:06x}\n\
         frames: {}\n\
         errors: {} (last: {})\n\
         busy: {}\n\
         timing: tick 12.5 ns, T0H {} T0L {} T1H {} T1L {} RES {} ticks, byte order {}\n\
         system: rmt_clk_en={} (want 1) rmt_rst={} (want 0)\n\
         sys_conf: 0x{:08x} clk_en={} sclk_sel={} (want 1, APB) sclk_div_num={} (want 0) sclk_active={} apb_fifo_mask={}\n\
         ch0_tx_conf0: 0x{:08x} div_cnt={} (want {}) idle_out_en={} (want 1) idle_out_lv={} (want 0) mem_size={} carrier_en={} (want 0) conti={}\n\
         ch0_tx_status: 0x{:08x} state={} mem_empty={} apb_mem_wr_err={}\n\
         int_raw: 0x{:08x}\n\
         gpio38: out_sel={} (want {}) oen_sel={} enable={} (want 1)\n\
         io_mux38: mcu_sel={} (want 1) fun_ie={} fun_drv={} fun_wpu={} fun_wpd={}\n\
         pad: {}{}\n",
        RGB_GPIO,
        if ready { "ready" } else { "not initialised" },
        colour,
        frames,
        errors,
        last_error,
        busy,
        T0H,
        T0L,
        T1H,
        T1L,
        RESET_TICKS,
        ORDER.name(),
        clk_en as u8,
        rst as u8,
        sys.bits(),
        sys.clk_en().bit() as u8,
        sys.sclk_sel().bits(),
        sys.sclk_div_num().bits(),
        sys.sclk_active().bit() as u8,
        sys.apb_fifo_mask().bit() as u8,
        conf0.bits(),
        conf0.div_cnt().bits(),
        CLK_DIV,
        conf0.idle_out_en().bit() as u8,
        conf0.idle_out_lv().bit() as u8,
        conf0.mem_size().bits(),
        conf0.carrier_en().bit() as u8,
        conf0.tx_conti_mode().bit() as u8,
        status.bits(),
        status.state().bits(),
        status.mem_empty().bit() as u8,
        status.apb_mem_wr_err().bit() as u8,
        int_raw,
        out_sel.out_sel().bits(),
        RMT_SIG_0,
        out_sel.oen_sel().bit() as u8,
        oe,
        mux.mcu_sel().bits(),
        mux.fun_ie().bit() as u8,
        mux.fun_drv().bits(),
        mux.fun_wpu().bit() as u8,
        mux.fun_wpd().bit() as u8,
        pad,
        if mux.fun_ie().bit() {
            " (idle, want 0)"
        } else {
            " (fun_ie=0: not a pad reading)"
        },
    ) + &crate::drivers::statusled::render()
}

/// Sets the bead from 0x00RRGGBB.
pub const RGB_IOC_SET: u32 = 0x5201;
/// Returns the last colour sent, as 0x00RRGGBB.
pub const RGB_IOC_GET: u32 = 0x5202;
/// Sends black.
pub const RGB_IOC_OFF: u32 = 0x5203;
/// The status heartbeat: 1 resumes it, 0 stops it and leaves the bead off.
/// Setting a colour or sending black also stops it.
pub const RGB_IOC_HEARTBEAT: u32 = 0x5204;

fn split(rgb: u32) -> (u8, u8, u8) {
    ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

pub struct RgbDevice;

impl crate::vfs::devfs::Device for RgbDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let s = render_status();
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

    /// Text verbs: `off`, `set RRGGBB`, or `heartbeat on|off`. Unlike the
    /// other device nodes an unrecognised verb is an error here, because the
    /// only thing this node does is change a colour and a silent no-op would
    /// look like a dead bead.
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let cmd = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?;
        let mut words = cmd.split_whitespace();
        match (words.next(), words.next()) {
            (Some("off"), None) => set_manual(0, 0, 0)?,
            (Some("set"), Some(hex)) => {
                let (r, g, b) = split(parse_hex(hex).ok_or(KError::InvalidArgument)?);
                set_manual(r, g, b)?
            }
            (Some("heartbeat"), Some("on")) => crate::drivers::statusled::set_enabled(true),
            (Some("heartbeat"), Some("off")) => set_manual(0, 0, 0)?,
            _ => return Err(KError::InvalidArgument),
        }
        Ok(buf.len())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            RGB_IOC_SET => {
                if arg > 0x00FF_FFFF {
                    return Err(KError::InvalidArgument);
                }
                let (r, g, b) = split(arg as u32);
                set_manual(r, g, b).map(|_| 0)
            }
            RGB_IOC_GET => Ok(colour() as usize),
            RGB_IOC_OFF => set_manual(0, 0, 0).map(|_| 0),
            RGB_IOC_HEARTBEAT => match arg {
                0 => set_manual(0, 0, 0).map(|_| 0),
                1 => {
                    crate::drivers::statusled::set_enabled(true);
                    Ok(0)
                }
                _ => Err(KError::InvalidArgument),
            },
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(RgbDevice)
}
