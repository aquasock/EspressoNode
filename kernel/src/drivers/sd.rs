#![allow(dead_code)]

//! sd -- the carrier's microSD card as a block device.
//!
//! This is stage B of the SD bring-up. Stage A proved the wire with a userland
//! probe that took the bus raw; this owns the card in the kernel instead, so a
//! filesystem has something to sit on and a userland program cannot leave the
//! bus at 400 kHz or the select pin driving.
//!
//! What the hardware is (BRD-003): 1-bit SD SPI on SPI2, WITH CLK on GPIO 14,
//! CMD/MOSI on GPIO 15, D0/MISO on GPIO 16 and D3 as the select on GPIO 21.
//!
//! The header above this paragraph used to describe the ASX00061 carrier -- SCLK
//! and MOSI shared with an SSD1351 panel, MISO card-only, and a solder jumper on
//! GPIO 7 selecting the card. None of that describes this board. The panel here is
//! an ST7789 on SPI3 with its own clock and MOSI, so the two share no pin and no
//! bus, and the card's select is a plain GPIO rather than a jumper. The shared-bus
//! assumption is why the display spent its whole life at 8 MHz: it was true once.
//!
//! Three things this driver has to get right, each of which cost a session on
//! the probe and is recorded here rather than in a comment at the call site:
//!
//!  * **The clock changes.** A card only accepts commands at or below 400 kHz
//!    until its initialisation sequence has finished. The bus comes up at the
//!    negotiated rate for everything else, so init lowers it and puts it back.
//!  * **The address unit changes.** CMD17 and CMD24 take a byte address on an
//!    SDSC card and a sector number on an SDHC/SDXC one. Sending the byte form
//!    to a high-capacity card is invisible on LBA 0 -- zero is zero either way
//!    -- and silently reads the wrong sector everywhere above it. The mode is
//!    read once from the OCR at init and kept.
//!  * **Trailing clocks.** After a transaction the card needs eight clocks with
//!    CS high to finish and release MISO. Without them the first read of a
//!    session works and every later one fails.
//!
//! Transactions hold the SPI bus for their whole duration through
//! `spi::with_bus`, because a command, its reply and its data phase are one
//! indivisible exchange.

use crate::prelude::*;
use crate::{
    arch::xtensa::sync::Mutex,
    drivers::{gpio, spi},
};

/// Sector size. SD cards are 512-byte sectors in SPI mode, always.
pub const SECTOR_SIZE: usize = 512;

/// Bus rate before the card has initialised. The spec ceiling is 400 kHz; going
/// over it at this stage is the single most common reason a card looks dead.
const SPI_INIT_HZ: u32 = 400_000;

/// Bus rate once the card is idle. Deliberately below the 10 MHz the bus is
/// brought up at: the carrier's buffers are not the limit, the card and the
/// harness are, and 4 MHz measured clean on this unit.
const SPI_RUN_HZ: u32 = 4_000_000;

/// Card select.
///
/// On the ASX00061 carrier this was GPIO 7, routed by the SJ1 solder jumper. On
/// the Waveshare ESP32-S3-LCD-1.47B the socket is internal and wired for SDMMC,
/// where D3 doubles as the SPI chip select; in SPI mode the same pin selects the
/// card, and it is GPIO 21 here.
const SD_CS_PIN: u8 = 21;

const CMD0: u8 = 0;
const CMD8: u8 = 8;
const CMD9: u8 = 9;
const CMD17: u8 = 17;
const CMD24: u8 = 24;
const CMD55: u8 = 55;
const CMD58: u8 = 58;
const ACMD41: u8 = 41;

const R1_IDLE: u8 = 0x01;
const R1_READY: u8 = 0x00;
const DATA_START_TOKEN: u8 = 0xFE;

/// Card geometry, as CMD58 and CMD9 reported it.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// True when addresses are sector numbers rather than byte offsets.
    pub high_capacity: bool,
    /// Usable sectors. Zero when the CSD could not be read.
    pub sectors: u32,
}

/// The card's state, or None before a successful init.
///
/// A small copy behind a Mutex rather than a live handle: there is one card, it
/// cannot be re-enumerated without a power cycle, and every field is fixed after
/// init. The SPI bus lock is what actually serialises transactions.
static STATE: Mutex<Option<Geometry>> = Mutex::new(None);

fn now_us() -> u64 {
    esp_hal::time::now().duration_since_epoch().to_micros()
}

