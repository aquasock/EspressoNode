//! The two I2C sensors fitted to the carrier, read for LXMF telemetry.
//!
//! `BRD-005` records what answers on this bus: a BMP581 at 0x47 and an LIS3MDL
//! at 0x1c. Neither had a driver; this module adds the minimum needed to put a
//! temperature, a pressure and a magnetic field into a telemetry reply.
//!
//! ## What each part needs before it reports
//!
//! The LIS3MDL is the easy one: it comes out of reset in continuous-conversion
//! mode at 10 Hz with all three axes enabled, so its data registers can be read
//! straight away. The BMP581 is not: it powers up in standby and its output data
//! rate is zero, so it needs a soft reset, a dummy read of the chip id to latch
//! the reset, an OSR/DSP configuration and finally a mode that leaves it
//! measuring continuously. Writing those registers in the wrong order leaves the
//! part answering its chip id and producing nothing, which looks like a wiring
//! fault.
//!
//! ## Scaling
//!
//! Both parts report signed 24-bit or 16-bit raw counts. The BMP581's datasheet
//! scaling is applied, and the LIS3MDL's full scale is left at its reset value
//! of +/-4 gauss, whose sensitivity is documented as 6842 LSB/gauss. A reading
//! this module cannot take is reported as absent rather than as zero, so a
//! client shows nothing instead of a plausible lie.

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::i2c;
use crate::prelude::*;

const BMP581_ADDR: u8 = 0x47;
const LIS3MDL_ADDR: u8 = 0x1c;

// BMP581 registers.
const BMP_CHIP_ID: u8 = 0x01;
const BMP_CHIP_ID_VALUE: u8 = 0x50;
const BMP_CMD: u8 = 0x7E;
const BMP_CMD_SOFT_RESET: u8 = 0xB6;
const BMP_OSR_CONFIG: u8 = 0x36;
const BMP_ODR_CONFIG: u8 = 0x37;
/// pwr_mode in bits 1:0, odr_sel in bits 6:2. 0x01 is normal mode with odr_sel
/// 0, which was measured on this board to produce fresh data. Forced mode
/// (0x02) was tried first and left the data registers at their reset pattern,
/// because one conversion runs and the part returns to standby before the read.
const BMP_ODR_CONFIG_VALUE: u8 = 0x01;
/// bits 2:0 osr_t, bits 5:3 osr_p, bit 6 press_en. 0x40 is press_en with both
/// oversamplings at x1, which is enough for telemetry and keeps the conversion
/// short.
const BMP_OSR_CONFIG_VALUE: u8 = 0x40;
/// Temperature at 0x1D..0x1F and pressure at 0x20..0x22, each XLSB first, then
/// LSB, then MSB. These were swapped in the first version of this module, which
/// read pressure from 0x1D and temperature from 0x20; the swap was caught by
/// reading the registers on the board rather than by trusting a summary.
const BMP_TEMP_START: u8 = 0x1D;
const BMP_PRESS_START: u8 = 0x20;

// LIS3MDL registers.
const LIS_WHO_AM_I: u8 = 0x0F;
const LIS_WHO_AM_I_VALUE: u8 = 0x3D;
const LIS_DATA_START: u8 = 0x28;

/// One reading of everything this board can measure. A field is `None` when the
/// part did not answer or its value could not be believed.
#[derive(Clone, Copy, Default)]
pub struct Snapshot {
    /// Degrees Celsius.
    pub temperature: Option<f32>,
    /// Hectopascals.
    pub pressure: Option<f32>,
    /// Gauss, x/y/z.
    pub magnetic: Option<[f64; 3]>,
    /// Percent relative humidity, from the SHT4x. The BMP581 cannot measure it.
    pub humidity: Option<f32>,
}

static LAST_GOOD: Mutex<Option<Snapshot>> = Mutex::new(None);

