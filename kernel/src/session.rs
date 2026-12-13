#![allow(dead_code)]

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::uart;
use crate::prelude::*;
use crate::vfs::inode::{Inode, InodeKind};
use alloc::collections::{BTreeMap, VecDeque};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub type SessionId = u32;

/// The boot console. Fixed id because main wires it before anything else exists.
pub const UART_SESSION: SessionId = 0;

/// The panel session: seat0.
///
/// A fixed id, like the serial console and unlike an SSH channel, because the
/// panel is a seat rather than a login. It is deliberately not 0 so the two are
/// distinguishable in `ps` and in any log that prints a session id.
pub const PANEL_SESSION: SessionId = 1;

const RING_CAP: usize = 16 * 1024;

// Terminal control requests, shared by every console-shaped node: the session
// consoles and the pty pair both answer these.
//
// Numbers in one block so a caller can tell a terminal ioctl from a driver's own at
// a glance, and defined here rather than per-driver because a program holding an fd
// should not have to know which kind of terminal it is holding to ask how wide it
// is. `TC_WINSIZE` returns `rows << 16 | cols` in the ioctl's value, so there is no
// user pointer to validate; `TC_SETWINSIZE` takes the same packing as its argument.

/// 1 stops output post-processing, 0 restores it. Binary on the wire, text on the
/// screen.
pub const TC_RAW: u32 = 0x7001;
/// Terminal geometry as `rows << 16 | cols`. Zeroes mean the console cannot say.
pub const TC_WINSIZE: u32 = 0x7002;
/// Sets terminal geometry, argument packed the same way as `TC_WINSIZE` returns.
pub const TC_SETWINSIZE: u32 = 0x7003;
/// Returns 1 for a terminal and `ENOTTY` for anything else.
///
/// The kernel's `isatty`. POSIX spells this as "did `tcgetattr` succeed", which
/// needs a termios struct this kernel does not have; a request whose whole purpose
/// is to answer the question is both smaller and impossible to misread, and a
/// program that only wants to know whether to colour its output does not need the
/// rest of termios to find out.
pub const TC_ISATTY: u32 = 0x7004;
/// Returns the slave number of this pair, for building `/dev/pts/N`.
pub const TC_PTSNAME: u32 = 0x7005;
/// Names the process group that owns this terminal, which is what makes job
/// control possible: a `^C` typed at the terminal is delivered to *that* group
/// and not to whoever happens to be running.
///
/// The kernel's `tcsetpgrp`, taking the group as the argument rather than a
/// pointer. Session consoles have carried a `fg_pgid` since before this, set
/// through the `tcsetpgrp` syscall; a pty has no session behind it, so it needs
/// its own way in, and an ioctl keeps it beside `TC_WINSIZE` rather than adding a
/// syscall to a table that is full at 0..=49.
pub const TC_SETPGRP: u32 = 0x7006;
/// Returns the process group named by `TC_SETPGRP`, or 0 for none.
pub const TC_GETPGRP: u32 = 0x7007;

/// `SIGINT`, delivered by `^C` at a terminal.
pub const SIGINT: i32 = 2;
/// `SIGQUIT`, delivered by `^\` at a terminal.
pub const SIGQUIT: i32 = 3;
/// `SIGWINCH`, delivered when a terminal's size changes.
pub const SIGWINCH: i32 = 28;
/// `SIGTSTP`, delivered by `^Z` at a terminal: suspend the foreground job.
pub const SIGTSTP: i32 = 20;
/// `SIGCONT`, which resumes a suspended job.
pub const SIGCONT: i32 = 18;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChannelKind {
    /// The serial console. Bytes go straight out through the UART driver, which
    /// blocks until they are on the wire. There is exactly one of these and the
    /// driver already buffers, so this arm needs no ring of its own.
    Uart,

    /// One SSH channel. Bytes are parked here and moved onto the wire by the net
    /// task, so this arm has rings and can run out of room.
    Ssh { channel_id: u32 },

    /// The panel: the LCD and the BLE keyboard, which are one seat.
    ///
    /// This mirrors how a Linux machine is arranged. A *seat* is a set of
    /// physically co-located hardware -- one display, one keyboard -- that a
    /// person sits down at; logind guarantees `seat0` exists and it is the
    /// machine's own console. Serial and SSH carry no seat tag of any kind, so
    /// they are remote or recovery doors, not seats. The panel and the keyboard
    /// are the only co-located pair on this board, so this is seat0 and the
    /// other two cannot be.
    ///
    /// Bytes are parked in rings like the SSH arm, because the panel task drains
    /// them at its own rate and the writer must not block on a slow redraw.
    Panel,

    /// One `rnsh` command, whose output goes back over a Reticulum link.
    ///
    /// The same rings as the SSH arm and for the same reason, but keyed by link
    /// rather than by SSH channel id: the net task is what moves these bytes onto
    /// the wire, and it identifies the session by the link it belongs to.
    Rnsh { link_id: [u8; 16] },
}

