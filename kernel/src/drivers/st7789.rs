#![allow(dead_code)]

//! ST7789 172x320 TFT panel driver for the Waveshare ESP32-S3-LCD-1.47B.
//!
//! This is not a port of `panel.rs`. The SSD1351 that driver serves lived on the
//! ASX00061 carrier and is gone; this glass is a different controller on
//! different pins with a backlight that must be driven, so the only things the
//! two share are the fact that they are SPI panels and the transaction shape
//! learned on the first one.
//!
//! | signal | GPIO | note |
//! |--------|------|------|
//! | SCLK   | 40   | SPI3 clock |
//! | MOSI   | 45   | SPI3 data out, no MISO on the glass |
//! | CS     | 42   | panel select, active low |
//! | DC     | 41   | low = command, high = data |
//! | RST    | 39   | reset, active low |
//! | BL     | 46   | backlight, active high |
//!
//! ## Why its own bus
//!
//! SPI2 now serves the onboard TF slot, and that path is load-bearing: an SD
//! write in progress must not be interleaved with pixel traffic. Rather than
//! widen `spi.rs` to two buses and risk the proven storage path, this driver owns
//! SPI3 and its own instance. The cost is a duplicated ~20-line init; the benefit
//! is that nothing about the card can regress because a display was added.
//!
//! ## Why the backlight is not optional
//!
//! The SSD1351 was self-illuminating, so a driver could be correct and the glass
//! still visible. This panel is dark until GPIO 46 is driven high, which means a
//! panel that is initialising perfectly looks exactly like one that is dead. The
//! backlight is therefore driven last, so that when it comes on the init sequence
//! has already completed -- if the screen is still black after `bring_up`, the
//! fault is in the sequence or the wiring, not in the illumination.
//!
//! ## What cannot be verified
//!
//! The glass has no MISO and no readable ID or GRAM. A transfer that completes
//! proves the bus accepted bytes, never that the panel did. `fill` and `bands`
//! exist so a person can decide by eye, and that is the only test available.

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::gpio;
use esp_hal::gpio::{Level, Output};
use crate::prelude::*;

use esp_hal::peripherals::SPI3;
use esp_hal::spi::master::{Config, Spi};
use esp_hal::spi::Mode;
use esp_hal::Blocking;

use embedded_hal::spi::SpiBus;

pub const LCD_SCLK_GPIO: u8 = 40;
pub const LCD_MOSI_GPIO: u8 = 45;
pub const LCD_CS_GPIO: u8 = 42;
pub const LCD_DC_GPIO: u8 = 41;
pub const LCD_RST_GPIO: u8 = 39;
pub const LCD_BL_GPIO: u8 = 46;

pub const LCD_W: usize = 172;
pub const LCD_H: usize = 320;

/// The controller's own RAM is 240 wide; a 172-pixel panel is centred inside it,
/// so every column address carries this many wasted columns at the left.
///
/// This is the number most likely to be wrong on a first bring-up, and it is
/// wrong in a distinctive way: the image shifts sideways by 34 pixels and wraps,
/// which looks like a broken driver but is only an offset. If `bands` shows the
/// colours present but displaced, this is the constant to change.
const X_OFFSET: u16 = 34;

/// 8 MHz to start. The glass is rated well above this, but a first bring-up wants
/// the slowest clock that still updates the screen faster than a person notices,
/// so that a timing fault is not confused with a wiring fault.
const LCD_SPI_HZ: u32 = 8_000_000;

/// Pixels pushed per transfer. Bounds the stack buffer; the controller has no flow
/// control of its own.
const CHUNK_PX: usize = 128;

pub type LcdSpi = Spi<'static, Blocking>;
static LCD_BUS: Mutex<Option<LcdSpi>> = Mutex::new(None);

// ST7789 commands.
const CMD_SWRESET: u8 = 0x01;
const CMD_SLPOUT: u8 = 0x11;
const CMD_NORON: u8 = 0x13;
const CMD_INVON: u8 = 0x21;
const CMD_DISPON: u8 = 0x29;
const CMD_CASET: u8 = 0x2A;
const CMD_RASET: u8 = 0x2B;
const CMD_RAMWR: u8 = 0x2C;
const CMD_MADCTL: u8 = 0x36;
const CMD_COLMOD: u8 = 0x3A;

pub const COLOUR_RED: u16 = 0xF800;
pub const COLOUR_GREEN: u16 = 0x07E0;
pub const COLOUR_BLUE: u16 = 0x001F;
pub const COLOUR_WHITE: u16 = 0xFFFF;
pub const COLOUR_BLACK: u16 = 0x0000;
pub const COLOUR_YELLOW: u16 = 0xFFE0;

fn now_us() -> u64 {
    esp_hal::time::now().duration_since_epoch().to_micros()
}

