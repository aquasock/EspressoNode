#![allow(dead_code)]

//! Seat0: the panel and the BLE keyboard as one terminal.
//!
//! ## Why this is a session and not a special case
//!
//! On a Linux machine a *seat* is a set of physically co-located hardware -- one
//! display and one keyboard -- that a person sits down at. logind guarantees
//! `seat0` exists and treats it as the machine's own console; serial ports and
//! SSH carry no seat tag at all and are doors into the machine from elsewhere.
//! This board has exactly one such pair, so the panel is seat0 by definition and
//! neither the serial console nor SSH can be.
//!
//! The consequence is the one that matters for the code: connecting a keyboard is
//! **not a login event**. It is the keyboard of the seat being plugged in. So the
//! panel session has a fixed id like the serial console, not a fresh one per
//! connection like an SSH channel.
//!
//! ## What this task does
//!
//! Two jobs, both cheap:
//!
//! * Drain the session's output ring and draw it. The ring is filled by whatever
//!   process owns the session's fds, so this is the display half of a terminal.
//! * Move decoded keystrokes from `att` into the session's input queue, which is
//!   the keyboard half.
//!
//! Nothing here parses or interprets output: it is a byte stream, and the escape
//! sequences a shell might emit are drawn as characters rather than acted on.
//! That is a deliberate limit -- a terminal emulator is a much larger thing than
//! a display for a shell that prints plain text -- and it is stated here so the
//! limit is visible rather than discovered.

use crate::drivers::st7789::{self, GRID_COLS, TEXT_FIRST_ROW, TEXT_LAST_ROW, TEXT_ROWS};
use crate::prelude::*;
use crate::session::{self, ChannelKind, SessionConsole};
use crate::scheduler;
use crate::println;
use crate::PRIO_DEFAULT;
use crate::vfs;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Rows of scrollback the panel keeps beyond the visible grid.
///
/// A screen that only ever shows the present is unreadable for anything that
/// prints more than a page, so output scrolls through a ring and the visible
/// rows are the tail of it. 64 rows is a little over two screens.
const SCROLL_ROWS: usize = 64;

/// One screen line, padded to the grid width.
///
/// A cell holds a codepoint rather than a byte. That widening is the cost of
/// using real U+2500 characters: box drawing is three bytes in UTF-8, so the
/// line buffer has to remember characters rather than bytes once the stream is
/// decoded. `u16` covers the Basic Multilingual Plane, which is everything the
/// panel's two glyph tables can address.
type Line = [u16; GRID_COLS];

/// A blank cell, as a codepoint.
const SPACE: u16 = b' ' as u16;
/// The colour of each cell on a line, as an index into `palette()`.
///
/// A parallel plane rather than a colour per line, because a prompt is green and
/// the text typed after it is not, and those share a row. One byte per cell is
/// the cheapest form that can express that.
type LineFg = [u8; GRID_COLS];

const FG_WHITE: u8 = 0;
const FG_GREEN: u8 = 1;
const FG_YELLOW: u8 = 2;
const FG_RED: u8 = 3;
const FG_CYAN: u8 = 4;
const FG_BLUE: u8 = 5;
const FG_MAGENTA: u8 = 6;

fn palette(i: u8) -> u16 {
    match i {
        FG_GREEN => st7789::COLOUR_GREEN,
        FG_YELLOW => st7789::COLOUR_YELLOW,
        FG_RED => st7789::COLOUR_RED,
        FG_CYAN => 0x07FF,
        FG_BLUE => st7789::COLOUR_BLUE,
        FG_MAGENTA => 0xF81F,
        _ => st7789::COLOUR_WHITE,
    }
}

static SCROLL: crate::arch::xtensa::sync::Mutex<[Line; SCROLL_ROWS]> =
    crate::arch::xtensa::sync::Mutex::new([[SPACE; GRID_COLS]; SCROLL_ROWS]);
static SCROLL_FG: crate::arch::xtensa::sync::Mutex<[LineFg; SCROLL_ROWS]> =
    crate::arch::xtensa::sync::Mutex::new([[FG_WHITE; GRID_COLS]; SCROLL_ROWS]);

/// Index of the next row to write, modulo `SCROLL_ROWS`.
static HEAD: AtomicU32 = AtomicU32::new(0);
/// The line being accumulated; commits on newline.
static CUR: crate::arch::xtensa::sync::Mutex<Line> = crate::arch::xtensa::sync::Mutex::new([SPACE; GRID_COLS]);
static CUR_FG: crate::arch::xtensa::sync::Mutex<LineFg> = crate::arch::xtensa::sync::Mutex::new([FG_WHITE; GRID_COLS]);
static CUR_COL: AtomicU32 = AtomicU32::new(0);
/// Physical rows the current logical line occupies, the one being written
/// included.
///
/// A logical line is not a row. A command longer than the grid wraps, and the
/// rows it wrapped through are already in the ring because that is where the
/// wrap puts them -- but they are not *finished* lines. The shell redraws its
/// input line by sending `\r` and the whole line again, and a carriage return
/// is only allowed to come back to the first row of the logical line if the
/// panel remembers how many rows that line has taken. Without this, each
/// redraw started on the row below and the prompt marched down the glass
/// (core-log entry 87).
static SPAN: AtomicU32 = AtomicU32::new(1);
/// Rows taken back off the ring by a cursor-up, since boot.
///
/// A cursor-up is a redraw asking to start higher, so this counts redraws of
/// wrapped lines the way `panel_redraws` counts redraws of ordinary ones.
static ROWS_UP: AtomicU32 = AtomicU32::new(0);
/// The colour new glyphs are drawn in, set by SGR and surviving across feeds.
static CUR_COLOUR: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(FG_WHITE);