pub struct SessionChannel {
    pub id: SessionId,
    pub kind: ChannelKind,

    /// Who authenticated on this session, or None for the console, which has no
    /// login. A task entry takes a usize and a name is a String, so this is how the
    /// user reaches the shell: the task gets its session id and looks itself up.
    pub user: Option<String>,

    /// wire -> session. Unused by the Uart arm, which reads the FIFO directly.
    to_session: Mutex<VecDeque<u8>>,

    /// session -> wire. Unused by the Uart arm.
    from_session: Mutex<VecDeque<u8>>,

    /// Foreground process group id for TTY job control (`0` = interactive shell owns TTY).
    fg_pgid: AtomicU32,

    /// Index of the pty pair this channel's stdio is attached to, or `None`.
    ///
    /// When set, `read` and `write` reach the pair instead of the rings, and the
    /// program on the other side of those fds is on a terminal without knowing it.
    /// The alternative was to seed the fd table with a different inode for
    /// interactive sessions, which would have meant every consumer of a session --
    /// the ELF loader, the shell, the fd table -- learning what a pty is. This way
    /// only the channel does.
    pty: core::sync::atomic::AtomicI32,

    /// Text size the far end reported, if it reported one.
    ///
    /// `0` in either field means it did not, and that distinction is the same one
    /// `TC_WINSIZE` makes: a client that never sent a `pty-req` size has an unknown
    /// terminal, not an 80x24 one. Kept on the channel because the size arrives with
    /// the channel request and the channel is what survives between requests.
    client_cols: AtomicU32,
    client_rows: AtomicU32,

    /// Output post-processing off, for a caller sending bytes rather than text.
    ///
    /// ONLCR is right for a terminal and wrong for a file: it turns every 0x0a in
    /// a stream into CRLF, so a binary copied to the wire arrives corrupted. POSIX
    /// solves this with termios; this is the same idea with the one bit that
    /// exists here. A program that emits binary sets it, and sets it back.
    raw: AtomicBool,

    open: AtomicBool,

    /// The command an `exec` request asked to run, or None for an interactive
    /// session.
    ///
    /// Held here rather than passed to the task entry because an entry point takes
    /// a `usize`, and it is the same route `user` travels: the task gets its session
    /// id and looks itself up. SFTP's `exec` is not the same request shape as a
    /// shell -- the client asked for one command, not a terminal -- so the difference
    /// has to survive the trip into the task, and this is where it survives.
    exec: Mutex<Option<String>>,
}

impl SessionChannel {
    /// Records what an `exec` request wants run. Set before the shell task is
    /// unblocked, so the task cannot miss it.
    pub fn set_exec(&self, cmd: String) {
        *self.exec.lock() = Some(cmd);
    }