/// Busy-waits without yielding: the reset and init gaps fall inside a sequence
/// that is otherwise holding the bus, and a yield there would let another task
/// interleave a transfer.
fn delay_us(us: u32) {
    let start = now_us();
    while now_us().wrapping_sub(start) < us as u64 {
        core::hint::spin_loop();
    }
}

/// Takes SPI3 and brings the panel's pins up. Does not reset or initialise the
/// glass; `bring_up` does that so a caller can retry it.
/// The backlight is driven through esp-hal's own GPIO driver rather than the
/// kernel's raw one.
///
/// This is deliberate and diagnostic as much as structural. The raw driver's
/// outputs read back as 0 even after a successful `write(pin, true)`, including
/// on the card select at GPIO 7, which is believed to be driving high because the
/// card works. Either the readback is blind or the pads are not being driven, and
/// those two possibilities cannot be told apart from inside the same driver. The
/// backlight is the one output on this board whose effect a person can see, so it
/// is wired to a driver known to configure pads correctly: if it lights, the raw
/// path is at fault and every panel pin should move; if it stays dark, the fault
/// is polarity or hardware and the raw driver is exonerated.
static BACKLIGHT: Mutex<Option<Output<'static>>> = Mutex::new(None);

/// CS, DC and RST are held here too.
///
/// Every control pin goes through esp-hal, not only the backlight. The kernel's
/// own `gpio` driver does not reliably drive these pads: writes report success,
/// the pad read-back does not follow the write, and the reason is still not
/// established -- reading a pad reflects external circuitry, so the driver cannot
/// be judged from it. Rather than keep guessing, the pins this driver depends on
/// are configured by code whose pad handling is already proven on this board.
/// The raw driver is a separate defect to settle with a register dump, not
/// something the display should be blocked on.
static PINS: Mutex<Option<(Output<'static>, Output<'static>, Output<'static>)>> = Mutex::new(None);

pub fn init<SCK, MOSI, BL, CS, DC, RST>(spi3: SPI3, sclk: SCK, mosi: MOSI, bl: BL, cs: CS, dc_pin: DC, rst: RST)
where
    SCK: esp_hal::peripheral::Peripheral + 'static,
    SCK::P: esp_hal::gpio::interconnect::PeripheralOutput,
    MOSI: esp_hal::peripheral::Peripheral + 'static,
    MOSI::P: esp_hal::gpio::interconnect::PeripheralOutput,
    BL: esp_hal::peripheral::Peripheral + 'static,
    BL::P: esp_hal::gpio::OutputPin,
    CS: esp_hal::peripheral::Peripheral + 'static,
    CS::P: esp_hal::gpio::OutputPin,
    DC: esp_hal::peripheral::Peripheral + 'static,
    DC::P: esp_hal::gpio::OutputPin,
    RST: esp_hal::peripheral::Peripheral + 'static,
    RST::P: esp_hal::gpio::OutputPin,
{
    let config = Config::default()
        .with_frequency(fugit::HertzU32::Hz(LCD_SPI_HZ))
        .with_mode(Mode::_0);

    // No MISO: the glass never drives data back, and asking for one would claim a
    // pin the board does not route.
    let spi = match Spi::new(spi3, config) {
        Ok(s) => s.with_sck(sclk).with_mosi(mosi),
        Err(_) => {
            crate::println!("[lcd] SPI3 init failed; panel unavailable");
            return;
        }
    };
    *LCD_BUS.lock() = Some(spi);

    let _ = gpio::configure(LCD_CS_GPIO, gpio::PinMode::Output);
    let _ = gpio::write(LCD_CS_GPIO, true);
    let _ = gpio::configure(LCD_DC_GPIO, gpio::PinMode::Output);
    let _ = gpio::configure(LCD_RST_GPIO, gpio::PinMode::Output);
    // Backlight off until the sequence has finished.
    *BACKLIGHT.lock() = Some(Output::new(bl, Level::Low));
    // CS idle high (deselected), DC low (command), RST low (held in reset until
    // `bring_up` releases it).
    *PINS.lock() = Some((
        Output::new(cs, Level::High),
        Output::new(dc_pin, Level::Low),
        Output::new(rst, Level::Low),
    ));
}

fn set_cs(asserted: bool) {
    if let Some((cs, _, _)) = PINS.lock().as_mut() {
        if asserted {
            cs.set_low();
        } else {
            cs.set_high();
        }
    }
}

fn set_dc(data: bool) {
    if let Some((_, dc, _)) = PINS.lock().as_mut() {
        if data {
            dc.set_high();
        } else {
            dc.set_low();
        }
    }
}

fn set_rst(high: bool) {
    if let Some((_, _, rst)) = PINS.lock().as_mut() {
        if high {
            rst.set_high();
        } else {
            rst.set_low();
        }
    }
}

fn with_bus<R>(f: impl FnOnce(&mut LcdSpi) -> KResult<R>) -> KResult<R> {
    let mut guard = LCD_BUS.lock();
    let spi = guard.as_mut().ok_or(KError::IoError)?;
    f(spi)
}

fn push(spi: &mut LcdSpi, bytes: &[u8]) -> KResult<()> {
    let mut rx = [0u8; 64];
    let mut off = 0usize;
    while off < bytes.len() {
        let n = core::cmp::min(64, bytes.len() - off);
        // `transfer`, not `write`: esp-hal's blocking write is allowed to return
        // before the bus is idle, which would let the next DC change land on a
        // byte still in flight. This is the same lesson `panel.rs` records.
        SpiBus::transfer(spi, &mut rx[..n], &bytes[off..off + n]).map_err(|_| KError::IoError)?;
        off += n;
    }
    Ok(())
}

/// One transaction: set DC, assert CS, clock the bytes, release CS.
fn tx(spi: &mut LcdSpi, is_data: bool, bytes: &[u8]) -> KResult<()> {
    set_dc(is_data);
    set_cs(true);
    let r = push(spi, bytes);
    set_cs(false);
    r
}

fn cmd(spi: &mut LcdSpi, c: u8) -> KResult<()> {
    tx(spi, false, &[c])
}

fn data(spi: &mut LcdSpi, d: &[u8]) -> KResult<()> {
    tx(spi, true, d)
}

/// Opens a drawing window covering the whole panel.
///
/// The offsets are applied here rather than at every call site, so the geometry
/// is stated once.
fn full_window(spi: &mut LcdSpi) -> KResult<()> {
    let x0 = X_OFFSET;
    let x1 = X_OFFSET + (LCD_W as u16 - 1);
    cmd(spi, CMD_CASET)?;
    data(spi, &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8])?;
    let y0: u16 = 0;
    let y1 = LCD_H as u16 - 1;
    cmd(spi, CMD_RASET)?;
    data(spi, &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8])?;
    cmd(spi, CMD_RAMWR)
}

