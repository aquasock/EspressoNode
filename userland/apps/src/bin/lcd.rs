#![no_std]
#![no_main]

//! Drive the onboard ST7789 panel through `/dev/lcd0`.
//!
//! The glass cannot be probed -- no MISO, no readable ID, no readable GRAM -- so
//! every verb here produces something a person has to look at. `info` is the only
//! one that reports anything machine-checkable, and it only reports what the
//! driver was told, not what the panel did.

use libc::{arg, close, ioctl, open, print, println, read, write};

const O_RDONLY: u32 = 1;
const O_WRONLY: u32 = 2;

// Mirrors kernel/src/drivers/st7789.rs.
const LCD_IOC_FILL: u32 = 0x4C01;
const LCD_IOC_BANDS: u32 = 0x4C02;
const LCD_IOC_INFO: u32 = 0x4C03;
const LCD_IOC_BACKLIGHT: u32 = 0x4C04;
const LCD_IOC_CHARS: u32 = 0x4C05;
const LCD_IOC_SPI_HZ: u32 = 0x4C06;
const LCD_IOC_SPI_GET: u32 = 0x4C07;

fn usage() {
    println!("Usage: lcd <info|bands|fill RRGGBB|on|off>");
    println!("  info         geometry and pin assignment");
    println!("  bands        reset, init, and draw five colour bands");
    println!("  fill RRGGBB  fill the whole panel with a colour");
    println!("  on | off     backlight");
    println!("  chars        fill the grid with printable ASCII (legibility test)");
    println!("  spi          report the panel's SPI clock");
    println!("  spi N        set the SPI clock to N Hz (8000000 to 80000000)");
}

/// Decimal only, so a stray `0x` is an error rather than a surprise.
fn parse_u32(s: &str) -> Option<u32> {
    let mut v: u32 = 0;
    for b in s.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add((b - b'0') as u32)?;
    }
    if v == 0 {
        None
    } else {
        Some(v)
    }
}

fn parse_hex(s: &str) -> Option<usize> {
    if s.len() != 6 {
        return None;
    }
    let mut v: usize = 0;
    for b in s.bytes() {
        let d = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return None,
        };
        v = (v << 4) | d as usize;
    }
    Some(v)
}

/// Packs 8-bit RGB into the RGB565 word the panel expects.
fn to_565(rgb: usize) -> usize {
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)
}

fn query(cmd: u32, val: usize) -> isize {
    let fd = open("/dev/lcd0", O_RDONLY);
    if fd < 0 {
        println!("lcd: cannot open /dev/lcd0");
        return -1;
    }
    let rc = ioctl(fd as i32, cmd, val);
    close(fd as i32);
    rc
}

fn send(cmd: &str) -> isize {
    let fd = open("/dev/lcd0", O_WRONLY);
    if fd < 0 {
        println!("lcd: cannot open /dev/lcd0");
        return -1;
    }
    let n = write(fd as i32, cmd.as_bytes());
    close(fd as i32);
    n
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc < 2 {
        usage();
        return 1;
    }

    match unsafe { arg(argv, 1) } {
        "info" => {
            let fd = open("/dev/lcd0", O_RDONLY);
            if fd < 0 {
                println!("lcd: cannot open /dev/lcd0");
                return 1;
            }
            let mut buf = [0u8; 320];
            let n = read(fd as i32, &mut buf);
            close(fd as i32);
            if n > 0 {
                print!("{}", core::str::from_utf8(&buf[..n as usize]).unwrap_or(""));
                0
            } else {
                println!("lcd: empty read");
                1
            }
        }
        "bands" => {
            let rc = query(LCD_IOC_BANDS, 0);
            if rc < 0 {
                println!("lcd: bands failed ({})", rc);
                1
            } else {
                println!("lcd: bands drawn -- look at the panel");
                0
            }
        }
        "fill" => {
            if argc < 3 {
                println!("Usage: lcd fill RRGGBB");
                return 1;
            }
            let s = unsafe { arg(argv, 2) };
            let rgb = match parse_hex(s) {
                Some(v) => v,
                None => {
                    println!("lcd: '{}' is not six hex digits", s);
                    return 1;
                }
            };
            let rc = query(LCD_IOC_FILL, to_565(rgb));
            if rc < 0 {
                println!("lcd: fill failed ({})", rc);
                1
            } else {
                println!("lcd: filled with #{:06x}", rgb);
                0
            }
        }
        "chars" => {
            let rc = query(LCD_IOC_CHARS, 0);
            if rc < 0 {
                println!("lcd: chars failed ({})", rc);
                1
            } else {
                println!("lcd: char grid drawn -- look at the panel");
                0
            }
        }
        "spi" => {
            if argc > 2 {
                let arg1 = unsafe { arg(argv, 2) };
                let hz = match parse_u32(arg1) {
                    Some(v) => v,
                    None => {
                        println!("lcd: '{}' is not a number", arg1);
                        return 1;
                    }
                };
                let rc = query(LCD_IOC_SPI_HZ, hz as usize);
                if rc < 0 {
                    println!("lcd: set clock failed ({})", rc);
                    1
                } else {
                    println!("lcd: SPI clock now {} Hz", rc);
                    0
                }
            } else {
                let rc = query(LCD_IOC_SPI_GET, 0);
                if rc < 0 {
                    println!("lcd: read clock failed ({})", rc);
                    1
                } else {
                    println!("lcd: SPI clock {} Hz", rc);
                    0
                }
            }
        }
        "on" | "off" => {
            let on = unsafe { arg(argv, 1) } == "on";
            let rc = query(LCD_IOC_BACKLIGHT, if on { 1 } else { 0 });
            if rc < 0 {
                println!("lcd: backlight failed ({})", rc);
                1
            } else {
                println!("lcd: backlight {}", if on { "on" } else { "off" });
                0
            }
        }
        "help" | "--help" | "-h" => {
            usage();
            0
        }
        other => {
            println!("lcd: unknown command '{}'", other);
            usage();
            1
        }
    }
}