    /// The command to run, if this session was opened by `exec`.
    pub fn exec_command(&self) -> Option<String> {
        self.exec.lock().clone()
    }

    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }

    pub fn close(&self) {
        self.open.store(false, Ordering::Release);
        self.to_session.lock().clear();
        self.from_session.lock().clear();
    }

    /// Accepts as much as fits and reports how much that was, which may be short.
    /// Never blocks and never spins.
    ///
    /// Blocking here would be legal -- vfs::write releases the fd table guard
    /// before it calls write_at -- but it would need a wakeup protocol with the
    /// drain task, and a short count plus a retry one level up buys the same
    /// thing for nothing. Callers that must not lose bytes loop until done and
    /// yield between attempts, which they can only do outside the VFS.
    ///
    /// "Ring full, try again" and "session is gone" MUST NOT both be Ok(0): a
    /// caller looping until it has written everything would spin forever on a
    /// closed channel. So: WouldBlock (EAGAIN) means retry, IoError (EIO) means
    /// stop, which is also what POSIX gives you for writing to a hung-up
    /// terminal.
    pub fn write(&self, buf: &[u8]) -> KResult<usize> {
        if !self.is_open() {
            return Err(KError::IoError);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        // ONLCR lives here, in the terminal, not in the shell. Callers emit a bare
        // \n and a channel turns it into \r\n on the way out; a file inode does no
        // such thing, so `echo x > f` lands as LF the way it should. That also
        // stops redirection from being a special case in the shell.
        // Raw output skips ONLCR entirely. Folding it into one branch here keeps
        // both arms from having to know about it.
        if self.raw.load(Ordering::Relaxed) {
            return match self.kind {
                ChannelKind::Uart => {
                    uart::write(buf);
                    Ok(buf.len())
                }
                ChannelKind::Ssh { .. } | ChannelKind::Panel | ChannelKind::Rnsh { .. } => {
                    let mut ring = self.from_session.lock();
                    let n = core::cmp::min(RING_CAP.saturating_sub(ring.len()), buf.len());
                    ring.extend(buf[..n].iter().copied());
                    match n {
                        0 => Err(KError::WouldBlock),
                        n => Ok(n),
                    }
                }
            };
        }

        match self.kind {
            // uart::write always takes the whole slice, so this arm can neither
            // tear a \r\n nor report WouldBlock.
            ChannelKind::Uart => {
                let mut rx = [0u8; 64];
                let got = uart::read(&mut rx);
                if got > 0 {
                    let _ = push(&self.to_session, &rx[..got]);
                }
                for (body, nl) in onlcr_chunks(buf) {
                    if !body.is_empty() {
                        uart::write(body);
                    }
                    if nl {
                        uart::write(b"\r\n");
                    }
                    let got2 = uart::read(&mut rx);
                    if got2 > 0 {
                        let _ = push(&self.to_session, &rx[..got2]);
                    }
                }
                Ok(buf.len())
            }
            ChannelKind::Panel | ChannelKind::Ssh { .. } | ChannelKind::Rnsh { .. } => {
                if let Some(idx) = self.pty_index() {
                    return crate::drivers::pty::channel_write(idx, buf);
                }
                let mut ring = self.from_session.lock();
                let mut taken = 0usize;
                for (body, nl) in onlcr_chunks(buf) {
                    let n = core::cmp::min(RING_CAP.saturating_sub(ring.len()), body.len());
                    ring.extend(body[..n].iter().copied());
                    taken += n;
                    if n < body.len() {
                        break;
                    }
                    if nl {
                        // All or nothing: half a \r\n on the wire is worse than
                        // none, so leave the \n for the caller's next attempt.
                        if RING_CAP.saturating_sub(ring.len()) < 2 {
                            break;
                        }
                        ring.extend(b"\r\n".iter().copied());
                        // The caller handed us one byte, not the two we sent.
                        taken += 1;
                    }
                }
                match taken {
                    0 => Err(KError::WouldBlock),
                    n => Ok(n),
                }
            }
        }
    }

    /// Ok(0) means end of session, matching read(2). "Nothing available yet" is
    /// WouldBlock, not Ok(0), because a channel cannot block waiting for input
    /// and the two are not the same thing to the caller.
    pub fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        if !self.is_open() {
            return Ok(0);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let n = match self.kind {
            ChannelKind::Uart => {
                let mut got = pop(&self.to_session, buf);
                if got < buf.len() {
                    got += uart::read(&mut buf[got..]);
                }
                got
            }
            ChannelKind::Panel | ChannelKind::Ssh { .. } | ChannelKind::Rnsh { .. } => {
                match self.pty_index() {
                    // An attached pair is the authority on what was typed, because
                    // the discipline has already edited it. Reading the ring here
                    // would hand the shell raw wire bytes alongside a terminal that
                    // claims to have delivered lines.
                    Some(idx) => return crate::drivers::pty::channel_read(idx, buf),
                    None => pop(&self.to_session, buf),
                }
            }
        };
        if n == 0 {
            return Err(KError::WouldBlock);
        }
        let fg = self.fg_pgid.load(Ordering::Acquire);
        if fg != 0 {
            let mut sig = 0i32;
            let mut keep = 0usize;
            for i in 0..n {
                let b = buf[i];
                if b == 0x03 {
                    sig = 2;
                } else if b == 0x1A {
                    sig = 20;
                } else {
                    buf[keep] = b;
                    keep += 1;
                }
            }
            if sig != 0 {
                let _ = self.write(b"^C\n");
                deliver_signal_to_pgid(fg, sig);
            }
            if keep == 0 {
                return Err(KError::WouldBlock);
            }
            return Ok(keep);
        }
        Ok(n)
    }

    pub fn set_fg_pgid(&self, pgid: u32) {
        self.fg_pgid.store(pgid, Ordering::Release);
        // An attached pair delivers signals itself, and it reads a group of its own,
        // so the two have to be told together. Propagating from here rather than at
        // each call site means `tcsetpgrp` -- a syscall that has no idea a pty exists
        // -- still reaches the discipline.
        if let Some(idx) = self.pty_index() {
            crate::drivers::pty::channel_set_pgrp(idx, pgid);
        }
    }

    /// Attaches a pty pair to this channel and returns its index.
    ///
    /// Only a session with no terminal of its own needs one, which is why this is
    /// something the session doer asks for rather than something every channel gets
    /// at birth: the panel and the serial console already are terminals.
    pub fn attach_pty(&self) -> Option<usize> {
        let index = crate::drivers::pty::attach()?;
        self.pty.store(index as i32, Ordering::Release);
        Some(index)
    }

    /// Records the size the far end reported.
    ///
    /// Zero means "did not report", which is why a zero does not overwrite: a client
    /// that sends a `shell` request without a preceding `pty-req` should not erase a
    /// size it sent earlier in the same session.
    pub fn set_client_winsize(&self, cols: u32, rows: u32) {
        if cols > 0 && rows > 0 {
            self.client_cols.store(cols, Ordering::Release);
            self.client_rows.store(rows, Ordering::Release);
        }
        // An attached pair takes it too, since a program asking the pair is asking
        // the same question and should get the same answer.
        if let Some(idx) = self.pty_index() {
            crate::drivers::pty::channel_set_winsize(idx, cols as u16, rows as u16);
        }
    }

    /// The attached pair, if any.
    pub fn pty_index(&self) -> Option<usize> {
        let v = self.pty.load(Ordering::Acquire);
        if v < 0 {
            None
        } else {
            Some(v as usize)
        }
    }

    pub fn fg_pgid(&self) -> u32 {
        self.fg_pgid.load(Ordering::Acquire)
    }

    /// Text columns and rows this session's terminal shows, or `(0, 0)` when it
    /// has no answer.
    ///
    /// Three sources, in order. What the far end reported wins, because it is a fact
    /// about the terminal a person is looking at. The panel is next, because it is
    /// the one console whose size the kernel owns outright: 24 columns of 7 pixels
    /// across a 172-pixel strip and 30 rows clear of the bezel, read from the display
    /// driver rather than repeated here so the two cannot disagree.
    ///
    /// Zero is last, and it is the honest answer rather than a default. A serial
    /// console's geometry belongs to whatever emulator is on the other end of the
    /// cable, and an SSH client's belongs to that client until it says so --
    /// `80x24` is what a program assumes when told nothing, and returning it here
    /// would convert "unknown" into a wrong fact a caller could then wrap against.
    /// Zero means unknown so a caller can tell the difference.
    ///
    /// An SSH client reports its size in the `pty-req` of the channel request, and a
    /// channel that carried that number but never passed it up is what made this arm
    /// answer zero for four cycles.
    pub fn winsize(&self) -> (u16, u16) {
        // What the client reported wins, because it is a fact about the terminal the
        // person is actually looking at. The panel is the one console whose geometry
        // the kernel owns outright and is the fallback for exactly that reason; an
        // SSH client that sent no size gets zero, which is honest, rather than 80x24,
        // which would be a guess that a program would then wrap against.
        let cols = self.client_cols.load(Ordering::Acquire);
        let rows = self.client_rows.load(Ordering::Acquire);
        if cols > 0 && rows > 0 {
            return (cols as u16, rows as u16);
        }
        match self.kind {
            ChannelKind::Panel => (
                crate::drivers::st7789::GRID_COLS as u16,
                crate::drivers::st7789::TEXT_ROWS as u16,
            ),
            _ => (0, 0),
        }
    }

    /// SSH receive path: wire bytes headed for this session's stdin.
    pub fn push_input(&self, data: &[u8]) -> usize {
        if !self.is_open() {
            return 0;
        }
        // An attached pair takes the bytes through its discipline, which is where
        // echoing, line editing and `ISIG` live. Handling `^C` here as well would
        // deliver the signal twice and eat the byte the discipline wanted.
        if let Some(idx) = self.pty_index() {
            crate::drivers::pty::channel_push(idx, data);
            return data.len();
        }
        let fg = self.fg_pgid.load(Ordering::Acquire);
        if fg != 0 && data.iter().any(|&b| b == 0x03 || b == 0x1A) {
            let mut sig = 0i32;
            let mut filtered = Vec::with_capacity(data.len());
            for &b in data {
                if b == 0x03 {
                    sig = 2;
                } else if b == 0x1A {
                    sig = 20;
                } else {
                    filtered.push(b);
                }
            }
            let _ = push(&self.to_session, &filtered);
            if sig != 0 {
                let _ = self.write(b"^C\n");
                deliver_signal_to_pgid(fg, sig);
            }
            return data.len();
        }
        push(&self.to_session, data)
    }

    /// SSH drain, called from the net task: bytes this session wants on the wire.
    pub fn take_output(&self, max: usize) -> Vec<u8> {
        // An attached pair holds the program's output and the discipline's echo, so
        // it is drained into the ring before the ring is read. Draining on demand
        // rather than on a timer keeps the net task's pump the only mover of bytes
        // toward the wire, the same as every other channel.
        if let Some(idx) = self.pty_index() {
            let mut ring = self.from_session.lock();
            let room = RING_CAP.saturating_sub(ring.len());
            if room > 0 {
                let mut tmp: Vec<u8> = Vec::new();
                crate::drivers::pty::channel_drain(idx, &mut tmp);
                let take = core::cmp::min(room, tmp.len());
                ring.extend(tmp[..take].iter().copied());
            }
        }
        let mut ring = self.from_session.lock();
        let n = core::cmp::min(max, ring.len());
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match ring.pop_front() {
                Some(b) => out.push(b),
                None => break,
            }
        }
        out
    }

    pub fn has_output(&self) -> bool {
        !self.from_session.lock().is_empty()
    }

    /// Bytes waiting in the session -> wire ring. Diagnostic only (netdiag).
    pub fn pending_output(&self) -> usize {
        self.from_session.lock().len()
    }
}

