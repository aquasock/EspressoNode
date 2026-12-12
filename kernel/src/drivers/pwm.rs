#![allow(dead_code)]

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;
use core::sync::atomic::{AtomicBool, Ordering};

const LEDC_BASE: usize = 0x6001_9000;
const LEDC_CONF_REG: usize = LEDC_BASE + 0x00D0;

// Channel cluster layout, from the esp32s3 PAC: CONF0 at 0x00, HPOINT at 0x04,
// DUTY at 0x08, CONF1 at 0x0C, stride 0x14. The duty offset was 0x04 here for a
// long time, which is HPOINT -- so every duty write landed in the high-point
// register and the duty itself stayed at its reset value of zero. That reads as
// "the channel is enabled and configured" while the pin sits low forever, which
// is exactly how it presented: the backlight went dark instead of dimming.
const LEDC_CH_CONF0_BASE: usize = LEDC_BASE + 0x0000;
const LEDC_CH_HPOINT_BASE: usize = LEDC_BASE + 0x0004;
const LEDC_CH_DUTY_BASE: usize = LEDC_BASE + 0x0008;
const LEDC_CH_CONF1_BASE: usize = LEDC_BASE + 0x000C;

const LEDC_TIMER0_CONF_REG: usize = LEDC_BASE + 0x00A0;

// Peripheral clock and reset control. On the ESP32-S3 the LEDC gate is not in
// the LEDC block: it is SYSTEM_PERIP_CLK_EN0 bit 11, with the matching release
// in SYSTEM_PERIP_RST_EN0 bit 11. Miss it and every write to an LEDC register is
// accepted and discarded -- the block reads back its reset value no matter what
// was written, while the GPIO matrix write beside it lands normally and quietly
// moves the pin onto a signal that never toggles. That combination is what took
// this driver from "reports enabled" to "backlight dark with no error".
const SYSTEM_BASE: usize = 0x600C_0000;
const SYSTEM_PERIP_CLK_EN0: usize = SYSTEM_BASE + 0x0018;
const SYSTEM_PERIP_RST_EN0: usize = SYSTEM_BASE + 0x0020;
const LEDC_PERIP_BIT: u32 = 11;

const GPIO_BASE: usize = 0x6000_4000;
const GPIO_ENABLE_W1TS: usize = GPIO_BASE + 0x0024;
const GPIO_ENABLE_W1TC: usize = GPIO_BASE + 0x0028;
const GPIO_ENABLE1_W1TS: usize = GPIO_BASE + 0x0030;
const GPIO_ENABLE1_W1TC: usize = GPIO_BASE + 0x0034;
const GPIO_FUNC_OUT_SEL_BASE: usize = GPIO_BASE + 0x0554;

// 73, not 45. The GPIO matrix signal index is per-chip, and 45 belongs to a
// different SoC. esp-hal's esp32s3 table gives LEDC_LS_SIG0 = 73 through
// LEDC_LS_SIG7 = 80, so a channel's output signal is 73 + channel. With the
// wrong index the pin is routed to an unrelated peripheral: the LEDC block
// reads back perfectly configured, the duty is correct, the timer runs, and the
// pad never moves. That is indistinguishable from a dark LED until the signal
// number is checked.
const LEDC_LS_SIG_OUT0_IDX: u32 = 73;
// 256, not 128. gpio.rs records the same correction: 256 selects "plain GPIO
// output" on the S3 and 128 selects a different peripheral signal, so the old
// value left a disabled channel still driven by whatever 128 was.
const SIG_GPIO_OUT_IDX: u32 = 256;
const MAX_CHANNELS: usize = 8;
const MAX_PINS: u8 = 48;
const APB_CLK_HZ: u32 = 80_000_000;

