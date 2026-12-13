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

use core::sync::atomic::{AtomicU32, Ordering};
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

/// 40 MHz, brought up from 8 after the reason for 8 turned out not to apply.
///
/// The slow clock was a first-bring-up caution, and it was held there afterwards
/// because the panel was believed to share its bus with the SD card. It does not:
/// the card is SPI2 on GPIO 14/15/16/21 and the panel is SPI3 on GPIO 40/45/42,
/// with separate drivers and separate locks. The two share no pin.
///
/// Measured on this board with `time lcd fill`, which pushes 110,080 bytes over the
/// wire: 140 ms at 8 MHz, 50 ms at 40 MHz, 39 ms at 80 MHz. The last step buys 11 ms
/// for doubling the clock, so past 40 the transfer overhead dominates the wire time
/// and the risk is no longer worth the return -- and the ST7789 write cycle is
/// specified to about 62.5 MHz, so 80 is outside the part's rating in any case.
///
/// What is not established: whether the glass renders correctly at 40 MHz. The
/// panel has no read line (DEV-001), so a clock too fast for the wiring shows up as
/// garbled pixels and nothing else, and that is a judgement only an eye can make.
/// `lcd spi <hz>` changes the rate at runtime for exactly that reason, so the rate
/// can be stepped down without a reflash if the picture degrades.
const LCD_SPI_HZ: u32 = 40_000_000;

/// Pixels pushed per transfer. Bounds the stack buffer; the controller has no flow
/// control of its own.
const CHUNK_PX: usize = 128;

pub type LcdSpi = Spi<'static, Blocking>;
static LCD_BUS: Mutex<Option<LcdSpi>> = Mutex::new(None);
/// The SPI rate last applied, in Hz. Reported by `LCD_IOC_SPI_GET`.
static LCD_HZ: AtomicU32 = AtomicU32::new(LCD_SPI_HZ);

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

/// CS, DC and RST go through the kernel's own GPIO driver.
///
/// They were briefly moved to esp-hal while the kernel driver was under suspicion;
/// that suspicion was correct, and the cause turned out to be two wrong constants
/// in `gpio.rs` -- `out_sel` was 128 where the GPIO signal is 256, and `mcu_sel`
/// was 0 where the IO_MUX GPIO function is 1. With those corrected the register
/// dump for a kernel-driven pin is identical to an esp-hal-driven one, so the
/// pins are back where they belong.
static PINS: Mutex<Option<()>> = Mutex::new(None);

pub fn init<SCK, MOSI, BL>(spi3: SPI3, sclk: SCK, mosi: MOSI, bl: BL)
where
    SCK: esp_hal::peripheral::Peripheral + 'static,
    SCK::P: esp_hal::gpio::interconnect::PeripheralOutput,
    MOSI: esp_hal::peripheral::Peripheral + 'static,
    MOSI::P: esp_hal::gpio::interconnect::PeripheralOutput,
    BL: esp_hal::peripheral::Peripheral + 'static,
    BL::P: esp_hal::gpio::OutputPin,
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
    // `bring_up` releases it). Back on the kernel driver, which now drives pads
    // correctly.
    let _ = gpio::configure(LCD_CS_GPIO, gpio::PinMode::Output);
    let _ = gpio::write(LCD_CS_GPIO, true);
    let _ = gpio::configure(LCD_DC_GPIO, gpio::PinMode::Output);
    let _ = gpio::write(LCD_DC_GPIO, false);
    let _ = gpio::configure(LCD_RST_GPIO, gpio::PinMode::Output);
    let _ = gpio::write(LCD_RST_GPIO, false);
    *PINS.lock() = Some(());
}

fn set_cs(asserted: bool) {
    let _ = gpio::write(LCD_CS_GPIO, !asserted);
}

fn set_dc(data: bool) {
    let _ = gpio::write(LCD_DC_GPIO, data);
}

fn set_rst(high: bool) {
    let _ = gpio::write(LCD_RST_GPIO, high);
}

fn with_bus<R>(f: impl FnOnce(&mut LcdSpi) -> KResult<R>) -> KResult<R> {
    let mut guard = LCD_BUS.lock();
    let spi = guard.as_mut().ok_or(KError::IoError)?;
    f(spi)
}

