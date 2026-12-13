#![no_std]
#![no_main]

use libc::{
    arg, chdir, close, dup2, getcwd, getpid, open, pipe, read, readdir, setpgid, spawn, tcsetpgrp,
    isatty, seek, set_raw, winsize, SEEK_END, SEEK_SET, Winsize,
    umask, uptime_ms, waitpid, write, yield_now, O_APPEND, O_CREATE, O_RDONLY, O_TRUNC, O_WRONLY,
    PATH_MAX, WNOHANG,
};

const MAX_ARGV: usize = 20;
const LINE: usize = 256;
const MAX_STAGES: usize = 8;
const SCRIPT_MAX: usize = 2048;
const HISTORY_MAX: usize = 12;
const ENV_MAX: usize = 16;
const KEY_MAX: usize = 20;
const VAL_MAX: usize = 48;

static mut USER_BUF: [u8; 32] = [0; 32];
static mut USER_LEN: usize = 0;

// The account's home directory, handed over by whoever started the session.
// `sh` cannot derive it: it has no /etc/passwd parser and the uid it runs under
// says nothing about which directory belongs to it. Empty means "not told", and
// then HOME keeps the built-in default.
static mut HOME_BUF: [u8; 96] = [0; 96];
static mut HOME_LEN: usize = 0;
static mut LAST_STATUS: i32 = 0;

static mut SCRIPT_BUF: [u8; SCRIPT_MAX] = [0; SCRIPT_MAX];
static mut DIR_BUF: [u8; 3584] = [0; 3584];
static mut EXP_BUF: [u8; LINE + 64] = [0; LINE + 64];

static mut HISTORY_BUF: [[u8; LINE]; HISTORY_MAX] = [[0; LINE]; HISTORY_MAX];
static mut HISTORY_LENS: [usize; HISTORY_MAX] = [0; HISTORY_MAX];
static mut HISTORY_COUNT: usize = 0;

static mut ENV_KEYS: [[u8; KEY_MAX]; ENV_MAX] = [[0; KEY_MAX]; ENV_MAX];
static mut ENV_KLEN: [usize; ENV_MAX] = [0; ENV_MAX];
static mut ENV_VALS: [[u8; VAL_MAX]; ENV_MAX] = [[0; VAL_MAX]; ENV_MAX];
static mut ENV_VLEN: [usize; ENV_MAX] = [0; ENV_MAX];

#[inline(never)]
fn bshift(buf: &mut [u8], src: usize, dst: usize, count: usize) {
    if count == 0 || src == dst || src.max(dst) + count > buf.len() {
        return;
    }
    let ptr = buf.as_mut_ptr();
    unsafe {
        if dst < src {
            let mut k = 0usize;
            while k < count {
                *ptr.add(dst + k) = *ptr.add(src + k);
                k += 1;
            }
        } else {
            let mut k = count;
            while k > 0 {
                k -= 1;
                *ptr.add(dst + k) = *ptr.add(src + k);
            }
        }
    }
}

#[inline(never)]
fn bcopy(dst: &mut [u8], off: usize, src: &[u8]) -> usize {
    if off >= dst.len() || src.is_empty() {
        return 0;
    }
    let n = src.len().min(dst.len() - off);
    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr().add(off), n);
    }
    n
}

#[inline(never)]
fn sw(a: &[u8], p: &[u8]) -> bool {
    a.len() >= p.len() && sub(a, 0, p.len()) == p
}

#[inline(never)]
fn ew(a: &[u8], s: &[u8]) -> bool {
    a.len() >= s.len() && sub(a, a.len() - s.len(), a.len()) == s
}

#[inline(always)]
fn sub(b: &[u8], s: usize, e: usize) -> &[u8] {
    if s >= e || e > b.len() {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(b.as_ptr().add(s), e - s) }
    }
}

#[inline(never)]
fn puts(s: &[u8]) {
    if !s.is_empty() {
        let _ = write(1, s);
    }
}

#[inline(never)]
fn putln(s: &[u8]) {
    puts(s);
    // `\r\n` while this shell owns the terminal, `\n` otherwise.
    //
    // In raw mode there is no ONLCR to turn a newline into CRLF, so a bare `\n`
    // moves down without returning to column zero and every line after the first
    // starts where the last one ended. That is the stair-step a terminal shows when
    // something forgets, and it appeared the moment the shell started taking the
    // terminal over. The byte is written here rather than left to the discipline
    // because the discipline is exactly what has been switched off.
    unsafe {
        if TERM_IS_TTY && TERM_PREV_ROWS_RAW {
            let _ = write(1, b"\r\n");
        } else {
            let _ = write(1, b"\n");
        }
    }
    // A newline ends whatever the line editor was tracking. Any redraw after this
    // starts at the cursor's own row, so the count of rows the previous render
    // occupied is no longer true and must not be used to move up.
    unsafe {
        TERM_PREV_ROWS = 0;
    }
}

#[inline(never)]
fn fmt_usize(mut n: usize, buf: &mut [u8; 16]) -> &[u8] {
    if n == 0 {
        buf[0] = b'0';
        return &buf[..1];
    }
    let mut tmp = [0u8; 16];
    let mut k = 0;
    while n > 0 {
        tmp[k] = b'0' + (n % 10) as u8;
        n /= 10;
        k += 1;
    }
    for i in 0..k {
        buf[i] = tmp[k - 1 - i];
    }
    &buf[..k]
}

fn fmt_i32(v: i32, buf: &mut [u8; 16]) -> &[u8] {
    if v < 0 {
        let mut ubuf = [0u8; 16];
        let ub = fmt_usize((-v) as usize, &mut ubuf);
        buf[0] = b'-';
        let n = bcopy(buf, 1, ub);
        sub(buf, 0, 1 + n)
    } else {
        fmt_usize(v as usize, buf)
    }
}

fn put_i32(v: i32) {
    let mut b = [0u8; 16];
    puts(fmt_i32(v, &mut b));
}

#[inline(never)]
fn ascii_str(b: &[u8]) -> Option<&str> {
    for &c in b {
        if c >= 0x80 {
            return None;
        }
    }
    Some(unsafe { core::str::from_utf8_unchecked(b) })
}

#[inline(never)]
fn reap_background_jobs() {
    let mut status = 0;
    while waitpid(-1, &mut status, WNOHANG) > 0 {}
}

fn set_status(st: i32) {
    unsafe { LAST_STATUS = st; }
}

fn get_status() -> i32 {
    unsafe { LAST_STATUS }
}

fn trim(buf: &[u8], mut s: usize, mut e: usize) -> (usize, usize) {
    if e > buf.len() {
        e = buf.len();
    }
    while s < e && (buf[s] == b' ' || buf[s] == b'\t') {
        s += 1;
    }
    while e > s && (buf[e - 1] == b' ' || buf[e - 1] == b'\t') {
        e -= 1;
    }
    (s, e)
}

fn is_var_char(b: u8) -> bool {
    (b >= b'a' && b <= b'z') || (b >= b'A' && b <= b'Z') || (b >= b'0' && b <= b'9') || b == b'_'
}

fn env_set(key: &[u8], val: &[u8]) {
    if key.is_empty() || key.len() > KEY_MAX {
        return;
    }
    unsafe {
        let mut free_slot = None;
        for i in 0..ENV_MAX {
            if ENV_KLEN[i] == key.len() && sub(&ENV_KEYS[i], 0, key.len()) == key {
                ENV_VLEN[i] = bcopy(&mut ENV_VALS[i], 0, val);
                return;
            }
            if ENV_KLEN[i] == 0 && free_slot.is_none() {
                free_slot = Some(i);
            }
        }
        if let Some(i) = free_slot {
            ENV_KLEN[i] = bcopy(&mut ENV_KEYS[i], 0, key);
            ENV_VLEN[i] = bcopy(&mut ENV_VALS[i], 0, val);
        }
    }
}

fn env_unset(key: &[u8]) {
    unsafe {
        for i in 0..ENV_MAX {
            if ENV_KLEN[i] == key.len() && sub(&ENV_KEYS[i], 0, key.len()) == key {
                ENV_KLEN[i] = 0;
                ENV_VLEN[i] = 0;
            }
        }
    }
}

