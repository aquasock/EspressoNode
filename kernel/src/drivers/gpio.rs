#![allow(dead_code)]

use crate::prelude::*;
use core::sync::atomic::{AtomicU32, Ordering};

pub enum PinMode {
    Input,
    Output,
}

const GPIO_BASE: usize = 0x6000_4000;

const GPIO_OUT_REG: usize = GPIO_BASE + 0x0004;
const GPIO_OUT_W1TS: usize = GPIO_BASE + 0x0008;
const GPIO_OUT_W1TC: usize = GPIO_BASE + 0x000C;
const GPIO_ENABLE_W1TS: usize = GPIO_BASE + 0x0024;
const GPIO_ENABLE_W1TC: usize = GPIO_BASE + 0x0028;
const GPIO_IN_REG: usize = GPIO_BASE + 0x003C;

const GPIO_OUT1_REG: usize = GPIO_BASE + 0x0010;
const GPIO_OUT1_W1TS: usize = GPIO_BASE + 0x0014;
const GPIO_OUT1_W1TC: usize = GPIO_BASE + 0x0018;
const GPIO_ENABLE1_W1TS: usize = GPIO_BASE + 0x0030;
const GPIO_ENABLE1_W1TC: usize = GPIO_BASE + 0x0034;
const GPIO_IN1_REG: usize = GPIO_BASE + 0x0040;

const GPIO_FUNC_OUT_SEL_BASE: usize = GPIO_BASE + 0x0554;

/// IO_MUX, one GPIO_PINn_REG per pad starting at +0x04.
///
/// Only the input-enable bit is touched here. MCU_SEL is deliberately left alone:
/// `panel.rs` records that forcing it to the GPIO function was tested and changed
/// nothing, and the card select on GPIO 7 proves MCU_SEL=0 reaches the pad on this
/// part. FUN_IE is a different matter -- without it the pad's input path is off,
/// so `read` returns 0 for any pin configured as an output regardless of what it
/// is driving, which makes a driven pin indistinguishable from a dead one.
const IO_MUX_BASE: usize = 0x6000_9000;
const IO_MUX_PIN0: usize = IO_MUX_BASE + 0x04;
const IO_MUX_FUN_IE: u32 = 1 << 9;
const IO_MUX_MCU_SEL_MASK: u32 = 0x7 << 12;

/// The GPIO function is alternate function 1 on this part, not 0.
///
/// esp-hal declares `GPIO_FUNCTION = AlternateFunction::_1` for the ESP32-S3, and
/// `panel.rs` had earlier tested MCU_SEL=0 against the card select at GPIO 7 and
/// concluded 0 was fine because the card worked. That test did not exclude the
/// theory: a select pin left floating or pulled low still reads as "always
/// selected", and with one device on that bus the card would work anyway. The
/// distinction was finally settled by driving the panel backlight: through this
/// driver the pad never lit, and through esp-hal's `Output` it lit immediately.
/// Leaving MCU_SEL at 0 is what made every output on this kernel a no-op --
/// including, almost certainly, the SSD1351 whose bring-up failed from entry 36.
///
/// The value is 1. That was settled by dumping this register for a pin esp-hal
/// drives and for the same pin driven here, not by reading documentation: esp-hal
/// leaves `mcu_sel=1` and the pad works. Two earlier guesses were wrong -- 0,
/// inherited from the original driver, and 2, taken from `PIN_FUNC_GPIO` in
/// esp-hal's psram code, which is a different constant in a different context.
/// `MCU_SEL` numbers the IO_MUX functions from one ("0: Select Function 1;
/// 1: Select Function 2"), which is what made 0 look plausible.
const IO_MUX_MCU_SEL_GPIO: u32 = 1;

