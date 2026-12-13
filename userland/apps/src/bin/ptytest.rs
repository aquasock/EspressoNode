#![no_std]
#![no_main]

//! Exercises a pseudoterminal end to end.
//!
//! ## What it demonstrates
//!
//! A pty is only a pty if the *kernel* does the line editing. A pipe plus a
//! userspace wrapper can move bytes in both directions and would look identical
//! until you press backspace, so this probe is built around exactly that case:
//!
//! 1. Open `/dev/ptmx`, take the master, and ask it for its slave number.
//! 2. Open `/dev/pts/N` and set the size from the slave side.
//! 3. Hand the slave to `/bin/head -n 1` as its stdin, stdout and stderr.
//! 4. Type `abX`, a backspace, `c` and Enter into the master.
//! 5. Read the master back.
//!
//! The result that matters is the two things that come back:
//!
//! * The echo the discipline produced, which shows the terminal reacted to a
//!   keystroke without the program being involved.
//! * `cat`'s own output, which shows what the program *received*. `cat` has no line
//!   editor and no idea what a backspace is. If `abc` comes back from `cat`, the
//!   kernel removed the `X` and `cat` never saw it. That is the whole point of a
//!   line discipline, and it cannot be faked from userland.
//!
//! `isatty` is checked on both ends and on a file, because a terminal that reports
//! itself as a terminal to everything is not reporting anything.

use libc::{
    close, dup2, foreground_pgrp, isatty, open, open_ptmx, ptsname, println, read,
    set_foreground_pgrp, set_winsize, setpgid, spawn, waitpid as wait_pid, winsize, write, O_RDWR,
    O_WRONLY,
    waitpid, WUNTRACED, Winsize, SIGCONT, SIGINT, SIGTSTP,
};

/// The slave number the probe expects to be handed. Any value is valid; printing it
/// is what makes a failure diagnosable.
const EXPECT_TRUE: i32 = 1;

fn open_slave(n: u32) -> i32 {
    let mut path = [0u8; 32];
    let pre = b"/dev/pts/";
    for (i, &b) in pre.iter().enumerate() {
        path[i] = b;
    }
    let mut i = pre.len();
    if n >= 10 {
        path[i] = b'0' + (n / 10) as u8;
        i += 1;
    }
    path[i] = b'0' + (n % 10) as u8;
    i += 1;
    // A path on the stack is not NUL-terminated, which `open` does not need.
    let s = match core::str::from_utf8(&path[..i]) {
        Ok(s) => s,
        Err(_) => return -1,
    };
    open(s, O_RDWR) as i32
}

/// Reads until end of file.
///
/// A pty read waits, so this returns either when the other end has closed or when
/// `passes` reads have come back -- the bound only exists so a bug cannot wedge the
/// probe forever.
fn drain(fd: i32, out: &mut [u8], passes: usize) -> usize {
    let mut n = 0usize;
    for _ in 0..passes {
        let mut tmp = [0u8; 64];
        let r = read(fd, &mut tmp);
        if r <= 0 {
            break; // end of file, or the bound on a wedged peer
        }
        let take = core::cmp::min(r as usize, out.len().saturating_sub(n));
        for k in 0..take {
            out[n + k] = tmp[k];
        }
        n += take;
        if n >= out.len() {
            break;
        }
    }
    n
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    if needle.len() > hay.len() {
        return false;
    }
    for start in 0..=(hay.len() - needle.len()) {
        if &hay[start..start + needle.len()] == needle {
            return true;
        }
    }
    false
}

/// One read, and no more.
///
/// For a probe where the other end stays open on purpose. Looping until end of file
/// would wait for a close that is not coming -- a pty read blocks, which is the whole
/// point of it -- and the probe would hang with the data already returned.
fn read_once(fd: i32, out: &mut [u8]) -> usize {
    let r = read(fd, out);
    if r > 0 {
        r as usize
    } else {
        0
    }
}

