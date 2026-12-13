#![no_std]
#![no_main]

use libc::{arg, close, ioctl, open, print, println, read, write};

const O_RDONLY: u32 = 1;
const O_WRONLY: u32 = 2;

fn show_status() -> i32 {
    let fd = open("/dev/gpio", O_RDONLY);
    if fd < 0 {
        println!("gpio: cannot open /dev/gpio");
        return 1;
    }
    let mut buf = [0u8; 128];
    let n = read(fd as i32, &mut buf);
    close(fd as i32);
    if n > 0 {
        let s = core::str::from_utf8(&buf[..n as usize]).unwrap_or("");
        print!("{}", s);
        0
    } else {
        println!("gpio: empty read from /dev/gpio");
        1
    }
}

/// Writes one command to `/dev/gpio` and returns the kernel's own result: a
/// byte count on success or a negative errno on refusal. The distinction is
/// kept because a refusal has a cause worth naming, and this app used to print
/// one generic message for every one of them.
fn send_cmd(cmd: &str) -> isize {
    let fd = open("/dev/gpio", O_WRONLY);
    if fd < 0 {
        println!("gpio: cannot open /dev/gpio for writing");
        return fd as isize;
    }
    let n = write(fd as i32, cmd.as_bytes());
    close(fd as i32);
    n
}

const EPERM: isize = -13;
const EINVAL: isize = -22;

/// Turns a refused command into the reason the kernel gave for refusing it.
/// A pin in input mode is the common case and the one that used to surface as
/// "write command failed", which named neither the pin nor the remedy.
fn explain_failure(verb: &str, pin: u8, rc: isize) -> i32 {
    if rc == EPERM {
        println!(
            "gpio: {} {} refused: pin {} is not an output -- run 'gpio mode {} out' first",
            verb, pin, pin, pin
        );
    } else if rc == EINVAL {
        println!("gpio: {} {} refused: kernel rejected the command", verb, pin);
    } else {
        println!("gpio: {} {} failed ({})", verb, pin, rc);
    }
    1
}

/// Parses and range-checks a pin before the command is built, so a typo is
/// reported here instead of being sent as a request the kernel has to refuse.
fn parse_pin(s: &str) -> Option<u8> {
    match s.parse::<u8>() {
        Ok(pin) if pin <= 48 => Some(pin),
        _ => None,
    }
}