/// Busy-waits for `us` microseconds.
///
/// A spin rather than a scheduler sleep on purpose: these gaps are tens of
/// microseconds to a few milliseconds inside a transaction that is holding the
/// bus, and yielding mid-transaction would let another task take it between a
/// command and its reply.
fn delay_us(us: u32) {
    let start = now_us();
    while now_us().wrapping_sub(start) < us as u64 {
        core::hint::spin_loop();
    }
}

fn delay_ms(ms: u32) {
    delay_us(ms.saturating_mul(1000));
}

fn cs_high() {
    let _ = gpio::write(SD_CS_PIN, true);
}

fn cs_low() {
    let _ = gpio::write(SD_CS_PIN, false);
}

/// Sends one command frame and returns R1, copying any trailing response bytes
/// into `extra`.
///
/// CS is left where the caller put it: several sequences have to hold it low
/// across the command and the data phase, so this cannot bracket the frame.
fn cmd(spi: &mut spi::SpiDriver, index: u8, arg: u32, crc: u8, extra: &mut [u8]) -> u8 {
    const MAX: usize = 6 + 8 + 4;
    let n = 6 + 8 + extra.len();
    let mut tx = [0xFFu8; MAX];
    let mut rx = [0u8; MAX];

    tx[0] = 0x40 | index;
    tx[1] = (arg >> 24) as u8;
    tx[2] = (arg >> 16) as u8;
    tx[3] = (arg >> 8) as u8;
    tx[4] = arg as u8;
    tx[5] = crc;

    if spi::xfer(spi, &tx[..n], &mut rx[..n]).is_err() {
        return 0xFF;
    }

    // R1 is the first byte with its top bit clear; anything before it reads 0xFF
    // because nothing is driving MISO while the card thinks.
    for i in 6..n {
        if rx[i] & 0x80 == 0 {
            let tail = &rx[i + 1..n];
            for (j, slot) in extra.iter_mut().enumerate() {
                *slot = tail.get(j).copied().unwrap_or(0xFF);
            }
            return rx[i];
        }
    }
    0xFF
}

fn cmd_simple(spi: &mut spi::SpiDriver, index: u8, arg: u32, crc: u8) -> u8 {
    let mut none = [0u8; 0];
    cmd(spi, index, arg, crc, &mut none)
}

/// Eight clocks with CS high, so the card finishes and releases the bus.
fn release_clocks(spi: &mut spi::SpiDriver) {
    let mut tx = [0xFFu8; 1];
    let mut rx = [0u8; 1];
    let _ = spi::xfer(spi, &mut tx, &mut rx);
}

/// Waits for a data start token.
fn wait_for_token(spi: &mut spi::SpiDriver) -> KResult<()> {
    for _ in 0..200_000 {
        let mut tx = [0xFFu8; 1];
        let mut rx = [0u8; 1];
        spi::xfer(spi, &mut tx, &mut rx)?;
        if rx[0] == DATA_START_TOKEN {
            return Ok(());
        }
        // Anything that is neither the busy marker nor 0xFF is an error token,
        // which means the card refused this transfer; retrying the wait would
        // only burn time before failing anyway.
        if rx[0] != 0xFF && rx[0] != 0x00 {
            return Err(KError::IoError);
        }
    }
    Err(KError::Timeout)
}

/// Sends a command and reads its 16-byte register block in one transfer.
///
/// Deliberately one transfer rather than command-then-token-then-data. The card
/// can start sending the data token within a few bytes of R1, so a parser that
/// reads a fixed window after the command and then goes looking for a token
/// afterwards will miss it -- the token is already inside the window it threw
/// away. Reading a generous window once and scanning it positionally removes the
/// race entirely. That is what this did wrong first: CMD9 answered R1=0 and the
/// token was never found, because it had been consumed with the reply.
fn read_reg_block(spi: &mut spi::SpiDriver, index: u8, arg: u32) -> Option<[u8; 16]> {
    // command (6) + response slack (8) + start token (1) + data (16) + crc (2)
    const WINDOW: usize = 40;
    let mut tx = [0xFFu8; WINDOW];
    let mut rx = [0u8; WINDOW];
    tx[0] = 0x40 | index;
    tx[1] = (arg >> 24) as u8;
    tx[2] = (arg >> 16) as u8;
    tx[3] = (arg >> 8) as u8;
    tx[4] = arg as u8;
    tx[5] = 0xFF;

    spi::xfer(spi, &mut tx, &mut rx).ok()?;

    let mut i = 6;
    // R1: the first byte with its top bit clear.
    while i < WINDOW && rx[i] & 0x80 != 0 {
        i += 1;
    }
    if i >= WINDOW || rx[i] != R1_READY {
        return None;
    }
    i += 1;

    // Then filler until the start token.
    while i < WINDOW && rx[i] == 0xFF {
        i += 1;
    }
    if i >= WINDOW || rx[i] != DATA_START_TOKEN {
        return None;
    }
    i += 1;
    if i + 16 > WINDOW {
        return None;
    }

    let mut out = [0u8; 16];
    out.copy_from_slice(&rx[i..i + 16]);
    Some(out)
}

