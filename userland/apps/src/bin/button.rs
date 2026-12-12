#![no_std]
#![no_main]

//! Read the onboard BOOT button through `/dev/btn0`.
//!
//! Presses are counted by the driver rather than sampled here, so `count`
//! reports presses that happened while nobody was watching. That matters on
//! this hardware: a press measured as short as 90 ms is easy to miss if the
//! only observation is a level read after the fact.

use libc::{arg, close, ioctl, open, print, println, read, write};

const O_RDONLY: u32 = 1;
const O_WRONLY: u32 = 2;

// Mirrors kernel/src/drivers/button.rs. The ioctl ABI is the device's, not
// this program's, so the numbers are repeated rather than shared.
const BTN_IOC_READ: u32 = 0x4201;
const BTN_IOC_PRESSES: u32 = 0x4202;
const BTN_IOC_STATUS: u32 = 0x4203;
const BTN_IOC_CLEAR: u32 = 0x4204;

fn usage() {
    println!("Usage: button <status|read|count|clear>");
    println!("  status   state, press and release counts, last press time");
    println!("  read     debounced level, 1 while held");
    println!("  count    presses since boot or the last clear");
    println!("  clear    reset the counters");
}

fn show_status() -> i32 {
    let fd = open("/dev/btn0", O_RDONLY);
    if fd < 0 {
        println!("button: cannot open /dev/btn0");
        return 1;
    }
    let mut buf = [0u8; 192];
    let n = read(fd as i32, &mut buf);
    close(fd as i32);
    if n > 0 {
        let s = core::str::from_utf8(&buf[..n as usize]).unwrap_or("");
        print!("{}", s);
        0
    } else {
        println!("button: empty read from /dev/btn0");
        1
    }
}

fn ioctl_query(cmd: u32) -> isize {
    let fd = open("/dev/btn0", O_RDONLY);
    if fd < 0 {
        println!("button: cannot open /dev/btn0");
        return -1;
    }
    let rc = ioctl(fd as i32, cmd, 0);
    close(fd as i32);
    rc
}

fn send_cmd(cmd: &str) -> i32 {
    let fd = open("/dev/btn0", O_WRONLY);
    if fd < 0 {
        println!("button: cannot open /dev/btn0 for writing");
        return 1;
    }
    let n = write(fd as i32, cmd.as_bytes());
    close(fd as i32);
    if n > 0 {
        0
    } else {
        println!("button: write command failed");
        1
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc < 2 {
        usage();
        return 1;
    }

    match unsafe { arg(argv, 1) } {
        "status" => show_status(),
        "read" => {
            let rc = ioctl_query(BTN_IOC_READ);
            if rc < 0 {
                println!("button: read failed ({})", rc);
                return 1;
            }
            println!("{}", rc);
            0
        }
        "count" => {
            // Ask for the packed status so the level and the count come from
            // one observation: two separate calls could disagree if a press
            // landed between them.
            let rc = ioctl_query(BTN_IOC_STATUS);
            if rc < 0 {
                println!("button: status failed ({})", rc);
                return 1;
            }
            let presses = (rc as usize) >> 8;
            let pressed = (rc as usize) & 1;
            if pressed == 1 {
                println!("{} (held)", presses);
            } else {
                println!("{}", presses);
            }
            0
        }
        "clear" => {
            // Clear goes through ioctl only. The text channel carries verbs
            // for the other device nodes, but here the ioctl is the precise
            // operation and doing both would be two paths to one effect.
            let rc = ioctl_query(BTN_IOC_CLEAR);
            if rc < 0 {
                println!("button: clear failed ({})", rc);
                1
            } else {
                println!("button: counters cleared");
                0
            }
        }
        "help" | "--help" | "-h" => {
            usage();
            0
        }
        other => {
            println!("button: unknown command '{}'", other);
            usage();
            1
        }
    }
}