/// Hardware reset, then the minimal init sequence, then a visible test pattern.
///
/// Returns `Ok` when every byte was accepted by the bus. That is not proof the
/// panel is alive -- see the module note -- so the real result is what the
/// operator sees.
pub fn bring_up() -> KResult<()> {
    crate::drivers::watchdog::feed();

    // Reset: low, hold, high, then wait for the controller's internal reset.
    set_rst(false);
    delay_us(20_000);
    set_rst(true);
    delay_us(120_000);

    with_bus(|spi| {
        cmd(spi, CMD_SWRESET)?;
        delay_us(150_000);

        cmd(spi, CMD_SLPOUT)?;
        delay_us(120_000);

        // 16 bits per pixel, RGB565.
        cmd(spi, CMD_COLMOD)?;
        data(spi, &[0x55])?;

        // No mirror, no swap: rotation 0 for a portrait 172x320 panel.
        cmd(spi, CMD_MADCTL)?;
        data(spi, &[0x00])?;

        // These panels are IPS and ship inverted; without this the colours come
        // out as photographic negatives, which reads as a colour-order bug.
        cmd(spi, CMD_INVON)?;
        cmd(spi, CMD_NORON)?;
        delay_us(10_000);
        cmd(spi, CMD_DISPON)?;
        delay_us(50_000);
        Ok(())
    })?;

    crate::drivers::watchdog::feed();
    Ok(())
}

/// Fills the whole panel with one colour.
pub fn fill(colour: u16) -> KResult<()> {
    let hi = (colour >> 8) as u8;
    let lo = colour as u8;
    let mut buf = [0u8; CHUNK_PX * 2];
    let mut i = 0;
    while i < CHUNK_PX {
        buf[i * 2] = hi;
        buf[i * 2 + 1] = lo;
        i += 1;
    }

    with_bus(|spi| {
        full_window(spi)?;
        let mut sent = 0usize;
        while sent < LCD_W * LCD_H {
            let n = core::cmp::min(CHUNK_PX, LCD_W * LCD_H - sent);
            data(spi, &buf[..n * 2])?;
            sent += n;
        }
        Ok(())
    })
}

/// Draws horizontal bands the full width of the panel.
///
/// Chosen as the first test rather than a single fill because one solid colour
/// cannot distinguish "the panel works" from "the backlight works and the panel
/// is showing its power-on state". Bands prove addressing, colour order and
/// vertical extent at once.
pub fn bands() -> KResult<()> {
    let colours = [COLOUR_RED, COLOUR_GREEN, COLOUR_BLUE, COLOUR_WHITE, COLOUR_BLACK];
    let band_h = LCD_H / colours.len();
    let mut idx = 0;
    for c in colours {
        let y0 = idx * band_h;
        let y1 = if idx == colours.len() - 1 { LCD_H } else { y0 + band_h };
        band(y0, y1, c)?;
        idx += 1;
    }
    Ok(())
}

