#![no_std]
#![no_main]

//! Reports terminal settings.
//!
//! ## Why the size is a query now
//!
//! This command used to print `24 80` for `size` as a literal string. Nothing
//! computed it and nothing could: the number was an assumption about a
//! development board's serial console written into a program that runs on three
//! different ones. The panel is 24 columns of 7 pixels across a 172-pixel strip
//! and 30 rows clear of the bezel, so `24 80` was wrong there in both
//! dimensions -- two rows and fifty-six columns of a lie.
//!
//! It now asks the kernel, through the session console's `TC_WINSIZE` ioctl. The
//! panel answers 24x30 because the kernel knows the display it owns. The serial
//! console and an SSH channel answer zero, because their geometry belongs to the
//! emulator or client on the far end and is not knowable from this side; that is
//! printed as `0 0`, which is what a pty with no size set reports on Linux. Zero
//! is the honest answer, and a caller can tell it apart from a wrong one.
//!
//! The remaining lines of the verbose report describe settings this kernel does
//! not have. There is no line discipline here, so `icanon`, `echo` and the rest
//! are not in force: the userland shell does its own line editing and the kernel
//! moves bytes. They are kept because they are what the shorthand report has
//! always printed, and removing them is a separate question from the geometry.

use libc::{TC_RAW, Winsize, arg, ioctl, println, winsize};

/// Reports the geometry as `rows columns`, the order `stty size` uses.
///
/// `0 0` when the console answered that it does not know, `unsupported` when the
/// console refused the question. Linux reports `0 0` for a pty with no size set,
/// so the first is the conventional spelling of "unknown"; the second is not a
/// geometry at all and is spelled differently so the two cannot be confused.
fn report_size() -> i32 {
    match winsize(0) {
        Winsize::Unknown => {
            println!("0 0");
            0
        }
        Winsize::Known(cols, rows) => {
            println!("{} {}", rows, cols);
            0
        }
        Winsize::Unsupported => {
            println!("unsupported");
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    for i in 1..argc {
        let a = unsafe { arg(argv, i) };
        if a == "-h" || a == "--help" {
            println!("Usage: stty [-a | size | speed | raw | sane]");
            return 0;
        } else if a == "size" {
            return report_size();
        } else if a == "speed" {
            println!("115200");
            return 0;
        } else if a == "raw" {
            // Output post-processing off: for a program writing bytes, not text.
            let r = ioctl(0, TC_RAW, 1);
            return if r < 0 { 1 } else { 0 };
        } else if a == "sane" {
            let r = ioctl(0, TC_RAW, 0);
            return if r < 0 { 1 } else { 0 };
        }
    }

    match winsize(0) {
        Winsize::Unknown => {
            // Saying `rows 0; columns 0` would read as a terminal of no size
            // rather than a console that cannot report one, and the difference
            // matters to anyone deciding whether to wrap.
            println!("speed 115200 baud; rows unknown; columns unknown; line = 0;");
        }
        Winsize::Known(cols, rows) => {
            println!(
                "speed 115200 baud; rows {}; columns {}; line = 0;",
                rows, cols
            );
        }
        Winsize::Unsupported => {
            println!("speed 115200 baud; rows unknown; columns unknown; line = 0;");
            println!("(this kernel does not implement TC_WINSIZE)");
        }
    }
    println!("intr = ^C; quit = ^\\; erase = ^?; kill = ^U; eof = ^D; susp = ^Z;");
    // Named rather than implied: these are the settings of a terminal this
    // kernel does not have, kept because the shorthand report has always shown
    // them. See the note at the top of this file.
    println!("icrnl ixon opost onlcr isig icanon echo echoe echok");
    0
}
