#![allow(dead_code)]

//! SSD1351 128x128 RGB OLED panel driver.
//!
//! The module is the Waveshare 1.5 inch RGB OLED: SSD1351, 128 by 128, 65K
//! colour, 4-wire SPI as shipped (BS0 grounded), self-illuminating, no backlight,
//! no MISO.
//!
//! | module | Nano ESP32 | GPIO | note |
//! |--------|------------|------|------|
//! | VCC    | 3V3        |      | must match the 3.3 V logic level |
//! | GND    | GND        |      | |
//! | DIN    | D11        | 38   | MOSI, shared with the microSD |
//! | SCL    | D13        | 48   | SCLK, shared with the microSD |
//! | CS     | D9         | 18   | panel select, active low |
//! | DC     | D8         | 17   | low = command, high = data |
//! | RST    | D7         | 10   | reset, active low |
//!
//! ## Why this file uses `spi::xfer` and nothing else
//!
//! Every SPI call that works on this board -- the whole of `sd.rs` -- goes through
//! `spi::xfer`, which is `SpiBus::transfer`. An earlier version of this driver
//! switched to `SpiBus::write` on the reasoning that the panel has no MISO and so
//! had no use for a receive buffer. That was the mistake that kept the panel dark
//! through several attempts: esp-hal's blocking `write_bytes` is documented as
//! allowed to return before the bus is idle, because it only flushes between
//! chunks and not after the last one. The next call in this driver then flips DC
//! while the previous byte is still going out, so the panel sees a command bit
//! attached to data or the reverse and silently discards it.
//!
//! `SpiBus::transfer` flushes before it reads the FIFO, so it returns with the
//! wire idle. That is the behaviour a 4-wire SPI panel needs, and it is the
//! behaviour every other device on this bus already relies on.
//!
//! ## What the wiring forces
//!
//! The panel cannot be probed: no MISO, no readable ID, no readable GRAM. A
//! transfer that completes without error proves only that the bus accepted bytes,
//! never that the panel did. `fill` and `test_pattern` exist so an operator can
//! decide by eye, and that is the only test there is.
//!
//! Clock and data are shared with the microSD, so every exchange holds the SPI
//! bus and the panel select for its whole duration, and the select is released
//! afterwards. The panel never drives MISO and both devices stay deselected unless
//! asserted.
//!
//! ## Provenance
//!
//! Register values and their order are TinyNode's
//! `ports/nanoesp32/main/ssd1351.c`, which drives this glass on this carrier. Two
//! details that were wrong in earlier attempts here: `SETCOLUMN` and `SETROW` take
//! two bytes each (start, end), not four; and `STARTLINE` is `0x00`, not `0x80`.

use crate::drivers::{gpio, spi};
use crate::prelude::*;

pub const PANEL_SCLK_GPIO: u8 = 48;

pub const PANEL_MOSI_GPIO: u8 = 38;

pub const PANEL_CS_GPIO: u8 = 18;

pub const PANEL_DC_GPIO: u8 = 17;

pub const PANEL_RST_GPIO: u8 = 10;

pub const PANEL_W: usize = 128;

pub const PANEL_H: usize = 128;

const BPP: usize = 2;

/// Pixels pushed per transfer. Bounds the stack buffer; the controller has no flow
/// control of its own.
const CHUNK_PX: usize = 256;

// --- SSD1351 commands ------------------------------------------------------

const CMD_SETCOL: u8 = 0x15;
const CMD_SETROW: u8 = 0x75;
const CMD_WRITERAM: u8 = 0x5C;
const CMD_SETREMAP: u8 = 0xA0;
const CMD_STARTLINE: u8 = 0xA1;
const CMD_DISPLAYOFFSET: u8 = 0xA2;
const CMD_NORMALDISPLAY: u8 = 0xA6;
const CMD_FUNCTIONSELECT: u8 = 0xAB;
const CMD_DISPLAYOFF: u8 = 0xAE;
const CMD_DISPLAYON: u8 = 0xAF;
const CMD_PRECHARGE: u8 = 0xB1;
const CMD_CLOCKDIV: u8 = 0xB3;
const CMD_SETVSL: u8 = 0xB4;
const CMD_SETGPIO: u8 = 0xB5;
const CMD_PRECHARGE2: u8 = 0xB6;
const CMD_VCOMH: u8 = 0xBE;
const CMD_CONTRASTABC: u8 = 0xC1;
const CMD_CONTRASTMASTER: u8 = 0xC7;
const CMD_MUXRATIO: u8 = 0xCA;
const CMD_COMMANDLOCK: u8 = 0xFD;

