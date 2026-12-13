//! Pseudoterminals.
//!
//! ## What this is for
//!
//! A pty is a pair of endpoints with the kernel in the middle. One side -- the
//! *master* -- is held by whatever owns the terminal: a shell that wants to run a
//! job under one, or `rnsh` serving a session over Reticulum. The other side --
//! the *slave* -- is handed to the program as its stdin, stdout and stderr. Bytes
//! the program writes appear on the master; bytes the master writes appear to the
//! program as typed input.
//!
//! The pair exists because a pipe cannot do three things a terminal must:
//!
//! * **Edit input.** The slave holds a line discipline: erase, kill, and a buffer
//!   that accumulates until a newline. A program reading the slave gets finished
//!   lines and never sees a backspace. Without this every program needs its own
//!   line editor, which is why `sh` currently carries one and why the panel had to
//!   be taught to infer redraws from carriage returns.
//! * **Echo.** Typed characters come back to whoever is typing without the program
//!   writing them, so a program that is not reading still shows what was typed.
//! * **Report a size.** The program asks how wide the terminal is instead of
//!   assuming, which is the `TC_WINSIZE` path added in entry 88.
//!
//! ## What this is not, yet
//!
//! No job control. A real pty delivers `SIGINT` to a foreground process group when
//! `^C` is typed, and `SIGWINCH` when the size changes. The machinery is half
//! present -- `tcsetpgrp` stores a `fg_pgid` on the session -- but it is not wired
//! to this pair, and a `^C` here is passed through to the slave as a byte rather
//! than turned into a signal. That is stated rather than implied because a program
//! that expects `^C` to interrupt will instead see a character, and the difference
//! matters to anything with a prompt.

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;
use crate::vfs::inode::{DirEntry, Inode, InodeKind};
use alloc::collections::VecDeque;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// How many pairs can exist at once.
///
/// Each pair costs two rings and a line buffer. Four is enough for a shell running
/// a job while a second session waits, and small enough that the worst case is a
/// few kilobytes rather than a PSRAM allocation.
pub const MAX_PTYS: usize = 4;

/// Bytes that can be in flight in either direction before a write is refused.
const PTY_RING: usize = 4096;

/// Longest line the discipline will accumulate before it forces a newline.
///
/// A terminal has a limit here for the same reason a shell does: an endless line
/// with no newline would otherwise consume memory forever. POSIX leaves the number
/// to the implementation; this one is the same 256 that `sh` uses for its own line
/// buffer, so the two agree about what "too long" means.
const MAX_CANON: usize = 256;

/// Our own erases, so a program that talks to the slave directly can tell how many
/// bytes the discipline invented rather than received.
static ERASE_COUNT: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Master,
    Slave,
}

struct State {
    /// Bytes the master wrote and the slave has not read: raw, then edited.
    input: VecDeque<u8>,
    /// Completed lines the slave may read, when the discipline is on.
    lines: VecDeque<u8>,
    /// The line being typed, before a newline completes it.
    editing: Vec<u8>,
    /// Bytes the slave wrote and the master has not read.
    output: VecDeque<u8>,
    cols: u16,
    rows: u16,
    /// Canonical mode: line editing, echo, and reads that wait for a newline.
    canonical: bool,
    echo: bool,
    master_open: bool,
    slave_open: bool,
    /// Tasks waiting for a byte, one list per end.
    ///
    /// A terminal read waits. That is not a nicety: `cat` treats a failed read as
    /// fatal and exits, so returning `EAGAIN` from an empty pty made every ordinary
    /// program fail to work on one. The pipe code established this pattern --
    /// enqueue the tid and go Blocked while still holding the state lock, then wake
    /// the other side on write -- and a pty is the same shape, so it uses the same
    /// one rather than inventing a second.
    master_readers: Vec<crate::scheduler::task::Tid>,
    slave_readers: Vec<crate::scheduler::task::Tid>,
}