/// Escape-sequence parser state, kept across `feed()` calls.
///
/// Bytes arrive in whatever chunks the session ring hands over, so a sequence
/// can be split anywhere. The state has to live in statics for that reason: a
/// local would forget it saw ESC and then draw the rest of the sequence.
const ESC_NONE: u8 = 0;
const ESC_SEEN: u8 = 1;
const ESC_CSI: u8 = 2;
static ESC_STATE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(ESC_NONE);
/// UTF-8 decode state, kept across `feed()` calls for the same reason as the
/// escape state: a three-byte sequence can arrive split across chunks.
///
/// Box drawing is U+2500..U+2593, which is three bytes each, so this is on the
/// hot path for exactly the characters this change exists to draw.
static UTF8_BUF: crate::arch::xtensa::sync::Mutex<[u8; 4]> =
    crate::arch::xtensa::sync::Mutex::new([0; 4]);
static UTF8_LEN: AtomicU32 = AtomicU32::new(0);
static UTF8_NEED: AtomicU32 = AtomicU32::new(0);

/// Decodes one byte, returning a codepoint when a sequence completes.
///
/// Rejects rather than guesses: an invalid or truncated sequence yields `?` and
/// resets, because a wrong character on screen is worse than an obvious one --
/// the same argument the escape parser makes for dropping what it cannot parse.
fn utf8_push(b: u8) -> Option<u16> {
    let mut buf = UTF8_BUF.lock();
    let len = UTF8_LEN.load(Ordering::Relaxed) as usize;

    if len == 0 {
        if b < 0x80 {
            return Some(b as u16);
        }
        let need = if b & 0xE0 == 0xC0 {
            2
        } else if b & 0xF0 == 0xE0 {
            3
        } else if b & 0xF8 == 0xF0 {
            4
        } else {
            return Some(b'?' as u16); // continuation byte with no lead
        };
        buf[0] = b;
        UTF8_LEN.store(1, Ordering::Relaxed);
        UTF8_NEED.store(need, Ordering::Relaxed);
        return None;
    }

    if b & 0xC0 != 0x80 {
        // A lead byte where a continuation belonged: the previous sequence is
        // broken, so report it and let this byte start fresh on the next call.
        UTF8_LEN.store(0, Ordering::Relaxed);
        return Some(b'?' as u16);
    }

    buf[len] = b;
    let n = len + 1;
    UTF8_LEN.store(n as u32, Ordering::Relaxed);

    let need = UTF8_NEED.load(Ordering::Relaxed) as usize;
    if n < need {
        return None;
    }
    UTF8_LEN.store(0, Ordering::Relaxed);

    let cp = match need {
        2 => ((buf[0] as u32 & 0x1F) << 6) | (buf[1] as u32 & 0x3F),
        3 => ((buf[0] as u32 & 0x0F) << 12)
            | ((buf[1] as u32 & 0x3F) << 6)
            | (buf[2] as u32 & 0x3F),
        _ => ((buf[0] as u32 & 0x07) << 18)
            | ((buf[1] as u32 & 0x3F) << 12)
            | ((buf[2] as u32 & 0x3F) << 6)
            | (buf[3] as u32 & 0x3F),
    };
    if cp > 0xFFFF {
        return Some(b'?' as u16); // outside the BMP, nothing can draw it
    }
    Some(cp as u16)
}

/// First numeric parameter of the sequence being consumed.
static CSI_ARG: AtomicU32 = AtomicU32::new(0);
static CSI_HAS_ARG: AtomicBool = AtomicBool::new(false);
/// Set when the panel needs a redraw.
static DIRTY: AtomicBool = AtomicBool::new(true);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Characters dropped because the input queue was full, so a lost keystroke is
/// a number rather than a mystery.
static KEYS_DROPPED: AtomicU32 = AtomicU32::new(0);
static KEYS_TAKEN: AtomicU32 = AtomicU32::new(0);
/// Bytes received from the session and fed into the line accumulator. If this
/// stays at zero the panel is drawing an empty buffer and the fault is upstream
/// of the display entirely, which is the distinction that matters.
static BYTES_FED: AtomicU32 = AtomicU32::new(0);
static REDRAWS: AtomicU32 = AtomicU32::new(0);