fn env_get<'a>(key: &[u8], out: &'a mut [u8; PATH_MAX]) -> Option<&'a [u8]> {
    if key == b"PWD" {
        let n = getcwd(out);
        if n >= 0 {
            return Some(sub(out, 0, n as usize));
        }
        return None;
    }
    unsafe {
        for i in 0..ENV_MAX {
            if ENV_KLEN[i] == key.len() && sub(&ENV_KEYS[i], 0, key.len()) == key {
                let vl = bcopy(out, 0, sub(&ENV_VALS[i], 0, ENV_VLEN[i]));
                return Some(sub(out, 0, vl));
            }
        }
    }
    None
}

fn sync_env_file() {
    let fd = open("/run/sh.env", O_WRONLY | O_CREATE | O_TRUNC);
    if fd < 0 {
        return;
    }
    let fd = fd as i32;
    unsafe {
        for i in 0..ENV_MAX {
            let kl = ENV_KLEN[i];
            if kl > 0 {
                let _ = write(fd, &ENV_KEYS[i][..kl]);
                let _ = write(fd, b"=");
                let _ = write(fd, &ENV_VALS[i][..ENV_VLEN[i]]);
                let _ = write(fd, b"\n");
            }
        }
    }
    close(fd);
}

#[inline(never)]
fn split_kv(s: &[u8]) -> Option<(&[u8], &[u8], bool)> {
    let mut eq = 0usize;
    while eq < s.len() && s[eq] != b'=' {
        eq += 1;
    }
    if eq == 0 || eq >= s.len() {
        return None;
    }
    let k = sub(s, 0, eq);
    let mut v = sub(s, eq + 1, s.len());
    let quoted = v.len() >= 2 && (v[0] == b'"' || v[0] == b'\'') && v[v.len() - 1] == v[0];
    if quoted {
        v = sub(v, 1, v.len() - 1);
    }
    Some((k, v, quoted))
}

fn parse_env_blob(blob: &[u8], require_export_prefix: bool) {
    let mut start = 0usize;
    let n = blob.len();
    while start < n {
        let mut end = start;
        while end < n && blob[end] != b'\n' {
            end += 1;
        }
        let mut e = end;
        if e > start && blob[e - 1] == b'\r' {
            e -= 1;
        }
        let (ts, te) = trim(blob, start, e);
        if ts < te && blob[ts] != b'#' {
            let line = sub(blob, ts, te);
            let assign = if require_export_prefix {
                if line.starts_with(b"export ") { sub(line, 7, line.len()) } else { &[] }
            } else {
                line
            };
            if let Some((k, v, _)) = split_kv(assign) {
                env_set(k, v);
            }
        }
        start = end + 1;
    }
}

fn init_env() {
    env_set(b"OS", b"EspressoOS");
    env_set(b"ARCH", b"xtensa-lx7");
    env_set(b"SHELL", b"/bin/sh");
    env_set(b"PATH", b"/bin");
    env_set(b"HOME", b"/root");
    env_set(b"USER", b"root");
    env_set(b"TERM", b"xterm-256color");

    unsafe {
        if USER_LEN > 0 {
            let u = &(&*core::ptr::addr_of!(USER_BUF))[..USER_LEN];
            env_set(b"USER", u);
        }
    }

    let mut ebuf = [0u8; 512];
    let fd = open("/run/sh.env", O_RDONLY);
    if fd >= 0 {
        let n = read(fd as i32, &mut ebuf);
        close(fd as i32);
        if n > 0 {
            parse_env_blob(&ebuf[..n as usize], false);
        }
    } else {
        let pfd = open("/etc/profile", O_RDONLY);
        if pfd >= 0 {
            let n = read(pfd as i32, &mut ebuf);
            close(pfd as i32);
            if n > 0 {
                parse_env_blob(&ebuf[..n as usize], true);
            }
        }
    }
    // Applied last, deliberately. /etc/profile is a system-wide file and may set
    // HOME for the root account; a session that was given an account's own home
    // must not have it overwritten by that.
    unsafe {
        if HOME_LEN > 0 {
            let h = &(&*core::ptr::addr_of!(HOME_BUF))[..HOME_LEN];
            env_set(b"HOME", h);
        }
    }

    sync_env_file();
}

fn push_history_mem(entry: &[u8]) {
    if entry.is_empty() || entry.len() > LINE {
        return;
    }
    unsafe {
        if HISTORY_COUNT > 0 {
            let prev = (HISTORY_COUNT - 1) % HISTORY_MAX;
            if HISTORY_LENS[prev] == entry.len() && sub(&HISTORY_BUF[prev], 0, entry.len()) == entry {
                return;
            }
        }
        let slot = HISTORY_COUNT % HISTORY_MAX;
        HISTORY_LENS[slot] = bcopy(&mut HISTORY_BUF[slot], 0, entry);
        HISTORY_COUNT += 1;
    }
}

#[inline(never)]
fn open_hist(flags: u32) -> isize {
    let fd = open("/root/.sh_history", flags);
    if fd >= 0 { fd } else { open("/tmp/.sh_history", flags) }
}

/// Bytes of `/root/.sh_history` read back at startup, taken from the end.
///
/// The tail, not the head. This read 768 bytes from offset zero until it was
/// noticed that a file which only ever grows then hands back the *oldest*
/// commands: the board's file held 15781 bytes, so recall was drawing from
/// roughly the first sixty commands ever typed and the most recent ones were
/// unreachable. A shell whose history button reaches into last week and not into
/// yesterday is worse than one with none, because it looks like it works.
///
/// 4 KB holds far more lines than the twelve recall keeps, so the window is
/// generous without reading a file that may have grown to megabytes.
const HIST_READ_TAIL: usize = 4096;

/// Bytes the file is allowed to reach before it is rewritten with just its tail.
///
/// The file grew without bound: every command appends and nothing ever trimmed,
/// so it reached 15781 bytes while `HISTORY_MAX` showed twelve. Rewriting costs a
/// read and a write, which is why this is checked against a size rather than done
/// on every command -- the file doubles and is then halved, so the rewrite is
/// amortised over thousands of commands.
const HIST_FILE_MAX: usize = 8192;

fn load_history() {
    let fd = open_hist(O_RDONLY);
    if fd < 0 {
        return;
    }
    let mut hbuf = [0u8; HIST_READ_TAIL];
    // Seek to the tail. A failed seek is not fatal: falling back to reading from
    // the start keeps the old behaviour rather than losing history entirely, and
    // the offset a failed seek leaves behind is the one `read` will use.
    let size = seek(fd as i32, 0, SEEK_END);
    let start = if size > 0 {
        let want = (size as usize).saturating_sub(HIST_READ_TAIL);
        let at = seek(fd as i32, want as isize, SEEK_SET);
        if at < 0 {
            0
        } else {
            want
        }
    } else {
        0
    };
    let n = read(fd as i32, &mut hbuf);
    close(fd as i32);
    if n <= 0 {
        return;
    }
    let limit = n as usize;
    // A window that begins mid-file begins mid-line, and half a command is worse
    // than none: skip to the first newline so the first entry loaded is whole.
    let mut first = 0usize;
    if start > 0 {
        while first < limit && hbuf[first] != b'\n' {
            first += 1;
        }
        first += 1;
    }
    let mut s = core::cmp::min(first, limit);
    while s < limit {
        let mut e = s;
        while e < limit && hbuf[e] != b'\n' {
            e += 1;
        }
        let mut le = e;
        if le > s && hbuf[le - 1] == b'\r' {
            le -= 1;
        }
        if le > s {
            push_history_mem(sub(&hbuf, s, le));
        }
        s = e + 1;
    }
}

fn record_history(entry: &[u8]) {
    let (s, e) = trim(entry, 0, entry.len());
    if s >= e {
        return;
    }
    let slice = sub(entry, s, e);
    push_history_mem(slice);
    let fd = open_hist(O_WRONLY | O_CREATE | O_APPEND);
    if fd >= 0 {
        let _ = write(fd as i32, slice);
        let _ = write(fd as i32, b"\n");
        close(fd as i32);
    }
    trim_history_file();
}