pub struct PtyPair {
    index: usize,
    /// The process group that owns this terminal.
    ///
    /// Set from the master with `TC_SETPGRP`, and read by the discipline when a
    /// signal key is typed. Zero means nobody owns it yet, and a signal key then
    /// does nothing rather than being delivered to group 0 -- which would mean
    /// "every process in the caller's group" and is exactly the sort of default
    /// that turns one `^C` into a system-wide event.
    fg_pgid: AtomicU32,
    state: Mutex<State>,
    /// Distinguishes a reused slot from the pair that was there before, so a stale
    /// fd cannot read the new pair's bytes after the old one was closed.
    ///
    /// `u32` and not `u64` because this target has no 64-bit atomics -- the same
    /// constraint that made `getuid` pack its two ids into a `usize`. Wrapping after
    /// four billion pty allocations is not a means of confusing a live fd with a
    /// stale one in practice.
    generation: AtomicU32,
    /// True once the pair has been allocated by an open of `/dev/ptmx`.
    allocated: AtomicBool,
}

impl PtyPair {
    const fn new(index: usize) -> Self {
        PtyPair {
            index,
            fg_pgid: AtomicU32::new(0),
            state: Mutex::new(State {
                input: VecDeque::new(),
                lines: VecDeque::new(),
                editing: Vec::new(),
                output: VecDeque::new(),
                cols: 0,
                rows: 0,
                canonical: true,
                echo: true,
                master_open: false,
                slave_open: false,
                master_readers: Vec::new(),
                slave_readers: Vec::new(),
            }),
            generation: AtomicU32::new(0),
            allocated: AtomicBool::new(false),
        }
    }
}

static PTYS: [PtyPair; MAX_PTYS] = [
    PtyPair::new(0),
    PtyPair::new(1),
    PtyPair::new(2),
    PtyPair::new(3),
];

/// Takes the first free pair, or None when all four are in use.
///
/// The slot is claimed before anything else, so two concurrent opens cannot pick the
/// same one. A pair whose master and slave are both closed is free again.
fn alloc() -> Option<usize> {
    for p in PTYS.iter() {
        if p
            .allocated
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            let mut st = p.state.lock();
            st.input.clear();
            st.lines.clear();
            st.editing.clear();
            st.output.clear();
            st.cols = 0;
            st.rows = 0;
            st.canonical = true;
            st.echo = true;
            st.master_open = false;
            st.slave_open = false;
            st.master_readers.clear();
            st.slave_readers.clear();
            drop(st);
            p.fg_pgid.store(0, Ordering::Release);
            p.generation.fetch_add(1, Ordering::AcqRel);
            return Some(p.index);
        }
    }
    None
}

fn pair(index: usize) -> Option<&'static PtyPair> {
    PTYS.get(index)
}

/// True while either end is open, for a directory listing that should not show a
/// pair nobody holds.
fn live(index: usize) -> bool {
    match pair(index) {
        Some(p) => {
            let st = p.state.lock();
            st.master_open || st.slave_open
        }
        None => false,
    }
}

/// Wakes every task waiting on one end.
///
/// Called with the state lock held, the same way the pipe code wakes its waiters:
/// a woken task cannot re-inspect the ring until this lock is released, so it cannot
/// observe a wakeup before the bytes that justified it.
fn wake(list: &mut Vec<crate::scheduler::task::Tid>) {
    for &tid in list.iter() {
        crate::scheduler::unblock_task(tid);
    }
    list.clear();
}