/// What is physically on the glass, one cell and one colour per position.
///
/// Compare-and-skip: a redraw used to push all thirty rows every time, which cost
/// about a hundred kilobytes over SPI for a clock that changes two rows. The shadow
/// is what makes a partial redraw possible, and it is also what makes the difference
/// observable -- `panel_rows_drawn` against `panel_rows_skipped` is the readout.
///
/// Held under `SHADOW` because `redraw()` runs from the panel task while `ring_lines`
/// can run from another one, the same reason every other buffer here has a lock.
static SHADOW: crate::arch::xtensa::sync::Mutex<[Line; TEXT_ROWS]> =
    crate::arch::xtensa::sync::Mutex::new([[SPACE; GRID_COLS]; TEXT_ROWS]);
static SHADOW_FG: crate::arch::xtensa::sync::Mutex<[LineFg; TEXT_ROWS]> =
    crate::arch::xtensa::sync::Mutex::new([[FG_WHITE; GRID_COLS]; TEXT_ROWS]);
/// Set when nothing has been drawn yet, so the first redraw paints every row.
static SHADOW_VALID: AtomicBool = AtomicBool::new(false);
/// Rows pushed to the panel since boot, and rows skipped because they matched.
static ROWS_DRAWN: AtomicU32 = AtomicU32::new(0);
static ROWS_SKIPPED: AtomicU32 = AtomicU32::new(0);
/// Duration of the most recent redraw, in milliseconds.
static LAST_REDRAW_MS: AtomicU32 = AtomicU32::new(0);

/// The welcome banner, drawn into the scroll ring before the shell starts.
///
/// It goes through `feed()` rather than onto the glass directly, so it becomes
/// ordinary scrollback: the shell's prompt lands beneath it and output scrolls
/// it away naturally. A banner painted straight onto the grid would be
/// overwritten by the first line the shell printed.
///
/// Every line is exactly 24 cells, which is the grid width. That is not a
/// coincidence and not a constraint worth working around -- a frame that is
/// narrower leaves a ragged right edge, and one that is wider wraps and breaks.
/// The box glyphs are full bleed, so the rules join across cell boundaries;
/// building the same frame from `-` and `|` would leave a two-dot gap at every
/// join, which is the whole reason the second table exists.
const WELCOME: &str = "\
\u{250C}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2510}\n\
\u{2502}                      \u{2502}\n\
\u{2502}   ESPRESSO NODE      \u{2502}\n\
\u{2502}   ready              \u{2502}\n\
\u{2502}                      \u{2502}\n\
\u{251C}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}\n\
\u{2502}  ble  wifi  ssh      \u{2502}\n\
\u{2502}  seat0  8M pram      \u{2502}\n\
\u{2514}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2518}\n";

/// Starts the panel session and returns its id, or an error if the scheduler
/// refuses.
///
/// Called once at boot. A failure is reported and the panel stays dark, which is
/// the right outcome: a machine with no seat still boots and is reachable over
/// serial and SSH, and a display is not worth refusing to start for.
pub fn start() -> KResult<u32> {
    let chan = session::create(ChannelKind::Panel, None);

    let tid = scheduler::spawn_blocked(
        "panel",
        panel_task,
        chan.id as usize,
        crate::layout::DEFAULT_STACK_SIZE,
        PRIO_DEFAULT,
        false,
    )?;

    let pid = scheduler::process::register_process("panel-sh", tid, false, None);
    scheduler::process::set_process_session(pid, chan.id);
    match vfs::seed_fd_table(pid, SessionConsole::new(chan.clone())) {
        Ok(()) => {}
        Err(e) => {
            scheduler::process::reap(pid);
            session::destroy(chan.id);
            return Err(e);
        }
    }
    scheduler::unblock_task(tid);
    Ok(chan.id)
}

