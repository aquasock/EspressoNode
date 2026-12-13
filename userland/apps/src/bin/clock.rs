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
//! moving the cursor back up over the box with `ESC[7A` before each redraw -- the
//! only way a terminal offers to change something already printed.
//!
//! That escape used to be refused by the panel once a line had been committed. It
//! is now permitted when the current line is empty, which is the case at the top of
//! a redraw, so the same bytes repaint the box on the panel as on a serial terminal,
//! over SSH and over `rnsh`. It is not a full-screen mode: the box is seven rows of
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

/// Accumulates the whole box so it can be written in one syscall.
///
/// This is not tidiness. Each `write` is a syscall, and the panel task redraws
/// whenever new output appears, so seven separate writes made it redraw about seven
/// times per second -- and one redraw measured 144 ms at the 8 MHz the panel was
/// running. Seven of those is a second per frame, which is exactly what the operator
/// saw. One write means one redraw.
///
/// The buffer is sized for the worst case: seven rows of a 24-cell frame plus a
/// newline each. Box glyphs are three UTF-8 bytes, so 24 cells can be 72 bytes; at
/// two such rows per box that is 144, plus five ASCII rows of 25, plus margin.
struct Frame {
    buf: [u8; 512],
    len: usize,
}

impl Frame {
    fn new() -> Self {
        Frame { buf: [0; 512], len: 0 }
    }

    /// Starts the frame by moving back to the box's first row.
    ///
    /// The escape goes *into* the buffer rather than being written ahead of it.
    /// That is the whole point: `print!` is its own `write`, and the panel redraws
    /// whenever new output arrives, so an escape sent separately caused a second
    /// redraw -- one that showed the screen shifted by seven rows, because moving
    /// the cursor up pulls those rows out of the scroll ring and back into the line
    /// being written. Twenty-nine rows then looked different and were repainted, once
    /// per second, which is exactly what the operator saw as "all the rows still
    /// update". Combined, the shift and the repaint land in one redraw and the
    /// comparison sees what actually changed.
    fn cursor_up(&mut self, rows: usize) {
        self.push_str("\x1b[");
        let mut b = [b'0'; 4];
        let n = put_num(&mut b, 0, rows as u64, 1);
        if let Ok(t) = core::str::from_utf8(&b[..n]) {
            self.push_str(t);
        }
        // `\r` is not decoration: `cursor_up` leaves the column at the row's end, so
        // without it the first cell wraps and the box grows a row per second.
        self.push_str("A\r");
    }

    fn push_str(&mut self, s: &str) {
        let b = s.as_bytes();
        let room = self.buf.len() - self.len;
        let n = if b.len() < room { b.len() } else { room };
        self.buf[self.len..self.len + n].copy_from_slice(&b[..n]);
        self.len += n;
    }

    /// One row: a bar, the content centred in 22 cells, another bar.
    ///
    /// Centring slices a run of spaces rather than using a format width, because
    /// `no_std` has no `format!` and `{:^22}` does not apply through `format_args!`
    /// -- an earlier version printed the content flush against the left bar, which
    /// compiled, ran, and was visibly wrong.
    fn row(&mut self, content: &str) {
        let n = content.len().min(22);
        let pad = 22 - n;
        let left = pad / 2;
        let right = pad - left;
        self.push_str("\u{2502}");
        self.push_str(&SPACES[..left]);
        self.push_str(&content[..n]);
        self.push_str(&SPACES[..right]);
        self.push_str("\u{2502}\n");
    }

    fn rule(&mut self, line: &str) {
        self.push_str(line);
        self.push_str("\n");
    }

    /// Emits the frame as a single write.
    fn flush(&self) {
        let _ = libc::write(1, &self.buf[..self.len]);
    }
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

/// Writes decimal `v`, zero-padded to at least `width`, into `buf` from `at`.
///
/// Returns the index after the last digit written. `no_std` has no `format!`, so
/// the digits are produced backwards from the least significant end and reversed on
/// the way out.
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

/// Rows the box occupies, so the cursor can return to its first row.
const BOX_ROWS: usize = 7;

/// Builds one complete box and writes it as a single call.
fn draw(clock_set: bool, tv: &timeval, first: bool) {
    let mut f = Frame::new();
    // One write covers the reposition and the repaint, so the panel redraws once.
    if !first {
        f.cursor_up(BOX_ROWS);
    }
    f.rule(TOP);
    f.row("ESPRESSO NODE");
    f.rule(MID);

    if clock_set {
        let secs = tv.tv_sec as u64;
        let days = secs / 86400;
        let day_secs = secs % 86400;
        let (hours, mins, s) = (day_secs / 3600, (day_secs % 3600) / 60, day_secs % 60);
        // 1970-01-01 was a Thursday, index 4.
        let wday = ((days + 4) % 7) as usize;
        let (d, m_idx, year) = civil_from_days(days);

        let mut b = [b' '; 22];
        let mut i = put_num(&mut b, 0, hours, 2);
        b[i] = b':';
        i = put_num(&mut b, i + 1, mins, 2);
        b[i] = b':';
        i = put_num(&mut b, i + 1, s, 2);
        f.row(core::str::from_utf8(&b[..i]).unwrap_or("?"));

        f.rule(MID);

        let mut b = [b' '; 22];
        let mut i = 0usize;
        for &c in DAYS[wday].as_bytes() {
            b[i] = c;
            i += 1;
        }
        b[i] = b' ';
        i += 1;
        for &c in MONTHS[m_idx].as_bytes() {
            b[i] = c;
            i += 1;
        }
        b[i] = b' ';
        i += 1;
        i = put_num(&mut b, i, d, 1);
        b[i] = b' ';
        i += 1;
        i = put_num(&mut b, i, year, 4);
        f.row(core::str::from_utf8(&b[..i]).unwrap_or("?"));
    } else {
        // No RTC and no NTP means neither the time nor the date is known, and saying
        // so is better than a box reading 00:00:00 that looks like a working clock.
        f.row("no clock set");
        f.rule(MID);
        let total = uptime_ms() / 1000;
        let mut b = [b' '; 22];
        let mut i = 0usize;
        for &c in b"up " {
            b[i] = c;
            i += 1;
        }
        i = put_num(&mut b, i, (total / 3600) as u64, 2);
        b[i] = b':';
        i = put_num(&mut b, i + 1, ((total % 3600) / 60) as u64, 2);
        b[i] = b':';
        i = put_num(&mut b, i + 1, (total % 60) as u64, 2);
        f.row(core::str::from_utf8(&b[..i]).unwrap_or("?"));
    }

    f.rule(BOT);
    f.flush();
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

    let mut first = true;
    loop {
        let mut tv = timeval { tv_sec: 0, tv_usec: 0 };
        let res = gettimeofday(&mut tv);
        // 2020-01-01.
        let clock_set = res == 0 && tv.tv_sec >= 1_577_836_800;

        draw(clock_set, &tv, first);
        if !watch {
            return 0;
        }
        first = false;
        libc::sleep_ms(1000);
    }
}