/// Feeds bytes from the master through the line discipline.
///
/// This is where a pty stops being a pipe. In canonical mode a byte is either an
/// editing instruction, the end of a line, or content:
///
/// * `0x7f` and `0x08` erase one character from the line being typed, and echo
///   "backspace, space, backspace" so the character visibly disappears.
/// * `0x15` kills the whole line.
/// * `\r` and `\n` end the line: the accumulated text plus `\n` goes to the reader
///   and the echo becomes `\r\n`, which is what makes Enter look like Enter.
/// * A byte that overflows `MAX_CANON` ends the line early rather than growing
///   without bound.
///
/// In raw mode every byte is passed through and nothing is echoed, which is what a
/// program that wants to interpret keystrokes itself needs.
fn discipline(p: &PtyPair, bytes: &[u8]) {
    let mut st = p.state.lock();
    let echo = st.echo && st.canonical;
    let mut back: Vec<u8> = Vec::with_capacity(bytes.len() * 2);

    // Signals raised by this write, delivered after the lock is dropped. The
    // discipline must not reach for the process table while holding the pair's
    // state: nothing in signal delivery takes a pty lock today, and keeping the two
    // apart means nothing has to remember that later.
    let mut raise: i32 = 0;

    for &b in bytes {
        if !st.canonical {
            st.lines.push_back(b);
            continue;
        }
        match b {
            0x7f | 0x08 => {
                if st.editing.pop().is_some() {
                    back.extend_from_slice(b"\x08 \x08");
                    ERASE_COUNT.fetch_add(1, Ordering::Relaxed);
                }
            }
            0x15 => {
                let n = st.editing.len();
                st.editing.clear();
                for _ in 0..n {
                    back.extend_from_slice(b"\x08 \x08");
                }
            }
            // `^C` and `^\` are signals, not characters.
            //
            // This is `ISIG`, and it is the half of job control that a user meets
            // first: typing `^C` has to interrupt the job, not insert an invisible
            // byte into its input. Before this the match fell through to the default
            // arm, so `^C` was pushed into the line buffer and delivered to the
            // program as data whenever the line was submitted -- which is why the
            // session consoles already translated it in `push_input` while a pty did
            // not.
            //
            // The line being typed is discarded, because a terminal does that: the
            // command you interrupted is not going to run. The echo is the two
            // characters a terminal shows so the interruption is visible.
            0x03 => {
                // Queued as echo, which the loop below drains in one place. Pushing
                // it to the output ring here as well was the first version of this
                // and it printed `^C` twice: the same two bytes, once directly and
                // once through `back`.
                st.editing.clear();
                back.extend_from_slice(b"^C\r\n");
                raise = crate::session::SIGINT;
            }
            0x1c => {
                st.editing.clear();
                back.extend_from_slice(b"^\\\r\n");
                raise = crate::session::SIGQUIT;
            }
            // `^Z` suspends rather than ends. The line in progress is discarded for
            // the same reason `^C` discards it: the job stopped where it was and will
            // be resumed, so a half-typed command has nowhere to go.
            0x1a => {
                st.editing.clear();
                back.extend_from_slice(b"^Z\r\n");
                raise = crate::session::SIGTSTP;
            }
            b'\r' | b'\n' => {
                // One newline regardless of which the typist's terminal sends, so a
                // CRLF arriving from a remote client does not produce a blank line.
                if b == b'\n' && st.editing.is_empty() && st.lines.back() == Some(&b'\n') {
                    // The '\n' of a CRLF whose '\r' already ended the line.
                    continue;
                }
                let mut line: Vec<u8> = core::mem::take(&mut st.editing);
                line.push(b'\n');
                for byte in line {
                    if st.lines.len() < PTY_RING {
                        st.lines.push_back(byte);
                    }
                }
                back.extend_from_slice(b"\r\n");
            }
            _ => {
                st.editing.push(b);
                back.push(b);
                if st.editing.len() >= MAX_CANON {
                    let mut line: Vec<u8> = core::mem::take(&mut st.editing);
                    line.push(b'\n');
                    for byte in line {
                        if st.lines.len() < PTY_RING {
                            st.lines.push_back(byte);
                        }
                    }
                    back.extend_from_slice(b"\r\n");
                }
            }
        }
    }

    // Echo goes back to whoever is typing, which is the master side.
    if echo {
        for b in back {
            if st.output.len() < PTY_RING {
                st.output.push_back(b);
            }
        }
    }
    // The program was waiting on the other end of this write.
    wake(&mut st.slave_readers);
    if echo {
        wake(&mut st.master_readers);
    }
    drop(st);

    if raise != 0 {
        let pgid = p.fg_pgid.load(Ordering::Acquire);
        if pgid != 0 {
            crate::session::deliver_signal_to_pgid(pgid, raise);
        }
    }
}

/// An endpoint. Both ends share the pair; `side` says which one this is.
struct PtyNode {
    index: usize,
    side: Open,
    generation: u32,
}

impl PtyNode {
    fn pair(&self) -> KResult<&'static PtyPair> {
        let p = pair(self.index).ok_or(KError::InvalidArgument)?;
        if p.generation.load(Ordering::Acquire) != self.generation {
            return Err(KError::BadFd);
        }
        Ok(p)
    }
}