/// Halves the file once it passes `HIST_FILE_MAX`, keeping its most recent lines.
///
/// Without this the file only ever grew: it reached 15781 bytes while recall showed
/// twelve, and because the loader used to read from the start, the growth was not
/// merely wasteful but the thing that hid the recent commands. Bounded here at the
/// source, so the loader's window and the file cannot drift apart by an order of
/// magnitude.
///
/// Rewriting rather than truncating in place, because a file cannot be shortened
/// from the front: the tail is read out, the file is truncated, and the tail is
/// written back. The window is half the cap, so each rewrite buys room for several
/// thousand commands before the next.
fn trim_history_file() {
    let size = {
        let fd = open_hist(O_RDONLY);
        if fd < 0 {
            return;
        }
        let size = seek(fd as i32, 0, SEEK_END);
        close(fd as i32);
        size
    };
    if size <= HIST_FILE_MAX as isize {
        return;
    }

    let keep = HIST_FILE_MAX / 2;
    let mut tail = [0u8; HIST_FILE_MAX / 2];
    let got = {
        let fd = open_hist(O_RDONLY);
        if fd < 0 {
            return;
        }
        let start = (size as usize).saturating_sub(keep);
        let n = if seek(fd as i32, start as isize, SEEK_SET) < 0 {
            0
        } else {
            read(fd as i32, &mut tail)
        };
        close(fd as i32);
        n
    };
    if got <= 0 {
        return;
    }
    // Start at a line boundary: the window cuts a line in half, and a history file
    // whose first entry is the back half of somebody's command is worse than one
    // entry short.
    let mut from = 0usize;
    while from < got as usize && tail[from] != b'\n' {
        from += 1;
    }
    from += 1;
    if from >= got as usize {
        return;
    }

    let fd = open_hist(O_WRONLY | O_CREATE | O_TRUNC);
    if fd < 0 {
        return;
    }
    let _ = write(fd as i32, &tail[from..got as usize]);
    close(fd as i32);
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut script_path: Option<&str> = None;
    let mut cmd_string: Option<&str> = None;
    let mut i = 1;
    while i < argc {
        let a = unsafe { arg(argv, i) };
        if a == "--user" && i + 1 < argc {
            i += 1;
            let u = unsafe { arg(argv, i) };
            unsafe {
                let ubuf = &mut *core::ptr::addr_of_mut!(USER_BUF);
                USER_LEN = bcopy(ubuf, 0, u.as_bytes());
            }
        } else if a == "--home" && i + 1 < argc {
            i += 1;
            let h = unsafe { arg(argv, i) };
            unsafe {
                let hbuf = &mut *core::ptr::addr_of_mut!(HOME_BUF);
                HOME_LEN = bcopy(hbuf, 0, h.as_bytes());
            }
        } else if a == "-c" && i + 1 < argc {
            i += 1;
            cmd_string = Some(unsafe { arg(argv, i) });
        } else if script_path.is_none() {
            script_path = Some(a);
        }
        i += 1;
    }

    init_env();

    if let Some(cmdline) = cmd_string {
        let mut buf = [0u8; LINE + 1];
        let bytes = cmdline.as_bytes();
        if bytes.len() > LINE {
            putln(b"sh: -c command too long");
            return 1;
        }
        let n = bcopy(&mut buf[..LINE], 0, bytes);
        let (s, e) = trim(&buf, 0, n);
        let _ = run_line(&mut buf, s, e);
        return get_status();
    }

    if let Some(path) = script_path {
        return run_script(path);
    }

    load_history();
    putln(b"--- EspressoOS Shell (Userland) ---");
    let mut buf = [0u8; LINE + 1];
    loop {
        reap_background_jobs();
        print_prompt();
        let len = read_line(&mut buf[..LINE]);
        // The line is finished, so the terminal goes back to the kernel before
        // anything runs. A command that reads stdin wants lines and echo, not the
        // raw stream this shell was using to edit its own input; and a background
        // job started from this line inherits whatever mode is in force here.
        terminal_give_back();
        if len == usize::MAX {
            break;
        }
        let (s, e) = trim(&buf, 0, len);
        if s < e {
            record_history(&buf[s..e]);
        }
        if !run_line(&mut buf, s, e) {
            putln(b"Exiting the shell...");
            break;
        }
    }
    get_status()
}

fn run_script(path: &str) -> i32 {
    let fd = open(path, O_RDONLY);
    if fd < 0 {
        puts(b"sh: cannot open ");
        putln(path.as_bytes());
        return 1;
    }
    let file = unsafe { &mut *core::ptr::addr_of_mut!(SCRIPT_BUF) };
    let mut end = 0usize;
    while end < file.len() {
        let n = read(fd as i32, &mut file[end..]);
        if n <= 0 {
            break;
        }
        end += n as usize;
    }
    close(fd as i32);

    let mut buf = [0u8; LINE + 1];
    let mut blen = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < end {
        let mut le = i;
        while le < end && file[le] != b'\n' {
            le += 1;
        }
        let mut e0 = le;
        if e0 > i && file[e0 - 1] == b'\r' {
            e0 -= 1;
        }
        let (ts, te) = trim(file, i, e0);
        i = le + 1;
        if ts >= te || file[ts] == b'#' {
            continue;
        }
        let part = sub(file, ts, te);
        if (sw(part, b"if ") && !ew(part, b"fi"))
            || ((sw(part, b"for ") || sw(part, b"while ")) && !ew(part, b"done"))
        {
            depth += 1;
        }
        if blen > 0 {
            let cur = sub(&buf, 0, blen);
            let sep: &[u8] = if buf[blen - 1] == b';'
                || ew(cur, b"then")
                || ew(cur, b"do")
                || ew(cur, b"else")
            {
                b" "
            } else {
                b"; "
            };
            blen += bcopy(&mut buf[..LINE], blen, sep);
        }
        blen += bcopy(&mut buf[..LINE], blen, part);
        if depth > 0 && (part == b"fi" || part == b"done" || ew(part, b" fi") || ew(part, b" done") || ew(part, b";fi") || ew(part, b";done")) {
            depth -= 1;
        }
        if depth == 0 {
            let cont = run_line(&mut buf, 0, blen);
            blen = 0;
            if !cont {
                return get_status();
            }
        }
    }
    if blen > 0 {
        let _ = run_line(&mut buf, 0, blen);
    }
    get_status()
}

fn expand_segment(src: &[u8], out: &mut [u8; LINE + 1]) -> usize {
    let exp = unsafe { &mut *core::ptr::addr_of_mut!(EXP_BUF) };
    let mut r = 0usize;
    let mut w = 0usize;
    let mut quote: u8 = 0;

    while r < src.len() && w < LINE {
        let c = src[r];
        if quote == b'\'' {
            if c == b'\'' {
                quote = 0;
            }
            exp[w] = c;
            w += 1;
            r += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = if quote == c { 0 } else { c };
            exp[w] = c;
            w += 1;
            r += 1;
            continue;
        }
        if c == b'$' && r + 1 < src.len() {
            let next = src[r + 1];
            if next == b'?' {
                let mut nbuf = [0u8; 16];
                let bytes = fmt_i32(get_status(), &mut nbuf);
                w += bcopy(&mut exp[..LINE], w, bytes);
                r += 2;
                continue;
            } else if next == b'$' {
                let mut nbuf = [0u8; 16];
                let bytes = fmt_usize(getpid() as usize, &mut nbuf);
                w += bcopy(&mut exp[..LINE], w, bytes);
                r += 2;
                continue;
            } else if next == b'{' {
                let mut close_pos = r + 2;
                while close_pos < src.len() && src[close_pos] != b'}' {
                    close_pos += 1;
                }
                if close_pos < src.len() {
                    let key = sub(src, r + 2, close_pos);
                    let mut vbuf = [0u8; PATH_MAX];
                    if let Some(val) = env_get(key, &mut vbuf) {
                        w += bcopy(&mut exp[..LINE], w, val);
                    }
                    r = close_pos + 1;
                    continue;
                }
            } else if is_var_char(next) {
                let mut kend = r + 1;
                while kend < src.len() && is_var_char(src[kend]) {
                    kend += 1;
                }
                let key = sub(src, r + 1, kend);
                let mut vbuf = [0u8; PATH_MAX];
                if let Some(val) = env_get(key, &mut vbuf) {
                    w += bcopy(&mut exp[..LINE], w, val);
                }
                r = kend;
                continue;
            }
        }
        exp[w] = c;
        w += 1;
        r += 1;
    }

    let n = bcopy(&mut out[..LINE], 0, sub(exp, 0, w));
    out[n] = 0;
    n
}