fn panel_task(arg: usize) {
    RUNNING.store(true, Ordering::Release);

    let id = arg as u32;
    let chan = match session::get(id) {
        Some(c) => c,
        None => loop {
            scheduler::yield_now();
        },
    };

    // Clear once so a previous frame is not mistaken for output, and bring the
    // backlight up here rather than at boot: the panel is this task's hardware.
    let _ = st7789::fill(st7789::COLOUR_BLACK);
    let _ = st7789::set_backlight(true);

    // The shell is started on this session in a child task so this one can keep
    // drawing. `sh` blocks on read, and if it ran here the display would freeze
    // for as long as the shell waited for input.
    feed(WELCOME.as_bytes());
    spawn_shell(id);
    redraw();

    let rx_len = 64usize;
    loop {
        let mut busy = false;

        // Output: draw it.
        //
        // `read()` is the wrong call here and cost a build cycle: it pops
        // `to_session`, which is the INPUT the shell is waiting to receive. The
        // bytes a process writes land in `from_session` and are drained by
        // `take_output()`. Reading the wrong ring meant the panel consumed its
        // own keyboard input and drew nothing, so the screen stayed black while
        // the session looked healthy -- the shell had written its prompt and
        // nobody ever picked it up.
        let out = chan.take_output(rx_len);
        if !out.is_empty() {
            BYTES_FED.fetch_add(out.len() as u32, Ordering::Relaxed);
            feed(&out);
            busy = true;
        }

        // Input: move decoded keys into the session.
        //
        // A burst rather than one byte per pass. The reason is arrow keys: they
        // arrive as `ESC [ A`, and the shell reads the three bytes with a 20 ms
        // window between them. Handing over one byte per iteration let the loop
        // yield between the `ESC` and the `[`, after which the shell gave up on
        // the sequence and drew the bracket as a character. Draining what is
        // queued and pushing it in one call keeps a sequence together; the cap
        // only bounds a single pass so a paste cannot starve the redraw.
        let mut keys = [0u8; 32];
        let mut n = 0usize;
        while n < keys.len() {
            match crate::drivers::att::read_char() {
                Some(c) => {
                    keys[n] = c;
                    n += 1;
                }
                None => break,
            }
        }
        if n > 0 {
            let pushed = chan.push_input(&keys[..n]);
            if pushed > 0 {
                KEYS_TAKEN.fetch_add(pushed as u32, Ordering::Relaxed);
            }
            if pushed < n {
                KEYS_DROPPED.fetch_add((n - pushed) as u32, Ordering::Relaxed);
            }
            busy = true;
        }

        if DIRTY.swap(false, Ordering::AcqRel) {
            redraw();
            busy = true;
        }

        if !busy {
            scheduler::yield_now();
        }
    }
}

/// Starts `sh` as a process whose fds point at the panel session.
///
/// This mirrors `ssh/channel.rs` and the reason is the defect it fixes: a task
/// spawned without a registered process inherits pid 0's fd table, which is the
/// serial console, so a shell started that way writes its prompt to the UART and
/// the panel stays blank while every counter says the session is healthy. The
/// session has to be seeded into a process before the shell runs in it.
fn spawn_shell(id: u32) {
    let chan = match session::get(id) {
        Some(c) => c,
        None => return,
    };
    let tid = match scheduler::spawn_blocked(
        "panel-sh",
        shell_entry,
        id as usize,
        crate::layout::DEFAULT_STACK_SIZE,
        PRIO_DEFAULT,
        false,
    ) {
        Ok(t) => t,
        Err(e) => {
            println!("[panel] could not start the shell: {:?}", e);
            return;
        }
    };
    let pid = scheduler::process::register_process("panel-sh", tid, false, None);
    scheduler::process::set_process_session(pid, id);
    if let Err(e) = vfs::seed_fd_table(pid, SessionConsole::new(chan)) {
        scheduler::process::reap(pid);
        println!("[panel] could not seed the shell's fds: {:?}", e);
        return;
    }
    scheduler::unblock_task(tid);
}

fn shell_entry(arg: usize) {
    let id = arg as u32;
    // A plain shell, not the supervisor: PID 1 keeps its own console and this is
    // a seat, not a second init.
    let _ = crate::shell::run_userland_at("sh", None, None);
    // If sh exits, the session is still open; start it again rather than leaving
    // a dead screen. The panel task owns the loop, so this only happens once.
    if let Some(c) = session::get(id) {
        if c.is_open() {
            println!("[panel] shell exited; seat0 is still open");
        }
    }
}

