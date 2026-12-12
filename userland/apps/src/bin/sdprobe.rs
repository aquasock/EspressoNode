#![no_std]
#![no_main]

//! sdprobe -- prove the microSD card on the ASX00061 carrier talks SPI.
//!
//! This is stage A of the SD bring-up: it speaks the SD SPI protocol from
//! userland against /dev/spi0 and /dev/gpio, with no kernel driver and no
//! filesystem. If it can get through CMD0, CMD8 and ACMD41 and read block 0,
//! then the wiring, the translator direction and the bus sharing are all real,
//! and everything after that is software.
//!
//! It answers one question the schematic cannot: which of the three solder
//! jumpers is bridged. Card select on this carrier is not a fixed pin -- SJ1, SJ2
//! and SJ3 on sheet 1 route D4, D3 and D2 respectively onto one node that also
//! drives the U1 buffer enable, and all three pads look identical on the drawing.
//! So the probe tries each in turn and reports the one that answers.
//!
//! Wiring it assumes, read from the schematic and not guessed:
//!   SCLK D13 GPIO48   shared with the panel
//!   MOSI D11 GPIO38   shared with the panel
//!   MISO D12 GPIO47   card only, the panel has no MISO
//!   CS   D4/D3/D2 = GPIO 7/6/5, one jumper, also enables the U1 translator

use libc::{close, ioctl, open, print, println, sleep_ms};

const O_RDWR: u32 = 3;

const SPI_TRANSFER: u32 = 0;
const SPI_SET_FREQ: u32 = 1;

const GPIO_IOC_CONFIGURE: u32 = 0x4701;
const GPIO_IOC_WRITE: u32 = 0x4702;

/// Cards only accept commands at or below 400 kHz until initialisation finishes.
const SPI_INIT_HZ: u32 = 400_000;
/// Rate for bulk reads once the card is idle. The bus is initialised at 10 MHz;
/// this is deliberately below that, because the carrier's translator is a
/// unidirectional buffer rated well above either figure and the card is the part
/// that has to keep up over a 20 cm harness.
const SPI_DATA_HZ: u32 = 4_000_000;
/// What the kernel brought the bus up at. Restored on every exit path, because a
/// probe that leaves the shared bus at 400 kHz would silently slow the next user
/// of it -- and the display shares SCLK, so "the next user" is not hypothetical.
const SPI_DEFAULT_HZ: u32 = 10_000_000;

/// On the ASX00061 carrier the select was one of three solder jumpers, so this
/// probed D4, D3 and D2 at GPIO 7, 6 and 5. On the Waveshare ESP32-S3-LCD-1.47B
/// the socket is internal and select is D3 at GPIO 21, with no alternative, so
/// the same pin is tried three times rather than pretending there are choices.
const CS_CANDIDATES: [u8; 3] = [21, 21, 21];

const CMD0: u8 = 0;
const CMD8: u8 = 8;
const CMD17: u8 = 17;
const CMD55: u8 = 55;
const CMD58: u8 = 58;
const ACMD41: u8 = 41;

/// True once CMD58 has reported the card is high capacity.
///
/// This is not a detail that can be skipped: CMD17's argument is a *byte* address
/// on an SDSC card and a *sector number* on an SDHC/SDXC card. Sending the wrong
/// one is invisible on LBA 0 -- zero is zero either way -- and then silently reads
/// an unrelated sector for every address above it.
static mut CARD_SDHC: bool = false;

#[repr(C)]
struct SpiReq {
    buf_ptr: usize,
    len: usize,
}

fn spi_xfer(fd: i32, buf: &mut [u8]) -> bool {
    let req = SpiReq {
        buf_ptr: buf.as_mut_ptr() as usize,
        len: buf.len(),
    };
    ioctl(fd, SPI_TRANSFER, &req as *const SpiReq as usize) >= 0
}

fn spi_hz(fd: i32, hz: u32) -> bool {
    ioctl(fd, SPI_SET_FREQ, hz as usize) >= 0
}

fn cs_write(gfd: i32, pin: u8, high: bool) {
    let arg = (pin as usize) | if high { 1 << 8 } else { 0 };
    let _ = ioctl(gfd, GPIO_IOC_WRITE, arg);
}