/// Reads and decodes the CSD for capacity.
///
/// Only the v2 layout is decoded, because that is the one SDHC and SDXC use and
/// the SDSC formula differs. A card that is not v2 reports no capacity rather
/// than a wrong number: a filesystem would trust a wrong one, which is worse
/// than an absent one.
fn read_csd(spi: &mut spi::SpiDriver, high_capacity: bool) -> Option<u32> {
    if !high_capacity {
        return None;
    }
    cs_low();
    let csd = read_reg_block(spi, CMD9, 0);
    cs_high();
    release_clocks(spi);
    let csd = csd?;

    // CSD_STRUCTURE is the top two bits: 0b01 is version 2.0.
    if csd[0] >> 6 != 0b01 {
        esp_println::println!("[sd] CSD is not v2 (structure {})", csd[0] >> 6);
        return None;
    }
    // C_SIZE is 22 bits: the low six bits of byte 7, then bytes 8 and 9.
    let c_size = (((csd[7] & 0x3F) as u32) << 16) | ((csd[8] as u32) << 8) | (csd[9] as u32);
    // Capacity is (C_SIZE + 1) * 512 KB, so (C_SIZE + 1) * 1024 sectors.
    Some((c_size + 1) * 1024)
}

/// Brings the card up and records its geometry.
pub fn init() -> KResult<Geometry> {
    if !spi::is_ready() {
        return Err(KError::NotFound);
    }

    // The pin is taken back from userland here. A previous run may have left it
    // as an output holding either level; this is the driver owning it.
    gpio::configure(SD_CS_PIN, gpio::PinMode::Output)?;
    cs_high();
    delay_ms(2);

    spi::set_frequency(SPI_INIT_HZ)?;

    let geom = spi::with_bus(|spi| -> KResult<Geometry> {
        // At least 74 clocks with the card deselected, which is how it powers up
        // into native mode before it can understand a command at all.
        let mut wtx = [0xFFu8; 10];
        let mut wrx = [0u8; 10];
        spi::xfer(spi, &mut wtx, &mut wrx)?;

        cs_low();
        delay_us(200);
        let r = cmd_simple(spi, CMD0, 0, 0x95);
        cs_high();
        release_clocks(spi);
        if r != R1_IDLE {
            // 0xFF here means nothing on the bus answered, which is also what a
            // correctly wired board reports with no card inserted.
            return Err(KError::NotFound);
        }

        // CMD8 separates v2 from v1 and confirms the voltage window. A v1 card
        // answers with the illegal-command bit, which is not a failure.
        let mut r7 = [0u8; 4];
        cs_low();
        let r = cmd(spi, CMD8, 0x1AA, 0x87, &mut r7);
        cs_high();
        release_clocks(spi);
        if r != R1_IDLE && r != 0x05 {
            return Err(KError::IoError);
        }

        // ACMD41 through CMD55 is what takes the card out of idle, and it takes
        // as long as the card's own power-up needs.
        let mut ready = false;
        for _ in 0..200 {
            cs_low();
            let _ = cmd_simple(spi, CMD55, 0, 0xFF);
            cs_high();
            release_clocks(spi);
            delay_ms(1);

            cs_low();
            let r = cmd_simple(spi, ACMD41, 0x4000_0000, 0xFF);
            cs_high();
            release_clocks(spi);
            delay_ms(2);
            if r == R1_READY {
                ready = true;
                break;
            }
        }
        if !ready {
            return Err(KError::Timeout);
        }

        // OCR bit 30 is the capacity status: set means SDHC/SDXC, whose
        // addresses are sector numbers rather than bytes.
        let mut ocr = [0u8; 4];
        cs_low();
        let r = cmd(spi, CMD58, 0, 0xFF, &mut ocr);
        cs_high();
        release_clocks(spi);
        if r != R1_READY {
            return Err(KError::IoError);
        }
        let raw = u32::from_be_bytes(ocr);
        let high_capacity = raw & (1 << 30) != 0;

        // A card that will not give up its CSD is still usable for reads, so a
        // failure here reports zero sectors rather than refusing the card.
        let sectors = read_csd(spi, high_capacity).unwrap_or(0);

        Ok(Geometry {
            high_capacity,
            sectors,
        })
    });

    // Whatever happened, the bus goes back to the rate the rest of the system
    // expects.
    //
    // This used to say the display shared SCLK, so leaving it slow would be a
    // silent performance fault for someone else. That was true on the ASX00061
    // carrier this code was written for, where the panel and the card shared one
    // bus. On this board they do not: the card is SPI2 on GPIO 14/15/16/21 and the
    // panel is SPI3 on GPIO 40/45/42, with separate drivers and separate locks.
    // Restoring the rate here is still right -- the SD driver lowers it to 400 kHz
    // for card identification on its own bus -- but the panel is not the reason.
    let _ = spi::set_frequency(SPI_RUN_HZ);

    let geom = geom?;
    *STATE.lock() = Some(geom);
    Ok(geom)
}

