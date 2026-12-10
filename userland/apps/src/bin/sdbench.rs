#![no_std]
#![no_main]

//! sdbench -- read throughput for a file or a block device, with the bytes
//! checked as they are counted.
//!
//! Throughput on its own is a number that a broken read path can inflate: a
//! syscall that returns early, or a block layer that hands back the same sector
//! twice, reads faster than correct code. So every pass folds the bytes it
//! received into a hash and the summary prints it. Two runs at different chunk
//! sizes must report the same hash; if they do not, the speed means nothing.
//!
//! Usage:
//!   sdbench <path> [chunk] [iters] [mode] [limit]
//!
//!     chunk   bytes per read() call, default 512, capped at MAX_CHUNK
//!     iters   passes over the source, default 1
//!     mode    "bench" (default) prints timings, "stream" copies the bytes to
//!             stdout and prints nothing, so a caller can hash what arrives
//!     limit   stop after this many bytes per pass; 0 means read until EOF
//!
//! The fd is reopened for each pass rather than rewound with seek(): a device
//! node has no meaningful file offset to rewind, and an open per pass costs
//! microseconds against a pass that takes tens of milliseconds.

use libc::{arg, close, open, println, read, set_raw, sleep_ms, uptime_ms, write};

const O_RDONLY: u32 = 1;
const STDOUT: i32 = 1;
const MAX_CHUNK: usize = 4096;

/// FNV-1a, 64-bit.
///
/// Deliberately not a cryptographic digest: this is a tripwire for "the bytes
/// changed between passes", not a security claim, and it has to be cheap enough
/// not to dominate the measurement.
fn fnv1a(state: &mut u64, buf: &[u8]) {
    for &b in buf {
        *state ^= b as u64;
        *state = state.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// One pass over the source. Returns (bytes, hash) or an error code.
fn pass(path: &str, chunk: usize, limit: usize, stream: bool) -> Result<(usize, u64), i32> {
    let fd = open(path, O_RDONLY);
    if fd < 0 {
        return Err(fd as i32);
    }
    let fd = fd as i32;

    let mut buf = [0u8; MAX_CHUNK];
    let mut total = 0usize;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    loop {
        let want = if limit != 0 && total + chunk > limit {
            limit - total
        } else {
            chunk
        };
        let r = read(fd, &mut buf[..want]);
        if r < 0 {
            let _ = close(fd);
            return Err(r as i32);
        }
        if r == 0 {
            break;
        }
        let n = r as usize;
        fnv1a(&mut hash, &buf[..n]);
        total += n;

        if stream {
            // The console accepts only what fits in its ring and answers EAGAIN
            // for the rest, which is ordinary non-blocking behaviour and not a
            // failure. Retrying here rather than treating a short write as fatal
            // is what lets a transfer survive the moment the ring fills; the
            // sleep yields the core to the net task that drains it.
            let mut done = 0usize;
            let mut stalls = 0;
            while done < n {
                let w = write(STDOUT, &buf[done..n]);
                if w > 0 {
                    done += w as usize;
                    stalls = 0;
                    continue;
                }
                stalls += 1;
                if stalls > 20_000 {
                    let _ = close(fd);
                    return Err(w as i32);
                }
                sleep_ms(1);
            }
        }

        if limit != 0 && total >= limit {
            break;
        }
    }

    let _ = close(fd);
    Ok((total, hash))
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let path = if argc > 1 {
        unsafe { arg(argv, 1) }
    } else {
        "/mnt/sd/blk64k.bin"
    };
    let chunk = if argc > 2 {
        (unsafe { arg(argv, 2) }.parse().unwrap_or(512usize)).clamp(1, MAX_CHUNK)
    } else {
        512
    };
    let iters = if argc > 3 {
        (unsafe { arg(argv, 3) }.parse().unwrap_or(1usize)).max(1)
    } else {
        1
    };
    let mode = if argc > 4 {
        unsafe { arg(argv, 4) }
    } else {
        "bench"
    };
    let stream = mode == "stream";
    let limit = if argc > 5 {
        unsafe { arg(argv, 5) }.parse().unwrap_or(0usize)
    } else {
        0
    };

    // In stream mode the data is the output, so the terminal must not rewrite
    // it: without this the console turns every 0x0a into CRLF and the receiver
    // gets a corrupted file that is a few percent longer than the original.
    if stream {
        let _ = set_raw(STDOUT, true);
    }

    if !stream {
        println!(
            "sdbench: {} chunk {} iters {} limit {}",
            path, chunk, iters, limit
        );
    }

    let mut total_bytes = 0usize;
    let mut total_ms = 0usize;
    let mut first_hash = 0u64;
    let mut hash_mismatch = false;

    for i in 0..iters {
        let t0 = uptime_ms();
        let (bytes, hash) = match pass(path, chunk, limit, stream) {
            Ok(v) => v,
            Err(e) => {
                // Nothing may be printed in stream mode: it would be appended to
                // the data the caller is hashing.
                if !stream {
                    println!("sdbench: pass {} failed {}", i + 1, e);
                }
                return 2;
            }
        };
        let ms = uptime_ms().wrapping_sub(t0);

        if i == 0 {
            first_hash = hash;
        } else if hash != first_hash {
            hash_mismatch = true;
        }

        total_bytes += bytes;
        total_ms += ms;

        if !stream {
            let bps = if ms > 0 { bytes as u64 * 1000 / ms as u64 } else { 0 };
            println!(
                "  pass {}: {} B in {} ms ({} KiB/s) hash {:016x}",
                i + 1, bytes, ms, bps / 1024, hash
            );
        }
    }

    if stream {
        let _ = set_raw(STDOUT, false);
        return if hash_mismatch { 3 } else { 0 };
    }

    let bytes = total_bytes as u64;
    let ms = total_ms as u64;
    let bps = if ms > 0 { bytes * 1000 / ms } else { 0 };
    println!(
        "sdbench: total {} B in {} ms = {} KiB/s ({} KB/s)",
        bytes, ms, bps / 1024, bps / 1000
    );
    if hash_mismatch {
        println!("sdbench: WARNING passes disagreed - the throughput is meaningless");
        3
    } else {
        0
    }
}