fn dump(label: &str, buf: &[u8], n: usize) {
    println!("{}: {} bytes", label, n);
    let mut shown = [b'.'; 160];
    let take = core::cmp::min(n, shown.len());
    for i in 0..take {
        let b = buf[i];
        shown[i] = if b >= 0x20 && b < 0x7f { b } else { b'.' };
    }
    if take > 0 {
        if let Ok(s) = core::str::from_utf8(&shown[..take]) {
            println!("  [{}]", s);
        }
    }
}

/// Checks the discipline with no child process at all.
///
/// The full probe depends on a spawned child being scheduled, reading, and exiting;
/// when it hangs it is not immediately obvious whether the pty or the child is at
/// fault. This mode removes the child: open both ends, write into the master, and
/// the echo the discipline produces comes back on the master. If this passes and the
/// full mode hangs, the pty is sound and the fault is in the child path.
fn probe_echo_only() -> i32 {
    let master = open_ptmx();
    if master < 0 {
        println!("ptytest: cannot open /dev/ptmx");
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => {
            println!("ptytest: no slave name");
            return 1;
        }
    };
    // The slave is opened and kept open: the master's read would otherwise see end
    // of file immediately, because a pair with nobody on the other end has no future.
    let slave = open_slave(n);
    if slave < 0 {
        println!("ptytest: cannot open the slave");
        return 1;
    }

    let w = write(master, b"abX\x7fc\n");
    println!("ptytest: wrote {} bytes", w);

    let mut buf = [0u8; 128];
    let got = read_once(master, &mut buf);
    dump("ptytest: master echo", &buf, got);

    let mut failures = 0i32;
    if contains(&buf[..got], b"abX\x08 \x08c") {
        println!("ptytest: OK   discipline echoed the erase");
    } else {
        println!("ptytest: FAIL no erase in the echo");
        failures += 1;
    }
    close(slave);
    close(master);
    if failures == 0 {
        println!("ptytest echo: PASS");
        0
    } else {
        println!("ptytest echo: FAIL");
        1
    }
}

/// Runs a child that never reads, to separate "the child is scheduled" from "the
/// child blocks on the pty".
///
/// `/bin/echo` writes and exits. If its output reaches the master, then spawning,
/// inheriting the slave through 0/1/2, and writing to the slave all work, and a hang
/// in the full probe is the read handoff and nothing else.
fn probe_child_writes() -> i32 {
    let master = open_ptmx();
    if master < 0 {
        println!("ptytest: cannot open /dev/ptmx");
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => return 1,
    };
    let slave = open_slave(n);
    if slave < 0 {
        println!("ptytest: cannot open the slave");
        return 1;
    }
    let saved_out = dup2(1, 21) as i32;
    let saved_err = dup2(2, 22) as i32;
    let d1 = dup2(slave, 1);
    let d2 = dup2(slave, 2);
    let argv: [*const u8; 2] = [b"/bin/echo\0".as_ptr(), core::ptr::null()];
    let pid = spawn("/bin/echo", argv.as_ptr()) as i32;
    let _ = dup2(saved_out, 1);
    let _ = dup2(saved_err, 2);
    close(slave);
    println!("ptytest: echo child pid {} wired={}", pid, d1 >= 0 && d2 >= 0);
    let mut status = 0i32;
    let _ = waitpid(pid, &mut status, 0);
    println!("ptytest: child reaped, status {}", status);
    let mut buf = [0u8; 512];
    let got = read_once(master, &mut buf);
    dump("ptytest: master got", &buf, got);
    close(master);
    if got > 0 {
        println!("ptytest childw: PASS");
        0
    } else {
        println!("ptytest childw: FAIL (no output from the child)");
        1
    }
}