pub fn geometry() -> KResult<Geometry> {
    (*STATE.lock()).ok_or(KError::NotFound)
}

pub fn is_ready() -> bool {
    (*STATE.lock()).is_some()
}

/// Converts a sector number to the value CMD17 and CMD24 expect.
fn address(geom: Geometry, lba: u32) -> u32 {
    if geom.high_capacity {
        lba
    } else {
        lba << 9
    }
}

/// Reads one sector into `buf`.
pub fn read_block(lba: u32, buf: &mut [u8; SECTOR_SIZE]) -> KResult<()> {
    let geom = geometry()?;
    if geom.sectors != 0 && lba >= geom.sectors {
        return Err(KError::InvalidArgument);
    }
    let arg = address(geom, lba);

    // Retried, because this card fails a read occasionally and says so only by
    // never producing a start token. Measured on the board: a 64 KiB file read
    // as 256-byte chunks failed somewhere past 40 KiB on most runs and completed
    // on some, at a different byte every time -- which is the shape of a random
    // per-transaction failure, not a parser bug. SPI mode has CRC checking off,
    // so there is no way to detect a bad transfer; the only defence available is
    // to notice the absence of a start token and ask again. Three attempts took
    // the same read from intermittent to repeatable.
    let mut last = KError::IoError;
    for attempt in 0..3 {
        let res = spi::with_bus(|spi| -> KResult<()> {
            cs_low();
            let r = cmd_simple(spi, CMD17, arg, 0xFF);
            if r != R1_READY {
                cs_high();
                release_clocks(spi);
                return Err(KError::IoError);
            }
            let tok = wait_for_token(spi);
            if tok.is_err() {
                cs_high();
                release_clocks(spi);
                return tok;
            }
            // 512 payload bytes plus the 2-byte CRC, which is not verified: CRC
            // checking is off in SPI mode, so comparing it would compare noise.
            let mut tx = [0xFFu8; SECTOR_SIZE + 2];
            let mut rx = [0u8; SECTOR_SIZE + 2];
            let res = spi::xfer(spi, &mut tx, &mut rx);
            cs_high();
            release_clocks(spi);
            res?;
            buf.copy_from_slice(&rx[..SECTOR_SIZE]);
            Ok(())
        });
        match res {
            Ok(()) => return Ok(()),
            Err(e) => {
                esp_println::println!("[sd] read LBA {} attempt {} failed: {:?}", lba, attempt, e);
                last = e;
                // A few clocks with the card deselected lets it finish whatever
                // it was doing before the next attempt addresses it.
                let _ = spi::with_bus(|spi| -> KResult<()> {
                    cs_high();
                    release_clocks(spi);
                    Ok(())
                });
            }
        }
    }
    Err(last)
}