/// Pins another driver in this kernel has already taken, and which one.
///
/// The LEDC block can be pointed at any pad, and it does not ask: point channel
/// 0 at GPIO 4 and the I2C bus loses its data line while the PWM block reports
/// itself perfectly configured. `pwm config 0 4 1000 50` then `pwm disable 0`
/// put this board into an RTC watchdog reset three times out of three, with no
/// panic text -- the command succeeded and the machine went down (core-log
/// entry 84). The same sequence on GPIO 6, which nothing owns, was clean.
///
/// So this table is the answer to "may PWM have this pin", and it is the whole
/// answer. It is hand-maintained against `kernel/src/main.rs`, one entry per pin
/// another driver configures, and it must be edited deliberately when ownership
/// changes rather than extended to make a call succeed. GPIO 46 is here because
/// the panel owns the backlight today; moving the backlight to LEDC means the
/// panel stops claiming it first, not that PWM starts ignoring the table.
///
/// Pins deliberately absent -- 2, 3, 6, 7, 8, 9, 10 and 11 -- are the header
/// pins with nothing on the other end, which is what a header pin is for. GPIO 3
/// is a strapping pin (JTAG source) reachable there, so it is usable as an
/// ordinary output after reset and not before.
///
/// Being fitted matters as much as being configured. GPIO 47 and 48 are the
/// on-board QMI8658 IMU's I2C bus and GPIO 1 is BAT_ADC; no driver in this tree
/// touches any of them, but a real part is soldered to each, so PWM driving one
/// would fight silicon rather than fill a gap. The first version of this table
/// omitted all three and the board accepted `pwm config 0 48` without complaint,
/// which is how the omission was found.
const CLAIMED: &[(u8, &str)] = &[
    (0, "BOOT button"),
    (1, "BAT_ADC"),
    (4, "I2C SDA"),
    (5, "I2C SCL"),
    (12, "IMU INT2"),
    (13, "IMU INT1"),
    (14, "SD CLK"),
    (15, "SD CMD/MOSI"),
    (16, "SD D0/MISO"),
    (17, "SD D2"),
    (18, "SD D1"),
    (19, "USB D-"),
    (20, "USB D+"),
    (21, "SD D3/CS"),
    (38, "RGB bead (RMT)"),
    (39, "LCD reset"),
    (40, "LCD SCLK"),
    (41, "LCD DC"),
    (42, "LCD CS"),
    (43, "UART0 TXD"),
    (44, "UART0 RXD"),
    (45, "LCD MOSI"),
    (46, "LCD backlight"),
    (47, "IMU SCL"),
    (48, "IMU SDA"),
];

// A pin listed twice would make `claimed_by` answer with whichever entry came
// first, which is a silent wrong answer rather than a wrong table. Caught at
// compile time, the way the SLOT assertions in `drivers::statusled` are.
const _: () = {
    let t = CLAIMED;
    let mut i = 0;
    while i < t.len() {
        let mut j = i + 1;
        while j < t.len() {
            assert!(t[i].0 != t[j].0, "CLAIMED lists the same pin twice");
            j += 1;
        }
        i += 1;
    }
};

/// The driver that owns `pin`, or `None` if PWM may use it.
pub fn claimed_by(pin: u8) -> Option<&'static str> {
    CLAIMED.iter().find(|(p, _)| *p == pin).map(|(_, owner)| *owner)
}

#[inline(always)]
unsafe fn reg_read(addr: usize) -> u32 {
    core::ptr::read_volatile(addr as *const u32)
}

#[inline(always)]
unsafe fn reg_write(addr: usize, val: u32) {
    core::ptr::write_volatile(addr as *mut u32, val)
}

#[derive(Clone, Copy)]
pub struct PwmChannelConfig {
    pub pin: u8,
    pub freq_hz: u32,
    pub duty_percent: u8,
    pub enabled: bool,
}

impl Default for PwmChannelConfig {
    fn default() -> Self {
        Self {
            pin: 0xFF,
            freq_hz: 1000,
            duty_percent: 0,
            enabled: false,
        }
    }
}

static PWM_INITIALIZED: AtomicBool = AtomicBool::new(false);
static CHANNELS: Mutex<[PwmChannelConfig; MAX_CHANNELS]> =
    Mutex::new([PwmChannelConfig {
        pin: 0xFF,
        freq_hz: 1000,
        duty_percent: 0,
        enabled: false,
    }; MAX_CHANNELS]);