/// Bytes per SPI transfer.
///
/// This was 64, and the cost was not where it looked. Every `transfer` carries a
/// fixed overhead that dwarfs the wire time for a small chunk: a full-screen fill
/// moved 110 KB in 50 ms, which is 17.6 Mbps out of the 40 the bus is set to, and
/// the missing 22 Mbps was per-call overhead, not clock. A text row is 344 bytes --
/// ten pixel rows of 172 pixels at two bytes each -- so at 64 bytes per call that
/// was six transfers per pixel row and sixty per text row.
///
/// 344 bytes now fits in one transfer, which is a whole text row's pixel row per
/// call. The buffer is on the stack inside `push`; 512 bytes is comfortably more
/// than one row and small enough to be safe on a 16 KB task stack.
const PUSH_CHUNK: usize = 512;

fn push(spi: &mut LcdSpi, bytes: &[u8]) -> KResult<()> {
    let mut rx = [0u8; PUSH_CHUNK];
    let mut off = 0usize;
    while off < bytes.len() {
        let n = core::cmp::min(PUSH_CHUNK, bytes.len() - off);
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

// --- text ------------------------------------------------------------------
//
// A character path, not a framebuffer. The panel is 172x320 with a 7x10 cell, so
// the grid is 24 columns by 32 rows and every dot in the font is exactly one
// panel pixel. Nothing is buffered: a text row is composed one pixel row at a
// time into a single scanline and pushed, so the largest allocation is 344 bytes
// rather than the 107 KB a full-screen framebuffer would need on a kernel whose
// SRAM heap is 128 KB.

pub const GRID_COLS: usize = 24;
pub const GRID_ROWS: usize = 32;

/// The grid is 32 rows, but the first and last are partly behind the bezel and
/// cannot be read. Measured on this unit rather than assumed: a full-screen fill
/// put glyphs in every row and the operator reported rows 0 and 31 clipped at the
/// top and bottom edges.
///
/// They are reserved rather than abandoned. A row that is half visible is still
/// readable enough for a status line the operator glances at -- an address, a
/// signal indicator -- and giving up two rows of a 32-row grid costs little next
/// to leaving 320 pixels of hardware unused. Text that must be read reliably goes
/// in `TEXT_FIRST_ROW..=TEXT_LAST_ROW`; the two reserved rows are for state that
/// can tolerate clipping.
pub const RESERVED_TOP_ROW: usize = 0;
pub const RESERVED_BOTTOM_ROW: usize = GRID_ROWS - 1;

/// First and last rows that are fully clear of the bezel.
pub const TEXT_FIRST_ROW: usize = RESERVED_TOP_ROW + 1;
pub const TEXT_LAST_ROW: usize = RESERVED_BOTTOM_ROW - 1;

/// Rows available for text that must not be clipped.
pub const TEXT_ROWS: usize = TEXT_LAST_ROW - TEXT_FIRST_ROW + 1;

/// 24 cells of 7 pixels is 168, leaving 4 of the panel's 172 columns. Two are put
/// on each side rather than all four on the right, so the text block is centred.
const GRID_X_ORIGIN: usize = 2;

/// Fallback glyph, used for anything neither table carries.
fn glyph_missing() -> &'static [u8; crate::drivers::font_lumen::FONT_CELL_H] {
    use crate::drivers::font_lumen::{FONT, FONT_FIRST};
    &FONT[(b'?' - FONT_FIRST) as usize]
}

/// Resolves one codepoint to a glyph, from either table.
///
/// Two tables rather than one because they obey opposite layout rules: Lumen's
/// text keeps a side bearing in columns 0 and 6, while the box glyphs are full
/// bleed so adjacent cells join. Keeping them apart is what lets each hold its
/// own rule without one silently corrupting the other.
///
/// The box table is a linear scan. Forty-one entries is not worth a binary
/// search, and it only runs for codepoints a text line rarely contains.
pub fn glyph_cp(cp: u16) -> &'static [u8; crate::drivers::font_lumen::FONT_CELL_H] {
    use crate::drivers::font_lumen::{FONT, FONT_FIRST, FONT_LAST};

    if (FONT_FIRST as u16..=FONT_LAST as u16).contains(&cp) {
        return &FONT[(cp - FONT_FIRST as u16) as usize];
    }
    for (code, rows) in crate::drivers::font_box::BOX.iter() {
        if *code == cp {
            return rows;
        }
    }
    glyph_missing()
}

fn glyph(ch: u8) -> &'static [u8; crate::drivers::font_lumen::FONT_CELL_H] {
    glyph_cp(ch as u16)
}