fn io_mux_configure(pin: u8, is_output: bool) {
    let reg = IO_MUX_PIN0 + (pin as usize) * 4;
    unsafe {
        let mut v = reg_read(reg);
        v &= !IO_MUX_MCU_SEL_MASK;
        v |= IO_MUX_MCU_SEL_GPIO << 12;
        // Match esp-hal's `init_output` for the fields it also sets: 20 mA drive
        // and the pad routed to IO_MUX rather than to the RTC domain. Both read
        // back correct on a working pin, but relying on reset defaults is not the
        // same as setting them.
        v &= !(0x3 << 10);
        v |= 2 << 10; // FUN_DRV: 2 = ~20 mA
        v &= !(1 << 1); // SLP_SEL: 0 = IO_MUX, not pad hold
        // Input path left on even for an output so `read` reports what the pad is
        // actually driving rather than a constant 0.
        let _ = is_output;
        v |= IO_MUX_FUN_IE;
        reg_write(reg, v);
    }
}

/// The GPIO matrix output signal that means "this pad, driven by the peripheral-less
/// GPIO output". Its value is 256, not 128.
///
/// Measured rather than reasoned: a pin driven by esp-hal's `Output` reads
/// `out_sel=256` in `GPIO_FUNC0_OUT_SEL_CFG`, and the same pin driven by this
/// driver read `out_sel=128`, which selects a different peripheral signal and
/// leaves the pad showing whatever that signal last was. The field is nine bits
/// wide (0x1FF), so 256 is a legal value and 128 is a different signal entirely.
const SIG_GPIO_OUT_IDX: u32 = 256;

const MAX_GPIO: u8 = 48;

static OUTPUT_MASK_LO: AtomicU32 = AtomicU32::new(0);
static OUTPUT_MASK_HI: AtomicU32 = AtomicU32::new(0);

#[inline(always)]
unsafe fn reg_read(addr: usize) -> u32 {
    core::ptr::read_volatile(addr as *const u32)
}

#[inline(always)]
unsafe fn reg_write(addr: usize, val: u32) {
    core::ptr::write_volatile(addr as *mut u32, val)
}

fn check_pin(pin: u8) -> KResult<()> {
    if pin > MAX_GPIO {
        Err(KError::InvalidArgument)
    } else {
        Ok(())
    }
}

fn is_output(pin: u8) -> bool {
    if pin < 32 {
        OUTPUT_MASK_LO.load(Ordering::Relaxed) & (1u32 << pin) != 0
    } else {
        OUTPUT_MASK_HI.load(Ordering::Relaxed) & (1u32 << (pin - 32)) != 0
    }
}

fn mark_output(pin: u8, is_out: bool) {
    if pin < 32 {
        let bit = 1u32 << pin;
        if is_out {
            OUTPUT_MASK_LO.fetch_or(bit, Ordering::Relaxed);
        } else {
            OUTPUT_MASK_LO.fetch_and(!bit, Ordering::Relaxed);
        }
    } else {
        let bit = 1u32 << (pin - 32);
        if is_out {
            OUTPUT_MASK_HI.fetch_or(bit, Ordering::Relaxed);
        } else {
            OUTPUT_MASK_HI.fetch_and(!bit, Ordering::Relaxed);
        }
    }
}

fn set_enable(pin: u8, enable: bool) {
    if pin < 32 {
        let reg = if enable {
            GPIO_ENABLE_W1TS
        } else {
            GPIO_ENABLE_W1TC
        };
        unsafe { reg_write(reg, 1u32 << pin) };
    } else {
        let reg = if enable {
            GPIO_ENABLE1_W1TS
        } else {
            GPIO_ENABLE1_W1TC
        };
        unsafe { reg_write(reg, 1u32 << (pin - 32)) };
    }
}

fn set_level(pin: u8, high: bool) {
    if pin < 32 {
        let reg = if high { GPIO_OUT_W1TS } else { GPIO_OUT_W1TC };
        unsafe { reg_write(reg, 1u32 << pin) };
    } else {
        let reg = if high { GPIO_OUT1_W1TS } else { GPIO_OUT1_W1TC };
        unsafe { reg_write(reg, 1u32 << (pin - 32)) };
    }
}