fn is_assignment_only(seg: &[u8]) -> Option<(&[u8], &[u8])> {
    let (key, val, quoted) = split_kv(seg)?;
    if key[0] >= b'0' && key[0] <= b'9' {
        return None;
    }
    let mut k = 0usize;
    while k < key.len() {
        if !is_var_char(key[k]) {
            return None;
        }
        k += 1;
    }
    if !quoted {
        let mut j = 0usize;
        while j < val.len() {
            if val[j] == b' ' {
                return None;
            }
            j += 1;
        }
    }
    Some((key, val))
}

fn builtin_export(rest: &[u8]) {
    let (s, e) = trim(rest, 0, rest.len());
    if s >= e {
        unsafe {
            for i in 0..ENV_MAX {
                let kl = ENV_KLEN[i];
                if kl > 0 {
                    puts(b"export ");
                    puts(sub(&ENV_KEYS[i], 0, kl));
                    puts(b"=\"");
                    puts(sub(&ENV_VALS[i], 0, ENV_VLEN[i]));
                    putln(b"\"");
                }
            }
        }
        set_status(0);
        return;
    }
    if let Some((k, v, _)) = split_kv(sub(rest, s, e)) {
        env_set(k, v);
    }
    sync_env_file();
    set_status(0);
}

fn builtin_history() {
    unsafe {
        let start = HISTORY_COUNT.saturating_sub(HISTORY_MAX);
        for idx in start..HISTORY_COUNT {
            let slot = idx % HISTORY_MAX;
            let mut nbuf = [0u8; 16];
            puts(b"  ");
            puts(fmt_usize(idx + 1, &mut nbuf));
            puts(b"  ");
            putln(sub(&HISTORY_BUF[slot], 0, HISTORY_LENS[slot]));
        }
    }
    set_status(0);
}