pub fn init() {
    if PWM_INITIALIZED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        // Release the peripheral from reset, then enable its clock. Both are
        // read-modify-write because this register is shared with every other
        // peripheral in the system block.
        let rst = reg_read(SYSTEM_PERIP_RST_EN0);
        reg_write(SYSTEM_PERIP_RST_EN0, rst & !(1 << LEDC_PERIP_BIT));

        let clk = reg_read(SYSTEM_PERIP_CLK_EN0);
        reg_write(SYSTEM_PERIP_CLK_EN0, clk | (1 << LEDC_PERIP_BIT));

        // Global config: bits 0:1 = 1 selects APB_CLK as the source for all four
        // timers; bit 31 forces the register clock on. Without the APB selection
        // the timers run from the slow clock and the frequency is meaningless.
        reg_write(LEDC_CONF_REG, (1 << 31) | 1);
    }
}

/// Parks the pad on the GPIO matrix so a peripheral signal can reach it.
///
/// The IO_MUX half is not optional, and its absence is what kept this dark: a
/// pad whose MCU_SEL points at something other than the GPIO function is driven
/// by its IO_MUX alternate function and ignores OUT_SEL entirely. The matrix
/// write lands, reads back, and reaches nothing. `gpio.rs` has always done this;
/// this driver did not.
fn io_mux_to_matrix(pin: u8) {
    const IO_MUX_BASE: usize = 0x6000_9000;
    let reg = IO_MUX_BASE + 0x04 + (pin as usize) * 4;
    unsafe {
        let mut v = reg_read(reg);
        v &= !(0x7 << 12);
        v |= 1 << 12; // MCU_SEL = 1, the GPIO function on this part
        v &= !(0x3 << 10);
        v |= 2 << 10; // FUN_DRV = ~20 mA
        v &= !(1 << 1); // SLP_SEL = 0, IO_MUX rather than pad hold
        v |= 1 << 9; // FUN_IE, so the driven level can be read back
        reg_write(reg, v);
    }
}

/// Reads the pad level through the input path, for diagnostics.
///
/// This is the difference between "the peripheral says it is driving" and "the
/// pad is actually high". Those are different claims, and only the second one
/// lights an LED.
pub fn pin_level(pin: u8) -> Option<bool> {
    if pin > MAX_PINS {
        return None;
    }
    const GPIO_IN_REG: usize = 0x6000_4000 + 0x003C;
    const GPIO_IN1_REG: usize = 0x6000_4000 + 0x0040;
    unsafe {
        Some(if pin < 32 {
            reg_read(GPIO_IN_REG) & (1 << pin) != 0
        } else {
            reg_read(GPIO_IN1_REG) & (1 << (pin - 32)) != 0
        })
    }
}

fn set_gpio_matrix(pin: u8, sig_idx: u32, enable: bool) {
    if pin > MAX_PINS {
        return;
    }
    io_mux_to_matrix(pin);
    unsafe {
        reg_write(
            GPIO_FUNC_OUT_SEL_BASE + (pin as usize) * 4,
            sig_idx,
        );
        if pin < 32 {
            let reg = if enable { GPIO_ENABLE_W1TS } else { GPIO_ENABLE_W1TC };
            reg_write(reg, 1u32 << pin);
        } else {
            let reg = if enable { GPIO_ENABLE1_W1TS } else { GPIO_ENABLE1_W1TC };
            reg_write(reg, 1u32 << (pin - 32));
        }
    }
}