/// 65K colour, BGR, scan bottom-up: rotation 0 for a 128x128 panel.
const REMAP_128X128: u8 = 0x74;

pub const COLOUR_RED: u16 = 0xF800;
pub const COLOUR_GREEN: u16 = 0x07E0;
pub const COLOUR_BLUE: u16 = 0x001F;
pub const COLOUR_WHITE: u16 = 0xFFFF;
pub const COLOUR_BLACK: u16 = 0x0000;
pub const COLOUR_YELLOW: u16 = 0xFFE0;
pub const COLOUR_CYAN: u16 = 0x07FF;
pub const COLOUR_MAGENTA: u16 = 0xF81F;

fn now_us() -> u64 {
    esp_hal::time::now().duration_since_epoch().to_micros()
}

/// Busy-waits for `us` microseconds.
///
/// A spin rather than a scheduler sleep because these gaps fall inside an exchange
/// that is holding the bus, and yielding there would let another task slip a
/// transfer into the middle of it.
fn delay_us(us: u32) {
    let start = now_us();
    while now_us().wrapping_sub(start) < us as u64 {
        core::hint::spin_loop();
    }
}

fn cs_assert() -> KResult<()> {
    // Active low.
    gpio::write(PANEL_CS_GPIO, false)
}

fn cs_release() -> KResult<()> {
    gpio::write(PANEL_CS_GPIO, true)
}

fn dc(is_data: bool) -> KResult<()> {
    gpio::write(PANEL_DC_GPIO, is_data)
}

/// One transaction: set DC, assert CS, clock the bytes, release CS.
///
/// This mirrors the reference driver exactly, which asserts the select around
/// every command byte and every data block rather than holding it across an
/// exchange. Earlier versions here held CS for the whole command-and-parameters
/// sequence on the reasoning that a selected device should stay selected; that is
/// the one structural difference left between this driver and the one known to
/// work on this glass, so it is what changed.
fn tx(spi: &mut spi::SpiDriver, is_data: bool, bytes: &[u8]) -> KResult<()> {
    dc(is_data)?;
    send(spi, bytes)
}

/// Sends bytes, matching the primitive the SD driver uses.
///
/// The receive buffer is the same length as the transmit buffer because that is
/// what `xfer` requires, and the bytes clocked back are discarded: the panel has no
/// MISO, so GPIO47 is sampled and ignored.
fn send(spi: &mut spi::SpiDriver, bytes: &[u8]) -> KResult<()> {
    let mut rx = [0u8; 64];
    let mut off = 0usize;
    while off < bytes.len() {
        let n = core::cmp::min(bytes.len() - off, rx.len());
        spi::xfer(spi, &bytes[off..off + n], &mut rx[..n])?;
        off += n;
    }
    Ok(())
}

/// A command and its parameters, each as its own selected transaction.
fn command_data(cmd: u8, params: &[u8]) -> KResult<()> {
    spi::with_bus(|spi| {
        cs_assert()?;
        let r = (|| {
            tx(spi, false, &[cmd])?;
            if !params.is_empty() {
                tx(spi, true, params)?;
            }
            Ok(())
        })();
        let released = cs_release();
        r.and(released)
    })
}

fn command(cmd: u8) -> KResult<()> {
    command_data(cmd, &[])
}