/// Splits `buf` into (body, ends_with_newline) pairs for ONLCR.
///
/// Allocates nothing and copies nothing: split_inclusive keeps each \n with its
/// own chunk, and a buffer with no \n at all is one chunk and one send.
fn onlcr_chunks(buf: &[u8]) -> impl Iterator<Item = (&[u8], bool)> {
    buf.split_inclusive(|&b| b == b'\n')
        .map(|chunk| match chunk.strip_suffix(b"\n") {
            Some(body) => (body, true),
            None => (chunk, false),
        })
}

fn push(ring: &Mutex<VecDeque<u8>>, data: &[u8]) -> usize {
    let mut r = ring.lock();
    let n = core::cmp::min(RING_CAP.saturating_sub(r.len()), data.len());
    r.extend(data[..n].iter().copied());
    n
}

fn pop(ring: &Mutex<VecDeque<u8>>, buf: &mut [u8]) -> usize {
    let mut r = ring.lock();
    let n = core::cmp::min(buf.len(), r.len());
    for slot in buf[..n].iter_mut() {
        match r.pop_front() {
            Some(b) => *slot = b,
            None => break,
        }
    }
    n
}

static SESSIONS: Mutex<BTreeMap<SessionId, Arc<SessionChannel>>> = Mutex::new(BTreeMap::new());