pub fn configure_channel(ch: usize, pin: u8, freq_hz: u32, duty_percent: u8) -> KResult<()> {
    if ch >= MAX_CHANNELS || pin > MAX_PINS || duty_percent > 100 {
        return Err(KError::InvalidArgument);
    }
    // Refuse a pin another driver owns, before touching any register. Doing this
    // first is the point: a refusal that has already written CONF0 has taken the
    // pad off the bus it was on, and the error would then be a report of damage
    // rather than a prevention of it.
    if let Some(owner) = claimed_by(pin) {
        println!("[pwm] refusing pin {}: it belongs to {}", pin, owner);
        return Err(KError::PermissionDenied);
    }

    let freq = if freq_hz == 0 { 1000 } else { freq_hz.min(40_000_000) };
    init();

    // 10-bit resolution (1024 levels). The register field holds the counter's
    // range index, which is one less than the bit count.
    let res_bits = 10u32;
    let res_field = res_bits - 1;
    let max_val = 1u32 << res_bits;
    // Calculate clock divider: APB_CLK / (freq * 1024) * 256 (fixed point 10.8)
    let div_fp = ((APB_CLK_HZ as u64 * 256) / (freq as u64 * max_val as u64)) as u32;
    let div_clamped = div_fp.max(256).min((1 << 18) - 1);

    unsafe {
        // Configure Timer 0 (used by default for channels)
        // bit 0..3: duty_res, bit 4..21: clock_div, bit 24: tick_sel (1 = apb_clk)
        // Bit 22 pause = 0, bit 23 rst = 0 (the reset value has rst set, which
        // holds the counter still), bit 24 tick_sel = 1, and bit 25 para_up =
        // 1. para_up is not optional: the divisor and duty resolution do not
        // latch without it, so duty_res stays at its reset value of 0 -- a
        // range of two -- and a duty written for a 10-bit range is far outside
        // it, which leaves the output pinned low. That is why the channel
        // reported ENABLED while the pin never moved.
        // tick_sel (bit 24) stays 0: with LEDC_CONF's apb_clk_sel set to 1 that
        // means the timer counts APB. Setting it to 1 selects REF_TICK, a 1 MHz
        // reference, which turns a requested 5 kHz into 0.24 Hz -- a four-second
        // period. para_up (bit 25) latches the divisor and duty_res; without it
        // both keep their reset values and the duty range is two.
        let timer_conf = (res_field & 0x0F) | (div_clamped << 4) | (1 << 25);
        reg_write(LEDC_TIMER0_CONF_REG, timer_conf);

        // Configure Channel CONF0
        let conf0_addr = LEDC_CH_CONF0_BASE + ch * 0x14;
        // timer_sel = 0 (bits 0..1), sig_out_en = 1 (bit 2)
        reg_write(conf0_addr, 1 << 2);

        // High-point zero: the output goes high at the start of each period.
        reg_write(LEDC_CH_HPOINT_BASE + ch * 0x14, 0);

        // Configure Duty: duty_percent * 1023 / 100, shifted by 4. The DUTY
        // field is 19 bits with the low four as the fractional part, which is
        // the same convention esp-hal uses.
        let duty_val = ((duty_percent as u32 * (max_val - 1)) / 100) << 4;
        reg_write(LEDC_CH_DUTY_BASE + ch * 0x14, duty_val);

        // Latch in CONF1. duty_start alone is not enough: the fade machinery
        // has to be told to apply the value once, immediately, or the write
        // never takes effect. Fields are duty_scale 0..9 = 0 (no fractional
        // step), duty_cycle 10..19 = 1, duty_num 20..29 = 1, duty_inc bit 30,
        // duty_start bit 31.
        let conf1_addr = LEDC_CH_CONF1_BASE + ch * 0x14;
        reg_write(conf1_addr, (1 << 31) | (1 << 30) | (1 << 20) | (1 << 10));
    }

    // Connect channel output to GPIO pin
    set_gpio_matrix(pin, LEDC_LS_SIG_OUT0_IDX + ch as u32, true);

    let mut guard = CHANNELS.lock();
    guard[ch] = PwmChannelConfig {
        pin,
        freq_hz: freq,
        duty_percent,
        enabled: true,
    };
    Ok(())
}

