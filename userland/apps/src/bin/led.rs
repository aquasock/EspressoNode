#![no_std]
#![no_main]

//! Set the onboard RGB bead through `/dev/rgb0`.
//!
//! The bead is one WS2812B-class pixel on GPIO 38, driven by RMT in the
//! kernel. This tool only packs a colour and hands it to the driver; `status`
//! prints the driver's register readback, which is the first thing to read if
//! the bead does not change.

use libc::{arg, close, ioctl, open, print, println, read};

const O_RDONLY: u32 = 1;

// Mirrors kernel/src/drivers/rgb.rs. The ioctl ABI is the device's, not this
// program's, so the numbers are repeated rather than shared.
const RGB_IOC_SET: u32 = 0x5201;
const RGB_IOC_GET: u32 = 0x5202;
const RGB_IOC_OFF: u32 = 0x5203;
const RGB_IOC_HEARTBEAT: u32 = 0x5204;

fn usage() {
    println!("Usage: led <r> <g> <b> | led #RRGGBB | led <off|get|status> | led heartbeat <on|off>");
    println!("  <r> <g> <b>    set the bead, each channel 0-255");
    println!("  #RRGGBB        set the bead from a hex colour");
    println!("  off            turn the bead off");
    println!("  get            print the last colour sent");
    println!("  status         driver state, RMT register readback and heartbeat");
    println!("  heartbeat on   resume the status heartbeat");
    println!("  heartbeat off  stop it and leave the bead off");
    println!("Setting a colour or turning the bead off pauses the heartbeat.");
}

fn show_status() -> i32 {
    let fd = open("/dev/rgb0", O_RDONLY);
    if fd < 0 {
        println!("led: cannot open /dev/rgb0");
        return 1;
    }
    let mut buf = [0u8; 2048];
    let n = read(fd as i32, &mut buf);
    close(fd as i32);
    if n > 0 {
        print!("{}", core::str::from_utf8(&buf[..n as usize]).unwrap_or(""));
        0
    } else {
        println!("led: empty read from /dev/rgb0");
        1
    }
}

fn do_ioctl(cmd: u32, val: usize) -> isize {
    let fd = open("/dev/rgb0", O_RDONLY);
    if fd < 0 {
        println!("led: cannot open /dev/rgb0");
        return -1;
    }
    let rc = ioctl(fd as i32, cmd, val);
    close(fd as i32);
    rc
}

fn set(rgb: u32) -> i32 {
    let rc = do_ioctl(RGB_IOC_SET, rgb as usize);
    if rc < 0 {
        println!("led: set failed ({})", rc);
        1
    } else {
        0
    }
}

fn parse_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok()
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc == 3 && unsafe { arg(argv, 1) } == "heartbeat" {
        let on = match unsafe { arg(argv, 2) } {
            "on" => 1,
            "off" => 0,
            other => {
                println!("led: heartbeat takes on or off, not '{}'", other);
                return 1;
            }
        };
        let rc = do_ioctl(RGB_IOC_HEARTBEAT, on);
        if rc < 0 {
            println!("led: heartbeat failed ({})", rc);
            return 1;
        }
        return 0;
    }
    if argc == 4 {
        let mut rgb: u32 = 0;
        for i in 1..4 {
            let s = unsafe { arg(argv, i) };
            match s.parse::<u8>() {
                Ok(v) => rgb = (rgb << 8) | v as u32,
                Err(_) => {
                    println!("led: '{}' is not a channel value 0-255", s);
                    return 1;
                }
            }
        }
        return set(rgb);
    }
    if argc != 2 {
        usage();
        return 1;
    }
    match unsafe { arg(argv, 1) } {
        "off" => {
            let rc = do_ioctl(RGB_IOC_OFF, 0);
            if rc < 0 {
                println!("led: off failed ({})", rc);
                1
            } else {
                0
            }
        }
        "get" => {
            let rc = do_ioctl(RGB_IOC_GET, 0);
            if rc < 0 {
                println!("led: get failed ({})", rc);
                return 1;
            }
            let v = rc as u32;
            println!("#{:06x}  r={} g={} b={}", v, (v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff);
            0
        }
        "status" => show_status(),
        "help" | "--help" | "-h" => {
            usage();
            0
        }
        other => match parse_hex(other) {
            Some(rgb) => set(rgb),
            None => {
                println!("led: unknown command '{}'", other);
                usage();
                1
            }
        },
    }
}