fn read_output_latch(pin: u8) -> bool {
    if pin < 32 {
        (unsafe { reg_read(GPIO_OUT_REG) } & (1u32 << pin)) != 0
    } else {
        (unsafe { reg_read(GPIO_OUT1_REG) } & (1u32 << (pin - 32))) != 0
    }
}

/// The most pins a single selector may name: GPIO 0 through 48.
const MAX_PIN_SELECT: usize = 49;

/// Parses a pin selector into the pins it names.
///
/// Accepted forms are one pin (`7`), an inclusive range (`7-10`), and a
/// comma-separated list mixing both (`7,9-10`). A selector exists because the
/// relay case needs one command to cover four pins: four separate invocations
/// are four process spawns, which put the contacts tens of milliseconds apart
/// instead of moving them together (core-log entry 12 measured one `gpio`
/// invocation at 14 ms on this board).
fn parse_pin_selector(sel: &str, pins: &mut [u8; MAX_PIN_SELECT]) -> KResult<usize> {
    let mut n = 0usize;
    for part in sel.split(',') {
        if part.is_empty() {
            return Err(KError::InvalidArgument);
        }
        if let Some((lo_s, hi_s)) = part.split_once('-') {
            let lo = lo_s.parse::<u8>().map_err(|_| KError::InvalidArgument)?;
            let hi = hi_s.parse::<u8>().map_err(|_| KError::InvalidArgument)?;
            if lo > hi {
                return Err(KError::InvalidArgument);
            }
            let mut p = lo;
            loop {
                // check_pin runs before the increment, so a range that runs past
                // GPIO 48 is refused rather than walked into an overflow.
                check_pin(p)?;
                if n >= MAX_PIN_SELECT {
                    return Err(KError::InvalidArgument);
                }
                pins[n] = p;
                n += 1;
                if p == hi {
                    break;
                }
                p += 1;
            }
        } else {
            let p = part.parse::<u8>().map_err(|_| KError::InvalidArgument)?;
            check_pin(p)?;
            if n >= MAX_PIN_SELECT {
                return Err(KError::InvalidArgument);
            }
            pins[n] = p;
            n += 1;
        }
    }
    if n == 0 {
        return Err(KError::InvalidArgument);
    }
    Ok(n)
}

/// Parses one level per named pin.
///
/// A single pin takes a level word (`0`, `1`, `low`, `high`, `false`, `true`).
/// More than one pin takes a run of `0` and `1` characters, one per pin in the
/// order the selector named them, so `write 7-10 1001` drives 7 and 10 high
/// while 8 and 9 go low. That mixed form is the one the two-wire relay sequence
/// needs, because its middle step is neither all-on nor all-off.
fn parse_levels(v: &str, count: usize, out: &mut [bool; MAX_PIN_SELECT]) -> KResult<()> {
    if count == 1 {
        out[0] = match v {
            "1" | "high" | "true" => true,
            "0" | "low" | "false" => false,
            _ => return Err(KError::InvalidArgument),
        };
        return Ok(());
    }
    let bytes = v.as_bytes();
    if bytes.len() != count {
        return Err(KError::InvalidArgument);
    }
    for (i, c) in bytes.iter().enumerate() {
        out[i] = match c {
            b'1' => true,
            b'0' => false,
            _ => return Err(KError::InvalidArgument),
        };
    }
    Ok(())
}

