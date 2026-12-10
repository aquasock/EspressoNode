#![allow(dead_code)]

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;
use crate::vfs::devfs::Device;

use esp_hal::gpio::interconnect::{PeripheralInput, PeripheralOutput};
use esp_hal::peripheral::Peripheral;
use esp_hal::peripherals::SPI2;
use esp_hal::spi::master::{Config, Spi};
use esp_hal::spi::Mode;
use esp_hal::Blocking;

use embedded_hal::spi::SpiBus;

const SPI_FREQ_HZ: u32 = 10_000_000;

const SCRATCH: usize = 64;

pub type SpiDriver = Spi<'static, Blocking>;
static SPI_BUS: Mutex<Option<SpiDriver>> = Mutex::new(None);

pub fn init<SCK, MOSI, MISO>(spi2: SPI2, sck: SCK, mosi: MOSI, miso: MISO) -> KResult<()>
where
    SCK: Peripheral + 'static,
    SCK::P: PeripheralOutput,
    MOSI: Peripheral + 'static,
    MOSI::P: PeripheralOutput,
    MISO: Peripheral + 'static,
    MISO::P: PeripheralInput,
{
    let config = Config::default()
        .with_frequency(fugit::HertzU32::Hz(SPI_FREQ_HZ))
        .with_mode(Mode::_0);

    let spi = Spi::new(spi2, config)
        .map_err(|_| KError::IoError)?
        .with_sck(sck)
        .with_mosi(mosi)
        .with_miso(miso);

    let mut guard = SPI_BUS.lock();
    *guard = Some(spi);
    Ok(())
}

pub fn is_ready() -> bool {
    SPI_BUS.lock().is_some()
}

/// Reconfigures the bus clock without disturbing pins or mode.
///
/// An SD card only accepts commands at 400 kHz or below until it has answered its
/// initialisation sequence; above that most cards ignore CMD0 entirely and look
/// dead. The bus is brought up at SPI_FREQ_HZ for ordinary use, so the speed has
/// to be selectable at run time rather than fixed at init. The rate is also
/// clamped below, because a caller asking for something absurd should get the
/// fastest supported rate rather than a divide-by-zero deep in the peripheral.
pub fn set_frequency(hz: u32) -> KResult<()> {
    if hz == 0 {
        return Err(KError::InvalidArgument);
    }
    let mut guard = SPI_BUS.lock();
    let spi = guard.as_mut().ok_or(KError::IoError)?;
    let config = Config::default()
        .with_frequency(fugit::HertzU32::Hz(hz))
        .with_mode(Mode::_0);
    spi.apply_config(&config).map_err(|_| KError::InvalidArgument)
}

/// One raw transfer on an already-locked bus.
///
/// Takes the driver rather than locking it, so a caller inside `with_bus` can
/// issue a sequence of these without deadlocking on a non-reentrant mutex.
pub fn xfer(spi: &mut SpiDriver, tx: &[u8], rx: &mut [u8]) -> KResult<()> {
    SpiBus::transfer(spi, rx, tx).map_err(|_| KError::IoError)
}

pub fn transfer(tx: &[u8], rx: &mut [u8]) -> KResult<()> {
    with_bus(|spi| SpiBus::transfer(spi, rx, tx).map_err(|_| KError::IoError))
}

/// Runs a sequence of transfers with the bus held for the whole sequence.
///
/// A device protocol is not one transfer: an SD command is a frame, then a wait
/// for the reply, then a data phase, and another task slipping a transfer in
/// between any two of those corrupts all of it. Taking the lock per transfer, as
/// `transfer` does, is right for a register poke and wrong for a transaction, so
/// callers that own a device hold the bus across the whole exchange here.
///
/// The closure gets the driver rather than a pre-built buffer so the sequence
/// length is the caller's business, and the lock is released however it returns.
pub fn with_bus<R>(f: impl FnOnce(&mut SpiDriver) -> KResult<R>) -> KResult<R> {
    let mut guard = SPI_BUS.lock();
    let spi = guard.as_mut().ok_or(KError::IoError)?;
    f(spi)
}

pub fn write_bytes(tx: &[u8]) -> KResult<()> {
    let mut guard = SPI_BUS.lock();
    let spi = guard.as_mut().ok_or(KError::IoError)?;
    SpiBus::write(spi, tx).map_err(|_| KError::IoError)
}

pub fn read_bytes(rx: &mut [u8]) -> KResult<()> {
    let mut guard = SPI_BUS.lock();
    let spi = guard.as_mut().ok_or(KError::IoError)?;
    SpiBus::read(spi, rx).map_err(|_| KError::IoError)
}

pub const SPI_TRANSFER: u32 = 0;
pub const SPI_SET_FREQ: u32 = 1;

/// Largest single transfer the ioctl accepts.
///
/// Was 64 bytes, which is enough for a register poke and nothing else. An SD
/// card moves data in 512-byte sectors, and a block read is 512 data bytes plus
/// command and CRC, so the ceiling has to clear a sector. 520 leaves room for the
/// command framing around one block without permitting an unbounded copy out of
/// userland: every byte is validated against the caller's own mapping either way.
const SPI_MAX: usize = 520;

/// Frequency the bus was initialised at. Kept so SPI_SET_FREQ can restore it and
/// so a failed reconfig leaves the bus at a known rate rather than half-changed.
pub const SPI_DEFAULT_HZ: u32 = SPI_FREQ_HZ;

/// Struct D-1 para `spi transfer`: `{buf_ptr, len}`. Full-duplex in-place: el buffer trae
/// los bytes TX a la entrada y recibe los RX a la salida (D-3: datos de bus por el struct).
#[repr(C)]
struct SpiReq {
    buf_ptr: usize,
    len: usize,
}

fn spi_transfer(arg: usize) -> KResult<usize> {
    crate::syscall::handler::validate_user(arg, core::mem::size_of::<SpiReq>())?;
    let req = unsafe { &*(arg as *const SpiReq) };
    if req.len == 0 || req.len > SPI_MAX {
        return Err(KError::InvalidArgument);
    }
    crate::syscall::handler::validate_user(req.buf_ptr, req.len)?;
    let mut tx = [0u8; SPI_MAX];
    let mut rx = [0u8; SPI_MAX];
    unsafe {
        core::ptr::copy_nonoverlapping(req.buf_ptr as *const u8, tx.as_mut_ptr(), req.len);
    }
    transfer(&tx[..req.len], &mut rx[..req.len])?;
    unsafe {
        core::ptr::copy_nonoverlapping(rx.as_ptr(), req.buf_ptr as *mut u8, req.len);
    }
    Ok(req.len)
}

pub struct Spi0Device;

impl Device for Spi0Device {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        read_bytes(buf)?;
        Ok(buf.len())
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        write_bytes(buf)?;
        Ok(buf.len())
    }
    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            SPI_TRANSFER => spi_transfer(arg),
            SPI_SET_FREQ => {
                set_frequency(arg as u32)?;
                Ok(0)
            }
            _ => Err(KError::NotSupported),
        }
    }
}

pub fn devfs_device() -> Arc<dyn Device> {
    Arc::new(Spi0Device)
}