/// Draws one row of characters into the given grid row.
///
/// Composes a single panel scanline at a time. `chars` is padded with spaces or
/// truncated to the grid width; a byte outside printable ASCII renders as `?`
/// rather than as nothing, so a bad string is visible instead of silently blank.
pub fn draw_text_row(row: usize, chars: &[u8], fg: u16, bg: u16) -> KResult<()> {
    draw_text_row_coloured(row, chars, None, fg, bg)
}

/// As `draw_text_row`, but with an optional foreground colour per cell.
///
/// A cell's entry in `fgs` wins; `fg_default` covers everything else, including
/// the whole line when `fgs` is `None`. Per cell rather than per line because a
/// prompt is green and the text typed after it is not, and those share a row.
pub fn draw_text_row_coloured(
    row: usize,
    chars: &[u8],
    fgs: Option<&[u16]>,
    fg_default: u16,
    bg: u16,
) -> KResult<()> {
    // Bytes in, codepoints to the core. ASCII is unchanged by the widening, so
    // the callers that pass byte strings -- the ruler, the status rows -- keep
    // working without knowing the cell now holds a codepoint.
    let mut cps = [0u16; GRID_COLS];
    for (i, &b) in chars.iter().take(GRID_COLS).enumerate() {
        cps[i] = b as u16;
    }
    for c in chars.len().min(GRID_COLS)..GRID_COLS {
        cps[c] = b' ' as u16;
    }
    draw_text_row_cp(row, &cps, fgs, fg_default, bg)
}

/// Draws one grid row from codepoints, which is what the panel's line buffer
/// holds now that a cell can be a box-drawing character rather than a byte.
pub fn draw_text_row_cp(
    row: usize,
    chars: &[u16],
    fgs: Option<&[u16]>,
    fg_default: u16,
    bg: u16,
) -> KResult<()> {
    use crate::drivers::font_lumen::{FONT_CELL_H, FONT_CELL_W};
    if row >= GRID_ROWS {
        return Err(KError::InvalidArgument);
    }
    let bg_hi = (bg >> 8) as u8;
    let bg_lo = bg as u8;

    with_bus(|spi| {
        // Window: the full panel width, this row's ten pixel rows.
        let x0 = X_OFFSET;
        let x1 = X_OFFSET + (LCD_W as u16 - 1);
        cmd(spi, CMD_CASET)?;
        data(spi, &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8])?;
        let ya = (row * FONT_CELL_H) as u16;
        let yb = ya + (FONT_CELL_H as u16 - 1);
        cmd(spi, CMD_RASET)?;
        data(spi, &[(ya >> 8) as u8, ya as u8, (yb >> 8) as u8, yb as u8])?;
        cmd(spi, CMD_RAMWR)?;

        let mut line = [0u8; LCD_W * 2];
        for py in 0..FONT_CELL_H {
            // Background everywhere, then the glyph's dots on top.
            let mut x = 0;
            while x < LCD_W {
                line[x * 2] = bg_hi;
                line[x * 2 + 1] = bg_lo;
                x += 1;
            }
            for ci in 0..GRID_COLS {
                let cp = chars.get(ci).copied().unwrap_or(b' ' as u16);
                let g = glyph_cp(cp);
                let bits = g[py];
                if bits == 0 {
                    continue;
                }
                let fg = fgs.and_then(|f| f.get(ci).copied()).unwrap_or(fg_default);
                let fg_hi = (fg >> 8) as u8;
                let fg_lo = fg as u8;
                for px in 0..FONT_CELL_W {
                    if bits & (1 << (FONT_CELL_W - 1 - px)) != 0 {
                        let gx = GRID_X_ORIGIN + ci * FONT_CELL_W + px;
                        if gx < LCD_W {
                            line[gx * 2] = fg_hi;
                            line[gx * 2 + 1] = fg_lo;
                        }
                    }
                }
            }
            data(spi, &line)?;
        }
        Ok(())
    })
}