/// Moves the cursor up `n` rows, un-committing the rows it passes.
///
/// This is `ESC [ A`, and it replaces the inference that stood here until now: the
/// panel used to guess that a carriage return on a wrapped line meant a redraw, and
/// rewind the line on the strength of the guess. It guessed correctly for one line
/// editor and would have been wrong for any program that ended a wrapped line with
/// `\r\n`. With the shell now counting its own rows and asking explicitly, the
/// guess is gone and the panel treats `\r` the way a terminal does -- column zero of
/// the current physical row.
///
/// There is no pixel cursor here, so "up" has a concrete meaning: the last row this
/// logical line pushed into the ring becomes the line in progress again. Popping it
/// back into `CUR` and stepping `HEAD` down one is display-neutral -- the window
/// slides down by a row and the row that left it reappears as `CUR` at the bottom --
/// so a redraw does not flicker on its way to rewriting itself.
///
/// Bounded by `SPAN`: up past the first row of the logical line does nothing at all.
/// That bound is what stops a stray `ESC [ A` from eating scrollback the user wanted
/// to keep, and it means a program that asks for more rows than it owns gets the
/// rows it owns rather than an error.
fn cursor_up(n: usize, cur: &mut Line, curfg: &mut LineFg) {
    for i in 0..n {
        if HEAD.load(Ordering::Relaxed) == 0 {
            break;
        }
        // Two reasons a step can be refused, and they are different questions.
        //
        // Inside the logical line, `SPAN` is the bound: up past its first row would
        // be leaving the line, and the count is what stops a stray escape from
        // eating scrollback.
        //
        // Once `SPAN` has reached 1, the step is leaving the line for a row that is
        // already committed. That stays refused while the current line holds text,
        // because it is then indistinguishable from the stray escape above. It is
        // allowed when the line is empty, because then it is a program repositioning
        // to repaint rows it wrote earlier -- the only way a terminal has to go back
        // up, and therefore the only way a refreshing display can exist without
        // owning the screen.
        //
        // `i == 0` is what keeps this to one decision: after the first step into the
        // committed rows the cursor is on one, and every further step is the same
        // operation, so the blank-line test would be asking about a line that is no
        // longer the concern.
        let span = SPAN.load(Ordering::Relaxed);
        if span <= 1 && i == 0 && CUR_COL.load(Ordering::Relaxed) != 0 {
            break;
        }

        let h = HEAD.load(Ordering::Relaxed) as usize;
        let idx = (h - 1) % SCROLL_ROWS;
        {
            let s = SCROLL.lock();
            *cur = s[idx];
        }
        {
            let s = SCROLL_FG.lock();
            *curfg = s[idx];
        }
        HEAD.store((h - 1) as u32, Ordering::Relaxed);
        if span > 1 {
            SPAN.fetch_sub(1, Ordering::Relaxed);
        }
        // The restored row is full, and a terminal would leave the cursor at its
        // end: a `\r` then takes it to column zero, and text with no `\r` wraps
        // again, which is what writing past the end of a full row does anywhere.
        CUR_COL.store(GRID_COLS as u32, Ordering::Relaxed);
        ROWS_UP.fetch_add(1, Ordering::Relaxed);
        DIRTY.store(true, Ordering::Release);
    }
}

/// Places one codepoint at the cursor, wrapping to a new line when full.
///
/// Shared by the ASCII path and the UTF-8 decoder so the two cannot disagree
/// about where a character goes or what happens at the right edge.
fn put_cp(cp: u16, cur: &mut Line, curfg: &mut LineFg) {
    let col = CUR_COL.load(Ordering::Relaxed) as usize;
    if col < GRID_COLS {
        cur[col] = cp;
        curfg[col] = CUR_COLOUR.load(Ordering::Relaxed);
        CUR_COL.store(col as u32 + 1, Ordering::Relaxed);
    } else {
        // A line too long for the grid wraps rather than being cut, so long
        // output stays readable. The row goes into the ring, but the span grows
        // with it: that row is the tail of a line still being written, not one
        // that ended, and `rewind()` is the only thing entitled to take it back.
        commit(cur, curfg);
        SPAN.fetch_add(1, Ordering::Relaxed);
        cur[0] = cp;
        curfg[0] = CUR_COLOUR.load(Ordering::Relaxed);
        CUR_COL.store(1, Ordering::Relaxed);
    }
}