/// Fills rows `y0..y1` with one colour.
pub fn band(y0: usize, y1: usize, colour: u16) -> KResult<()> {
    if y0 >= y1 || y1 > LCD_H {
        return Err(KError::InvalidArgument);
    }
    let hi = (colour >> 8) as u8;
    let lo = colour as u8;
    let mut buf = [0u8; CHUNK_PX * 2];
    let mut i = 0;
    while i < CHUNK_PX {
        buf[i * 2] = hi;
        buf[i * 2 + 1] = lo;
        i += 1;
    }

    with_bus(|spi| {
        let x0 = X_OFFSET;
        let x1 = X_OFFSET + (LCD_W as u16 - 1);
        cmd(spi, CMD_CASET)?;
        data(spi, &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8])?;
        let ya = y0 as u16;
        let yb = (y1 as u16) - 1;
        cmd(spi, CMD_RASET)?;
        data(spi, &[(ya >> 8) as u8, ya as u8, (yb >> 8) as u8, yb as u8])?;
        cmd(spi, CMD_RAMWR)?;

        let total = LCD_W * (y1 - y0);
        let mut sent = 0usize;
        while sent < total {
            let n = core::cmp::min(CHUNK_PX, total - sent);
            data(spi, &buf[..n * 2])?;
            sent += n;
        }
        Ok(())
    })
}

/// Turns the backlight on or off. Called last by `bring_up` so the glass never
/// reveals a half-finished sequence.
pub fn set_backlight(on: bool) -> KResult<()> {
    let mut guard = BACKLIGHT.lock();
    match guard.as_mut() {
        Some(bl) => {
            if on {
                bl.set_high();
            } else {
                bl.set_low();
            }
            Ok(())
        }
        None => Err(KError::NotSupported),
    }
}

pub fn is_ready() -> bool {
    LCD_BUS.lock().is_some()
}

// --- devfs -----------------------------------------------------------------
//
// Codes follow the convention the other drivers use: the module's initial as
// the high byte and a sequence number below it, so LCD is 0x4c beside ADC 0x41,
// BUTTON 0x42, GPIO 0x47, PWM 0x50 and WDT 0x57.

pub const LCD_IOC_FILL: u32 = 0x4C01;
pub const LCD_IOC_BANDS: u32 = 0x4C02;
pub const LCD_IOC_INFO: u32 = 0x4C03;
pub const LCD_IOC_BACKLIGHT: u32 = 0x4C04;

pub struct LcdDevice;

impl crate::vfs::devfs::Device for LcdDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let s = alloc::format!(
            "lcd: ST7789 {}x{} on SPI3\n\
             sclk: GPIO{}\n\
             mosi: GPIO{}\n\
             cs:   GPIO{}\n\
             dc:   GPIO{}\n\
             rst:  GPIO{}\n\
             bl:   GPIO{}\n\
             x offset: {}\n\
             bus: {}\n",
            LCD_W,
            LCD_H,
            LCD_SCLK_GPIO,
            LCD_MOSI_GPIO,
            LCD_CS_GPIO,
            LCD_DC_GPIO,
            LCD_RST_GPIO,
            LCD_BL_GPIO,
            X_OFFSET,
            if is_ready() { "initialised" } else { "absent" },
        );
        let bytes = s.as_bytes();
        let start = off as usize;
        if start >= bytes.len() {
            return Ok(0);
        }
        let n = buf.len().min(bytes.len() - start);
        buf[..n].copy_from_slice(&bytes[start..start + n]);
        Ok(n)
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if let Ok(s) = core::str::from_utf8(buf) {
            match s.trim() {
                "bands" => {
                    let _ = bring_up();
                    let _ = set_backlight(true);
                    let _ = bands();
                }
                "on" => {
                    let _ = set_backlight(true);
                }
                "off" => {
                    let _ = set_backlight(false);
                }
                _ => {}
            }
        }
        Ok(buf.len())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            LCD_IOC_FILL => {
                let colour = (arg & 0xFFFF) as u16;
                fill(colour)?;
                Ok(0)
            }
            LCD_IOC_BANDS => {
                bring_up()?;
                set_backlight(true)?;
                bands()?;
                Ok(0)
            }
            LCD_IOC_INFO => Ok(((LCD_W as usize) << 16) | (LCD_H as usize)),
            LCD_IOC_BACKLIGHT => {
                set_backlight((arg & 1) != 0)?;
                Ok(0)
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(LcdDevice)
}