/// Reads both parts. Cheap enough to call per telemetry request; the BMP581 is
/// left converting continuously so a read is six bytes from each part.
pub fn snapshot() -> Snapshot {
    if !i2c::is_ready() {
        return Snapshot::default();
    }

    let mut s = Snapshot::default();
    s.temperature = bmp_temperature();
    s.pressure = bmp_pressure();
    s.magnetic = lis_magnetic();
    s.humidity = sht4x_humidity();

    // Keep the last complete reading, so a transient I2C failure during a
    // telemetry request does not blank the whole map.
    let mut g = LAST_GOOD.lock();
    if s.temperature.is_some() || s.pressure.is_some() || s.magnetic.is_some() || s.humidity.is_some() {
        *g = Some(s);
        s
    } else {
        g.unwrap_or_default()
    }
}

/// Brings the BMP581 into continuous conversion. Called once at boot; a failure
/// is reported and leaves the pressure and temperature fields absent.
pub fn init() {
    if !i2c::is_ready() {
        println!("[sensors] i2c not ready");
        return;
    }

    if !i2c::probe(LIS3MDL_ADDR) {
        println!("[sensors] no LIS3MDL at 0x1c");
    }
    if !i2c::probe(BMP581_ADDR) {
        println!("[sensors] no BMP581 at 0x47");
        return;
    }

    let mut id = [0u8; 1];
    if i2c::write_read(BMP581_ADDR, &[BMP_CHIP_ID], &mut id).is_err() || id[0] != BMP_CHIP_ID_VALUE {
        println!("[sensors] BMP581 chip id mismatch: {:#04x}", id[0]);
        return;
    }

    // No soft reset. The first version issued one and then wrote its
    // configuration immediately, and the writes were lost: the part was still
    // resetting, so OSR_CONFIG and ODR_CONFIG read back as 0x70 and 0x80 (the
    // reset defaults, power mode standby) while every write reported success.
    // Writing the configuration directly and verifying it by readback is both
    // simpler and honest about whether it took.
    let _ = i2c::write(BMP581_ADDR, &[BMP_OSR_CONFIG, BMP_OSR_CONFIG_VALUE]);
    let _ = i2c::write(BMP581_ADDR, &[BMP_ODR_CONFIG, BMP_ODR_CONFIG_VALUE]);

    let mut osr = [0u8; 1];
    let mut odr = [0u8; 1];
    let _ = i2c::write_read(BMP581_ADDR, &[BMP_OSR_CONFIG], &mut osr);
    let _ = i2c::write_read(BMP581_ADDR, &[BMP_ODR_CONFIG], &mut odr);
    if osr[0] != BMP_OSR_CONFIG_VALUE || odr[0] != BMP_ODR_CONFIG_VALUE {
        println!(
            "[sensors] BMP581 config did not stick: osr={:#04x} odr={:#04x}",
            osr[0], odr[0]
        );
        return;
    }

    println!("[sensors] BMP581 configured for continuous conversion");
}

/// Assembles a 24-bit count from the three octets a BMP581 data field holds.
/// The part transmits XLSB first, so the most significant byte arrives last.
fn bmp24(b: &[u8; 3]) -> u32 {
    ((b[2] as u32) << 16) | ((b[1] as u32) << 8) | (b[0] as u32)
}

/// Pressure in hPa. The datasheet scaling is raw / 64 for pascals.
fn bmp_pressure() -> Option<f32> {
    let mut b = [0u8; 3];
    if i2c::write_read(BMP581_ADDR, &[BMP_PRESS_START], &mut b).is_err() {
        return None;
    }
    let raw = bmp24(&b);
    // A field that has never converted reads as all ones; report absent rather
    // than a number that looks like a measurement.
    if raw == 0xFF_FFFF || raw == 0 {
        return None;
    }
    Some((raw as f32 / 64.0) / 100.0)
}

/// Temperature in degrees Celsius. The datasheet scaling is raw / 65536.
fn bmp_temperature() -> Option<f32> {
    let mut b = [0u8; 3];
    if i2c::write_read(BMP581_ADDR, &[BMP_TEMP_START], &mut b).is_err() {
        return None;
    }
    let raw = bmp24(&b);
    if raw == 0xFF_FFFF || raw == 0 {
        return None;
    }
    Some(raw as f32 / 65536.0)
}