/// Appends bytes to the accumulating line, committing on newline.
///
/// Control characters are handled minimally: `\r` is ignored because the session
/// already produces `\r\n`, `\n` commits a line, and backspace erases one cell.
/// Anything else below 0x20 is dropped rather than drawn, because a control code
/// rendered as a glyph is a lie about what the program sent.
fn feed(bytes: &[u8]) {
    let mut cur = CUR.lock();
    let mut curfg = CUR_FG.lock();
    for &b in bytes {
        // Escape sequences are consumed before anything else looks at the byte.
        // This is not decoration: the userland shell redraws its input line with
        // `\r` + prompt + text + `ESC[K` on every keystroke, and the previous
        // version dropped the ESC while drawing `[K` as two glyphs, so the glass
        // showed literal `[K` after every character typed.
        match ESC_STATE.load(Ordering::Relaxed) {
            ESC_SEEN => {
                if b == b'[' {
                    ESC_STATE.store(ESC_CSI, Ordering::Relaxed);
                } else {
                    ESC_STATE.store(ESC_NONE, Ordering::Relaxed);
                }
                CSI_ARG.store(0, Ordering::Relaxed);
                CSI_HAS_ARG.store(false, Ordering::Relaxed);
                continue;
            }
            ESC_CSI => {
                match b {
                    b'0'..=b'9' => {
                        let v = CSI_ARG.load(Ordering::Relaxed);
                        CSI_ARG.store(v.saturating_mul(10).saturating_add((b - b'0') as u32), Ordering::Relaxed);
                        CSI_HAS_ARG.store(true, Ordering::Relaxed);
                    }
                    b';' => {
                        // Second and later parameters are not needed by anything
                        // this draws, so the run is simply restarted.
                        CSI_ARG.store(0, Ordering::Relaxed);
                        CSI_HAS_ARG.store(false, Ordering::Relaxed);
                    }
                    b'm' => {
                        if CSI_HAS_ARG.load(Ordering::Relaxed) {
                            apply_sgr(CSI_ARG.load(Ordering::Relaxed) as u8);
                        } else {
                            apply_sgr(0);
                        }
                        ESC_STATE.store(ESC_NONE, Ordering::Relaxed);
                    }
                    b'K' => {
                        // Erase to end of line: blank the rest of this row. This
                        // is what makes the shell's redraw erase rather than leave
                        // the tail of a longer previous line behind.
                        let col = CUR_COL.load(Ordering::Relaxed) as usize;
                        let mut c = col;
                        while c < GRID_COLS {
                            cur[c] = SPACE;
                            curfg[c] = CUR_COLOUR.load(Ordering::Relaxed);
                            c += 1;
                        }
                        ESC_STATE.store(ESC_NONE, Ordering::Relaxed);
                    }
                    b'A' => {
                        // Cursor up by N, which a line editor emits before redrawing
                        // a line that has wrapped. See `cursor_up()`.
                        let n = if CSI_HAS_ARG.load(Ordering::Relaxed) {
                            core::cmp::max(1, CSI_ARG.load(Ordering::Relaxed)) as usize
                        } else {
                            1
                        };
                        cursor_up(n, &mut cur, &mut curfg);
                        ESC_STATE.store(ESC_NONE, Ordering::Relaxed);
                    }
                    b'D' => {
                        // Cursor left by N, used to position after an echo.
                        let n = if CSI_HAS_ARG.load(Ordering::Relaxed) {
                            core::cmp::max(1, CSI_ARG.load(Ordering::Relaxed)) as usize
                        } else {
                            1
                        };
                        let col = CUR_COL.load(Ordering::Relaxed) as usize;
                        CUR_COL.store(col.saturating_sub(n) as u32, Ordering::Relaxed);
                        ESC_STATE.store(ESC_NONE, Ordering::Relaxed);
                    }
                    b'C' => {
                        let n = if CSI_HAS_ARG.load(Ordering::Relaxed) {
                            core::cmp::max(1, CSI_ARG.load(Ordering::Relaxed)) as usize
                        } else {
                            1
                        };
                        let col = CUR_COL.load(Ordering::Relaxed) as usize;
                        CUR_COL.store(core::cmp::min(GRID_COLS, col + n) as u32, Ordering::Relaxed);
                        ESC_STATE.store(ESC_NONE, Ordering::Relaxed);
                    }
                    // `?`, `>` and `=` begin private or DA sequences. Their
                    // parameters are not needed, so they are consumed and dropped.
                    b'?' | b' ' | b'>' | b'=' => {}
                    _ => ESC_STATE.store(ESC_NONE, Ordering::Relaxed),
                }
                continue;
            }
            _ => {}
        }

        if b == 0x1b {
            ESC_STATE.store(ESC_SEEN, Ordering::Relaxed);
            continue;
        }

        match b {
            b'\r' => {
                // Carriage return moves to column zero rather than being dropped.
                // Dropping it turned every line-editor redraw into another append,
                // so the row grew instead of being rewritten.
                //
                // Column zero of the current physical row, which is what a
                // terminal does with `\r` and is no longer inferred to mean
                // anything more: a program that wants to redraw a line that has
                // wrapped says so with `ESC [ A`. Guessing here was the previous
                // design and it would have been wrong for anything that ended a
                // wrapped line with `\r\n`.
                CUR_COL.store(0, Ordering::Relaxed);
            }
            b'\n' => {
                // A newline ends the logical line whatever its span was, so the
                // rows a wrapped line already pushed stay where they are and the
                // final row is committed beneath them.
                commit(&mut cur, &mut curfg);
                SPAN.store(1, Ordering::Relaxed);
            }
            0x08 => {
                let col = CUR_COL.load(Ordering::Relaxed) as usize;
                if col > 0 {
                    let nc = col - 1;
                    cur[nc] = SPACE;
                    curfg[nc] = CUR_COLOUR.load(Ordering::Relaxed);
                    CUR_COL.store(nc as u32, Ordering::Relaxed);
                }
            }
            b if b < 0x20 => {}
            b if b == 0x7f => {}
            b => {
                // ASCII reaches here directly; anything above goes through the
                // decoder, which may hold the byte until its sequence completes.
                let cp = if b < 0x80 {
                    Some(b as u16)
                } else {
                    utf8_push(b)
                };
                if let Some(cp) = cp {
                    put_cp(cp, &mut cur, &mut curfg);
                }
            }
        }
    }
    DIRTY.store(true, Ordering::Release);
}

/// Applies one SGR parameter, which is the subset of colour a shell prompt uses.
///
/// Codes only ever set the drawing colour; nothing here clears the screen or
/// moves the cursor, because the shell does not ask for either and a half
/// understood control code is worse than an ignored one.
fn apply_sgr(code: u8) {
    let fg = match code {
        0 | 39 => FG_WHITE,
        1 => FG_WHITE, // bold: nothing bolder to draw with
        30 => FG_WHITE,
        31 => FG_RED,
        32 => FG_GREEN,
        33 => FG_YELLOW,
        34 => FG_BLUE,
        35 => FG_MAGENTA,
        36 => FG_CYAN,
        37 => FG_WHITE,
        90 => FG_WHITE,
        92 => FG_GREEN,
        93 => FG_YELLOW,
        94 => FG_BLUE,
        96 => FG_CYAN,
        _ => CUR_COLOUR.load(Ordering::Relaxed),
    };
    CUR_COLOUR.store(fg, Ordering::Relaxed);
}