fn cs_output(gfd: i32, pin: u8) -> bool {
    let arg = (pin as usize) | (1 << 8);
    ioctl(gfd, GPIO_IOC_CONFIGURE, arg) >= 0
}

/// Leaves a candidate pin high-impedance so it cannot fight the one under test.
///
/// This matters because the three jumpers share one net at the carrier. If more
/// than one were bridged, two GPIOs would be driving the same node, and a pin
/// left as an output holding one level would hold the select in whatever state
/// it was left in -- which is exactly how a probe ends up reporting a card on a
/// pin that is not connected to anything.
fn cs_release(gfd: i32, pin: u8) {
    let arg = pin as usize; // bit 8 clear = input
    let _ = ioctl(gfd, GPIO_IOC_CONFIGURE, arg);
}

/// Sends one command frame and returns R1, copying any trailing response bytes
/// into `extra`.
///
/// The whole frame goes out in one transfer with CS already low, then the reply
/// is hunted for in the returned bytes: a card may take a few clocks to answer,
/// and every byte before R1 reads as 0xFF because nothing is driving MISO. R1 is
/// simply the first byte with its top bit clear.
fn send_cmd(
    fd: i32,
    cmd: u8,
    arg: u32,
    crc: u8,
    extra_len: usize,
    extra: &mut [u8],
) -> u8 {
    let mut buf = [0xFFu8; 6 + 8 + 4];
    buf[0] = 0x40 | cmd;
    buf[1] = (arg >> 24) as u8;
    buf[2] = (arg >> 16) as u8;
    buf[3] = (arg >> 8) as u8;
    buf[4] = arg as u8;
    buf[5] = crc;

    let n = 6 + 8 + extra_len;
    if !spi_xfer(fd, &mut buf[..n]) {
        return 0xFF;
    }

    for i in 6..n {
        if buf[i] & 0x80 == 0 {
            for (j, slot) in extra.iter_mut().enumerate().take(extra_len) {
                *slot = buf.get(i + 1 + j).copied().unwrap_or(0xFF);
            }
            return buf[i];
        }
    }
    0xFF
}

/// CMD17 with CS held low across the command, the data token and the payload.
fn read_block(fd: i32, gfd: i32, pin: u8, sector: u32, out: &mut [u8; 512]) -> bool {
    cs_write(gfd, pin, false);
    let mut none = [0u8; 0];
    let arg = unsafe {
        if CARD_SDHC {
            sector
        } else {
            sector << 9
        }
    };
    let r1 = send_cmd(fd, CMD17, arg, 0xFF, 0, &mut none);
    if r1 != 0 {
        cs_write(gfd, pin, true);
        return false;
    }

    // Wait for the start token. A card that is still busy sends 0x00; anything
    // else with its top bit set and not 0xFF is an error token, which means the
    // block failed and retrying the wait would just spin.
    let mut ok = false;
    for _ in 0..100_000 {
        let mut b = [0xFFu8; 1];
        if !spi_xfer(fd, &mut b) {
            break;
        }
        if b[0] == 0xFE {
            ok = true;
            break;
        }
        if b[0] != 0xFF && b[0] != 0x00 {
            break;
        }
    }
    if !ok {
        cs_write(gfd, pin, true);
        return false;
    }

    let mut data = [0xFFu8; 512 + 2]; // payload plus its CRC, which is ignored
    let got = spi_xfer(fd, &mut data);
    cs_write(gfd, pin, true);
    // Eight clocks with CS high so the card can finish its internal work and
    // release MISO before the next command. Without this the second block read of
    // a session fails: the card is still driving the bus when the next command
    // frame starts, and the reply is missed. Measured, not assumed -- the first
    // read of a run succeeded and every later one did not until this was added.
    let mut idle = [0xFFu8; 1];
    let _ = spi_xfer(fd, &mut idle);
    if !got {
        return false;
    }
    out.copy_from_slice(&data[..512]);
    true
}