/// Sets the address window then starts a RAM write, each a separate transaction.
///
/// Two bytes per bounds command: the panel is 128 wide and 128 tall, so start and
/// end are 8-bit. Four bytes leaves two strays that the controller reads as the
/// next command.
fn window_and_write(spi: &mut spi::SpiDriver, x0: u8, y0: u8, x1: u8, y1: u8) -> KResult<()> {
    tx(spi, false, &[CMD_SETCOL])?;
    tx(spi, true, &[x0, x1])?;
    tx(spi, false, &[CMD_SETROW])?;
    tx(spi, true, &[y0, y1])?;
    tx(spi, false, &[CMD_WRITERAM])
}

/// Brings the panel out of reset and initialises the controller.
pub fn init() -> KResult<()> {
    if !spi::is_ready() {
        return Err(KError::NotSupported);
    }

    // A note on pad ownership, because it cost a cycle and the answer was
    // "no": the suspicion was that IO_MUX MCU_SEL left these pads off the GPIO
    // peripheral, since esp-hal declares its GPIO function as
    // AlternateFunction::_1 for this part. The microSD select on GPIO 7 reads
    // back MCU_SEL=0 both before and after that theory was tested and it drives
    // the card correctly, so MCU_SEL=0 does reach the pad here, and forcing 1
    // changed nothing on the glass. `gpio::configure` is left alone.
    diag("before init");

    // 8 MHz is the rate the reference driver clocks this glass at. The bus is
    // shared with the card, which leaves it at its own rate, so it is set here
    // rather than assumed.
    spi::set_frequency(8_000_000)?;

    gpio::configure(PANEL_CS_GPIO, gpio::PinMode::Output)?;
    cs_release()?;
    gpio::configure(PANEL_DC_GPIO, gpio::PinMode::Output)?;
    dc(true)?;
    gpio::configure(PANEL_RST_GPIO, gpio::PinMode::Output)?;

    // Reset. The module has no reset supervisor, so the host holds RST low and lets
    // it come up: 20 ms asserted, then 120 ms to settle before the first command.
    gpio::write(PANEL_RST_GPIO, false)?;
    delay_us(20_000);
    gpio::write(PANEL_RST_GPIO, true)?;
    delay_us(120_000);

    // Unlock the command set, then the second lock value that reaches the rest of
    // the register map. If the controller is not ready for this pair it ignores it
    // and discards everything after, which looks exactly like a dead panel.
    command_data(CMD_COMMANDLOCK, &[0x12])?;
    command_data(CMD_COMMANDLOCK, &[0xB1])?;

    command(CMD_DISPLAYOFF)?;
    // osc frequency 15, clock divide by 2
    command_data(CMD_CLOCKDIV, &[0xF1])?;
    // 127: 128 rows
    command_data(CMD_MUXRATIO, &[0x7F])?;
    command_data(CMD_DISPLAYOFFSET, &[0x00])?;
    command_data(CMD_SETGPIO, &[0x00])?;
    // Internal VDD regulator, which is what the module is wired for.
    command_data(CMD_FUNCTIONSELECT, &[0x01])?;
    command_data(CMD_PRECHARGE, &[0x32])?;
    command_data(CMD_VCOMH, &[0x05])?;
    command(CMD_NORMALDISPLAY)?;
    command_data(CMD_CONTRASTABC, &[0xC8, 0x80, 0xC8])?;
    command_data(CMD_CONTRASTMASTER, &[0x0F])?;
    command_data(CMD_SETVSL, &[0xA0, 0xB5, 0x55])?;
    command_data(CMD_PRECHARGE2, &[0x01])?;

    // Orientation before display-on, so the first frame is already right way up.
    command_data(CMD_SETREMAP, &[REMAP_128X128])?;
    command_data(CMD_STARTLINE, &[0x00])?;

    command(CMD_DISPLAYON)?;
    // The controller needs a moment after display-on before it takes a RAM write.
    delay_us(50_000);

    Ok(())
}