pub fn set_duty(ch: usize, duty_percent: u8) -> KResult<()> {
    if ch >= MAX_CHANNELS || duty_percent > 100 {
        return Err(KError::InvalidArgument);
    }
    let mut guard = CHANNELS.lock();
    if !guard[ch].enabled {
        return Err(KError::PermissionDenied);
    }
    let max_val = 1024u32;
    let duty_val = ((duty_percent as u32 * (max_val - 1)) / 100) << 4;

    unsafe {
        reg_write(LEDC_CH_DUTY_BASE + ch * 0x14, duty_val);
        let conf1_addr = LEDC_CH_CONF1_BASE + ch * 0x14;
        reg_write(conf1_addr, (1 << 31) | (1 << 30) | (1 << 20) | (1 << 10));
    }

    guard[ch].duty_percent = duty_percent;
    Ok(())
}

pub fn disable_channel(ch: usize) -> KResult<()> {
    if ch >= MAX_CHANNELS {
        return Err(KError::InvalidArgument);
    }
    let mut guard = CHANNELS.lock();
    if guard[ch].enabled {
        let pin = guard[ch].pin;
        unsafe {
            let duty_addr = LEDC_CH_DUTY_BASE + ch * 0x14;
            reg_write(duty_addr, 0);
            let conf1_addr = LEDC_CH_CONF1_BASE + ch * 0x14;
            reg_write(conf1_addr, 1u32 << 31);
        }
        set_gpio_matrix(pin, SIG_GPIO_OUT_IDX, false);
        guard[ch].enabled = false;
    }
    Ok(())
}

pub const PWM_IOC_CONFIG: u32 = 0x5001;
pub const PWM_IOC_SET_DUTY: u32 = 0x5002;
pub const PWM_IOC_ENABLE: u32 = 0x5003;
pub const PWM_IOC_DISABLE: u32 = 0x5004;
pub const PWM_IOC_GET_STATUS: u32 = 0x5005;

pub struct PwmDevice;