/// Proves `^C` at the terminal interrupts the job running on it.
///
/// This is the half of job control a user meets first, and the part that cannot be
/// faked from userland: the child is a separate process busy-yielding in `sleep`,
/// knowing nothing about terminals. `^C` goes into the master, the discipline turns
/// it into `SIGINT`, the pair delivers it to the group named by `TC_SETPGRP`, and the
/// kernel's default action for an uncaught `SIGINT` ends the process.
///
/// The assertion is the exit status. `sleep 5` that has been interrupted comes back
/// as `-SIGINT`; a `sleep` that was never signalled would still be running when the
/// probe's own wait returned, or would return 0 after five seconds -- so the check
/// also has to be quick. Timing is not asserted, because a slow pass is not a wrong
/// pass; the status is.
fn probe_isig() -> i32 {
    let master = open_ptmx();
    if master < 0 {
        println!("ptytest: cannot open /dev/ptmx");
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => return 1,
    };
    let slave = open_slave(n);
    if slave < 0 {
        println!("ptytest: cannot open the slave");
        return 1;
    }

    let saved_in = dup2(0, 20) as i32;
    let saved_out = dup2(1, 21) as i32;
    let saved_err = dup2(2, 22) as i32;
    let _ = dup2(slave, 0);
    let _ = dup2(slave, 1);
    let _ = dup2(slave, 2);
    let argv: [*const u8; 3] = [b"/bin/sleep\0".as_ptr(), b"5\0".as_ptr(), core::ptr::null()];
    let pid = spawn("/bin/sleep", argv.as_ptr()) as i32;
    let _ = dup2(saved_in, 0);
    let _ = dup2(saved_out, 1);
    let _ = dup2(saved_err, 2);
    close(slave);

    if pid < 0 {
        println!("ptytest: cannot spawn /bin/sleep");
        return 1;
    }

    // The child gets its own group, and that group is named as the terminal's owner.
    // Both steps are what a shell does before running a foreground job: without the
    // setpgid the child shares the probe's group and the signal would land on the
    // probe as well.
    let _ = setpgid(pid as u32, pid as u32);
    if set_foreground_pgrp(master, pid as u32) < 0 {
        println!("ptytest: TC_SETPGRP refused");
        return 1;
    }
    let owner = foreground_pgrp(master);
    println!("ptytest: sleep pid {} owns the tty (group {})", pid, owner);

    libc::sleep_ms(30);
    write(master, b"\x03");
    println!("ptytest: typed ^C");

    let mut status = 0i32;
    let _ = waitpid(pid, &mut status, 0);
    println!("ptytest: sleep exited with {}", status);

    let mut failures = 0i32;
    if status == -SIGINT {
        println!("ptytest: OK   ^C interrupted the foreground job with SIGINT");
    } else if status == 0 {
        println!("ptytest: FAIL sleep finished normally: the ^C was ignored");
        failures += 1;
    } else {
        println!("ptytest: FAIL sleep exited with {} rather than SIGINT", status);
        failures += 1;
    }

    // The echo, which is the terminal's own acknowledgement of the keystroke.
    let mut buf = [0u8; 128];
    let got = read_once(master, &mut buf);
    dump("ptytest: tty echo", &buf, got);
    if contains(&buf[..got], b"^C") {
        println!("ptytest: OK   the terminal echoed ^C");
    } else {
        println!("ptytest: FAIL no ^C echoed");
        failures += 1;
    }

    close(master);
    if failures == 0 {
        println!("ptytest isig: PASS");
        0
    } else {
        println!("ptytest isig: FAIL");
        1
    }
}