/// Fills every grid cell with printable ASCII, cycling from 32 to 126.
///
/// This is a legibility test rather than content: it puts every glyph the table
/// carries on the glass at maximum density, so the operator can judge at a glance
/// whether a 7x10 cell on a 247 ppi panel is readable. Nothing is asserted about
/// whether it is -- that is a judgement only an eye can make.
pub fn char_test() -> KResult<()> {
    // A ruler rather than a flood of glyphs: every cell is labelled, so a fault
    // can be named by row and column instead of described. That matters because
    // the failure modes here are positional -- a row behind the bezel, a column
    // clipped at the edge, a glyph shifted one cell -- and "the fifth line down"
    // is not a usable report.
    //
    // Layout, in the 30 rows clear of the bezel and 24 columns:
    //   row  1   column tens digit,  0000000000111111111111
    //   row  2   column units digit, 0123456789012345678901
    //   row  3+  "NN " then the character set, 21 cells per line
    //
    // The reserved rows are left blank and explicitly cleared, so nothing from a
    // previous frame can be mistaken for content in a place text will never go.
    let blank = [b' '; GRID_COLS];
    let mut row = TEXT_FIRST_ROW;

    // Column ruler. Two header lines rather than one because the tens digit only
    // changes twice across 24 columns, which would make a single line ambiguous
    // to read back.
    let mut tens = blank;
    let mut units = blank;
    let mut c = 0;
    while c < GRID_COLS {
        tens[c] = b'0' + (c / 10) as u8;
        units[c] = b'0' + (c % 10) as u8;
        c += 1;
    }
    draw_text_row(row, &tens, COLOUR_YELLOW, COLOUR_BLACK)?;
    row += 1;
    draw_text_row(row, &units, COLOUR_YELLOW, COLOUR_BLACK)?;
    row += 1;

    // Body: row number, then printable ASCII from 0x20, advancing per cell so the
    // whole set appears across the screen without repeating within a line.
    let mut next_char = 0x20u8;
    while row <= TEXT_LAST_ROW {
        let mut line = blank;
        // Two-digit row number and a space, in colour so it reads as a label.
        line[0] = b'0' + (row / 10) as u8;
        line[1] = b'0' + (row % 10) as u8;
        line[2] = b' ';
        let mut col = 3;
        while col < GRID_COLS {
            if next_char > 0x7E {
                next_char = 0x20;
            }
            line[col] = next_char;
            next_char += 1;
            col += 1;
        }
        draw_text_row(row, &line, COLOUR_WHITE, COLOUR_BLACK)?;
        row += 1;
    }

    // Header rows use their own colour, which `draw_text_row` takes per call; the
    // row-number label is white like the body because it is drawn in the same
    // pass. Splitting it would cost another scanline per row for a cosmetic gain.

    draw_text_row(RESERVED_TOP_ROW, b"", COLOUR_WHITE, COLOUR_BLACK)?;
    draw_text_row(RESERVED_BOTTOM_ROW, b"", COLOUR_WHITE, COLOUR_BLACK)?;
    Ok(())
}

/// Draws a string at one grid row, padded to the grid width with spaces.
pub fn draw_text_line(row: usize, text: &str, fg: u16, bg: u16) -> KResult<()> {
    let b = text.as_bytes();
    let n = core::cmp::min(b.len(), GRID_COLS);
    draw_text_row(row, &b[..n], fg, bg)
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
/// Sets the panel's SPI clock in Hz, returning the rate actually applied.
///
/// Exists for bring-up rather than for applications: the panel has no read line
/// (DEV-001), so a clock too fast for the wiring cannot be detected in software --
/// it shows up as garbled pixels and nothing else. Being able to step the rate at
/// runtime turns "reflash and look" into "try a number and look", which is what
/// makes finding the failure point practical.
pub const LCD_IOC_SPI_HZ: u32 = 0x4C06;
/// Returns the value the driver believes it is running at, in Hz.
pub const LCD_IOC_SPI_GET: u32 = 0x4C07;
pub const LCD_IOC_CHARS: u32 = 0x4C05;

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
                "chars" => {
                    let _ = char_test();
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
            LCD_IOC_SPI_HZ => {
                let hz = arg as u32;
                if hz == 0 || hz > 80_000_000 {
                    // 80 MHz is the ceiling worth offering on this part; above it
                    // the request is more likely a typo than an intention.
                    return Err(KError::InvalidArgument);
                }
                let mut guard = LCD_BUS.lock();
                let spi = match guard.as_mut() {
                    Some(s) => s,
                    None => return Err(KError::IoError),
                };
                let config = Config::default()
                    .with_frequency(fugit::HertzU32::Hz(hz))
                    .with_mode(Mode::_0);
                match spi.apply_config(&config) {
                    Ok(()) => {
                        LCD_HZ.store(hz, Ordering::Relaxed);
                        Ok(hz as usize)
                    }
                    Err(_) => Err(KError::InvalidArgument),
                }
            }
            LCD_IOC_SPI_GET => Ok(LCD_HZ.load(Ordering::Relaxed) as usize),
            LCD_IOC_CHARS => {
                char_test()?;
                Ok(0)
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(LcdDevice)
}
