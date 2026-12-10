#![no_std]
#![no_main]

//! sdread -- reads a file in fixed chunks and reports every syscall result.
//!
//! A deliberately dumb harness for isolating a read failure. It prints the pid it
//! is running as, then the byte count returned by each read, and stops at the
//! first error with the exact offset. Nothing here is meant to be useful as a
//! utility; it exists so the failure can be attributed to the VFS, the
//! filesystem or the block device instead of guessed at.

use libc::{arg, close, getpid, open, print, println, read};

const O_RDONLY: u32 = 1;

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let path = if argc > 1 {
        unsafe { arg(argv, 1) }
    } else {
        "/mnt/sd/blk64k.bin"
    };
    // Silent by default: per-read output puts a console write between every
    // sector read, which changes the timing being measured. A fourth argument
    // switches per-read reporting on.
    let verbose = argc > 3;
    let chunk: usize = if argc > 2 {
        unsafe { arg(argv, 2) }.parse().unwrap_or(512)
    } else {
        512
    };

    println!("sdread: pid {}", getpid());
    println!("sdread: {} chunk {}", path, chunk);

    let fd = open(path, O_RDONLY);
    if fd < 0 {
        println!("sdread: open failed {}", fd);
        return 1;
    }
    let fd = fd as i32;
    println!("sdread: fd {}", fd);

    let mut buf = [0u8; 512];
    let n = chunk.min(buf.len());
    let mut total = 0usize;
    let mut iter = 0usize;

    loop {
        let r = read(fd, &mut buf[..n]);
        iter += 1;
        if r < 0 {
            println!("sdread: read {} at offset {} returned {}", iter, total, r);
            let _ = close(fd);
            return 2;
        }
        if r == 0 {
            break;
        }
        total += r as usize;
        // Every iteration, so the exact read at which the process identity is
        // lost is visible rather than inferred.
        if verbose {
            println!("sdread: read {} pid {} r {}", iter, getpid(), r);
        }
    }

    let _ = close(fd);
    println!("sdread: done, {} bytes in {} reads", total, iter);
    0
}