/// Counts non-overlapping occurrences of `needle` in `hay`.
fn count_of(hay: &[u8], needle: &[u8]) -> usize {
    if needle.is_empty() || needle.len() > hay.len() {
        return 0;
    }
    let mut n = 0usize;
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

/// Runs `sh` on a pty and checks it does not double-echo.
///
/// This is the one thing that cannot be checked from the shell's own side: the
/// duplication only exists in the relationship between the shell and the discipline.
/// With the shell in raw mode the prompt and the typed line appear once; with the
/// discipline also echoing, every keystroke appears twice, and a command typed into
/// the terminal arrives scrambled.
///
/// The marker is a single word written as a command argument and echoed by `echo`,
/// so it appears exactly twice in a correct session -- once in the line the shell
/// draws, once in the output of the command. Three times or more means something
/// else is echoing.
fn probe_sh_under_pty() -> i32 {
    let master = open_ptmx();
    if master < 0 {
        println!("ptytest: cannot open /dev/ptmx");
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => return 1,
    };
    let slave = open_slave(n);
    if slave < 0 {
        println!("ptytest: cannot open the slave");
        return 1;
    }
    set_winsize(slave, 60, 20);

    let saved_in = dup2(0, 20) as i32;
    let saved_out = dup2(1, 21) as i32;
    let saved_err = dup2(2, 22) as i32;
    let _ = dup2(slave, 0);
    let _ = dup2(slave, 1);
    let _ = dup2(slave, 2);
    let argv: [*const u8; 2] = [b"/bin/sh\0".as_ptr(), core::ptr::null()];
    let pid = spawn("/bin/sh", argv.as_ptr()) as i32;
    let _ = dup2(saved_in, 0);
    let _ = dup2(saved_out, 1);
    let _ = dup2(saved_err, 2);
    close(slave);

    if pid < 0 {
        println!("ptytest: cannot spawn /bin/sh");
        return 1;
    }
    println!("ptytest: sh is pid {}", pid);

    // Let it draw its banner and first prompt.
    libc::sleep_ms(80);
    let mut warm = [0u8; 512];
    let got = read_once(master, &mut warm);
    dump("ptytest: sh startup", &warm, got);

    // Type a command whose argument is a unique marker, then leave.
    //
    // Both are typed before anything is collected, and the reads that follow run
    // until end of file, because that is the only end this probe can see: a pty read
    // blocks while the shell is alive, so "read once and look" catches whichever
    // chunk happened to arrive first. Ordering the shutdown first turns the whole
    // session into a buffer with a definite end.
    libc::sleep_ms(40);
    write(master, b"echo PZQ7\r");
    libc::sleep_ms(120);
    write(master, b"exit\r");
    libc::sleep_ms(120);

    // Reap before draining. This kernel closes a process's descriptors at reap time
    // and not when its task exits, so the slave only reads as closed once the child
    // has been waited for -- and end of file is what ends the loop below. Draining
    // first would block against a writer that is notionally still there.
    let mut status = 0i32;
    let _ = waitpid(pid, &mut status, 0);

    let mut buf = [0u8; 2048];
    let mut got = 0usize;
    while got < buf.len() {
        let mut chunk = [0u8; 256];
        let n = read_once(master, &mut chunk);
        if n == 0 {
            break;
        }
        let take = core::cmp::min(n, buf.len() - got);
        for k in 0..take {
            buf[got + k] = chunk[k];
        }
        got += take;
    }
    dump("ptytest: session output", &buf, got);

    let mut failures = 0i32;
    let marker = b"PZQ7";
    let seen = count_of(&buf[..got], marker);
    println!("ptytest: marker appeared {} times (expect 2)", seen);
    if seen == 2 {
        println!("ptytest: OK   one echo from the shell, one from the command");
    } else if seen > 2 {
        println!("ptytest: FAIL the line was echoed more than once");
        failures += 1;
    } else {
        println!("ptytest: FAIL the command produced no output at all");
        failures += 1;
    }

    // The shell's own prompt should be present, which shows it is drawing rather
    // than the discipline feeding it back.
    if contains(&buf[..got], b"$") {
        println!("ptytest: OK   the shell drew its prompt");
    } else {
        println!("ptytest: FAIL no prompt in the output");
        failures += 1;
    }

    close(master);

    if failures == 0 {
        println!("ptytest sh: PASS");
        0
    } else {
        println!("ptytest sh: FAIL");
        1
    }
}

/// The process state character from `/proc/<pid>/stat`, or None.
///
/// The format is `pid (name) STATE ...`, and the name can contain spaces and
/// parentheses, so the state is found after the *last* `)` rather than by splitting
/// on whitespace -- the same reason Linux users get this wrong.
fn read_proc_state(pid: i32) -> Option<char> {
    let mut path = [0u8; 32];
    let pre = b"/proc/";
    for (i, &b) in pre.iter().enumerate() {
        path[i] = b;
    }
    let mut i = pre.len();
    // pid, then /stat
    let mut digits = [0u8; 10];
    let mut n = 0usize;
    let mut v = pid as usize;
    if v == 0 {
        digits[0] = b'0';
        n = 1;
    }
    while v > 0 {
        digits[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    for k in 0..n {
        path[i] = digits[n - 1 - k];
        i += 1;
    }
    for &b in b"/stat" {
        path[i] = b;
        i += 1;
    }
    let path = core::str::from_utf8(&path[..i]).ok()?;
    let fd = open(path, libc::O_RDONLY) as i32;
    if fd < 0 {
        return None;
    }
    let mut buf = [0u8; 256];
    let got = libc::read(fd, &mut buf);
    close(fd);
    if got <= 0 {
        return None;
    }
    let text = &buf[..got as usize];
    let mut close_paren = None;
    for (idx, &b) in text.iter().enumerate() {
        if b == b')' {
            close_paren = Some(idx);
        }
    }
    let after = close_paren? + 1;
    for &b in &text[after..] {
        if b != b' ' {
            return Some(b as char);
        }
    }
    None
}

/// Proves `^Z` suspends the job and `SIGCONT` resumes it.
///
/// The stop is checked three ways, because each of them could be faked alone: the
/// process state from the outside, the `wait` status the kernel reports, and the
/// fact that the job is still there afterwards. A "stop" that actually killed the
/// child would satisfy the first check and fail the third.
///
/// Then `SIGCONT` is delivered through the terminal's owning group, the same route a
/// shell would use, and the child has to finish on its own afterwards.
fn probe_stop_continue() -> i32 {
    let master = open_ptmx();
    if master < 0 {
        println!("ptytest: cannot open /dev/ptmx");
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => return 1,
    };
    let slave = open_slave(n);
    if slave < 0 {
        println!("ptytest: cannot open the slave");
        return 1;
    }

    let saved_in = dup2(0, 20) as i32;
    let saved_out = dup2(1, 21) as i32;
    let saved_err = dup2(2, 22) as i32;
    let _ = dup2(slave, 0);
    let _ = dup2(slave, 1);
    let _ = dup2(slave, 2);
    let argv: [*const u8; 3] = [b"/bin/sleep\0".as_ptr(), b"1\0".as_ptr(), core::ptr::null()];
    let pid = spawn("/bin/sleep", argv.as_ptr()) as i32;
    let _ = dup2(saved_in, 0);
    let _ = dup2(saved_out, 1);
    let _ = dup2(saved_err, 2);
    close(slave);

    if pid < 0 {
        println!("ptytest: cannot spawn /bin/sleep");
        return 1;
    }
    let _ = setpgid(pid as u32, pid as u32);
    set_foreground_pgrp(master, pid as u32);
    println!("ptytest: sleep pid {} (group {})", pid, pid);

    let mut failures = 0i32;
    libc::sleep_ms(30);

    // `^Z` at the terminal, which is `SIGTSTP` through the discipline.
    write(master, b"\x1a");
    println!("ptytest: typed ^Z");

    let mut status = 0i32;
    let got = wait_pid(pid, &mut status, WUNTRACED);
    println!("ptytest: wait returned {}, status {} (stop signal {})",
             got, status, libc::wstopsig(status));

    if got != pid as isize {
        println!("ptytest: FAIL wait returned {} rather than the child", got);
        failures += 1;
    } else if !libc::wifstopped(status) {
        println!("ptytest: FAIL the status does not report a stop");
        failures += 1;
    } else if libc::wstopsig(status) != SIGTSTP {
        println!("ptytest: FAIL stop signal is {} rather than SIGTSTP", libc::wstopsig(status));
        failures += 1;
    } else {
        println!("ptytest: OK   ^Z suspended the job and wait reported it");
    }

    // Still alive, not reaped. This is what separates a stop from a kill.
    let mut probe = 0i32;
    let again = wait_pid(pid, &mut probe, libc::WNOHANG);
    if again == 0 {
        println!("ptytest: OK   the stopped job was not reaped");
    } else if again == pid as isize {
        println!("ptytest: FAIL the stopped job was taken by wait again");
        failures += 1;
    } else {
        // -ECHILD would mean it is already gone.
        println!("ptytest: FAIL the stopped job is gone ({})", again);
        failures += 1;
    }

    // The state has to be visible from outside, or "stopped" is indistinguishable
    // from "hung". Read it back from procfs, which is the only place the *process*
    // state is exposed -- `ps` reports the task's view, which is `blocked` for any
    // waiting task and so cannot tell a stop from a sleep.
    let stopped_state = read_proc_state(pid);
    println!("ptytest: /proc/{}/stat state = {:?}", pid, stopped_state);
    match stopped_state {
        Some('T') => println!("ptytest: OK   the stopped state is visible in procfs"),
        other => {
            println!("ptytest: FAIL procfs reports {:?} rather than T", other);
            failures += 1;
        }
    }

    // Resume through the terminal's owning group, the way a shell does.
    libc::kill_pgid(pid as u32, SIGCONT);
    println!("ptytest: sent SIGCONT to the group");

    let mut final_status = 0i32;
    let done = wait_pid(pid, &mut final_status, 0);
    println!("ptytest: after SIGCONT wait returned {}, status {}", done, final_status);
    if done == pid as isize && !libc::wifstopped(final_status) {
        println!("ptytest: OK   the job resumed and finished on its own");
    } else if done == pid as isize {
        println!("ptytest: FAIL the job is still stopped after SIGCONT");
        failures += 1;
    } else {
        println!("ptytest: FAIL the job did not finish after SIGCONT");
        failures += 1;
    }

    close(master);
    if failures == 0 {
        println!("ptytest stop: PASS");
        0
    } else {
        println!("ptytest stop: FAIL");
        1
    }
}

/// Leaves a job suspended and prints its pid, so `ps` can be asked about it.
///
/// A state nothing outside the kernel can observe is a state that cannot be
/// verified, and "the child did not run" is also what a hung child looks like. This
/// holds the job stopped so `ps` can report `T` for it; the caller is expected to
/// kill it afterwards.
fn probe_hold_stopped() -> i32 {
    let master = open_ptmx();
    if master < 0 {
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => return 1,
    };
    let slave = open_slave(n);
    if slave < 0 {
        return 1;
    }
    let saved_in = dup2(0, 20) as i32;
    let saved_out = dup2(1, 21) as i32;
    let _ = dup2(slave, 0);
    let _ = dup2(slave, 1);
    let argv: [*const u8; 3] = [b"/bin/sleep\0".as_ptr(), b"30\0".as_ptr(), core::ptr::null()];
    let pid = spawn("/bin/sleep", argv.as_ptr()) as i32;
    let _ = dup2(saved_in, 0);
    let _ = dup2(saved_out, 1);
    setpgid(pid as u32, pid as u32);
    set_foreground_pgrp(master, pid as u32);
    libc::sleep_ms(30);
    write(master, b"\x1a");
    libc::sleep_ms(60);
    println!("ptytest hold: {} is suspended; check `ps` then `kill {} 9`", pid, pid);
    // The master and slave both stay open: closing them would let the pair be freed.
    libc::sleep_ms(10);
    0
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc > 1 {
        let a = unsafe { libc::arg(argv, 1) };
        if a == "echo" {
            return probe_echo_only();
        }
        if a == "childw" {
            return probe_child_writes();
        }
        if a == "isig" {
            return probe_isig();
        }
        if a == "stop" {
            return probe_stop_continue();
        }
        if a == "hold" {
            return probe_hold_stopped();
        }
        if a == "sh" {
            return probe_sh_under_pty();
        }
    }
    let mut failures = 0i32;

    // 1. The master.
    let master = open_ptmx();
    if master < 0 {
        println!("ptytest: cannot open /dev/ptmx ({})", master);
        return 1;
    }
    let n = match ptsname(master) {
        Some(n) => n,
        None => {
            println!("ptytest: master has no slave name");
            return 1;
        }
    };
    println!("ptytest: master fd {} -> /dev/pts/{}", master, n);

    // 2. The slave, by name.
    let slave = open_slave(n);
    if slave < 0 {
        println!("ptytest: cannot open /dev/pts/{} ({})", n, slave);
        return 1;
    }
    println!("ptytest: slave fd {}", slave);

    // 3. Both ends are terminals; a file is not.
    if isatty(master) {
        println!("ptytest: OK   master is a tty");
    } else {
        println!("ptytest: FAIL master is not a tty");
        failures += 1;
    }
    if isatty(slave) {
        println!("ptytest: OK   slave is a tty");
    } else {
        println!("ptytest: FAIL slave is not a tty");
        failures += 1;
    }
    let f = open("/dev/null", O_WRONLY) as i32;
    if f >= 0 {
        if isatty(f) {
            println!("ptytest: FAIL /dev/null claims to be a tty");
            failures += 1;
        } else {
            println!("ptytest: OK   /dev/null is not a tty");
        }
        close(f);
    }

    // 4. The size, set through the slave and read back from the master, because a
    //    size only one end knows about is not a shared terminal.
    set_winsize(slave, 80, 24);
    match winsize(master) {
        Winsize::Known(cols, rows) => {
            if cols == 80 && rows == 24 {
                println!("ptytest: OK   size 80x24 shared across the pair");
            } else {
                println!("ptytest: FAIL size is {}x{}, expected 80x24", cols, rows);
                failures += 1;
            }
        }
        _ => {
            println!("ptytest: FAIL master does not report a size");
            failures += 1;
        }
    }

    // 5. Hand the slave to a program that has no line editor of its own.
    //    Everything it writes goes to the slave, which is why `descend` matters: the
    //    child inherits whatever is in 0/1/2 at spawn time.
    let saved_in = dup2(0, 20) as i32;
    let saved_out = dup2(1, 21) as i32;
    let saved_err = dup2(2, 22) as i32;
    // Checked rather than ignored: a silent failure here leaves the child reading
    // the serial console, where it waits for a line nobody will type, and the probe
    // then waits on the child. That is a hang with the cause three calls back.
    let d0 = dup2(slave, 0);
    let d1 = dup2(slave, 1);
    let d2 = dup2(slave, 2);
    let wired = d0 >= 0 && d1 >= 0 && d2 >= 0;

    // `head -n 1` and not `cat`, because the child has to leave on its own. Reads on
    // a pty wait for input -- that is what makes them usable by ordinary programs --
    // so a child that keeps reading after the test line would sit in a read forever
    // while this probe sat in its own, and each would be waiting for the other. A
    // child that reads one line and exits closes the slave, which is what turns this
    // probe's next read into end of file.
    let argv: [*const u8; 4] = [
        b"/bin/head\0".as_ptr(),
        b"-n\0".as_ptr(),
        b"1\0".as_ptr(),
        core::ptr::null(),
    ];
    let pid = spawn("/bin/head", argv.as_ptr()) as i32;

    // Back to our own console immediately, whether or not the spawn worked.
    let _ = dup2(saved_in, 0);
    let _ = dup2(saved_out, 1);
    let _ = dup2(saved_err, 2);

    if pid < 0 {
        println!("ptytest: cannot spawn /bin/head ({})", pid);
        return 1;
    }
    println!("ptytest: head is pid {}, stdio wired={}", pid, wired);
    if !wired {
        println!("ptytest: FAIL could not attach the slave to 0/1/2");
        failures += 1;
    }

    // Our own slave fd goes now that the child holds its own copies. Two things
    // depend on it: the pair's slave end stays "open" for as long as any fd
    // references it, so holding this one would keep the master from ever seeing end
    // of file; and the child is only guaranteed to be the last holder once ours is
    // gone.
    close(slave);

    // Let it get as far as its first read before typing at it.
    libc::sleep_ms(40);

    // 6. Type `abX`, erase the X, then `c` and Enter.
    //
    // The backspace has to be 0x7f, which is what a real keyboard sends for the key
    // above Enter. `cat` will never see it: the discipline turns it into an erase
    // and echoes BS-space-BS so the character visibly disappears.
    let typed: &[u8] = b"abX\x7fc\n";
    let w = write(master, typed);
    if w < 0 {
        println!("ptytest: write to master failed ({})", w);
        failures += 1;
    } else {
        println!("ptytest: typed {} bytes into the master", w);
    }

    // 7. Wait for the child before reading anything.
    //
    // The order is forced by when this kernel closes a process's descriptors: at
    // *reap* time, which is what `waitpid` does, and not when the task exits. So the
    // slave end only becomes closed once the child has been waited for, and until
    // then a read on the master waits -- correctly -- for a writer that is still
    // notionally there. Draining first would hang with the output already sitting in
    // the ring, which is exactly what the first run of this probe did.
    let mut status = 0i32;
    let _ = waitpid(pid, &mut status, 0);

    // 8. What came back.
    //
    // One read, not a loop. Everything the pair produced is already in the ring by
    // now -- the echo went in when we typed, and the child's output went in before it
    // exited -- so a single read returns all of it. Looping for more would wait for
    // end of file, and end of file only arrives when the slave's last reference is
    // closed; a device fd is not guaranteed to be closed at reap time here, so that
    // wait can be forever. Bounding it this way keeps the probe honest about what the
    // kernel actually promises rather than relying on a cleanup that may not happen.
    let mut buf = [0u8; 512];
    let got = read_once(master, &mut buf);
    dump("ptytest: master received", &buf, got);

    // The echo proves the discipline saw the keystroke.
    if contains(&buf[..got], b"abX\x08 \x08c") {
        println!("ptytest: OK   discipline echoed the erase");
    } else {
        println!("ptytest: FAIL no erase echoed -- the line discipline did not run");
        failures += 1;
    }

    // The child's output proves the program was handed the edited line. This is the
    // assertion a pipe would fail: with no discipline the child would have written
    // `abX\x7fc` and the X would still be there.
    let child_saw_x = contains(&buf[..got], b"abX\r\n") || contains(&buf[..got], b"abX\n");
    if contains(&buf[..got], b"abc\r\n") || contains(&buf[..got], b"abc\n") {
        println!("ptytest: OK   the program received the edited line");
    } else {
        println!("ptytest: FAIL the program did not receive `abc`");
        failures += 1;
    }
    if child_saw_x {
        println!("ptytest: FAIL the program received the erased character");
        failures += 1;
    } else {
        println!("ptytest: OK   the program never saw the erased character");
    }

    close(master);

    if failures == 0 {
        println!("ptytest: PASS");
        0
    } else {
        println!("ptytest: FAIL ({} checks)", failures);
        EXPECT_TRUE
    }
}