impl Inode for PtyNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    /// Distinguishes the two ends of the same pair, so a program that opened both
    /// can tell them apart with `fstat`.
    fn inode_key(&self) -> (usize, u64) {
        (
            self as *const Self as *const () as usize,
            self.index as u64,
        )
    }

    /// Reads from one end, waiting until there is something to read.
    ///
    /// Blocking is what makes this a terminal rather than a pipe with a line editor.
    /// `cat` treats `EAGAIN` as fatal -- it printed "read error" and exited the
    /// first time this returned `WouldBlock`, which is the ordinary program's
    /// behaviour and not a bug in `cat`. POSIX gives a terminal `VMIN` and `VTIME`
    /// for the same reason: a read that returns nothing is a read nobody can use.
    ///
    /// End of file is returned as zero when the *other* end is closed, which is what
    /// a program needs to stop. An empty pty with both ends open is not end of file
    /// and never reports as such.
    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let p = self.pair()?;
        loop {
            let mut st = p.state.lock();
            let (empty, peer_open) = match self.side {
                Open::Master => (st.output.is_empty(), st.slave_open),
                Open::Slave => (st.lines.is_empty(), st.master_open),
            };
            if !empty {
                let n = match self.side {
                    Open::Master => {
                        let n = buf.len().min(st.output.len());
                        for slot in buf.iter_mut().take(n) {
                            *slot = st.output.pop_front().unwrap_or(0);
                        }
                        n
                    }
                    Open::Slave => {
                        let n = buf.len().min(st.lines.len());
                        for slot in buf.iter_mut().take(n) {
                            *slot = st.lines.pop_front().unwrap_or(0);
                        }
                        n
                    }
                };
                // Space just freed up. Nothing blocks on write here -- a full ring
                // refuses rather than waiting -- so there is no writer to wake. The
                // reader lists belong to the *write* paths to clear.
                return Ok(n);
            }
            if !peer_open {
                // The other end is gone and nothing is left: this is end of file.
                return Ok(0);
            }
            let tid = crate::scheduler::current();
            match self.side {
                Open::Master => st.master_readers.push(tid),
                Open::Slave => st.slave_readers.push(tid),
            }
            // Blocked while still holding the lock, so a writer cannot observe this
            // tid on the list without also seeing it Blocked. Same argument as the
            // pipe: `unblock_task` no-ops on a Ready task, and a wakeup landing in
            // that window would be lost with data sitting in the ring.
            crate::scheduler::block_current_noswitch();
            drop(st);
            crate::scheduler::yield_now();
        }
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let p = match self.pair() {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        match self.side {
            Open::Master => {
                // The master's bytes are input to the program, so they go through
                // the discipline rather than straight into a buffer.
                discipline(p, buf);
                Ok(buf.len())
            }
            Open::Slave => {
                // The program's bytes are output. With post-processing on, a `\n`
                // becomes `\r\n` so text written the way a file would be written
                // still lands correctly on a terminal.
                //
                // Room is checked once, for the worst case, before anything is
                // queued. One lock per write instead of one per byte, and a write
                // that does not fit is refused whole rather than landing half in
                // the ring -- which would put a partial line on the glass with no
                // way to know it was partial.
                let mut st = p.state.lock();
                let post = st.canonical;
                let need = if post {
                    buf.iter().filter(|&&b| b == b'\n').count() + buf.len()
                } else {
                    buf.len()
                };
                if st.output.len() + need > PTY_RING {
                    return Err(KError::NoSpace);
                }
                for &b in buf {
                    if post && b == b'\n' {
                        st.output.push_back(b'\r');
                    }
                    st.output.push_back(b);
                }
                wake(&mut st.master_readers);
                Ok(buf.len())
            }
        }
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        let p = self.pair()?;
        match cmd {
            crate::session::TC_RAW => {
                let mut st = p.state.lock();
                let raw = arg != 0;
                st.canonical = !raw;
                st.echo = !raw;
                Ok(0)
            }
            crate::session::TC_WINSIZE => {
                let st = p.state.lock();
                Ok(((st.rows as usize) << 16) | st.cols as usize)
            }
            crate::session::TC_SETWINSIZE => {
                let cols = (arg & 0xFFFF) as u16;
                let rows = ((arg >> 16) & 0xFFFF) as u16;
                let changed = {
                    let mut st = p.state.lock();
                    let changed = st.cols != cols || st.rows != rows;
                    st.cols = cols;
                    st.rows = rows;
                    changed
                };
                // Only on a real change. A program that redraws itself in response to
                // `SIGWINCH` would otherwise redraw on every redundant set, and
                // resizing is the one signal where doing nothing is noticeable.
                if changed {
                    let pgid = p.fg_pgid.load(Ordering::Acquire);
                    if pgid != 0 {
                        crate::session::deliver_signal_to_pgid(pgid, crate::session::SIGWINCH);
                    }
                }
                Ok(0)
            }
            crate::session::TC_SETPGRP => {
                // The group is accepted as given. Refusing a group that does not
                // exist would be checking a fact that can change before the next
                // keystroke, and a `^C` for a group that has since exited is already
                // handled: delivery simply matches nothing.
                p.fg_pgid.store(arg as u32, Ordering::Release);
                Ok(0)
            }
            crate::session::TC_GETPGRP => Ok(p.fg_pgid.load(Ordering::Acquire) as usize),
            crate::session::TC_ISATTY => Ok(1),
            crate::session::TC_PTSNAME => Ok(self.index),
            _ => Err(KError::NotSupported),
        }
    }

    fn on_close(&self) -> KResult<()> {
        let p = self.pair()?;
        let mut st = p.state.lock();
        match self.side {
            Open::Master => st.master_open = false,
            Open::Slave => st.slave_open = false,
        }
        // Wake the end that is still open: its next read has to see end of file
        // rather than wait for a write that can no longer come.
        wake(&mut st.master_readers);
        wake(&mut st.slave_readers);
        let free = !st.master_open && !st.slave_open;
        drop(st);
        if free {
            // Both ends are gone, so the slot can be handed out again. Edge-triggered
            // rather than a hangup byte: a reader that finds the master closed has
            // nothing left to read either way, and inventing `EIO` here would need
            // every caller to handle an error a closed pipe does not raise.
            p.allocated.store(false, Ordering::Release);
        }
        Ok(())
    }
}