static NEXT_ID: AtomicU32 = AtomicU32::new(1);

pub fn create(kind: ChannelKind, user: Option<String>) -> Arc<SessionChannel> {
    let id = match kind {
        ChannelKind::Uart => UART_SESSION,
        // The panel is one seat with one shell, like the serial console: a fixed
        // id rather than a fresh one per connection, because connecting a
        // keyboard is not a login event.
        ChannelKind::Panel => PANEL_SESSION,
        ChannelKind::Ssh { .. } | ChannelKind::Rnsh { .. } => NEXT_ID.fetch_add(1, Ordering::Relaxed),
    };
    let chan = Arc::new(SessionChannel {
        id,
        kind,
        user,
        to_session: Mutex::new(VecDeque::new()),
        from_session: Mutex::new(VecDeque::new()),
        fg_pgid: AtomicU32::new(0),
        pty: core::sync::atomic::AtomicI32::new(-1),
        client_cols: AtomicU32::new(0),
        client_rows: AtomicU32::new(0),
        raw: AtomicBool::new(false),
        open: AtomicBool::new(true),
        exec: Mutex::new(None),
    });
    SESSIONS.lock().insert(id, chan.clone());
    chan
}

pub fn deliver_signal_to_pgid(pgid: u32, sig: i32) {
    if pgid == 0 || sig <= 0 || sig >= 32 {
        return;
    }
    let mut pt = crate::scheduler::process::PROCESS_TABLE.lock();
    let mut matched = false;
    let mut resume: Vec<u32> = Vec::new();
    for proc in pt.table.values_mut() {
        if proc.pgid == pgid {
            proc.pending_signals |= 1 << sig;
            crate::scheduler::unblock_task(proc.main_task);
            // `SIGCONT` has to be acted on by the sender, not the receiver: a stopped
            // process is not scheduled, so it can never reach the code that drains
            // its pending signals. Collecting the pids and resuming them after the
            // table lock is dropped keeps the two lock orders apart.
            if sig == 18 {
                resume.push(proc.pid);
            }
            matched = true;
        }
    }
    drop(pt);
    for pid in resume {
        let _ = crate::scheduler::process::continue_process(pid);
    }
    if matched {
        crate::scheduler::set_need_resched();
    }
}