impl crate::vfs::devfs::Device for PwmDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let guard = CHANNELS.lock();
        let mut s = alloc::string::String::from("CH  PIN  FREQ(Hz)  DUTY(%)  STATUS\n");
        for (i, ch) in guard.iter().enumerate() {
            let status = if ch.enabled { "ENABLED" } else { "DISABLED" };
            let pin_str = if ch.pin <= MAX_PINS {
                alloc::format!("{:3}", ch.pin)
            } else {
                alloc::string::String::from(" --")
            };
            s.push_str(&alloc::format!(
                "{:2}  {}  {:8}  {:7}  {}\n",
                i, pin_str, ch.freq_hz, ch.duty_percent, status
            ));
            // The registers for an enabled channel, because the counters above
            // can only report what was asked for. Every fault this driver has
            // had so far looked correct in the table and wrong in the hardware:
            // a duty written to the wrong offset, a resolution that never
            // latched. Reading back is the only way to see the difference.
            if ch.enabled {
                let pin = ch.pin;
                let out_sel = if pin <= MAX_PINS {
                    unsafe { reg_read(GPIO_FUNC_OUT_SEL_BASE + (pin as usize) * 4) }
                } else {
                    0
                };
                // The pad level is the claim that matters. Every register above
                // can be correct while the pin stays low, and only this line
                // distinguishes "the peripheral says it is driving" from "the
                // pad is actually high".
                let level = match pin_level(pin) {
                    Some(true) => "high",
                    Some(false) => "low",
                    None => "?",
                };
                s.push_str(&alloc::format!(
                    "      regs: conf0={:#010x} hpoint={:#010x} duty={:#010x} conf1={:#010x}\n                            timer0={:#010x} out_sel={:#06x} pad={}\n",
                    unsafe { reg_read(LEDC_CH_CONF0_BASE + i * 0x14) },
                    unsafe { reg_read(LEDC_CH_HPOINT_BASE + i * 0x14) },
                    unsafe { reg_read(LEDC_CH_DUTY_BASE + i * 0x14) },
                    unsafe { reg_read(LEDC_CH_CONF1_BASE + i * 0x14) },
                    unsafe { reg_read(LEDC_TIMER0_CONF_REG) },
                    out_sel,
                    level
                ));
            }
        }

        // Which pins are spoken for. An operator reaching for a header pin needs
        // this more than the channel table above, because the refusal is the one
        // answer this driver gives that depends on something outside itself.
        s.push_str("\nclaimed by other drivers:\n");
        for (pin, owner) in CLAIMED {
            s.push_str(&alloc::format!("  {:2}  {}\n", pin, owner));
        }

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
            let trimmed = cmd_str.trim();
            let mut parts = trimmed.split_whitespace();
            if let Some(verb) = parts.next() {
                match verb {
                    "config" => {
                        // config <ch> <pin> <freq> <duty>
                        if let (Some(ch_s), Some(pin_s), Some(freq_s), Some(duty_s)) =
                            (parts.next(), parts.next(), parts.next(), parts.next())
                        {
                            if let (Ok(ch), Ok(pin), Ok(freq), Ok(duty)) = (
                                ch_s.parse::<usize>(),
                                pin_s.parse::<u8>(),
                                freq_s.parse::<u32>(),
                                duty_s.parse::<u8>(),
                            ) {
                                configure_channel(ch, pin, freq, duty)?;
                                return Ok(buf.len());
                            }
                        }
                    }
                    "duty" => {
                        // duty <ch> <duty>
                        if let (Some(ch_s), Some(duty_s)) = (parts.next(), parts.next()) {
                            if let (Ok(ch), Ok(duty)) =
                                (ch_s.parse::<usize>(), duty_s.parse::<u8>())
                            {
                                set_duty(ch, duty)?;
                                return Ok(buf.len());
                            }
                        }
                    }
                    "disable" | "stop" => {
                        // disable <ch>
                        if let Some(ch_s) = parts.next() {
                            if let Ok(ch) = ch_s.parse::<usize>() {
                                disable_channel(ch)?;
                                return Ok(buf.len());
                            }
                        }
                    }
                    _ => {}
                }
            }
            // Reaching here means a verb, field count or number did not parse.
            // This used to return Ok, so `pwm config 0` and `pwm nonsense` both
            // made the tool print success for a command that did nothing --
            // the same "reports success on refusal" family as the pin check
            // above (core-log entry 84).
            println!("[pwm] unparseable command; see 'pwm help'");
            return Err(KError::InvalidArgument);
        }
        Err(KError::InvalidArgument)
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            PWM_IOC_CONFIG => {
                // arg: (ch & 0xFF) | ((pin & 0xFF) << 8) | ((duty & 0xFF) << 16) | ((freq & 0xFF) << 24)
                let ch = arg & 0xFF;
                let pin = ((arg >> 8) & 0xFF) as u8;
                let duty = ((arg >> 16) & 0xFF) as u8;
                let freq = 1000u32;
                configure_channel(ch, pin, freq, duty)?;
                Ok(0)
            }
            PWM_IOC_SET_DUTY => {
                let ch = arg & 0xFF;
                let duty = ((arg >> 8) & 0xFF) as u8;
                set_duty(ch, duty)?;
                Ok(0)
            }
            PWM_IOC_ENABLE => {
                let ch = arg & 0xFF;
                let guard = CHANNELS.lock();
                if ch < MAX_CHANNELS && guard[ch].pin <= MAX_PINS {
                    let pin = guard[ch].pin;
                    let freq = guard[ch].freq_hz;
                    let duty = guard[ch].duty_percent;
                    drop(guard);
                    configure_channel(ch, pin, freq, duty)?;
                    Ok(0)
                } else {
                    Err(KError::InvalidArgument)
                }
            }
            PWM_IOC_DISABLE => {
                let ch = arg & 0xFF;
                disable_channel(ch)?;
                Ok(0)
            }
            PWM_IOC_GET_STATUS => {
                let ch = arg & 0xFF;
                if ch >= MAX_CHANNELS {
                    return Err(KError::InvalidArgument);
                }
                let guard = CHANNELS.lock();
                let status = if guard[ch].enabled { 1 } else { 0 };
                Ok(status | ((guard[ch].duty_percent as usize) << 8))
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(PwmDevice)
}