/// `/dev/ptmx`: every open mints a new pair.
///
/// The node itself holds no state. It is a factory, which is why it implements
/// `open_fresh` -- without that hook the fd would point at this object and every
/// open would share one pair.
struct PtmxNode;

impl Inode for PtmxNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn open_fresh(&self) -> KResult<Option<Arc<dyn Inode>>> {
        let index = alloc().ok_or(KError::NoSpace)?;
        let p = pair(index).ok_or(KError::InvalidArgument)?;
        {
            let mut st = p.state.lock();
            st.master_open = true;
        }
        Ok(Some(Arc::new(PtyNode {
            index,
            side: Open::Master,
            generation: p.generation.load(Ordering::Acquire),
        })))
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        // Reached only if someone reads the factory node itself, which `open_fresh`
        // prevents. Refusing is better than quietly reading somebody's terminal.
        Err(KError::InvalidArgument)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::InvalidArgument)
    }
}

/// A slave opened by name.
fn open_slave(index: usize) -> KResult<Arc<dyn Inode>> {
    if index >= MAX_PTYS {
        return Err(KError::NotFound);
    }
    if !live(index) {
        // A name that was never handed out, and is not a pair that exists because
        // its master has been closed. `/dev/pts/0` before any `/dev/ptmx` open is
        // not a terminal, and saying so is more useful than creating one.
        return Err(KError::NotFound);
    }
    let p = pair(index).ok_or(KError::NotFound)?;
    {
        let mut st = p.state.lock();
        st.slave_open = true;
    }
    Ok(Arc::new(PtyNode {
        index,
        side: Open::Slave,
        generation: p.generation.load(Ordering::Acquire),
    }))
}

/// `/dev/pts`: the directory of live slaves.
struct PtsDir;