/// Polls UART0 RX FIFO when the serial console has an active foreground job (`fg_pgid != 0`),
/// delivering `SIGINT`/`SIGTSTP` on `Ctrl+C`/`Ctrl+Z` while stashing ordinary input bytes.
pub fn poll_uart_signals() {
    let chan = match get(UART_SESSION) {
        Some(c) => c,
        None => return,
    };
    let fg = chan.fg_pgid();
    if fg == 0 {
        return;
    }
    let mut raw = [0u8; 32];
    let n = uart::read(&mut raw);
    if n == 0 {
        return;
    }
    let mut sig = 0i32;
    for &b in &raw[..n] {
        if b == 0x03 {
            sig = 2;
        } else if b == 0x1A {
            sig = 20;
        } else {
            let _ = push(&chan.to_session, &[b]);
        }
    }
    if sig != 0 {
        let _ = chan.write(b"^C\n");
        deliver_signal_to_pgid(fg, sig);
    }
}

pub fn set_session_fg_pgid(id: SessionId, pgid: u32) -> KResult<()> {
    let chan = get(id).ok_or(KError::NotFound)?;
    chan.set_fg_pgid(pgid);
    Ok(())
}

pub fn get(id: SessionId) -> Option<Arc<SessionChannel>> {
    SESSIONS.lock().get(&id).cloned()
}

pub fn destroy(id: SessionId) {
    // Take the entry out and release SESSIONS before close() touches the ring
    // locks, so the two are never held at once.
    let chan = SESSIONS.lock().remove(&id);
    if let Some(c) = chan {
        c.close();
        // A pair attached to this channel goes back to the pool here and not when a
        // program exits, because the pair belongs to the session: a session that runs
        // a shell and then a command wants the same terminal for both. Without this
        // the four pairs were allocated once each and never returned, so the fifth
        // interactive session on a boot would be refused -- the same shape as the
        // slot leak entry 90 found, in the layer above it.
        if let Some(idx) = c.pty_index() {
            crate::drivers::pty::detach(idx);
        }
    }
}

pub fn list_sessions() -> Vec<(SessionId, String, &'static str, bool)> {
    let map = SESSIONS.lock();
    let mut out = Vec::new();
    for (&id, chan) in map.iter() {
        let user = chan.user.clone().unwrap_or_else(|| String::from("console"));
        let kind_str = match chan.kind {
            ChannelKind::Uart => "tty0",
            // The panel is the machine's own seat, so it is named the way Linux
            // names a seat rather than the way it names a remote terminal.
            ChannelKind::Panel => "seat0",
            ChannelKind::Ssh { .. } => "pts/0",
            ChannelKind::Rnsh { .. } => "rnsh",
        };
        out.push((id, user, kind_str, chan.is_open()));
    }
    out
}