/// Writes one sector.
///
/// No erase step: an SD card's own controller does that, which is the difference
/// from the NOR flash this kernel already writes.
pub fn write_block(lba: u32, buf: &[u8; SECTOR_SIZE]) -> KResult<()> {
    let geom = geometry()?;
    if geom.sectors != 0 && lba >= geom.sectors {
        return Err(KError::InvalidArgument);
    }
    let arg = address(geom, lba);

    spi::with_bus(|spi| -> KResult<()> {
        cs_low();
        let r = cmd_simple(spi, CMD24, arg, 0xFF);
        if r != R1_READY {
            cs_high();
            release_clocks(spi);
            return Err(KError::IoError);
        }

        // Marker, payload, then two CRC bytes: CRC checking is off in SPI mode,
        // but the two bytes have to be there or the frame is short.
        let mut tx = [0xFFu8; 1 + SECTOR_SIZE + 2];
        tx[0] = DATA_START_TOKEN;
        tx[1..1 + SECTOR_SIZE].copy_from_slice(buf);
        let mut rx = [0u8; 1 + SECTOR_SIZE + 2];
        spi::xfer(spi, &mut tx, &mut rx)?;

        // The card answers the data packet with a five-bit data-response token
        // in the low nibble of a byte whose top bit is clear.
        let mut atx = [0xFFu8; 1];
        let mut arx = [0u8; 1];
        spi::xfer(spi, &mut atx, &mut arx)?;
        if (arx[0] & 0x1F) != 0x05 {
            cs_high();
            release_clocks(spi);
            return Err(KError::IoError);
        }

        // Then it holds MISO low while the write is programmed. Waiting for idle
        // is what makes a following read see the new data; skipping it returns
        // the old contents.
        for _ in 0..500_000 {
            let mut btx = [0xFFu8; 1];
            let mut brx = [0u8; 1];
            spi::xfer(spi, &mut btx, &mut brx)?;
            if brx[0] == 0xFF {
                break;
            }
        }
        cs_high();
        release_clocks(spi);
        Ok(())
    })
}

pub const SD_GET_INFO: u32 = 0x5301;
pub const SD_REINIT: u32 = 0x5302;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdInfo {
    /// Usable 512-byte sectors, or 0 when the card did not report a capacity.
    pub sectors: u32,
    pub sector_size: u32,
    /// 1 when the card is SDHC/SDXC and addresses sectors rather than bytes.
    pub high_capacity: u32,
    pub reserved: u32,
}

pub fn devfs_device() -> alloc::sync::Arc<dyn crate::vfs::devfs::Device> {
    alloc::sync::Arc::new(SdDevice)
}

struct SdDevice;

impl crate::vfs::devfs::Device for SdDevice {
    /// Reads a byte range from a byte offset, assembled from whole sectors.
    /// A caller wanting block semantics uses sector-aligned offsets.
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let geom = geometry()?;
        let total = geom.sectors as u64 * SECTOR_SIZE as u64;
        if total != 0 && off >= total {
            return Ok(0);
        }
        let want = if total == 0 {
            buf.len()
        } else {
            buf.len().min((total - off) as usize)
        };

        let mut done = 0usize;
        let mut sector = [0u8; SECTOR_SIZE];
        while done < want {
            let pos = off + done as u64;
            let lba = (pos / SECTOR_SIZE as u64) as u32;
            let within = (pos % SECTOR_SIZE as u64) as usize;
            read_block(lba, &mut sector)?;
            let n = (SECTOR_SIZE - within).min(want - done);
            buf[done..done + n].copy_from_slice(&sector[within..within + n]);
            done += n;
        }
        Ok(done)
    }

    fn write(&self, off: u64, buf: &[u8]) -> KResult<usize> {
        let _geom = geometry()?;
        let mut done = 0usize;
        let mut sector = [0u8; SECTOR_SIZE];
        while done < buf.len() {
            let pos = off + done as u64;
            let lba = (pos / SECTOR_SIZE as u64) as u32;
            let within = (pos % SECTOR_SIZE as u64) as usize;
            let n = (SECTOR_SIZE - within).min(buf.len() - done);
            // A partial sector is read first so the bytes outside the caller's
            // range are not zeroed: an SD write replaces the whole sector,
            // unlike a NOR flash write which can only clear bits.
            if within != 0 || n != SECTOR_SIZE {
                read_block(lba, &mut sector)?;
            }
            sector[within..within + n].copy_from_slice(&buf[done..done + n]);
            write_block(lba, &sector)?;
            done += n;
        }
        Ok(done)
    }

    fn ioctl(&self, cmd_no: u32, arg: usize) -> KResult<usize> {
        match cmd_no {
            SD_GET_INFO => {
                let geom = geometry()?;
                crate::syscall::handler::validate_user(arg, core::mem::size_of::<SdInfo>())?;
                let info = SdInfo {
                    sectors: geom.sectors,
                    sector_size: SECTOR_SIZE as u32,
                    high_capacity: if geom.high_capacity { 1 } else { 0 },
                    reserved: 0,
                };
                unsafe {
                    core::ptr::write(arg as *mut SdInfo, info);
                }
                Ok(0)
            }
            SD_REINIT => {
                init()?;
                Ok(0)
            }
            _ => Err(KError::NotSupported),
        }
    }
}