/// Moves a finished line into the scroll ring and clears it for the next one.
///
/// Takes the line by mutable reference and does **not** lock `CUR`: the caller
/// already holds that lock, and an earlier version re-locked it here, which the
/// kernel's own deadlock detector caught as "core 0 re-entered Mutex". The
/// detector earning its keep is worth recording -- a self-deadlock inside a
/// driver looks exactly like a hang with no output at all.
fn commit(line: &mut Line, fg: &mut LineFg) {
    let h = HEAD.load(Ordering::Relaxed) as usize;
    {
        let mut s = SCROLL.lock();
        s[h % SCROLL_ROWS] = *line;
    }
    {
        let mut s = SCROLL_FG.lock();
        s[h % SCROLL_ROWS] = *fg;
    }
    HEAD.store((h + 1) as u32, Ordering::Relaxed);
    *line = [SPACE; GRID_COLS];
    *fg = [FG_WHITE; GRID_COLS];
    CUR_COL.store(0, Ordering::Relaxed);
    DIRTY.store(true, Ordering::Release);
}

/// Draws the visible tail of the scroll ring into the grid.
fn redraw() {
    // Timed, because "the panel feels slow" is not a number and the cost has to be
    // attributable before it can be fixed. The figure reported is the last redraw's
    // duration in milliseconds, which is what a refresh rate is actually limited by.
    let started = crate::arch::xtensa::timer::uptime_ms();
    REDRAWS.fetch_add(1, Ordering::Relaxed);
    let h = HEAD.load(Ordering::Relaxed) as usize;
    let visible = core::cmp::min(TEXT_ROWS, SCROLL_ROWS);
    let valid = SHADOW_VALID.load(Ordering::Acquire);

    for i in 0..visible {
        let row = TEXT_FIRST_ROW + i;
        if row > TEXT_LAST_ROW {
            break;
        }

        // Copy one row out under the locks, then release them before touching the
        // bus. This is the whole point of the loop's shape.
        //
        // `Mutex::lock` calls `interrupts::disable` and holds them off until the
        // guard drops, so the previous version -- which kept all four locks alive
        // across the entire thirty-row draw -- stopped the timer tick for the length
        // of a full screen push. With ticks stopped nothing is preempted, so the
        // shell task never ran, so a `^C` typed at the panel was never delivered: the
        // board looked wedged for as long as the draw took and the signal arrived
        // only if it happened to finish. One row at a time bounds the window to a
        // single row push, which is what lets the scheduler run between rows.
        //
        // Lock order is `CUR` before `SCROLL`, the same order `feed()` takes them.
        let (line, fg) = {
            let cur = CUR.lock();
            let curfg = CUR_FG.lock();
            let s = SCROLL.lock();
            let sfg = SCROLL_FG.lock();
            let idx = window_index(h, visible, i);
            let last = i == visible - 1;
            if last {
                (*cur, *curfg)
            } else {
                (s[idx], sfg[idx])
            }
        };

        // Skip a row that is already on the glass. The first redraw paints
        // everything, because until then the shadow describes nothing.
        if valid {
            let same = {
                let sh = SHADOW.lock();
                let shfg = SHADOW_FG.lock();
                sh[i] == line && shfg[i] == fg
            };
            if same {
                ROWS_SKIPPED.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }

        // Resolved from palette indices to panel colours here, so the ring stays one
        // byte per cell and the driver keeps owning the colour values.
        let mut colours = [st7789::COLOUR_WHITE; GRID_COLS];
        for c in 0..GRID_COLS {
            colours[c] = palette(fg[c]);
        }
        let _ = st7789::draw_text_row_cp(
            row,
            &line,
            Some(&colours),
            st7789::COLOUR_WHITE,
            st7789::COLOUR_BLACK,
        );
        ROWS_DRAWN.fetch_add(1, Ordering::Relaxed);

        // Only after the push: a shadow updated first would claim a row was drawn
        // that a failed transfer never reached, and the row would then never be
        // painted again because every later comparison would match.
        {
            let mut sh = SHADOW.lock();
            let mut shfg = SHADOW_FG.lock();
            sh[i] = line;
            shfg[i] = fg;
        }
    }
    SHADOW_VALID.store(true, Ordering::Release);
    let elapsed = crate::arch::xtensa::timer::uptime_ms().wrapping_sub(started);
    LAST_REDRAW_MS.store(elapsed as u32, Ordering::Relaxed);
}

/// Fills the two bezel rows with the seat's identity.
///
/// They are the rows that tolerate clipping, and a label that is half behind the
/// bezel is still the right place for something a person only glances at.
pub fn draw_status() {
    let _ = st7789::draw_text_line(
        st7789::RESERVED_TOP_ROW,
        "seat0  panel+kbd",
        st7789::COLOUR_YELLOW,
        st7789::COLOUR_BLACK,
    );
    let _ = st7789::draw_text_line(
        st7789::RESERVED_BOTTOM_ROW,
        "serial tty0  ssh pts",
        st7789::COLOUR_BLUE,
        st7789::COLOUR_BLACK,
    );
}

/// Appends one codepoint to a string as UTF-8.
///
/// Only the three ranges the two glyph tables can produce are handled. Anything
/// else becomes `?`, which is also what the display would draw, so the text
/// reported here and the pixels on the glass never disagree about whether a
/// character was understood.
fn push_utf8(out: &mut alloc::string::String, cp: u16) {
    if cp < 0x80 {
        out.push(cp as u8 as char);
    } else if (0x80..0x800).contains(&cp) {
        let b = [0xC0 | (cp >> 6) as u8, 0x80 | (cp & 0x3F) as u8];
        if let Ok(s) = core::str::from_utf8(&b) {
            out.push_str(s);
        }
    } else {
        let b = [
            0xE0 | (cp >> 12) as u8,
            0x80 | ((cp >> 6) & 0x3F) as u8,
            0x80 | (cp & 0x3F) as u8,
        ];
        if let Ok(s) = core::str::from_utf8(&b) {
            out.push_str(s);
        }
    }
}

/// The visible screen as text, for the serial diagnostic.
///
/// Without this the panel is write-only from outside: its state was reported as
/// counters, and every question about what was actually drawn had to be answered
/// by a person looking at the glass. That is a poor feedback loop for debugging a
/// display and it is the reason this exists.
/// Ring index of the i-th row of the visible window.
///
/// The window ends at the line being typed, not at the last committed line: the
/// final row of the grid shows `CUR`, so the `visible - 1` ring rows above it are
/// the newest committed ones, `HEAD - 1` down to `HEAD - visible + 1`.
///
/// One function rather than the same expression written twice, because this is
/// where the picture was wrong. Both `redraw()` and `ring_lines()` used to start
/// the window at `HEAD - visible`, which is one row too far back: the most
/// recently committed row fell outside the window and was never drawn. That is
/// invisible until a line wraps, because until then the newest committed row is
/// off-screen work; after a wrap it is the row the prompt sits on, so typing past
/// the first row made the prompt row disappear and appear again one wrap later
/// (core-log entry 87). Two copies of an expression are two chances to disagree;
/// two calls to one function are none.
fn window_index(h: usize, visible: usize, i: usize) -> usize {
    (h + SCROLL_ROWS + 1 - visible + i) % SCROLL_ROWS
}

fn ring_lines(n: usize) -> alloc::string::String {
    let h = HEAD.load(Ordering::Relaxed) as usize;
    let visible = core::cmp::min(n, SCROLL_ROWS);
    // `CUR` before `SCROLL`, for the reason given in `redraw()`.
    let cur = CUR.lock();
    let s = SCROLL.lock();
    let cur_col = CUR_COL.load(Ordering::Relaxed) as usize;
    let mut out = alloc::string::String::new();
    for i in 0..visible {
        let idx = window_index(h, visible, i);
        let line = if i + 1 == visible { *cur } else { s[idx] };
        // Trailing blanks are padding, not content; trimming keeps the report
        // readable and makes a short line visibly short.
        let mut end = GRID_COLS;
        if i + 1 == visible {
            end = cur_col.min(GRID_COLS);
        } else {
            while end > 0 && line[end - 1] == SPACE {
                end -= 1;
            }
        }
        for c in 0..end {
            push_utf8(&mut out, line[c]);
        }
        out.push('\n');
    }
    out
}

pub fn render() -> alloc::string::String {
    let mut out = alloc::format!(
        "panel_running: {}\npanel_session: {}\npanel_head: {}\npanel_bytes_fed: {}\npanel_redraws: {}\npanel_keys_taken: {}\npanel_keys_dropped: {}\npanel_line_span: {}\npanel_rows_up: {}\npanel_rows_drawn: {}\npanel_rows_skipped: {}\npanel_redraw_ms: {}\n",
        RUNNING.load(Ordering::Acquire),
        session::PANEL_SESSION,
        HEAD.load(Ordering::Relaxed),
        BYTES_FED.load(Ordering::Relaxed),
        REDRAWS.load(Ordering::Relaxed),
        KEYS_TAKEN.load(Ordering::Relaxed),
        KEYS_DROPPED.load(Ordering::Relaxed),
        SPAN.load(Ordering::Relaxed),
        ROWS_UP.load(Ordering::Relaxed),
        ROWS_DRAWN.load(Ordering::Relaxed),
        ROWS_SKIPPED.load(Ordering::Relaxed),
        LAST_REDRAW_MS.load(Ordering::Relaxed),
    );
    out.push_str("--- panel screen ---\n");
    out.push_str(&ring_lines(TEXT_ROWS));
    out
}
