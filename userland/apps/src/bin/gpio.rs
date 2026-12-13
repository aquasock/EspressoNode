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
fn explain_failure(verb: &str, sel: &str, rc: isize) -> i32 {
    if rc == EPERM {
        println!(
            "gpio: {} {} refused: not every pin there is an output -- run 'gpio mode {} out' first",
            verb, sel, sel
        );
    } else if rc == EINVAL {
        println!("gpio: {} {} refused: kernel rejected the command", verb, sel);
    } else {
        println!("gpio: {} {} failed ({})", verb, sel, rc);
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

/// Validates a pin selector and returns how many pins it names.
///
/// Accepted forms are one pin (`7`), an inclusive range (`7-10`), and a
/// comma-separated list of both (`7,9-10`). The count is returned because it
/// decides whether a level argument is a word or a run of digits: a selector
/// naming four pins needs `1001`, not `1`.
fn parse_selector(s: &str) -> Option<usize> {
    // A selector longer than this cannot be a real request, and the bound keeps
    // the command buffer below from overrunning without a length check of its
    // own for the selector half.
    if s.is_empty() || s.len() > 64 {
        return None;
    }
    let mut n = 0usize;
    for part in s.split(',') {
        if part.is_empty() {
            return None;
        }
        match part.split_once('-') {
            Some((lo_s, hi_s)) => {
                let lo: u8 = lo_s.parse().ok()?;
                let hi: u8 = hi_s.parse().ok()?;
                if lo > hi || hi > 48 {
                    return None;
                }
                n += (hi - lo) as usize + 1;
            }
            None => {
                let p: u8 = part.parse().ok()?;
                if p > 48 {
                    return None;
                }
                n += 1;
            }
        }
    }
    if n == 0 {
        None
    } else {
        Some(n)
    }
}

/// Checks a level argument against however many pins the selector named.
fn level_is_valid(v: &str, count: usize) -> bool {
    if count == 1 {
        matches!(v, "0" | "1" | "low" | "high" | "false" | "true")
    } else {
        v.len() == count && v.bytes().all(|b| b == b'0' || b == b'1')
    }
}

fn push_str(buf: &mut [u8], pos: &mut usize, s: &str) -> bool {
    let b = s.as_bytes();
    if *pos + b.len() > buf.len() {
        return false;
    }
    buf[*pos..*pos + b.len()].copy_from_slice(b);
    *pos += b.len();
    true
}

/// Builds `verb selector [argument]` and sends it in one write.
///
/// One command is the whole point: four single-pin invocations are four process
/// spawns at about 14 ms each, which is what made the relay contacts click in
/// sequence instead of together.
fn send_selector_cmd(verb: &str, sel: &str, extra: Option<&str>) -> isize {
    let mut buf = [0u8; 96];
    let mut pos = 0usize;
    if !push_str(&mut buf, &mut pos, verb)
        || !push_str(&mut buf, &mut pos, " ")
        || !push_str(&mut buf, &mut pos, sel)
    {
        return EINVAL;
    }
    if let Some(e) = extra {
        if !push_str(&mut buf, &mut pos, " ") || !push_str(&mut buf, &mut pos, e) {
            return EINVAL;
        }
    }
    match core::str::from_utf8(&buf[..pos]) {
        Ok(s) => send_cmd(s),
        Err(_) => EINVAL,
    }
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
                println!("Usage: gpio mode <pin|range> <in|out>");
                return 1;
            }
            let sel = unsafe { arg(argv, 2) };
            let mode = unsafe { arg(argv, 3) };
            if parse_selector(sel).is_none() {
                println!(
                    "gpio: bad pin selector '{}' (use 7, 7-10, or 7,9-10; valid: 0 to 48)",
                    sel
                );
                return 1;
            }
            // The direction is checked here so a typo is named as a typo
            // rather than sent on and refused by the kernel.
            let dir = match mode {
                "out" | "output" => "out",
                "in" | "input" => "in",
                _ => {
                    println!("gpio: bad mode '{}' (use 'in' or 'out')", mode);
                    return 1;
                }
            };
            let rc = send_selector_cmd("mode", sel, Some(dir));
            if rc > 0 {
                println!("gpio: pin {} configured as {}", sel, mode);
                0
            } else {
                explain_failure("mode", sel, rc)
            }
        }
        "write" => {
            if argc < 4 {
                println!("Usage: gpio write <pin|range> <0|1|bits>");
                return 1;
            }
            let sel = unsafe { arg(argv, 2) };
            let val = unsafe { arg(argv, 3) };
            let count = match parse_selector(sel) {
                Some(c) => c,
                None => {
                    println!(
                        "gpio: bad pin selector '{}' (use 7, 7-10, or 7,9-10; valid: 0 to 48)",
                        sel
                    );
                    return 1;
                }
            };
            if !level_is_valid(val, count) {
                if count == 1 {
                    println!("gpio: bad value '{}' (use 0 or 1)", val);
                } else {
                    println!(
                        "gpio: value '{}' must be {} bits of 0/1, one per pin (e.g. 1001)",
                        val, count
                    );
                }
                return 1;
            }
            let rc = send_selector_cmd("write", sel, Some(val));
            if rc > 0 {
                println!("gpio: pin {} set to {}", sel, val);
                0
            } else {
                explain_failure("write", sel, rc)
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
                println!("Usage: gpio toggle <pin|range>");
                return 1;
            }
            let sel = unsafe { arg(argv, 2) };
            if parse_selector(sel).is_none() {
                println!(
                    "gpio: bad pin selector '{}' (use 7, 7-10, or 7,9-10; valid: 0 to 48)",
                    sel
                );
                return 1;
            }
            // One command flips every named pin together: the kernel reads the
            // latch once and issues the whole change as a single masked write.
            let rc = send_selector_cmd("toggle", sel, None);
            if rc > 0 {
                println!("gpio: pin {} toggled", sel);
                0
            } else {
                explain_failure("toggle", sel, rc)
            }
        }
        "help" | "--help" | "-h" => {
            println!("Usage: gpio <command> [arguments]");
            println!("Commands:");
            println!("  mode <pin|range> <in|out>  Configure pin direction");
            println!("  write <pin|range> <level>   Set pin level(s)");
            println!("  toggle <pin|range>         Toggle pin level(s)");
            println!("  status                     Show GPIO output mask registers");
            println!("  help                       Show this help message");
            println!("\nValid pins on ESP32-S3: 0 to 48");
            println!("Selector forms: 7, 7-10, 7,9-10");
            println!("Level forms: one pin takes 0|1|low|high;");
            println!("  several pins take one 0/1 per pin, e.g. 'write 7-10 1001'");
            println!("Several pins move together in one masked register write.");
            0
        }
        _ => {
            println!("gpio: unknown command '{}'. Try 'gpio help'", verb);
            1
        }
    }
}