fn exec_line(raw_buf: &[u8], s: usize, e: usize) -> bool {
    if s >= e {
        return true;
    }
    let mut exp_line = [0u8; LINE + 1];
    let elen = expand_segment(sub(raw_buf, s, e), &mut exp_line);
    let (mut s, e) = trim(&exp_line, 0, elen);
    while sub(&exp_line, s, e).starts_with(b"sudo ") {
        s = trim(&exp_line, s + 5, e).0;
    }
    if s >= e {
        return true;
    }
    let slice = sub(&exp_line, s, e);
    if slice == b"exit" || slice.starts_with(b"exit ") {
        if slice.len() > 5 {
            let mut code = 0i32;
            let (cs, ce) = trim(&exp_line, s + 5, e);
            let mut k = cs;
            while k < ce {
                let b = exp_line[k];
                if b >= b'0' && b <= b'9' {
                    code = code * 10 + (b - b'0') as i32;
                }
                k += 1;
            }
            set_status(code);
        }
        return false;
    }
    if slice == b"help" {
        print_help();
        set_status(0);
        return true;
    }
    if slice == b"clear" {
        puts(b"\x1b[2J\x1b[H");
        set_status(0);
        return true;
    }
    if slice == b"true" || slice == b"false" {
        set_status(if slice[0] == b't' { 0 } else { 1 });
        return true;
    }
    if slice == b"history" {
        builtin_history();
        return true;
    }

    if find_top(&exp_line, s, e, b'|').is_none() && find_top(&exp_line, s, e, b'>').is_none() {
        if slice == b"cd" || slice.starts_with(b"cd ") {
            builtin_cd(slice);
            return true;
        }
        if slice == b"export" {
            builtin_export(&[]);
            return true;
        }
        if slice.starts_with(b"export ") {
            builtin_export(sub(slice, 7, slice.len()));
            return true;
        }
        if slice.starts_with(b"unset ") {
            let (ks, ke) = trim(slice, 6, slice.len());
            if ks < ke {
                env_unset(sub(slice, ks, ke));
                sync_env_file();
            }
            set_status(0);
            return true;
        }
        if slice == b"umask" || slice.starts_with(b"umask ") {
            builtin_umask(slice);
            return true;
        }
        if slice.starts_with(b". ") || slice.starts_with(b"source ") {
            let skip = if slice[0] == b'.' { 2 } else { 7 };
            let (ps, pe) = trim(slice, skip, slice.len());
            if let Some(spath) = ascii_str(sub(slice, ps, pe)) {
                let st = run_script(spath);
                set_status(st);
            }
            return true;
        }
        if let Some((k, v)) = is_assignment_only(slice) {
            env_set(k, v);
            sync_env_file();
            set_status(0);
            return true;
        }
    }

    let mut ce = e;
    let mut is_bg = false;
    if ce > s && exp_line[ce - 1] == b'&' {
        is_bg = true;
        ce -= 1;
        let t = trim(&exp_line, s, ce);
        ce = t.1;
    }

    let mut stages = [(0usize, 0usize); MAX_STAGES];
    let mut nst = 0usize;
    let mut a = s;
    loop {
        let cut = find_top(&exp_line, a, ce, b'|');
        let b = cut.unwrap_or(ce);
        if nst >= MAX_STAGES {
            putln(b"sh: too many pipeline stages");
            set_status(1);
            return true;
        }
        stages[nst] = (a, b);
        nst += 1;
        match cut {
            Some(k) => a = k + 1,
            None => break,
        }
    }
    run_stages(&mut exp_line, &stages[..nst], is_bg);
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChainOp {
    Always,
    And,
    Or,
}

#[inline(never)]
fn strip_semi(b: &[u8]) -> &[u8] {
    let (s, mut e) = trim(b, 0, b.len());
    if e > s && b[e - 1] == b';' {
        e -= 1;
    }
    sub(b, s, e)
}

#[inline(never)]
fn find_kw(hay: &[u8], kw: &[u8]) -> Option<usize> {
    if hay.len() < kw.len() {
        return None;
    }
    let mut i = 0usize;
    let mut quote: u8 = 0;
    while i + kw.len() <= hay.len() {
        let c = hay[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'\'' || c == b'"' {
            quote = c;
        } else if sub(hay, i, i + kw.len()) == kw {
            let l = i == 0 || hay[i - 1] == b' ' || hay[i - 1] == b';' || hay[i - 1] == b'\t';
            let r_i = i + kw.len();
            let r = r_i == hay.len() || hay[r_i] == b' ' || hay[r_i] == b';' || hay[r_i] == b'\t';
            if l && r {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

#[inline(never)]
fn run_sub(slice: &[u8]) -> bool {
    let sub_s = strip_semi(slice);
    if sub_s.is_empty() {
        return true;
    }
    let mut tmp = [0u8; LINE + 1];
    let n = bcopy(&mut tmp[..LINE], 0, sub_s);
    run_line(&mut tmp, 0, n)
}

#[inline(never)]
fn try_control_flow(raw: &[u8]) -> Option<bool> {
    let (s, e) = trim(raw, 0, raw.len());
    let line = sub(raw, s, e);
    if line.len() > 7 && sw(line, b"if ") && ew(line, b"fi") {
        let inner = sub(line, 3, line.len() - 2);
        let tp = find_kw(inner, b"then")?;
        if !run_sub(sub(inner, 0, tp)) {
            return Some(false);
        }
        let rest = sub(inner, tp + 4, inner.len());
        let (tb, eb) = match find_kw(rest, b"else") {
            Some(ep) => (sub(rest, 0, ep), Some(sub(rest, ep + 4, rest.len()))),
            None => (rest, None),
        };
        if get_status() == 0 {
            return Some(run_sub(tb));
        } else if let Some(el) = eb {
            return Some(run_sub(el));
        }
        set_status(0);
        return Some(true);
    }
    if line.len() > 12 && sw(line, b"while ") && ew(line, b"done") {
        let inner = sub(line, 6, line.len() - 4);
        let dp = find_kw(inner, b"do")?;
        let mut g = 0usize;
        while g < 256 {
            if !run_sub(sub(inner, 0, dp)) {
                return Some(false);
            }
            if get_status() != 0 {
                set_status(0);
                break;
            }
            if !run_sub(sub(inner, dp + 2, inner.len())) {
                return Some(false);
            }
            g += 1;
        }
        return Some(true);
    }
    if line.len() > 12 && sw(line, b"for ") && ew(line, b"done") {
        let inner = sub(line, 4, line.len() - 4);
        let ip = find_kw(inner, b"in")?;
        let dp = find_kw(inner, b"do")?;
        if dp <= ip {
            return None;
        }
        let var = strip_semi(sub(inner, 0, ip));
        let mut exp_items = [0u8; LINE + 1];
        let elen = expand_segment(strip_semi(sub(inner, ip + 2, dp)), &mut exp_items);
        let body = sub(inner, dp + 2, inner.len());
        let mut k = 0usize;
        while k < elen {
            while k < elen && (exp_items[k] == b' ' || exp_items[k] == b'\t') {
                k += 1;
            }
            let ws = k;
            while k < elen && exp_items[k] != b' ' && exp_items[k] != b'\t' {
                k += 1;
            }
            if k > ws {
                env_set(var, sub(&exp_items, ws, k));
                if !run_sub(body) {
                    return Some(false);
                }
            }
        }
        sync_env_file();
        return Some(true);
    }
    None
}

fn builtin_umask(line: &[u8]) {
    let (ts, te) = if line.len() > 5 {
        trim(&line[5..], 0, line.len() - 5)
    } else {
        (0, 0)
    };
    if ts >= te {
        let cur = umask(0o022);
        let _ = umask(cur);
        let out = [
            b'0',
            b'0' + ((cur >> 6) & 7) as u8,
            b'0' + ((cur >> 3) & 7) as u8,
            b'0' + (cur & 7) as u8,
        ];
        putln(&out);
        set_status(0);
        return;
    }
    let mut val = 0u16;
    for &b in &line[5 + ts..5 + te] {
        if b < b'0' || b > b'7' {
            putln(b"umask: invalid octal mask");
            set_status(1);
            return;
        }
        val = (val << 3) | ((b - b'0') as u16);
    }
    let _ = umask(val);
    set_status(0);
}

fn run_line(buf: &mut [u8], s: usize, e: usize) -> bool {
    if s < e {
        if let Some(cont) = try_control_flow(&buf[s..e]) {
            return cont;
        }
    }
    let mut seg_start = s;
    let mut prev_op = ChainOp::Always;
    let mut i = s;
    let mut quote: u8 = 0;

    loop {
        let split = if i >= e {
            Some((e, 0usize, ChainOp::Always))
        } else {
            let c = buf[i];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
                None
            } else if c == b'\'' || c == b'"' {
                quote = c;
                None
            } else if c == b';' {
                Some((i, 1usize, ChainOp::Always))
            } else if c == b'&' && i + 1 < e && buf[i + 1] == b'&' {
                Some((i, 2usize, ChainOp::And))
            } else if c == b'|' && i + 1 < e && buf[i + 1] == b'|' {
                Some((i, 2usize, ChainOp::Or))
            } else {
                None
            }
        };

        if let Some((pos, adv, next_op)) = split {
            let st = get_status();
            let run = prev_op == ChainOp::Always
                || (prev_op == ChainOp::And && st == 0)
                || (prev_op == ChainOp::Or && st != 0);
            if run {
                let (ss, se) = trim(buf, seg_start, pos);
                if ss < se && !exec_line(buf, ss, se) {
                    return false;
                }
            }
            if pos >= e {
                break;
            }
            prev_op = next_op;
            seg_start = pos + adv;
            i = pos + adv;
        } else {
            i += 1;
        }
    }
    true
}

fn builtin_cd(line: &[u8]) {
    let (ts, te) = if line.len() > 2 {
        trim(&line[2..], 0, line.len() - 2)
    } else {
        (0, 0)
    };
    let mut hbuf = [0u8; PATH_MAX];
    let target_bytes = if ts >= te || &line[2 + ts..2 + te] == b"~" {
        env_get(b"HOME", &mut hbuf).unwrap_or(b"/")
    } else {
        &line[2 + ts..2 + te]
    };
    let target = ascii_str(target_bytes).unwrap_or("/");
    let r = chdir(target);
    if r < 0 {
        puts(b"cd: ");
        puts(target.as_bytes());
        if r == -20 {
            putln(b": not a directory");
        } else {
            putln(b": no such file or directory");
        }
        set_status(1);
    } else {
        set_status(0);
    }
}

/// Writes the hostname for the prompt, with bash's `\h` semantics.
///
/// `\h` is not a truncation of arbitrary length -- it is the hostname up to the
/// first dot, which is why `web01.prod.example.com` shows as `web01`. That is the
/// whole mechanism, so it is what this reproduces rather than a fixed-width cut.
/// Reading /etc/hostname rather than printing a constant is the other half: the
/// prompt used to say `EspressoOS` while the file said `esp32s3`, so the prompt
/// was the one place that disagreed with the machine's own name.
fn hostname(out: &mut [u8]) -> usize {
    const FALLBACK: &[u8] = b"espnode";
    let mut tmp = [0u8; 64];
    let fd = open("/etc/hostname", O_RDONLY);
    if fd < 0 {
        return bcopy(out, 0, FALLBACK);
    }
    let n = read(fd as i32, &mut tmp);
    close(fd as i32);
    if n <= 0 {
        return bcopy(out, 0, FALLBACK);
    }
    let raw = sub(&tmp, 0, n as usize);
    let mut s = 0usize;
    let mut e = raw.len();
    while s < e && matches!(raw[s], b' ' | b'\t' | b'\n' | b'\r') {
        s += 1;
    }
    while e > s && matches!(raw[e - 1], b' ' | b'\t' | b'\n' | b'\r') {
        e -= 1;
    }
    // `\h`: stop at the first dot.
    let mut k = s;
    while k < e && raw[k] != b'.' {
        k += 1;
    }
    if k == s {
        return bcopy(out, 0, FALLBACK);
    }
    bcopy(out, 0, sub(raw, s, k))
}

/// True when stdin is a terminal that a line discipline sits behind.
///
/// Asked once per line, and the answer decides whether this shell is the thing
/// editing input or the kernel is. Two consoles behave differently here and the
/// shell should not have to know which it has.
static mut TERM_IS_TTY: bool = false;

/// True while this shell has the terminal in raw mode, so output must supply the
/// carriage return the kernel would otherwise add.
static mut TERM_PREV_ROWS_RAW: bool = false;

/// Takes the terminal out of the kernel's hands while a line is being typed.
///
/// Under a pty this is not an optimisation, it is a requirement: the discipline runs
/// in canonical mode, so it buffers everything until a newline and the `read` below
/// would return nothing until Enter -- which means the arrows could not work even in
/// principle, and every keystroke would be echoed once by the discipline and once by
/// this shell's redraw. Raw mode turns both off together, because they are the same
/// decision seen twice.
///
/// On the panel and the serial console there is no discipline, so `TC_RAW` only
/// controls output post-processing; turning echo and canonical off is a no-op there
/// and the shell keeps editing exactly as it did.
fn terminal_take_over() {
    unsafe {
        if TERM_IS_TTY {
            let _ = set_raw(0, true);
            TERM_PREV_ROWS_RAW = true;
        }
    }
}

/// Gives the terminal back, so a child program sees the kitchen settings.
///
/// Called before a command runs and not after a line is read: a command that reads
/// stdin wants a terminal that returns lines, not one that hands it individual
/// keystrokes with no echo. Restoring in `read_line`'s caller keeps the takeover in
/// one place and its release in the obvious one.
fn terminal_give_back() {
    unsafe {
        if TERM_IS_TTY {
            let _ = set_raw(0, false);
            TERM_PREV_ROWS_RAW = false;
        }
    }
}

/// Text columns of the terminal on stdin, or 0 when it cannot say.
///
/// Queried once per command through `TC_WINSIZE`. The panel answers 24 because the
/// kernel owns that display; a serial console answers unknown, because its width
/// belongs to whatever emulator is on the far end of the cable. Zero therefore means
/// "do not attempt wrap accounting" rather than "zero columns", and the redraw path
/// degrades to the bare-`\r` behaviour that predates all of this instead of guessing
/// a width and wrapping at the wrong column.
static mut TERM_COLS: usize = 0;

/// Visible cells the prompt occupies, measured once per line.
///
/// Cached because measuring it means building the prompt, and building the prompt
/// reads `/etc/hostname` and calls `getcwd` -- four or five syscalls. Typing at the
/// end of a line now recounts rows on every keystroke, so measuring there would put
/// that whole sequence on the latency of each character. The prompt cannot change
/// while a line is being edited, so once per `read_line` is both cheaper and more
/// correct than once per render.
static mut TERM_PROMPT_W: usize = 0;

/// Rows the previous render occupied, or 0 when there is nothing to move up over.
///
/// Reset by every newline: once a line is committed, the cursor is wherever the
/// newline left it and the old row count describes nothing on screen.
static mut TERM_PREV_ROWS: usize = 0;

fn prompt_bytes(out: &mut [u8]) -> usize {
    let mut cwd = [0u8; PATH_MAX];
    let mut o = 0;
    // Green, because a prompt is furniture and should read as such at a glance.
    // The reset at the end is what keeps the typed text and the output in the
    // default colour instead of inheriting the prompt's.
    o += bcopy(out, o, b"\x1b[32m");
    unsafe {
        if USER_LEN > 0 {
            let u = sub(&*core::ptr::addr_of!(USER_BUF), 0, USER_LEN);
            o += bcopy(out, o, u);
            o += bcopy(out, o, b"@");
        }
    }
    o += hostname(&mut out[o..]);
    o += bcopy(out, o, b":");
    let cn = getcwd(&mut cwd);
    if cn == 1 && cwd[0] == b'/' {
        o += bcopy(out, o, b"~");
    } else if cn > 0 {
        o += bcopy(out, o, sub(&cwd, 0, cn as usize));
    } else {
        o += bcopy(out, o, b"?");
    }
    o += bcopy(out, o, b"$ ");
    o += bcopy(out, o, b"\x1b[0m");
    o
}

fn print_prompt() {
    let mut buf = [0u8; 128];
    let n = prompt_bytes(&mut buf);
    puts(sub(&buf, 0, n));
}

/// Cells a byte string occupies on the screen, counting only what is drawn.
///
/// The prompt is green because a prompt is furniture, and the colour travels as
/// SGR before the text and a reset after it -- nine bytes that occupy no cell.
/// Counting them as characters would overstate the prompt by nine, and every
/// wrapped redraw would then ask for one row too many. Escapes are skipped rather
/// than counted, by walking CSI sequences to their final byte.
fn visible_width(bytes: &[u8]) -> usize {
    let mut w = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            i += 2;
            // Parameter and intermediate bytes, then one final byte in 0x40..=0x7e.
            while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
        } else {
            w += 1;
            i += 1;
        }
    }
    w
}

/// Rows a line of `cells` cells occupies at `cols` columns.
///
/// A terminal wraps when the next character would not fit, so a line of exactly
/// `cols` cells fills one row and the first cell past it needs a second. This has
/// to agree with the panel's `put_cp`, which writes while the column is below
/// `GRID_COLS` and wraps on the first cell that is not -- the arithmetic below is
/// that rule written once instead of traced.
fn rows_used(cells: usize, cols: usize) -> usize {
    if cols == 0 || cells == 0 {
        return 1;
    }
    (cells + cols - 1) / cols
}

/// Records how many rows the screen now shows for a line of `len` bytes.
///
/// Both render paths have to call this, and the reason is the bug this comment
/// replaces. Typing at the end of the line takes a fast path that writes the
/// single character straight to the terminal instead of redrawing the line --
/// cheaper, and worth keeping on a 240 MHz core. But the terminal still moved its
/// cursor, and may still have wrapped, so the row count changed underneath. With
/// the fast path not updating it, `TERM_PREV_ROWS` described a render that had
/// already been overwritten: the next backspace moved up by one row too few, the
/// line ended up one row higher, and repeating type-then-backspace at the wrap
/// boundary walked the previous entries up the screen a row at a time.
fn note_rows(len: usize, cols: usize) {
    unsafe {
        if cols == 0 {
            // No width means no wrap accounting: a redraw cannot know which row it
            // started on, so it must not try to move up.
            TERM_PREV_ROWS = 0;
            return;
        }
        TERM_PREV_ROWS = rows_used(TERM_PROMPT_W + len, cols);
    }
}

fn redraw_line(buf: &[u8], len: usize, pos: usize) {
    let mut scratch = [0u8; 384];
    let mut o = 0;

    // Move to the first row of what the previous render drew, before rewriting it.
    //
    // This is the only way to redraw a line that has wrapped. `\r` reaches column
    // zero of the current physical row, so without an explicit cursor-up every
    // redraw would begin one row lower and the prompt would walk down the screen --
    // which is exactly what happened, and what the panel used to paper over by
    // inferring a redraw from a bare `\r`. Now the shell says what it means.
    //
    // Going up by the *previous* count and not the new one is what lets a line get
    // shorter: recalling a long command and then erasing it has to reclaim the rows
    // the long one used. On the panel that is not erasure at all but the ring
    // giving rows back, so stale text cannot survive underneath.
    let cols = unsafe { TERM_COLS };
    let up = unsafe { TERM_PREV_ROWS.saturating_sub(1) };
    if cols > 0 && up > 0 {
        let mut num_buf = [0u8; 16];
        let nbytes = fmt_usize(up, &mut num_buf);
        o += bcopy(&mut scratch, o, b"\x1b[");
        o += bcopy(&mut scratch, o, nbytes);
        o += bcopy(&mut scratch, o, b"A");
    }
    o += bcopy(&mut scratch, o, b"\r");
    o += prompt_bytes(&mut scratch[o..]);
    let chunk = len.min(LINE).min(scratch.len().saturating_sub(o + 24));
    o += bcopy(&mut scratch, o, sub(buf, 0, chunk));
    o += bcopy(&mut scratch, o, b"\x1b[K");
    if pos < len {
        let mut num_buf = [0u8; 16];
        let bbytes = fmt_usize(len - pos, &mut num_buf);
        o += bcopy(&mut scratch, o, b"\x1b[");
        o += bcopy(&mut scratch, o, bbytes);
        o += bcopy(&mut scratch, o, b"D");
    }
    puts(sub(&scratch, 0, o));
    note_rows(len, cols);
}

fn try_read_byte() -> Option<u8> {
    let mut c = [0u8; 1];
    let start = uptime_ms();
    loop {
        if read(0, &mut c) > 0 {
            return Some(c[0]);
        }
        if uptime_ms().saturating_sub(start) > 20 {
            return None;
        }
        yield_now();
    }
}

fn rfind_slash(b: &[u8]) -> Option<usize> {
    let mut i = b.len();
    while i > 0 {
        i -= 1;
        if b[i] == b'/' {
            return Some(i);
        }
    }
    None
}

fn handle_tab_completion(buf: &mut [u8], len: &mut usize, pos: &mut usize) {
    let mut idx = *pos;
    while idx > 0 && buf[idx - 1] != b' ' {
        idx -= 1;
    }
    let word_start = idx;
    let mut pfx_copy = [0u8; 64];
    let plen = bcopy(&mut pfx_copy, 0, sub(buf, word_start, *pos));
    let prefix = sub(&pfx_copy, 0, plen);
    let (dir_str, file_pfx) = if word_start == 0 && rfind_slash(prefix).is_none() {
        ("/bin", prefix)
    } else {
        match rfind_slash(prefix) {
            Some(sp) => (ascii_str(sub(prefix, 0, sp + 1)).unwrap_or("."), sub(prefix, sp + 1, prefix.len())),
            None => (".", prefix),
        }
    };

    let dbuf = unsafe { &mut *core::ptr::addr_of_mut!(DIR_BUF) };
    let n = readdir(dir_str, dbuf);
    if n <= 0 {
        return;
    }
    let limit = n as usize;
    let mut p = 0usize;
    let mut first_match: &[u8] = &[];
    let mut first_kind = 0u8;
    let mut count = 0usize;
    while p + 11 <= limit {
        let kind = dbuf[p + 8];
        let nl = u16::from_le_bytes([dbuf[p + 9], dbuf[p + 10]]) as usize;
        p += 11;
        if p + nl > limit {
            break;
        }
        let name = sub(dbuf, p, p + nl);
        if name != b"." && name != b".." && name.starts_with(file_pfx) {
            if count == 0 {
                first_match = name;
                first_kind = kind;
            } else {
                if count == 1 {
                    putln(b"");
                    puts(first_match);
                    puts(b"  ");
                }
                puts(name);
                puts(b"  ");
            }
            count += 1;
        }
        p += nl;
    }
    if count == 1 && first_match.len() >= file_pfx.len() {
        let comp = sub(first_match, file_pfx.len(), first_match.len());
        let suff: &[u8] = if dir_str != "/bin" && first_kind == 2 { b"/" } else { b" " };
        let add = comp.len() + suff.len();
        if *len + add <= buf.len() {
            bshift(buf, *pos, *pos + add, *len - *pos);
            let c1 = bcopy(buf, *pos, comp);
            let _ = bcopy(buf, *pos + c1, suff);
            *len += add;
            *pos += add;
            redraw_line(buf, *len, *pos);
        }
    } else if count > 1 {
        putln(b"");
        redraw_line(buf, *len, *pos);
    }
}

fn read_line(buf: &mut [u8]) -> usize {
    let mut len = 0usize;
    let mut pos = 0usize;

    // One ioctl per command. The panel's geometry cannot change under us, and the
    // serial console's answer cannot change at all, so re-asking is cheaper than
    // caching and cannot go stale.
    unsafe {
        TERM_IS_TTY = isatty(0);
    }
    terminal_take_over();
    unsafe {
        TERM_COLS = match winsize(0) {
            Winsize::Known(cols, _rows) => cols as usize,
            _ => 0,
        };
        TERM_PREV_ROWS = 0;
        let mut pb = [0u8; 128];
        let pn = prompt_bytes(&mut pb);
        TERM_PROMPT_W = visible_width(sub(&pb, 0, pn));
    }

    unsafe {
        let mut history_idx = HISTORY_COUNT;
        let mut draft_buf = [0u8; LINE];
        let mut draft_len = 0usize;

        loop {
            let mut c = [0u8; 1];
            if read(0, &mut c) <= 0 {
                yield_now();
                continue;
            }
            let ch = c[0];
            let mut dirty = false;

            match ch {
                b'\n' | b'\r' => {
                    putln(b"");
                    return len;
                }
                0x08 | 0x7f if pos > 0 => {
                    bshift(buf, pos, pos - 1, len - pos);
                    len -= 1;
                    pos -= 1;
                    dirty = true;
                }
                0x09 => handle_tab_completion(buf, &mut len, &mut pos),
                0x01 => {
                    pos = 0;
                    dirty = true;
                }
                0x05 => {
                    pos = len;
                    dirty = true;
                }
                0x15 if pos > 0 => {
                    bshift(buf, pos, 0, len - pos);
                    len -= pos;
                    pos = 0;
                    dirty = true;
                }
                0x0b if pos < len => {
                    len = pos;
                    dirty = true;
                }
                0x0c => {
                    puts(b"\x1b[2J\x1b[H");
                    dirty = true;
                }
                0x04 => {
                    if len == 0 {
                        putln(b"exit");
                        return usize::MAX;
                    } else if pos < len {
                        bshift(buf, pos + 1, pos, len - (pos + 1));
                        len -= 1;
                        dirty = true;
                    }
                }
                0x03 => {
                    putln(b"^C");
                    len = 0;
                    pos = 0;
                    set_status(130);
                    print_prompt();
                }
                0x1b => {
                    if try_read_byte() == Some(b'[') {
                        if let Some(code) = try_read_byte() {
                            match code {
                                b'A' => {
                                    let min_idx = HISTORY_COUNT.saturating_sub(HISTORY_MAX);
                                    if history_idx > min_idx {
                                        if history_idx == HISTORY_COUNT {
                                            draft_len = bcopy(&mut draft_buf, 0, sub(buf, 0, len));
                                        }
                                        history_idx -= 1;
                                        let h_idx = history_idx % HISTORY_MAX;
                                        len = bcopy(buf, 0, sub(&HISTORY_BUF[h_idx], 0, HISTORY_LENS[h_idx]));
                                        pos = len;
                                        dirty = true;
                                    }
                                }
                                b'B' if history_idx < HISTORY_COUNT => {
                                    history_idx += 1;
                                    let src: &[u8] = if history_idx == HISTORY_COUNT {
                                        sub(&draft_buf, 0, draft_len)
                                    } else {
                                        let h_idx = history_idx % HISTORY_MAX;
                                        sub(&HISTORY_BUF[h_idx], 0, HISTORY_LENS[h_idx])
                                    };
                                    len = bcopy(buf, 0, src);
                                    pos = len;
                                    dirty = true;
                                }
                                b'C' if pos < len => {
                                    pos += 1;
                                    dirty = true;
                                }
                                b'D' if pos > 0 => {
                                    pos -= 1;
                                    dirty = true;
                                }
                                b'H' => {
                                    pos = 0;
                                    dirty = true;
                                }
                                b'F' => {
                                    pos = len;
                                    dirty = true;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ if (0x20..0x7f).contains(&ch) && len < buf.len() => {
                    if pos == len {
                        buf[pos] = ch;
                        len += 1;
                        pos += 1;
                        let _ = write(1, &[ch]);
                        // The character was written without a redraw, but the
                        // terminal's cursor moved and may have wrapped, so the row
                        // count is stale the moment this returns. See `note_rows`.
                        note_rows(len, unsafe { TERM_COLS });
                    } else {
                        bshift(buf, pos, pos + 1, len - pos);
                        buf[pos] = ch;
                        len += 1;
                        pos += 1;
                        dirty = true;
                    }
                }
                _ => {}
            }

            if dirty {
                redraw_line(buf, len, pos);
            }
        }
    }
}

fn tokenize(
    buf: &mut [u8],
    start: usize,
    end: usize,
    argv: &mut [*const u8; MAX_ARGV],
) -> Option<usize> {
    let mut offs = [0usize; MAX_ARGV];
    let mut n = 0;
    let mut r = start;
    let mut w = start;
    while r < end {
        while r < end && (buf[r] == b' ' || buf[r] == b'\t') {
            r += 1;
        }
        if r >= end {
            break;
        }
        if n + 1 >= MAX_ARGV {
            return None;
        }
        offs[n] = w;
        n += 1;
        let mut quote: u8 = 0;
        while r < end {
            let c = buf[r];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                } else {
                    buf[w] = c;
                    w += 1;
                }
                r += 1;
            } else if c == b'"' || c == b'\'' {
                quote = c;
                r += 1;
            } else if c == b' ' || c == b'\t' {
                break;
            } else {
                buf[w] = c;
                w += 1;
                r += 1;
            }
        }
        buf[w] = 0;
        w += 1;
        if r < end {
            r += 1;
        }
    }
    let base = buf.as_ptr();
    for k in 0..n {
        argv[k] = unsafe { base.add(offs[k]) };
    }
    argv[n] = core::ptr::null();
    Some(n)
}

fn find_top(buf: &[u8], from: usize, to: usize, delim: u8) -> Option<usize> {
    let mut i = from;
    let mut quote: u8 = 0;
    while i < to {
        let c = buf[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'\'' || c == b'"' {
            quote = c;
        } else if c == delim {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn prepare<'a>(
    buf: &mut [u8],
    range: (usize, usize),
    argv: &mut [*const u8; MAX_ARGV],
    path_buf: &'a mut [u8],
) -> Option<&'a str> {
    match tokenize(buf, range.0, range.1, argv) {
        None => {
            putln(b"sh: too many arguments");
            return None;
        }
        Some(0) => return None,
        Some(_) => {}
    }
    let path = resolve_path(unsafe { arg(argv.as_ptr(), 0) }, path_buf);
    if path.is_empty() {
        putln(b"sh: invalid command path");
        return None;
    }
    Some(path)
}

#[derive(Clone, Copy)]
struct RedirSpec {
    stdin: Option<(usize, usize)>,
    stdout: Option<(usize, usize, bool)>,
    stderr: Option<(usize, usize, bool)>,
    err_to_out: bool,
}

fn take_redir_tok(orig_buf: &[u8], clean_buf: &mut [u8], op_start: usize, after: usize, b: usize) -> (usize, usize, usize) {
    let (ts, te0) = trim(orig_buf, after, b);
    let te = find_top(orig_buf, ts, te0, b' ').unwrap_or(te0);
    for k in op_start..te {
        clean_buf[k] = b' ';
    }
    (ts, te, te)
}

fn extract_redirs(orig_buf: &[u8], clean_buf: &mut [u8], a: usize, b: usize) -> RedirSpec {
    let mut spec = RedirSpec {
        stdin: None,
        stdout: None,
        stderr: None,
        err_to_out: false,
    };
    let mut i = a;
    let mut quote: u8 = 0;

    while i < b {
        let c = orig_buf[i];
        if quote != 0 {
            if c == quote { quote = 0; }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = c;
            i += 1;
            continue;
        }

        if c == b'2' && i + 1 < b && orig_buf[i + 1] == b'>' && (i == a || orig_buf[i - 1] == b' ') {
            if i + 3 < b && orig_buf[i + 2] == b'&' && orig_buf[i + 3] == b'1' {
                spec.err_to_out = true;
                for k in i..i + 4 { clean_buf[k] = b' '; }
                i += 4;
                continue;
            }
            let append = i + 2 < b && orig_buf[i + 2] == b'>';
            let (ts, te, next_i) = take_redir_tok(orig_buf, clean_buf, i, if append { i + 3 } else { i + 2 }, b);
            spec.stderr = Some((ts, te, append));
            i = next_i;
            continue;
        }

        if c == b'>' {
            let append = i + 1 < b && orig_buf[i + 1] == b'>';
            let (ts, te, next_i) = take_redir_tok(orig_buf, clean_buf, i, if append { i + 2 } else { i + 1 }, b);
            spec.stdout = Some((ts, te, append));
            i = next_i;
            continue;
        }

        if c == b'<' {
            let (ts, te, next_i) = take_redir_tok(orig_buf, clean_buf, i, i + 1, b);
            spec.stdin = Some((ts, te));
            i = next_i;
            continue;
        }
        i += 1;
    }
    spec
}

fn unquote_slice(buf: &[u8], ts: usize, te: usize) -> Option<&str> {
    let (mut a, mut b) = (ts, te);
    if b > a + 1 && (buf[a] == b'"' || buf[a] == b'\'') && buf[b - 1] == buf[a] {
        a += 1;
        b -= 1;
    }
    if a >= b {
        return None;
    }
    ascii_str(&buf[a..b])
}

fn open_redir(buf: &[u8], ts: usize, te: usize, flags: u32) -> i32 {
    match unquote_slice(buf, ts, te) {
        Some(p) => {
            let fd = open(p, flags);
            if fd >= 0 { fd as i32 } else { -1 }
        }
        None => -1,
    }
}

/// Unified executor for single commands and multi-stage pipelines (`1..=MAX_STAGES`).
fn run_stages(buf: &mut [u8], stages: &[(usize, usize)], is_bg: bool) {
    let n = stages.len();
    let saved_out = dup2(1, 10) as i32;
    let saved_in = dup2(0, 11) as i32;
    let saved_err = dup2(2, 13) as i32;

    let mut prev_read = -1i32;
    let mut pids = [-1i32; MAX_STAGES];
    let mut nspawned = 0usize;
    let mut leader_pgid = 0u32;

    for i in 0..n {
        let (a, b) = stages[i];
        let mut clean = [0u8; LINE + 1];
        let _ = bcopy(&mut clean, a, sub(buf, a, b));
        let spec = extract_redirs(buf, &mut clean, a, b);

        let mut in_rfd = -1i32;
        let mut out_rfd = -1i32;
        let mut err_rfd = -1i32;
        let mut redir_fail = false;

        if let Some((ts, te)) = spec.stdin {
            in_rfd = open_redir(buf, ts, te, O_RDONLY);
            if in_rfd < 0 {
                redir_fail = true;
            }
        }
        if !redir_fail {
            if let Some((ts, te, app)) = spec.stdout {
                let fl = O_WRONLY | O_CREATE | if app { O_APPEND } else { O_TRUNC };
                out_rfd = open_redir(buf, ts, te, fl);
                if out_rfd < 0 {
                    redir_fail = true;
                }
            }
        }
        if !redir_fail {
            if let Some((ts, te, app)) = spec.stderr {
                let fl = O_WRONLY | O_CREATE | if app { O_APPEND } else { O_TRUNC };
                err_rfd = open_redir(buf, ts, te, fl);
                if err_rfd < 0 {
                    redir_fail = true;
                }
            }
        }
        if redir_fail {
            putln(b"sh: cannot open redirection target");
            if in_rfd >= 0 { close(in_rfd); }
            if out_rfd >= 0 { close(out_rfd); }
            if err_rfd >= 0 { close(err_rfd); }
            set_status(1);
            break;
        }

        let mut argv = [core::ptr::null(); MAX_ARGV];
        let mut path_buf = [0u8; PATH_MAX];
        let path = match prepare(&mut clean, (a, b), &mut argv, &mut path_buf) {
            Some(p) => p,
            None => {
                if in_rfd >= 0 { close(in_rfd); }
                if out_rfd >= 0 { close(out_rfd); }
                if err_rfd >= 0 { close(err_rfd); }
                break;
            }
        };

        let mut next_read = -1i32;
        let mut this_write = -1i32;
        if i + 1 < n {
            let mut pp = [0i32; 2];
            if pipe(&mut pp) < 0 {
                putln(b"sh: pipe error");
                if in_rfd >= 0 { close(in_rfd); }
                if out_rfd >= 0 { close(out_rfd); }
                if err_rfd >= 0 { close(err_rfd); }
                break;
            }
            next_read = pp[0];
            this_write = pp[1];
        }

        let _ = dup2(if in_rfd >= 0 { in_rfd } else if prev_read >= 0 { prev_read } else { saved_in }, 0);
        let _ = dup2(if out_rfd >= 0 { out_rfd } else if this_write >= 0 { this_write } else { saved_out }, 1);
        if err_rfd >= 0 {
            let _ = dup2(err_rfd, 2);
        } else if spec.err_to_out {
            let _ = dup2(1, 2);
        } else {
            let _ = dup2(saved_err, 2);
        }

        let pid = spawn(path, argv.as_ptr());
        if pid >= 0 {
            let upid = pid as u32;
            if leader_pgid == 0 {
                leader_pgid = upid;
            }
            let _ = setpgid(upid, leader_pgid);
            pids[nspawned] = pid as i32;
            nspawned += 1;
        } else {
            puts(b"Error executing: ");
            putln(path.as_bytes());
        }

        if in_rfd >= 0 { close(in_rfd); }
        if out_rfd >= 0 { close(out_rfd); }
        if err_rfd >= 0 { close(err_rfd); }
        if prev_read >= 0 { close(prev_read); }
        if this_write >= 0 { close(this_write); }
        prev_read = next_read;
    }

    if prev_read >= 0 {
        close(prev_read);
    }

    let _ = dup2(saved_out, 1);
    let _ = dup2(saved_in, 0);
    let _ = dup2(saved_err, 2);
    close(saved_out);
    close(saved_in);
    close(saved_err);

    if nspawned == 0 {
        set_status(127);
        return;
    }

    if is_bg {
        puts(b"[1] ");
        put_i32(pids[nspawned - 1]);
        putln(b"");
        set_status(0);
        return;
    }

    if leader_pgid != 0 {
        let _ = tcsetpgrp(leader_pgid);
    }
    let mut last_st = 0;
    for k in 0..nspawned {
        let mut status = 0;
        let _ = waitpid(pids[k], &mut status, 0);
        last_st = status;
    }
    let _ = tcsetpgrp(0);
    set_status(last_st);
}

fn print_help() {
    putln(b"EspressoOS /bin/sh builtins: help clear cd export unset umask source history if for while exit");
    putln(b"Operators: ; && || & | < > >> 2> 2>&1 $VAR ${VAR} $? $$  (run 'ls /bin' for all commands)");
}

fn resolve_path<'a>(cmd: &str, out_buf: &'a mut [u8]) -> &'a str {
    let cb = cmd.as_bytes();
    let (s, e) = trim(cb, 0, cb.len());
    let cb = sub(cb, s, e);
    if cb.is_empty() {
        return "";
    }
    if rfind_slash(cb).is_some() {
        if cb.len() < out_buf.len() {
            let n = bcopy(out_buf, 0, cb);
            ascii_str(sub(out_buf, 0, n)).unwrap_or("")
        } else {
            ""
        }
    } else {
        let p = b"/bin/";
        if p.len() + cb.len() < out_buf.len() {
            let n1 = bcopy(out_buf, 0, p);
            let n2 = bcopy(out_buf, n1, cb);
            ascii_str(sub(out_buf, 0, n1 + n2)).unwrap_or("")
        } else {
            ""
        }
    }
}