/// Runs the SD SPI initialisation against one candidate select pin.
///
/// Returns true only if the card reached idle-then-ready, so a false answer
/// means "no card on this select", not "the probe broke".
fn init_card(fd: i32, gfd: i32, pin: u8) -> bool {
    if !cs_output(gfd, pin) {
        return false;
    }
    cs_write(gfd, pin, true);
    sleep_ms(2);

    // At least 74 clocks with the card deselected, which is how a card powers up
    // into its native protocol before the first command can be understood.
    let mut wake = [0xFFu8; 10];
    if !spi_xfer(fd, &mut wake) {
        return false;
    }

    cs_write(gfd, pin, false);
    sleep_ms(1);
    let mut none = [0u8; 0];
    let r1 = send_cmd(fd, CMD0, 0, 0x95, 0, &mut none);
    cs_write(gfd, pin, true);
    if r1 != 0x01 {
        // 0xFF means nothing answered at all, which is the ordinary result for a
        // pin that is not the bridged one.
        return false;
    }

    // CMD8 tells a v2 card from a v1 one and confirms the voltage window. A v1
    // card answers the illegal-command bit instead, which this probe treats as a
    // card rather than a failure -- there is nothing here that needs >2 GB.
    cs_write(gfd, pin, false);
    let mut r7 = [0u8; 4];
    let r = send_cmd(fd, CMD8, 0x1AA, 0x87, 4, &mut r7);
    cs_write(gfd, pin, true);
    let v2 = r == 0x01 && r7[2] == 0x01 && r7[3] == 0xAA;

    if v2 {
        println!(
            "    CMD8 echo {:02x}{:02x}{:02x}{:02x} -> v2 card",
            r7[0], r7[1], r7[2], r7[3]
        );
    } else {
        println!("    CMD8 r1={:02x}, treating as v1", r);
    }

    // ACMD41 by way of CMD55, which is the app-command prefix. The card answers
    // 0x00 once it is out of idle; the loop is bounded because a card that never
    // leaves idle is broken and should be reported, not spun on.
    let mut ready = false;
    for _ in 0..100 {
        cs_write(gfd, pin, false);
        let _ = send_cmd(fd, CMD55, 0, 0xFF, 0, &mut none);
        cs_write(gfd, pin, true);
        sleep_ms(1);

        cs_write(gfd, pin, false);
        let r = send_cmd(fd, ACMD41, 0x4000_0000, 0xFF, 0, &mut none);
        cs_write(gfd, pin, true);
        sleep_ms(2);
        if r == 0x00 {
            ready = true;
            break;
        }
    }
    if !ready {
        println!("    ACMD41 never cleared");
        return false;
    }

    // CMD58 reads the OCR: bit 30 says the card is high capacity, which decides
    // whether addresses are bytes or 512-byte sectors.
    cs_write(gfd, pin, false);
    let mut ocr = [0u8; 4];
    let r = send_cmd(fd, CMD58, 0, 0xFF, 4, &mut ocr);
    cs_write(gfd, pin, true);
    if r == 0x00 {
        let raw = u32::from_be_bytes(ocr);
        let sdhc = raw & (1 << 30) != 0;
        unsafe {
            CARD_SDHC = sdhc;
        }
        println!(
            "    OCR {:08x} -> {}",
            raw,
            if sdhc {
                "SDHC/SDXC, sector addressed"
            } else {
                "SDSC, byte addressed"
            }
        );
    } else {
        println!("    CMD58 r1={:02x}", r);
    }
    true
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let sfd = open("/dev/spi0", O_RDWR);
    if sfd < 0 {
        println!("sdprobe: cannot open /dev/spi0");
        return 1;
    }
    let sfd = sfd as i32;
    let gfd = open("/dev/gpio", O_RDWR);
    if gfd < 0 {
        println!("sdprobe: cannot open /dev/gpio");
        let _ = close(sfd);
        return 1;
    }
    let gfd = gfd as i32;

    println!("sdprobe: SD SPI on SCLK D13 / MOSI D11 / MISO D12");

    if !spi_hz(sfd, SPI_INIT_HZ) {
        println!("sdprobe: cannot set {} Hz", SPI_INIT_HZ);
        let _ = close(gfd);
        let _ = close(sfd);
        return 1;
    }

    // Try each jumper candidate. The first one that completes initialisation is
    // the bridged pad; the others are reported so the result is not a guess.
    let mut found: Option<u8> = None;
    for &pin in CS_CANDIDATES.iter() {
        println!("  trying card select on GPIO{}", pin);
        for &other in CS_CANDIDATES.iter() {
            if other != pin {
                cs_release(gfd, other);
            }
        }
        if init_card(sfd, gfd, pin) {
            println!("  card ready on GPIO{}", pin);
            found = Some(pin);
            break;
        }
        println!("  no card on GPIO{}", pin);
    }

    let pin = match found {
        Some(p) => p,
        None => {
            println!("sdprobe: no card answered on any select pin");
            let _ = spi_hz(sfd, SPI_DEFAULT_HZ);
            let _ = close(gfd);
            let _ = close(sfd);
            return 2;
        }
    };
    let _ = spi_hz(sfd, SPI_DATA_HZ);

    // Block 0 is the filesystem's boot sector. Reading it is the proof that the
    // bus carries a real sector, not just command replies: 0x55AA is the FAT
    // signature and "FAT32" sits in the BPB's filesystem-type field.
    let mut sector0 = [0u8; 512];
    if !read_block(sfd, gfd, pin, 0, &mut sector0) {
        println!("sdprobe: block 0 read failed");
        let _ = spi_hz(sfd, SPI_DEFAULT_HZ);
        let _ = close(gfd);
        let _ = close(sfd);
        return 3;
    }

    let sig = u16::from_le_bytes([sector0[510], sector0[511]]);
    println!("  block 0: signature {:04x} (want aa55)", sig);

    // Sector 0 is not necessarily a filesystem boot sector. This card carries a
    // partition table, so 0x1BE holds four 16-byte entries and the FAT BPB lives
    // at the start of whichever entry is marked as a partition. Reporting the
    // filesystem-type string from offset 82 here would always read zeros on an
    // MBR, which says nothing.
    let mut boot_sec = sector0;
    let mut start_lba = 0u32;
    for i in 0..4 {
        let e = 446 + i * 16;
        if boot_sec[e + 4] == 0 {
            continue;
        }
        let lba = u32::from_le_bytes([
            boot_sec[e + 8],
            boot_sec[e + 9],
            boot_sec[e + 10],
            boot_sec[e + 11],
        ]);
        println!(
            "  partition {}: type {:02x} start LBA {}",
            i + 1,
            boot_sec[e + 4],
            lba
        );
        if start_lba == 0 && boot_sec[e + 4] != 0xEE {
            start_lba = lba;
        }
    }

    // Print the first bytes so the operator can see a sector that is not all
    // zeros or all 0xFF, which is what a misread bus returns.
    print!("  first 32 bytes:");
    for b in &sector0[..32] {
        print!(" {:02x}", b);
    }
    println!("");

    // Read the filesystem's own boot sector and check it against what the host
    // sees. The volume label is the strongest end-to-end proof available here:
    // it is text the operator put there, at a known offset, and a wrong sector,
    // a byte-order slip or a misread bus cannot produce it by accident.
    let mut bpb = [0u8; 512];
    if start_lba != 0 && read_block(sfd, gfd, pin, start_lba, &mut bpb) {
        let bytes_per_sector = u16::from_le_bytes([bpb[11], bpb[12]]);
        let sec_per_cluster = bpb[13];
        let clusters = sec_per_cluster as u32 * bytes_per_sector as u32;
        let label = &bpb[71..82];
        let label_str = core::str::from_utf8(label).unwrap_or("?").trim_end();
        let bs_sig = u16::from_le_bytes([bpb[510], bpb[511]]);
        println!(
            "  BPB at LBA {}: {} B/sector x {} = {} B/cluster, sig {:04x}",
            start_lba, bytes_per_sector, sec_per_cluster, clusters, bs_sig
        );
        println!("  volume label \"{}\"", label_str);
    } else {
        println!("  could not read the partition's boot sector");
    }

    let _ = spi_hz(sfd, SPI_DEFAULT_HZ);
    let _ = close(gfd);
    let _ = close(sfd);

    if sig == 0xAA55 {
        println!("sdprobe: PASS");
        0
    } else {
        println!("sdprobe: sector read but not a FAT boot sector");
        4
    }
}