/// Prints the pad state a caller cannot otherwise see.
///
/// A panel with no MISO cannot confirm it received anything, so the one thing
/// that can be shown from the host side is that each control pad is finally
/// owned by the GPIO peripheral with its output enabled. That distinguishes
/// "the driver is not driving the pin" from "the pin is driven and the glass is
/// silent", which are otherwise the same black screen.
fn diag(stage: &str) {
    const GPIO_BASE: usize = 0x6000_4000;
    let en_lo = unsafe { core::ptr::read_volatile((GPIO_BASE + 0x20) as *const u32) };
    let out_lo = unsafe { core::ptr::read_volatile((GPIO_BASE + 0x04) as *const u32) };
    for &pin in &[PANEL_CS_GPIO, PANEL_DC_GPIO, PANEL_RST_GPIO] {
        let mux = unsafe {
            core::ptr::read_volatile((0x6000_9000usize + 4 * pin as usize) as *const u32)
        };
        let out_sel = unsafe {
            core::ptr::read_volatile((GPIO_BASE + 0x554 + 4 * pin as usize) as *const u32) & 0x1FF
        };
        crate::println!(
            "[panel] {} gpio{}: MCU_SEL={} FUN_IE={} OUT_SEL={} EN={} OUT={}",
            stage,
            pin,
            (mux >> 12) & 0xF,
            (mux >> 9) & 1,
            out_sel,
            (en_lo >> pin) & 1,
            (out_lo >> pin) & 1
        );
    }
}

/// Pushes one colour into the window already set, `px` pixels' worth.
fn push_colour(spi: &mut spi::SpiDriver, colour: u16, px: usize) -> KResult<()> {
    let hi = (colour >> 8) as u8;
    let lo = colour as u8;
    let mut buf = [0u8; CHUNK_PX * BPP];
    let mut i = 0;
    while i < buf.len() {
        buf[i] = hi;
        buf[i + 1] = lo;
        i += BPP;
    }
    let mut done = 0usize;
    while done < px {
        let n = core::cmp::min(px - done, CHUNK_PX);
        // Exactly n pixels; a short send would shift everything after it.
        tx(spi, true, &buf[..n * BPP])?;
        done += n;
    }
    Ok(())
}

/// Fills the whole panel with one colour.
pub fn fill(colour: u16) -> KResult<()> {
    spi::with_bus(|spi| {
        cs_assert()?;
        let r = (|| {
            window_and_write(spi, 0, 0, (PANEL_W - 1) as u8, (PANEL_H - 1) as u8)?;
            push_colour(spi, colour, PANEL_W * PANEL_H)
        })();
        let released = cs_release();
        r.and(released)
    })
}

/// Eight horizontal colour bands, for an operator to confirm by eye.
pub fn test_pattern() -> KResult<()> {
    const BANDS: [u16; 8] = [
        COLOUR_RED,
        COLOUR_GREEN,
        COLOUR_BLUE,
        COLOUR_WHITE,
        COLOUR_BLACK,
        COLOUR_YELLOW,
        COLOUR_CYAN,
        COLOUR_MAGENTA,
    ];
    let band_h = PANEL_H / BANDS.len();
    for (i, &colour) in BANDS.iter().enumerate() {
        let y0 = (i * band_h) as u8;
        let y1 = ((i + 1) * band_h - 1) as u8;
        spi::with_bus(|spi| {
            window_and_write(spi, 0, y0, (PANEL_W - 1) as u8, y1)?;
            push_colour(spi, colour, PANEL_W * band_h)
        })?;
    }
    Ok(())
}

/// Initialise and prove the pipeline: a solid fill first, then the bands.
///
/// The solid fill is the simplest thing that can possibly appear, so it separates
/// "nothing works" from "the per-band windowing is wrong".
pub fn bring_up() -> KResult<()> {
    let t0 = now_us();
    init()?;
    let init_us = now_us().wrapping_sub(t0);
    diag("after init");

    // A white fill is the brightest thing the panel can be asked to show, so a
    // working panel is unmissable rather than merely plausible. The bands then
    // prove the per-band windowing, not just the full-screen one.
    let t1 = now_us();
    fill(COLOUR_WHITE)?;
    let fill_us = now_us().wrapping_sub(t1);
    crate::println!(
        "[panel] init {} us, fill {} us ({} bytes at 8 MHz is about {} us)",
        init_us,
        fill_us,
        PANEL_W * PANEL_H * BPP,
        (PANEL_W * PANEL_H * BPP * 8) / 8
    );

    test_pattern()
}