impl Inode for PtsDir {
    fn kind(&self) -> InodeKind {
        InodeKind::Dir
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::IsADirectory)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::IsADirectory)
    }

    /// Lists only the pairs that exist, so a listing of `/dev/pts` shows terminals
    /// rather than every slot the array happens to have.
    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        let mut seen = 0usize;
        for i in 0..MAX_PTYS {
            if !live(i) {
                continue;
            }
            if seen == index {
                return Ok(Some(DirEntry {
                    name: alloc::format!("{}", i),
                    kind: InodeKind::Device,
                    ino: i as u64 + 1,
                    meta: None,
                }));
            }
            seen += 1;
        }
        Ok(None)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        // Parsed rather than scanned: the name is a number and a name that is not
        // one cannot be a slave, so there is nothing to look up.
        let mut n: usize = 0;
        if name.is_empty() || name.len() > 3 {
            return Err(KError::NotFound);
        }
        for c in name.bytes() {
            if !c.is_ascii_digit() {
                return Err(KError::NotFound);
            }
            n = n * 10 + (c - b'0') as usize;
        }
        open_slave(n)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::PermissionDenied)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::PermissionDenied)
    }
}

/// Registers `/dev/ptmx` and `/dev/pts` on the device filesystem.
pub fn init(devfs: &Arc<crate::vfs::devfs::DevFs>) -> KResult<()> {
    crate::vfs::devfs::register_node(devfs, "ptmx", Arc::new(PtmxNode))?;
    crate::vfs::devfs::register_node(devfs, "pts", Arc::new(PtsDir))?;
    Ok(())
}

/// Readout for `/proc` style introspection.
pub fn render() -> alloc::string::String {
    let mut out = alloc::string::String::new();
    let mut live_count = 0usize;
    for i in 0..MAX_PTYS {
        if !live(i) {
            continue;
        }
        live_count += 1;
        let p = match pair(i) {
            Some(p) => p,
            None => continue,
        };
        let st = p.state.lock();
        out.push_str(&alloc::format!(
            "pty{}: cols={} rows={} canonical={} echo={} master={} slave={} in={} out={} editing={}\n",
            i,
            st.cols,
            st.rows,
            st.canonical,
            st.echo,
            st.master_open,
            st.slave_open,
            st.lines.len(),
            st.output.len(),
            st.editing.len(),
        ));
    }
    out.push_str(&alloc::format!(
        "pty_count: {}\npty_erases: {}\n",
        live_count,
        ERASE_COUNT.load(Ordering::Relaxed),
    ));
    out
}

// ---------------------------------------------------------------------------
// Attachment: a session channel delegating to a pair
// ---------------------------------------------------------------------------
//
// An interactive session needs the program's stdin and stdout to be a terminal,
// and the thing a session channel already is -- the stdio of a task -- can
// delegate to a pair instead of to a byte ring. That is the whole trick: the
// shell keeps the fds it always had, and the channel underneath them changes what
// it means. Nothing in the fd table, the ELF loader or the shell had to learn
// about ptys.
//
// The three entry points below are the only surface. `attach` allocates a pair and
// returns its index; the channel stores that index and calls in.

/// Allocates a pair for a session and returns its index.
///
/// The pair starts with nobody holding either end: `attach` marks the slave open on
/// the session's behalf, because the session channel *is* the slave as far as the
/// program can tell, and the master is written to and drained by the net task.
pub fn attach() -> Option<usize> {
    let index = alloc()?;
    let p = pair(index)?;
    {
        let mut st = p.state.lock();
        st.slave_open = true;
    }
    Some(index)
}

/// Releases a pair a session attached, at session end.
///
/// Called when the channel is destroyed rather than when a program exits: the pair
/// belongs to the session, and a session that runs two commands in a row wants the
/// same terminal for both.
pub fn detach(index: usize) {
    if let Some(p) = pair(index) {
        {
            let mut st = p.state.lock();
            st.master_open = false;
            st.slave_open = false;
            wake(&mut st.master_readers);
            wake(&mut st.slave_readers);
        }
        p.allocated.store(false, Ordering::Release);
    }
}

