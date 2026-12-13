#![no_std]
#![no_main]

//! Prints the current time inside a box drawn with the same glyphs as the panel's
//! welcome banner.
//!
//! ## Why a box, and why these characters
//!
//! The panel's banner is built from U+2500 to U+2593, which the display driver
//! carries as a real glyph table rather than falling back to a placeholder. Using
//! the same characters here means this looks deliberate on the glass rather than
//! like ASCII pretending, and it goes through the ordinary text path, so nothing
//! new was needed to put it there.
//!
//! The frame is 24 cells wide to match `GRID_COLS`, which is exactly one panel row.
//! Any wider would wrap on the panel and break its own border; any narrower would
//! sit off to the left of a display that is otherwise full width. Twenty-four is
//! not a style choice, it is the width of the thing this is most likely to be read
//! on.
//!
//! ## Refreshing in place
//!
//! `--watch` repaints the same box once a second instead of printing once and
//! exiting, which is what makes this a clock rather than a timestamp. It works by
//! moving the cursor back up over the box with `ESC[5A` before each redraw -- the
//! only way a terminal offers to change something already printed.
//!
//! That escape used to be refused by the panel once a line had been committed. It
//! is now permitted when the current line is empty, which is the case at the top of
//! a redraw, so the same bytes repaint the box on the panel as on a serial terminal,
//! over SSH and over `rnsh`. It is not a full-screen mode: the box is five rows of
//! ordinary scrollback that happen to be rewritten, and scrolling away from it by
//! printing more text leaves it behind like anything else.
//!
//! `\x03` is how it stops. The shell has already wired `^C` to `SIGINT` for the
//! foreground group on every console, so the program needs no handler of its own --
//! the kernel ends it, and a program that catches nothing cannot get that wrong.
//!
//! ## The same program on every console
//!
//! This prints text and nothing else, so it behaves the same over the serial
//! console, SSH, the panel and an interactive `rnsh` session. On a serial terminal
//! the box glyphs render at whatever the emulator does with them, which may not be
//! the panel's font; that is the price of not writing to the display directly, and
//! it buys a program that also works from a desktop over Reticulum.

use libc::{gettimeofday, print, println, timeval, uptime_ms};

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Frame and bar, 24 cells each, matching `GRID_COLS`.
const TOP: &str = "\u{250C}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2510}";
const MID: &str = "\u{251C}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}";
const BOT: &str = "\u{2514}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2518}";

/// Twenty-two spaces, the widest any row can be.
const SPACES: &str = "                      ";

/// One row: a bar, the content centred in 22 cells, a bar.
///
/// Centring is done by slicing a run of spaces rather than by a format width,
/// because `no_std` has no `format!` and `{:^22}` does not apply through
/// `format_args!` -- the first version printed the content with no padding at all,
/// which is obvious the moment it is printed and invisible in the source.
fn row(content: &str) {
    let n = content.len().min(22);
    let pad = 22 - n;
    let left = pad / 2;
    let right = pad - left;
    println!(
        "\u{2502}{}{}{}\u{2502}",
        &SPACES[..left],
        &content[..n],
        &SPACES[..right]
    );
}

/// Writes decimal `v`, zero-padded to at least `width`, into `buf` from `at`.
///
/// Returns the index after the last digit written.
fn put_num(buf: &mut [u8], at: usize, v: u64, width: usize) -> usize {
    let mut tmp = [b'0'; 20];
    let mut n = 0usize;
    let mut x = v;
    loop {
        tmp[n] = b'0' + (x % 10) as u8;
        x /= 10;
        n += 1;
        if x == 0 || n == tmp.len() {
            break;
        }
    }
    let digits = if n < width { width } else { n };
    let mut i = at;
    for _ in n..digits {
        if i < buf.len() {
            buf[i] = b'0';
            i += 1;
        }
    }
    for k in (0..n).rev() {
        if i < buf.len() {
            buf[i] = tmp[k];
            i += 1;
        }
    }
    i
}

/// Builds a row in a stack buffer and prints it.
///
/// The numbers go through `put_num` rather than a format argument, so the content
/// is a `&str` the `row` helper can measure. `HH:MM:SS` is eight cells and the date
/// is at most sixteen, so 22 is always enough.
fn print_time(h: u64, m: u64, s: u64) {
    let mut b = [b' '; 22];
    let mut i = put_num(&mut b, 0, h, 2);
    b[i] = b':';
    i = put_num(&mut b, i + 1, m, 2);
    b[i] = b':';
    i = put_num(&mut b, i + 1, s, 2);
    row(core::str::from_utf8(&b[..i]).unwrap_or("?"));
}