fn push_u8(buf: &mut [u8], pos: &mut usize, v: u8) {
    if v >= 10 {
        buf[*pos] = b'0' + v / 10;
        *pos += 1;
    }
    buf[*pos] = b'0' + v % 10;
    *pos += 1;
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc < 2 {
        println!("Usage: gpio <mode|write|read|toggle|status> [pin] [val]");
        println!("Try 'gpio help' for more information.");
        return 1;
    }

    let verb = unsafe { arg(argv, 1) };
    match verb {
        "status" => show_status(),
        "mode" => {
            if argc < 4 {
                println!("Usage: gpio mode <pin> <in|out>");
                return 1;
            }
            let pin_s = unsafe { arg(argv, 2) };
            let mode = unsafe { arg(argv, 3) };
            let pin = match parse_pin(pin_s) {
                Some(p) => p,
                None => {
                    println!("gpio: bad pin '{}' (valid: 0 to 48)", pin_s);
                    return 1;
                }
            };
            // The direction is checked here so a typo is named as a typo
            // rather than sent on and refused by the kernel.
            let dir: &[u8] = match mode {
                "out" | "output" => b"out",
                "in" | "input" => b"in",
                _ => {
                    println!("gpio: bad mode '{}' (use 'in' or 'out')", mode);
                    return 1;
                }
            };
            let mut cmd_buf = [0u8; 24];
            let mut pos = 0;
            for b in b"mode " { cmd_buf[pos] = *b; pos += 1; }
            push_u8(&mut cmd_buf, &mut pos, pin);
            cmd_buf[pos] = b' '; pos += 1;
            for b in dir { cmd_buf[pos] = *b; pos += 1; }
            let cmd_str = core::str::from_utf8(&cmd_buf[..pos]).unwrap_or("");
            let rc = send_cmd(cmd_str);
            if rc > 0 {
                println!("gpio: pin {} configured as {}", pin, mode);
                0
            } else {
                explain_failure("mode", pin, rc)
            }
        }
        "write" => {
            if argc < 4 {
                println!("Usage: gpio write <pin> <0|1>");
                return 1;
            }
            let pin_s = unsafe { arg(argv, 2) };
            let val = unsafe { arg(argv, 3) };
            let pin = match parse_pin(pin_s) {
                Some(p) => p,
                None => {
                    println!("gpio: bad pin '{}' (valid: 0 to 48)", pin_s);
                    return 1;
                }
            };
            let level: &[u8] = match val {
                "1" | "high" | "true" => b"1",
                "0" | "low" | "false" => b"0",
                _ => {
                    println!("gpio: bad value '{}' (use 0 or 1)", val);
                    return 1;
                }
            };
            let mut cmd_buf = [0u8; 24];
            let mut pos = 0;
            for b in b"write " { cmd_buf[pos] = *b; pos += 1; }
            push_u8(&mut cmd_buf, &mut pos, pin);
            cmd_buf[pos] = b' '; pos += 1;
            for b in level { cmd_buf[pos] = *b; pos += 1; }
            let cmd_str = core::str::from_utf8(&cmd_buf[..pos]).unwrap_or("");
            let rc = send_cmd(cmd_str);
            if rc > 0 {
                println!("gpio: pin {} set to {}", pin, val);
                0
            } else {
                explain_failure("write", pin, rc)
            }
        }
        "read" => {
            if argc < 3 {
                println!("Usage: gpio read <pin>");
                return 1;
            }
            let pin_s = unsafe { arg(argv, 2) };
            let pin: u8 = match parse_pin(pin_s) {
                Some(v) => v,
                None => {
                    println!("gpio: bad pin '{}' (valid: 0 to 48)", pin_s);
                    return 1;
                }
            };
            // Read goes through ioctl, not the text command channel: the text
            // path only carries setup verbs, and a level has to come back.
            let fd = open("/dev/gpio", O_RDONLY);
            if fd < 0 {
                println!("gpio: cannot open /dev/gpio");
                return 1;
            }
            let rc = ioctl(fd as i32, 0x4703 /* GPIO_IOC_READ */, pin as usize);
            close(fd as i32);
            if rc < 0 {
                println!("gpio: read {} failed ({})", pin, rc);
                1
            } else {
                println!("gpio: pin {} = {}", pin, rc);
                0
            }
        }
        "toggle" => {
            if argc < 3 {
                println!("Usage: gpio toggle <pin>");
                return 1;
            }
            let pin_s = unsafe { arg(argv, 2) };
            let pin = match parse_pin(pin_s) {
                Some(p) => p,
                None => {
                    println!("gpio: bad pin '{}' (valid: 0 to 48)", pin_s);
                    return 1;
                }
            };
            let mut cmd_buf = [0u8; 24];
            let mut pos = 0;
            for b in b"toggle " { cmd_buf[pos] = *b; pos += 1; }
            push_u8(&mut cmd_buf, &mut pos, pin);
            let cmd_str = core::str::from_utf8(&cmd_buf[..pos]).unwrap_or("");
            let rc = send_cmd(cmd_str);
            if rc > 0 {
                println!("gpio: pin {} toggled", pin);
                0
            } else {
                explain_failure("toggle", pin, rc)
            }
        }
        "help" | "--help" | "-h" => {
            println!("Usage: gpio <command> [arguments]");
            println!("Commands:");
            println!("  mode <pin> <in|out>    Configure pin direction");
            println!("  write <pin> <0|1>      Set pin output level");
            println!("  toggle <pin>           Toggle pin output level");
            println!("  status                 Show GPIO output mask registers");
            println!("  help                   Show this help message");
            println!("\nValid pins on ESP32-S3: 0 to 48");
            0
        }
        _ => {
            println!("gpio: unknown command '{}'. Try 'gpio help'", verb);
            1
        }
    }
}