/// Reads what the program typed, without waiting.
///
/// A session channel cannot block -- its `read` reports `WouldBlock` and the shell
/// yields -- so the blocking `read_at` is the wrong one here. Both exist because
/// both callers are real: a program with the slave on fd 0 must wait, and a channel
/// polled by a shell must not.
pub fn channel_read(index: usize, buf: &mut [u8]) -> KResult<usize> {
    let p = pair(index).ok_or(KError::BadFd)?;
    let mut st = p.state.lock();
    if st.lines.is_empty() {
        return Err(KError::WouldBlock);
    }
    let n = core::cmp::min(buf.len(), st.lines.len());
    for slot in buf.iter_mut().take(n) {
        *slot = st.lines.pop_front().unwrap_or(0);
    }
    Ok(n)
}

/// Writes the program's output, which lands in the master's read ring.
///
/// Post-processing lives in the pair, so this does not add `\r` itself; the pair
/// already turns `\n` into `\r\n` when it is in canonical mode, which is exactly
/// when the far end is a person's terminal.
pub fn channel_write(index: usize, buf: &[u8]) -> KResult<usize> {
    let p = pair(index).ok_or(KError::BadFd)?;
    let mut st = p.state.lock();
    let post = st.canonical;
    let need = if post {
        buf.iter().filter(|&&b| b == b'\n').count() + buf.len()
    } else {
        buf.len()
    };
    if st.output.len() + need > PTY_RING {
        return Err(KError::WouldBlock);
    }
    for &b in buf {
        if post && b == b'\n' {
            st.output.push_back(b'\r');
        }
        st.output.push_back(b);
    }
    wake(&mut st.master_readers);
    Ok(buf.len())
}

/// Feeds bytes from the wire through the discipline, as if typed.
pub fn channel_push(index: usize, data: &[u8]) {
    if let Some(p) = pair(index) {
        discipline(p, data);
    }
}

/// Drains the master's read ring, which is what the wire should carry.
pub fn channel_drain(index: usize, out: &mut Vec<u8>) {
    let Some(p) = pair(index) else { return };
    let mut st = p.state.lock();
    while let Some(b) = st.output.pop_front() {
        if out.len() >= PTY_RING {
            // Put it back rather than dropping it: the caller will ask again, and a
            // dropped byte here is a character missing from somebody's terminal.
            st.output.push_front(b);
            break;
        }
        out.push(b);
    }
}

/// True when the pair has output waiting, so a pump can avoid a pointless drain.
pub fn channel_has_output(index: usize) -> bool {
    match pair(index) {
        Some(p) => !p.state.lock().output.is_empty(),
        None => false,
    }
}

/// Sets raw (canonical off, echo off) on an attached pair.
pub fn channel_set_raw(index: usize, raw: bool) {
    if let Some(p) = pair(index) {
        let mut st = p.state.lock();
        st.canonical = !raw;
        st.echo = !raw;
    }
}

/// The attached pair's geometry, so a session can report the client's size.
pub fn channel_winsize(index: usize) -> (u16, u16) {
    match pair(index) {
        Some(p) => {
            let st = p.state.lock();
            (st.cols, st.rows)
        }
        None => (0, 0),
    }
}

/// Sets an attached pair's geometry from what a client reported.
///
/// Separate from `TC_SETWINSIZE` because that path also raises `SIGWINCH` to the
/// foreground group, and a client reporting its size at connect time is not a
/// resize: waking a program to tell it the size it has always had would make the
/// first draw of every session redraw itself.
pub fn channel_set_winsize(index: usize, cols: u16, rows: u16) {
    if let Some(p) = pair(index) {
        let mut st = p.state.lock();
        st.cols = cols;
        st.rows = rows;
    }
}

/// Names the group that owns an attached pair.
///
/// The pair needs this to deliver `ISIG` at all: a `^C` goes to whatever group owns
/// the terminal, and a shell names it with `tcsetpgrp` after forking a job. While
/// this was unset, `^C` at an interactive session echoed and did nothing, which
/// looks exactly like a working terminal until you try to interrupt something.
pub fn channel_set_pgrp(index: usize, pgid: u32) {
    if let Some(p) = pair(index) {
        p.fg_pgid.store(pgid, Ordering::Release);
    }
}