/// Drives several pins in one operation.
///
/// `W1TS` and `W1TC` are write-1-to-set and write-1-to-clear masks, so each
/// register write touches only the bits it names. That is why this is safe here
/// and a read-modify-write of `GPIO_OUT_REG` would not be: the SD select on
/// GPIO 21 and the panel's control pins share the same register and are written
/// concurrently by their own drivers. Setting and clearing are two adjacent
/// writes rather than one, so pins that must move together move within a few
/// instructions instead of across separate process invocations.
fn apply_levels(pins: &[u8], levels: &[bool]) -> KResult<()> {
    let mut set_lo = 0u32;
    let mut clr_lo = 0u32;
    let mut set_hi = 0u32;
    let mut clr_hi = 0u32;
    for (i, &pin) in pins.iter().enumerate() {
        check_pin(pin)?;
        if !is_output(pin) {
            return Err(KError::PermissionDenied);
        }
        if pin < 32 {
            if levels[i] {
                set_lo |= 1u32 << pin;
            } else {
                clr_lo |= 1u32 << pin;
            }
        } else if levels[i] {
            set_hi |= 1u32 << (pin - 32);
        } else {
            clr_hi |= 1u32 << (pin - 32);
        }
    }
    unsafe {
        if set_lo != 0 {
            reg_write(GPIO_OUT_W1TS, set_lo);
        }
        if clr_lo != 0 {
            reg_write(GPIO_OUT_W1TC, clr_lo);
        }
        if set_hi != 0 {
            reg_write(GPIO_OUT1_W1TS, set_hi);
        }
        if clr_hi != 0 {
            reg_write(GPIO_OUT1_W1TC, clr_hi);
        }
    }
    Ok(())
}

/// Prints every register that decides whether a pad drives, so two pins can be
/// compared field by field instead of inferred from their voltage.
pub fn dump(pin: u8) -> KResult<()> {
    check_pin(pin)?;
    let io_mux = IO_MUX_PIN0 + (pin as usize) * 4;
    let sel = GPIO_FUNC_OUT_SEL_BASE + (pin as usize) * 4;
    let m = unsafe { reg_read(io_mux) };
    let s = unsafe { reg_read(sel) };
    let (out, en) = if pin < 32 {
        (
            unsafe { reg_read(GPIO_OUT_REG) } & (1u32 << pin) != 0,
            unsafe { reg_read(GPIO_BASE + 0x0020) } & (1u32 << pin) != 0,
        )
    } else {
        (
            unsafe { reg_read(GPIO_OUT1_REG) } & (1u32 << (pin - 32)) != 0,
            unsafe { reg_read(GPIO_BASE + 0x002C) } & (1u32 << (pin - 32)) != 0,
        )
    };
    crate::println!(
        "[gpio] pin {} iomux={:#010x} mcu_sel={} fun_ie={} fun_wpu={} fun_wpd={} fun_drv={} slp_sel={} sel={:#x} out_sel={} oe={} out={}",
        pin,
        m,
        (m >> 12) & 7,
        (m >> 9) & 1,
        (m >> 8) & 1,
        (m >> 7) & 1,
        (m >> 10) & 3,
        (m >> 1) & 1,
        s,
        s & 0x1FF,
        en as u8,
        out as u8,
    );
    Ok(())
}

pub fn configure(pin: u8, mode: PinMode) -> KResult<()> {
    check_pin(pin)?;
    match mode {
        PinMode::Output => {
            unsafe {
                reg_write(
                    GPIO_FUNC_OUT_SEL_BASE + (pin as usize) * 4,
                    SIG_GPIO_OUT_IDX,
                )
            };

            set_enable(pin, true);
            mark_output(pin, true);
            io_mux_configure(pin, true);
        }
        PinMode::Input => {
            set_enable(pin, false);
            mark_output(pin, false);
            io_mux_configure(pin, false);
        }
    }
    Ok(())
}

pub fn write(pin: u8, high: bool) -> KResult<()> {
    check_pin(pin)?;
    if !is_output(pin) {
        return Err(KError::PermissionDenied);
    }
    set_level(pin, high);
    Ok(())
}

pub fn read(pin: u8) -> KResult<bool> {
    check_pin(pin)?;
    let level = if pin < 32 {
        (unsafe { reg_read(GPIO_IN_REG) } & (1u32 << pin)) != 0
    } else {
        (unsafe { reg_read(GPIO_IN1_REG) } & (1u32 << (pin - 32))) != 0
    };
    Ok(level)
}

