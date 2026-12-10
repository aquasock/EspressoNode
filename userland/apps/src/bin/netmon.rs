#![no_std]
#![no_main]

//! netmon -- print /proc/net/diag at a fixed interval.
//!
//! A diagnostic sampler for the SSH bulk-transfer stall. It runs on the serial
//! console, in its own task, so it keeps reporting while the net task is busy or
//! wedged: if `loops=` stops advancing between lines while netmon is still
//! printing, the net task has stopped and the rest of the system has not. If
//! netmon itself stops, the whole scheduler has.
//!
//! Usage:
//!   netmon [interval_ms] [count]
//!
//!     interval_ms  time between samples, default 1000, minimum 100
//!     count        samples to print, default 0 = until killed
//!
//! Each line is "netmon " followed by the diag line as the kernel renders it.
//! Samples are scheduled against an absolute deadline, so a slow read does not
//! drift the cadence; a sample that falls more than one interval behind is
//! skipped rather than bunched.

use libc::{arg, close, open, read, sleep_ms, uptime_ms, write};

const O_RDONLY: u32 = 1;
const STDOUT: i32 = 1;
const PATH: &str = "/proc/net/diag";

fn sample(buf: &mut [u8]) -> usize {
    let fd = open(PATH, O_RDONLY);
    if fd < 0 {
        return 0;
    }
    let fd = fd as i32;
    let mut total = 0usize;
    while total < buf.len() {
        let n = read(fd, &mut buf[total..]);
        if n <= 0 {
            break;
        }
        total += n as usize;
    }
    let _ = close(fd);
    total
}

fn write_all(mut b: &[u8]) {
    while !b.is_empty() {
        let w = write(STDOUT, b);
        if w <= 0 {
            return;
        }
        b = &b[w as usize..];
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let interval = if argc > 1 {
        unsafe { arg(argv, 1) }.parse().unwrap_or(1000usize).max(100)
    } else {
        1000
    };
    let count = if argc > 2 {
        unsafe { arg(argv, 2) }.parse().unwrap_or(0usize)
    } else {
        0
    };

    let mut buf = [0u8; 768];
    let mut next = uptime_ms();
    let mut printed = 0usize;
    loop {
        let n = sample(&mut buf);
        if n == 0 {
            write_all(b"netmon: cannot read /proc/net/diag\n");
            return 1;
        }
        write_all(b"netmon ");
        write_all(&buf[..n]);
        if buf[n - 1] != b'\n' {
            write_all(b"\n");
        }
        printed += 1;
        if count != 0 && printed >= count {
            return 0;
        }

        next = next.wrapping_add(interval);
        let now = uptime_ms();
        // Fell behind by more than an interval: resynchronise instead of
        // emitting a burst of back-to-back samples.
        if now.wrapping_sub(next) < usize::MAX / 2 && now.wrapping_sub(next) > interval {
            next = now;
        }
        let wait = next.wrapping_sub(now);
        if wait < usize::MAX / 2 {
            sleep_ms(wait);
        }
    }
}