/// A session's console as a VFS inode.
///
/// It holds the `Arc<SessionChannel>` directly rather than a `SessionId`, so
/// nothing on the fd path ever needs a SESSIONS lookup. That is deliberate:
/// SESSIONS must never be locked while PROCESS_FD_TABLES is held, and capturing
/// the Arc at construction makes that ordering impossible to get wrong later.
pub struct SessionConsole {
    chan: Arc<SessionChannel>,
}

impl SessionConsole {
    /// `TC_RAW`: 1 turns output post-processing off, 0 turns it back on.
    pub const TC_RAW: u32 = TC_RAW;

    /// `TC_WINSIZE`: the terminal's geometry, packed `rows << 16 | cols`.
    ///
    /// This is the kernel's answer to `TIOCGWINSZ`, reduced to what a 32-bit
    /// ioctl return can carry: the caller gets a value, not a pointer, so no
    /// user memory is written and there is no copy-out to get wrong. A program
    /// that needs the two numbers separately takes them apart with shifts.
    ///
    /// A packed return rather than a struct because the alternative -- an
    /// `arg` pointing at a winsize in the caller's address space -- would put a
    /// user pointer on the fd path for four numbers that fit in the value the
    /// ioctl already returns. The same reasoning as `getuid`, which packs uid
    /// and gid into one usize for the same reason.
    pub const TC_WINSIZE: u32 = TC_WINSIZE;
    /// Re-exported so every console-shaped node answers the same requests under the
    /// same names, whether the caller reached a session or a pty.
    pub const TC_ISATTY: u32 = TC_ISATTY;
    pub const TC_SETPGRP: u32 = TC_SETPGRP;
    pub const TC_GETPGRP: u32 = TC_GETPGRP;

    pub fn new(chan: Arc<SessionChannel>) -> Arc<dyn Inode> {
        Arc::new(SessionConsole { chan })
    }

    pub fn channel(&self) -> &Arc<SessionChannel> {
        &self.chan
    }
}

impl Inode for SessionConsole {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    /// A channel has no length. Reporting 0 also keeps vfs::write's O_APPEND path
    /// harmless: it resolves the offset to 0, and read_at/write_at ignore the
    /// offset anyway.
    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        self.chan.read(buf)
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        self.chan.write(buf)
    }

    /// `TC_RAW` and `TC_WINSIZE` are supported. Anything else stays NotSupported
    /// so a probe for termios cannot mistake this for a full terminal interface:
    /// there is no line discipline behind these fds, and a program that believed
    /// otherwise would set canonical mode and wait for a line that never comes.
    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            Self::TC_RAW => {
                // On an attached pair this is the discipline's canonical and echo
                // bits, not just output post-processing: a program asking for raw
                // wants to see keystrokes, and leaving the discipline cooking them
                // would make the request a lie.
                if let Some(idx) = self.chan.pty_index() {
                    crate::drivers::pty::channel_set_raw(idx, arg != 0);
                }
                self.chan.raw.store(arg != 0, Ordering::Relaxed);
                Ok(0)
            }
            Self::TC_WINSIZE => {
                // The pair's geometry wins when there is one, because it is what the
                // client reported; otherwise the channel's own answer stands, which
                // is how the panel reports the display it owns.
                let (cols, rows) = match self.chan.pty_index() {
                    Some(idx) => crate::drivers::pty::channel_winsize(idx),
                    None => self.chan.winsize(),
                };
                Ok(((rows as usize) << 16) | cols as usize)
            }
            // A session console is a terminal, and saying so matters: `sh` asks
            // `isatty` to decide whether to put the terminal in raw mode and edit its
            // own lines. Answering "not a terminal" here would have sent it down the
            // non-terminal path on the panel and the serial console alike.
            Self::TC_ISATTY => Ok(1),
            // The same foreground-group requests the pty answers, backed by the
            // `fg_pgid` this channel has carried since before there was a pty. The
            // `tcsetpgrp` syscall sets it too; having both means a shell can use one
            // spelling on every kind of console instead of branching on which it has.
            Self::TC_SETPGRP => {
                self.chan.set_fg_pgid(arg as u32);
                Ok(0)
            }
            Self::TC_GETPGRP => Ok(self.chan.fg_pgid() as usize),
            _ => Err(KError::NotSupported),
        }
    }
}