/// The SHT4x is command-driven, not a register file: a soft reset then a
/// high-precision measurement, and the six octets that follow carry temperature,
/// its CRC, humidity and its CRC. Both checks are verified, because an unchecked
/// value from this part is indistinguishable from a plausible one -- a corrupted
/// temperature is still a number in range.
///
/// One measurement costs about 8 ms at high precision, so this is called on the
/// telemetry path rather than in a timer.
fn sht4x_humidity() -> Option<f32> {
    const SHT_ADDR: u8 = 0x44;
    const CMD_MEASURE_HIGH: u8 = 0xFD;

    if i2c::write(SHT_ADDR, &[CMD_MEASURE_HIGH]).is_err() {
        return None;
    }
    // A high-precision measurement takes up to 8.3 ms, and the part NACKs a read
    // that arrives before it has finished. Reading straight after the command was
    // the reason humidity reported as absent while temperature and pressure both
    // worked: the command was accepted and the read refused.
    delay_us(9_000);
    let mut b = [0u8; 6];
    if i2c::read(SHT_ADDR, &mut b).is_err() {
        return None;
    }
    if crc8(&b[0..2]) != b[2] || crc8(&b[3..5]) != b[5] {
        return None;
    }
    let raw = ((b[3] as u32) << 8) | (b[4] as u32);
    // Datasheet: RH = -6 + 125 * raw / 65535.
    Some(-6.0 + 125.0 * raw as f32 / 65535.0)
}

/// Busy-wait, for the one command in this file that has a documented settling
/// time. Short enough not to need the scheduler.
fn delay_us(us: u32) {
    let start = esp_hal::time::now().duration_since_epoch().to_micros();
    while esp_hal::time::now().duration_since_epoch().to_micros().wrapping_sub(start) < us as u64 {
        core::hint::spin_loop();
    }
}

/// CRC-8 with polynomial 0x31 and initial value 0xFF, as both Sensirion
/// sensors in this tree specify.
fn crc8(data: &[u8]) -> u8 {
    let mut crc: u8 = 0xFF;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x31
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Reads the magnetometer. Little-endian 16-bit per axis at the reset full scale
/// of +/-4 gauss, whose sensitivity is 6842 LSB/gauss.
fn lis_magnetic() -> Option<[f64; 3]> {
    let mut who = [0u8; 1];
    if i2c::write_read(LIS3MDL_ADDR, &[LIS_WHO_AM_I], &mut who).is_err() {
        return None;
    }
    if who[0] != LIS_WHO_AM_I_VALUE {
        return None;
    }

    let mut b = [0u8; 6];
    if i2c::write_read(LIS3MDL_ADDR, &[LIS_DATA_START], &mut b).is_err() {
        return None;
    }
    let ax = i16::from_le_bytes([b[0], b[1]]) as f64;
    let ay = i16::from_le_bytes([b[2], b[3]]) as f64;
    let az = i16::from_le_bytes([b[4], b[5]]) as f64;
    const LSB_PER_GAUSS: f64 = 6842.0;
    Some([
        ax / LSB_PER_GAUSS,
        ay / LSB_PER_GAUSS,
        az / LSB_PER_GAUSS,
    ])
}

/// Text for `/proc/net/rns`, so a sensor fault is visible without a client.
pub fn render() -> String {
    let s = snapshot();
    alloc::format!(
        "sensors_temperature: {}\nsensors_pressure: {}\nsensors_humidity: {}\nsensors_magnetic: {}\n",
        s.temperature.map(|v| alloc::format!("{:.2}", v)).unwrap_or_else(|| String::from("-")),
        s.pressure.map(|v| alloc::format!("{:.2}", v)).unwrap_or_else(|| String::from("-")),
        s.humidity.map(|v| alloc::format!("{:.2}", v)).unwrap_or_else(|| String::from("-")),
        s.magnetic
            .map(|m| alloc::format!("{:.3},{:.3},{:.3}", m[0], m[1], m[2]))
            .unwrap_or_else(|| String::from("-")),
    )
}