pub fn toggle(pin: u8) -> KResult<()> {
    check_pin(pin)?;
    if !is_output(pin) {
        return Err(KError::PermissionDenied);
    }
    let current = read_output_latch(pin);
    set_level(pin, !current);
    Ok(())
}

pub const GPIO_IOC_CONFIGURE: u32 = 0x4701;
pub const GPIO_IOC_WRITE: u32 = 0x4702;
pub const GPIO_IOC_READ: u32 = 0x4703;
pub const GPIO_IOC_TOGGLE: u32 = 0x4704;

pub struct GpioDevice;

impl crate::vfs::devfs::Device for GpioDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let lo = OUTPUT_MASK_LO.load(Ordering::Relaxed);
        let hi = OUTPUT_MASK_HI.load(Ordering::Relaxed);
        let s = alloc::format!("gpio: out_lo={:#010x} out_hi={:#010x}\n", lo, hi);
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
        // Anything not understood is refused rather than reported as accepted.
        // A caller cannot tell a silently ignored command from an applied one,
        // and this handler used to answer every malformed request with success:
        // `gpio mode xx out` printed "pin xx configured as out" and changed
        // nothing, so a pin left in input mode looked configured and the next
        // `gpio write` was refused for a reason nothing had reported.
        let cmd_str = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?;
        let mut parts = cmd_str.trim().split_whitespace();
        let verb = parts.next().ok_or(KError::InvalidArgument)?;
        let sel = parts.next().ok_or(KError::InvalidArgument)?;

        let mut pins = [0u8; MAX_PIN_SELECT];
        let n = parse_pin_selector(sel, &mut pins)?;

        match verb {
            "mode" => {
                // Only the two documented directions are accepted. Treating any
                // other word as input made a typo look like a successful write.
                let is_out = match parts.next().ok_or(KError::InvalidArgument)? {
                    "out" | "output" => true,
                    "in" | "input" => false,
                    _ => return Err(KError::InvalidArgument),
                };
                // Configuration is not time-critical, so each pin is programmed
                // in turn; the pins only have to move together when written.
                for &pin in &pins[..n] {
                    configure(
                        pin,
                        if is_out {
                            PinMode::Output
                        } else {
                            PinMode::Input
                        },
                    )?;
                }
            }
            "write" => {
                let mut levels = [false; MAX_PIN_SELECT];
                parse_levels(parts.next().ok_or(KError::InvalidArgument)?, n, &mut levels)?;
                apply_levels(&pins[..n], &levels[..n])?;
            }
            "toggle" => {
                // The latch is read once and the whole flip is then issued as
                // one masked write, so a multi-pin toggle moves together rather
                // than one contact per invocation.
                let mut levels = [false; MAX_PIN_SELECT];
                for (i, &pin) in pins[..n].iter().enumerate() {
                    check_pin(pin)?;
                    if !is_output(pin) {
                        return Err(KError::PermissionDenied);
                    }
                    levels[i] = !read_output_latch(pin);
                }
                apply_levels(&pins[..n], &levels[..n])?;
            }
            "dump" => {
                if n != 1 {
                    return Err(KError::InvalidArgument);
                }
                dump(pins[0])?;
            }
            _ => return Err(KError::InvalidArgument),
        }
        Ok(buf.len())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        let pin = (arg & 0xFF) as u8;
        match cmd {
            GPIO_IOC_CONFIGURE => {
                let mode = if ((arg >> 8) & 1) != 0 {
                    PinMode::Output
                } else {
                    PinMode::Input
                };
                configure(pin, mode)?;
                Ok(0)
            }
            GPIO_IOC_WRITE => {
                let high = ((arg >> 8) & 1) != 0;
                write(pin, high)?;
                Ok(0)
            }
            GPIO_IOC_READ => {
                let val = read(pin)?;
                Ok(if val { 1 } else { 0 })
            }
            GPIO_IOC_TOGGLE => {
                toggle(pin)?;
                Ok(0)
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(GpioDevice)
}