fn print_date(wday: &str, month: &str, d: u64, year: u64) {
    let mut b = [b' '; 22];
    let mut i = 0usize;
    for &c in wday.as_bytes() {
        b[i] = c;
        i += 1;
    }
    b[i] = b' ';
    i += 1;
    for &c in month.as_bytes() {
        b[i] = c;
        i += 1;
    }
    b[i] = b' ';
    i += 1;
    i = put_num(&mut b, i, d, 1);
    b[i] = b' ';
    i += 1;
    i = put_num(&mut b, i, year, 4);
    row(core::str::from_utf8(&b[..i]).unwrap_or("?"));
}

fn print_uptime(total: u64) {
    let mut b = [b' '; 22];
    let mut i = 0usize;
    for &c in b"up " {
        b[i] = c;
        i += 1;
    }
    i = put_num(&mut b, i, total / 3600, 2);
    b[i] = b':';
    i = put_num(&mut b, i + 1, (total % 3600) / 60, 2);
    b[i] = b':';
    i = put_num(&mut b, i + 1, total % 60, 2);
    row(core::str::from_utf8(&b[..i]).unwrap_or("?"));
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    // `--watch` refreshes once a second; anything else prints one box and exits.
    // Opting in rather than out keeps the default useful in a pipeline and in a
    // command substitution, where a program that never returns is a hang.
    let mut watch = false;
    for i in 1..argc {
        let a = unsafe { libc::arg(argv, i) };
        if a == "--watch" || a == "-w" {
            watch = true;
        } else if a == "--help" || a == "-h" {
            println!("Usage: clock [--watch]");
            println!("  (no option)  print the time once and exit");
            println!("  --watch, -w  refresh every second until ^C");
            return 0;
        }
    }

    loop {
        let mut tv = timeval { tv_sec: 0, tv_usec: 0 };
        let res = gettimeofday(&mut tv);

        // 2020-01-01. Below it the clock has not been set, and saying so is the
        // honest answer. A board with no RTC and no NTP yet knows neither the time
        // nor the date, and a box reading 00:00:00 would look like a working clock
        // that happens to be wrong.
        let clock_set = res == 0 && tv.tv_sec >= 1_577_836_800;

        draw(clock_set, &tv);
        if !watch {
            return 0;
        }

        // Sleep just under a second so the seconds tick over rather than drifting
        // slowly late; anything closer to exactly 1000 ms accumulates the time each
        // draw takes and the display falls behind the clock it is showing.
        libc::sleep_ms(1000);

        // Nothing above the box to move into on the first frame, so the escape only
        // makes sense from the second one onward.
        move_back_to_top();
    }
}

/// The "no clock set" line, kept separate so the labelled row and the uptime row
/// are clearly two different claims.
fn print_uptime_text() {
    row("no clock set");
}

/// Rows the box occupies: top, title, rule, value, rule, value, bottom.
const BOX_ROWS: usize = 7;

/// Moves the cursor to the first row of a box that was just printed.
///
/// Written as an escape rather than by scrolling because there is no other way to
/// revisit output. `ESC[7A` goes up seven rows and `\r` returns to column zero; the
/// redraw then overwrites the box in place.
fn move_back_to_top() {
    print!("\x1b[{}A\r", BOX_ROWS);
}

/// Prints one complete box for the current clock state.
fn draw(clock_set: bool, tv: &timeval) {
    println!("{}", TOP);
    row("ESPRESSO NODE");
    println!("{}", MID);
    if clock_set {
        let secs = tv.tv_sec as u64;
        let days = secs / 86400;
        let day_secs = secs % 86400;
        let (hours, mins, s) = (day_secs / 3600, (day_secs % 3600) / 60, day_secs % 60);
        let wday = ((days + 4) % 7) as usize;
        let (d, m_idx, year) = civil_from_days(days);
        print_time(hours, mins, s);
        println!("{}", MID);
        print_date(DAYS[wday], MONTHS[m_idx], d, year);
    } else {
        print_uptime_text();
        println!("{}", MID);
        print_uptime((uptime_ms() / 1000) as u64);
    }
    println!("{}", BOT);
}

/// Days since the epoch to a calendar date, by Howard Hinnant's civil-from-days.
///
/// The same arithmetic `/bin/date` uses, kept here rather than shared because there
/// is no common library between userland programs and duplicating twenty lines is
/// cheaper than the mechanism that would avoid it.
fn civil_from_days(days: u64) -> (u64, usize, u64) {
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (d, (m - 1).min(11) as usize, year)
}
