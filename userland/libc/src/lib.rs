#![no_std]
#![feature(asm_experimental_arch)]

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::fmt::{Write, Result};





extern "Rust" {
    fn main(argc: i32, argv: *const *const u8) -> i32;
}

/// Entry point. The kernel hands one usize in a2: a pointer to the argv blob it
/// wrote into the top of this program's data slot, laid out as
///
///     [argc: u32][argv[0]]..[argv[argc-1]][NULL][strings...]
///
/// main takes two parameters and the kernel only passes one, so `_start` unpacks:
/// argc is the first word and argv is the blob plus four.
///
/// The `entry` below is load-bearing and easy to leave out.
///
/// On Xtensa the register window is not rotated by the call -- it is rotated by the
/// `entry` instruction in the callee's prologue, by PS.CALLINC*4. A #[naked]
/// function has no prologue, so without this it runs in the CALLER's window and a2
/// holds whatever the caller had there, not the argument. The kernel invokes this
/// through a callx8, which by the ABI leaves the argument in a10; `entry` rotates
/// by eight and brings it to a2. Reading a10 directly would work today and break
/// the day the compiler picks call4 or call12.
///
/// Then, since call4 rotates the callee's window by four, the caller's a6..a9 land
/// in the callee's a2..a5 -- so argc in a6 and argv in a7 is what puts them in
/// main's a2 and a3.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _start() -> ! {
    core::arch::naked_asm!(
        "entry a1, 32",
        "l32i  a6, a2, 0",
        "addi  a7, a2, 4",
        "call4 main",
        "mov a2, a6",
        "call4 exit",
        "loop:",
        "j loop"
    );
}

/// The `i`th argument as a string.
///
/// # Safety
/// `argv` must be the pointer main was given, and `i` must be less than its argc.
pub unsafe fn arg(argv: *const *const u8, i: i32) -> &'static str {
    let p = *argv.offset(i as isize);
    if p.is_null() {
        return "";
    }
    let mut len = 0usize;
    while *p.add(len) != 0 {
        len += 1;
    }
    core::str::from_utf8_unchecked(core::slice::from_raw_parts(p, len))
}





#[unsafe(naked)]
unsafe extern "C" fn sys5(
    num: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
    arg3: usize,
    arg4: usize,
) -> isize {
    core::arch::naked_asm!(
        "entry a1, 32",
        "syscall",
        "retw.n",
    );
}

#[inline(always)]
pub unsafe fn syscall(
    num: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
    arg3: usize,
    arg4: usize,
    _arg5: usize,
) -> isize {
    sys5(num, arg0, arg1, arg2, arg3, arg4)
}

pub fn read(fd: i32, buf: &mut [u8]) -> isize {
    if !is_blocking_fd(fd) {
        // Console, file and other non-socket reads keep their previous
        // behaviour: one attempt, and EAGAIN is returned to the caller.
        return unsafe { syscall(0, fd as usize, buf.as_mut_ptr() as usize, buf.len(), 0, 0, 0) };
    }
    // A socket read blocks by retrying: each attempt is its own syscall that
    // returns normally, so the yield between attempts never nests inside the
    // dispatcher (the hazard core-reference API-001 records). The kernel turns
    // SO_RCVTIMEO into a real deadline and answers Timeout once it passes,
    // which ends this loop with a negative result.
    let start = uptime_ms();
    let timeout = sock_timeout_ms(fd);
    loop {
        let r = unsafe { syscall(0, fd as usize, buf.as_mut_ptr() as usize, buf.len(), 0, 0, 0) };
        if r != EAGAIN {
            return r;
        }
        if sock_nonblocking(fd) {
            return r;
        }
        if timeout > 0 && uptime_ms().wrapping_sub(start) >= timeout {
            return r;
        }
        yield_now();
    }
}

/// Error number this kernel returns for WouldBlock; the retry loops compare
/// against it directly rather than decoding errno.
const EAGAIN: isize = -11;

/// fds known to be sockets, so `read` knows it may wait on them. A console or a
/// file descriptor is never registered, which is what keeps this change from
/// altering how the shell or any file-backed read behaves.
static mut SOCK_FDS: [bool; 64] = [false; 64];
static mut SOCK_TIMEOUT_MS: [u32; 64] = [0; 64];
static mut SOCK_NONBLOCK: [bool; 64] = [false; 64];

fn sock_slot(fd: i32) -> Option<usize> {
    if fd < 0 || fd >= 64 {
        None
    } else {
        Some(fd as usize)
    }
}

fn is_blocking_fd(fd: i32) -> bool {
    match sock_slot(fd) {
        Some(i) => unsafe { SOCK_FDS[i] },
        None => false,
    }
}

fn sock_timeout_ms(fd: i32) -> usize {
    match sock_slot(fd) {
        Some(i) => unsafe { SOCK_TIMEOUT_MS[i] as usize },
        None => 0,
    }
}

fn sock_nonblocking(fd: i32) -> bool {
    match sock_slot(fd) {
        Some(i) => unsafe { SOCK_NONBLOCK[i] },
        None => false,
    }
}

fn mark_socket(fd: i32) {
    if let Some(i) = sock_slot(fd) {
        unsafe { SOCK_FDS[i] = true };
    }
}

pub fn write(fd: i32, buf: &[u8]) -> isize {
    unsafe { syscall(1, fd as usize, buf.as_ptr() as usize, buf.len(), 0, 0, 0) }
}

pub const O_RDONLY: u32 = 0x0001;
pub const O_WRONLY: u32 = 0x0002;
pub const O_RDWR: u32 = 0x0003;
pub const O_CREATE: u32 = 0x0100;
pub const O_APPEND: u32 = 0x0200;
pub const O_TRUNC: u32 = 0x0400;
pub const O_EXCL: u32 = 0x0800;

pub const LOCK_SH: u32 = 1;
pub const LOCK_EX: u32 = 2;
pub const LOCK_NB: u32 = 4;
pub const LOCK_UN: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct StatBuf {
    pub ino: u64,
    pub size: u64,
    pub mode: u16,
    pub kind: u8,
    pub nlink: u8,
    pub uid: u16,
    pub gid: u16,
    pub mtime: u64,
}

impl StatBuf {
    pub const fn zeroed() -> Self {
        Self {
            ino: 0,
            size: 0,
            mode: 0,
            kind: 0,
            nlink: 0,
            uid: 0,
            gid: 0,
            mtime: 0,
        }
    }
}

pub fn open(path: &str, flags: u32) -> isize {
    unsafe { syscall(2, path.as_ptr() as usize, path.len(), flags as usize, 0, 0, 0) }
}

pub fn close(fd: i32) -> isize {
    unsafe { syscall(3, fd as usize, 0, 0, 0, 0, 0) }
}

#[no_mangle]
pub fn exit(code: i32) -> ! {
    unsafe {
        syscall(5, code as usize, 0, 0, 0, 0, 0);
    }
    loop {}
}

/// Starts `path` and returns its pid.
///
/// `argv` is a NULL-terminated array of NUL-terminated strings, exactly as execve
/// takes one, or null for no arguments -- in which case the child gets `[path]`, so
/// argv[0] always exists. By convention argv[0] is the name as the user typed it, not
/// the resolved path.
///
/// The kernel copies argv into the child's memory before returning, so it does not
/// have to outlive this call. Passing a pointer this process does not own returns
/// EFAULT rather than corrupting anything, which is why this is not `unsafe`.
pub fn spawn(path: &str, argv: *const *const u8) -> isize {
    unsafe { syscall(6, path.as_ptr() as usize, path.len(), argv as usize, 0, 0, 0) }
}

/// ioctl(fd, cmd, arg) -> resultado | -errno. `arg` es un `usize` opaco: para órdenes con
/// datos variables, un puntero a un struct que el kernel valida campo a campo (D-1). Es la
/// puerta de userland a los drivers en SP2 (`/dev/wlan0`, i2c, spi, …) — syscall 4, ya
/// existente, así que no toca la tabla congelada.
pub fn ioctl(fd: i32, cmd: u32, arg: usize) -> isize {
    unsafe { syscall(4, fd as usize, cmd as usize, arg, 0, 0, 0) }
}
/// `TC_RAW` for the session console: 1 stops the terminal turning every LF into
/// CRLF, 0 restores it.
///
/// Needed by anything that writes bytes rather than text. A program that emits
/// binary without this arrives at the far end with an extra 0x0d in front of
/// every 0x0a.
pub const TC_RAW: u32 = 0x7001;

pub fn set_raw(fd: i32, on: bool) -> isize {
    ioctl(fd, TC_RAW, if on { 1 } else { 0 })
}

/// `TC_WINSIZE`: terminal geometry, packed `rows << 16 | cols`.
///
/// The kernel's `TIOCGWINSZ`. A packed return rather than a struct pointer, so
/// there is no user memory for the kernel to write into and nothing to validate.
pub const TC_WINSIZE: u32 = 0x7002;

/// Terminal geometry of `fd`, with the three states kept apart.
///
/// * `Winsize::Known(cols, rows)` -- the kernel knows the display.
/// * `Winsize::Unknown` -- the kernel answered, and its answer is that it does not
///   know.
/// * `Winsize::Unsupported` -- the console refused the question, which means this
///   kernel does not implement `TC_WINSIZE` at all.
///
/// The distinction is worth a third state rather than a bare `Option`. Collapsing
/// "no geometry" into "failure" makes a caller unable to tell a console that
/// honestly has no size from a kernel that has never heard of the request, and it
/// leaves the ioctl's presence unverifiable from userland -- which is exactly the
/// kind of thing that turns "the feature shipped" into "the feature cannot be
/// observed".
/// `TC_SETWINSIZE`: sets terminal geometry, argument packed `rows << 16 | cols`.
pub const TC_SETWINSIZE: u32 = 0x7003;

/// `TC_ISATTY`: returns 1 for a terminal, `ENOTTY` for anything else.
///
/// The kernel's `isatty`, spelled as a request rather than as "did the termios get
/// succeed". A program that only wants to know whether to colour its output does not
/// need a whole termios struct to find out.
pub const TC_ISATTY: u32 = 0x7004;

/// `TC_PTSNAME`: returns the slave number of the pty this fd is an end of.
pub const TC_PTSNAME: u32 = 0x7005;

/// True when `fd` is a terminal.
///
/// A pipe and a file both refuse `TC_ISATTY`, so a false answer here means "not a
/// terminal" rather than "the question failed" -- the two cases a caller cares about
/// are the same case, which is why this returns a bool and not an error.
pub fn isatty(fd: i32) -> bool {
    ioctl(fd, TC_ISATTY, 0) > 0
}

/// Opens `/dev/ptmx`, returning the master fd, or a negative errno.
///
/// Every successful call creates a fresh pair; the slave is `/dev/pts/N` where `N`
/// is what [`ptsname`] reports for this fd.
pub fn open_ptmx() -> i32 {
    open("/dev/ptmx", O_RDWR) as i32
}

/// The slave number of the pair behind master `fd`, or `None` if `fd` is not a pty
/// master.
pub fn ptsname(fd: i32) -> Option<u32> {
    let r = ioctl(fd, TC_PTSNAME, 0);
    if r < 0 {
        None
    } else {
        Some(r as u32)
    }
}

/// Sets the geometry the program on the other side of a pty will report.
pub fn set_winsize(fd: i32, cols: u16, rows: u16) -> isize {
    ioctl(fd, TC_SETWINSIZE, ((rows as usize) << 16) | cols as usize)
}

/// `TC_SETPGRP`: names the process group that owns a terminal.
///
/// The kernel's `tcsetpgrp`, taking the group as the argument. A `^C` typed at the
/// terminal is delivered to this group and to nothing else, which is what makes a
/// job interruptible without interrupting its shell.
pub const TC_SETPGRP: u32 = 0x7006;

/// `TC_GETPGRP`: returns the owning process group, or 0 for none.
pub const TC_GETPGRP: u32 = 0x7007;

/// Names `pgid` as the owner of the terminal behind `fd`.
pub fn set_foreground_pgrp(fd: i32, pgid: u32) -> isize {
    ioctl(fd, TC_SETPGRP, pgid as usize)
}

/// The process group that owns the terminal behind `fd`, or 0 for none.
pub fn foreground_pgrp(fd: i32) -> u32 {
    let r = ioctl(fd, TC_GETPGRP, 0);
    if r < 0 {
        0
    } else {
        r as u32
    }
}

/// `SIGINT`, what `^C` at a terminal delivers.
pub const SIGINT: i32 = 2;
/// `SIGQUIT`, what `^\` at a terminal delivers.
pub const SIGQUIT: i32 = 3;
/// `SIGWINCH`, delivered when a terminal's size changes.
pub const SIGWINCH: i32 = 28;

/// `SIGTSTP`, what `^Z` at a terminal delivers: suspend the job.
pub const SIGTSTP: i32 = 20;
/// `SIGCONT`, which resumes a suspended job.
pub const SIGCONT: i32 = 18;
/// `SIGSTOP`, which suspends a job and cannot be caught.
pub const SIGSTOP: i32 = 19;

/// `wait` flag: report a stopped child without reaping it.
pub const WUNTRACED: u32 = 2;
/// True when a `wait` status means the child was suspended rather than finished.
///
/// The kernel encodes a stop as `signal << 8 | 0x7f`, which is the POSIX shape, so
/// this is the same test a C program would make. Exit statuses here are the plain
/// code, so the low byte distinguishes them without ambiguity.
pub fn wifstopped(status: i32) -> bool {
    (status & 0xff) == 0x7f
}

/// The signal that suspended a child, from a `wait` status that `wifstopped` accepts.
pub fn wstopsig(status: i32) -> i32 {
    (status >> 8) & 0xff
}

/// The three answers `TC_WINSIZE` can give.
///
/// An enum rather than `Result`, both because the three cases are equally
/// ordinary -- not knowing the geometry is not an error -- and because `Result`
/// is shadowed in this crate's prelude by `core::fmt::Result`, which makes the
/// obvious spelling of a fallible return a compile error.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Winsize {
    /// The kernel knows the display: `(columns, rows)`.
    Known(u16, u16),
    /// The kernel answered that it does not know this console's geometry.
    Unknown,
    /// This kernel does not implement `TC_WINSIZE`.
    Unsupported,
}

pub fn winsize(fd: i32) -> Winsize {
    let raw = ioctl(fd, TC_WINSIZE, 0);
    if raw < 0 {
        return Winsize::Unsupported;
    }
    let cols = (raw as usize & 0xFFFF) as u16;
    let rows = ((raw as usize >> 16) & 0xFFFF) as u16;
    if cols == 0 || rows == 0 {
        return Winsize::Unknown;
    }
    Winsize::Known(cols, rows)
}


/// Cambia el directorio de trabajo del proceso llamante. 0 en éxito, -errno si el
/// destino no existe o no es un directorio.
pub fn chdir(path: &str) -> isize {
    unsafe { syscall(28, path.as_ptr() as usize, path.len(), 0, 0, 0, 0) }
}

/// Escribe la ruta absoluta del cwd en `buf` (sin NUL, sin newline) y devuelve su
/// longitud, o -errno. Misma convención de buffer que `readdir`.
pub fn getcwd(buf: &mut [u8]) -> isize {
    unsafe { syscall(29, buf.as_mut_ptr() as usize, buf.len(), 0, 0, 0, 0) }
}

/// Longitud de buffer que alcanza para cualquier cwd real de este sistema (rutas
/// cortas y absolutas). NOTA: el kernel no impone hoy una cota `PATH_MAX` en `chdir`,
/// así que esto es un tamaño práctico, no un invariante garantizado por construcción.
pub const PATH_MAX: usize = 128;

/// Conveniencia: `getcwd` como `&str`. Evita que cada consumidor (`sh`, `cwdtest`)
/// repita la danza longitud-negativa → slice → `from_utf8`.
///
/// Usa `core::result::Result` cualificado a propósito: este crate define
/// `type Result = result::Result<(), Error>` (0 argumentos), que ensombrecería el
/// `Result` genérico de aquí.
pub fn getcwd_str(buf: &mut [u8]) -> core::result::Result<&str, isize> {
    let n = getcwd(buf);
    if n < 0 {
        return Err(n);
    }
    core::str::from_utf8(&buf[..n as usize]).map_err(|_| -1)
}

pub const WNOHANG: u32 = 1;

pub fn wait(status: &mut i32) -> isize {
    waitpid(-1, status, 0)
}

pub fn waitpid(pid: i32, status: &mut i32, options: u32) -> isize {
    let target = if pid <= 0 { 0usize } else { pid as usize };
    unsafe { syscall(7, status as *mut i32 as usize, options as usize, target, 0, 0, 0) }
}

/// `seek` whence values, matching POSIX and the kernel's `sys_seek` encoding.
pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;
pub const SEEK_END: i32 = 2;

pub fn seek(fd: i32, offset: isize, whence: i32) -> isize {
    unsafe { syscall(8, fd as usize, offset as usize, whence as usize, 0, 0, 0) }
}

pub fn mkdir(path: &str) -> isize {
    unsafe { syscall(9, path.as_ptr() as usize, path.len(), 0, 0, 0, 0) }
}

pub fn mkfifo(path: &str) -> isize {
    unsafe { syscall(9, path.as_ptr() as usize, path.len(), 0x1000, 0, 0, 0) }
}

pub fn unlink(path: &str) -> isize {
    unsafe { syscall(10, path.as_ptr() as usize, path.len(), 0, 0, 0, 0) }
}

pub fn readdir(path: &str, buf: &mut [u8]) -> isize {
    unsafe { syscall(11, path.as_ptr() as usize, path.len(), buf.as_mut_ptr() as usize, buf.len(), 0, 0) }
}

pub fn uptime_ms() -> usize {
    unsafe { syscall(12, 0, 0, 0, 0, 0, 0) as usize }
}


pub fn pipe(fds: &mut [i32; 2]) -> isize {
    unsafe { syscall(26, fds.as_mut_ptr() as usize, 0, 0, 0, 0, 0) }
}

pub fn dup2(oldfd: i32, newfd: i32) -> isize {
    unsafe { syscall(27, oldfd as usize, newfd as usize, 0, 0, 0, 0) }
}

pub fn getpgid(pid: u32) -> isize {
    unsafe { syscall(30, pid as usize, 0, 0, 0, 0, 0) }
}

pub fn setpgid(pid: u32, pgid: u32) -> isize {
    unsafe { syscall(31, pid as usize, pgid as usize, 0, 0, 0, 0) }
}

pub fn sbrk(size: usize) -> isize {
    unsafe { syscall(13, size, 0, 0, 0, 0, 0) }
}

pub fn yield_now() {
    unsafe { syscall(14, 0, 0, 0, 0, 0, 0); }
}

pub fn sleep_ms(ms: usize) {
    let start = uptime_ms();
    while uptime_ms().wrapping_sub(start) < ms {
        yield_now();
    }
}

#[repr(C)]
pub struct timeval {
    pub tv_sec: i32,
    pub tv_usec: i32,
}

pub fn gettimeofday(tv: &mut timeval) -> isize {
    unsafe { syscall(23, tv as *mut timeval as usize, 0, 0, 0, 0, 0) }
}

pub fn settimeofday(tv: &timeval) -> isize {
    unsafe { syscall(24, tv as *const timeval as usize, 0, 0, 0, 0, 0) }
}

#[repr(C)]
pub struct sockaddr_in {
    pub sin_family: u16,
    pub sin_port: u16,
    pub sin_addr: u32,
    pub sin_zero: [u8; 8],
}

pub fn socket(domain: i32, ty: i32, protocol: i32) -> isize {
    let fd = unsafe { syscall(18, domain as usize, ty as usize, protocol as usize, 0, 0, 0) };
    if fd >= 0 {
        mark_socket(fd as i32);
    }
    fd
}

pub fn bind(fd: i32, addr: &sockaddr_in) -> isize {
    unsafe { syscall(19, fd as usize, addr as *const sockaddr_in as usize, core::mem::size_of::<sockaddr_in>(), 0, 0, 0) }
}

pub fn listen(fd: i32, backlog: i32) -> isize {
    unsafe { syscall(20, fd as usize, backlog as usize, 0, 0, 0, 0) }
}

pub fn accept(fd: i32, addr: &mut sockaddr_in) -> isize {
    let mut len = core::mem::size_of::<sockaddr_in>();
    unsafe { syscall(21, fd as usize, addr as *mut sockaddr_in as usize, &mut len as *mut usize as usize, 0, 0, 0) }
}

pub fn connect(fd: i32, addr: &sockaddr_in) -> isize {
    mark_socket(fd);
    // The kernel cannot perform the handshake itself: it queues the request for
    // the net task and reports progress. So a blocking connect waits here, one
    // syscall per attempt, and gives up once the socket's timeout passes. With
    // no timeout configured it uses a bounded default rather than hanging.
    let configured = sock_timeout_ms(fd);
    let limit: usize = if configured > 0 { configured } else { 10_000 };
    let start = uptime_ms();
    loop {
        let r = unsafe { syscall(22, fd as usize, addr as *const sockaddr_in as usize, core::mem::size_of::<sockaddr_in>(), 0, 0, 0) };
        if r != EAGAIN {
            return r;
        }
        if uptime_ms().wrapping_sub(start) >= limit {
            return r;
        }
        yield_now();
    }
}

pub const SO_RCVTIMEO: u32 = 0x1006;
pub const FIONBIO: u32 = 0x5421;

pub fn setsockopt_timeout(fd: i32, timeout_ms: u32) -> isize {
    mark_socket(fd);
    if let Some(i) = sock_slot(fd) {
        unsafe { SOCK_TIMEOUT_MS[i] = timeout_ms };
    }
    ioctl(fd, SO_RCVTIMEO, timeout_ms as usize)
}

pub fn set_nonblocking(fd: i32, nonblocking: bool) -> isize {
    mark_socket(fd);
    if let Some(i) = sock_slot(fd) {
        unsafe { SOCK_NONBLOCK[i] = nonblocking };
    }
    ioctl(fd, FIONBIO, if nonblocking { 1 } else { 0 })
}

pub fn send(fd: i32, buf: &[u8]) -> isize {
    write(fd, buf)
}

pub fn recv(fd: i32, buf: &mut [u8]) -> isize {
    read(fd, buf)
}

pub fn ota_state(op: usize, state: usize) -> isize {
    unsafe { syscall(25, op, state, 0, 0, 0, 0) }
}

pub fn signal(sig: i32, handler: usize, restorer: usize) -> isize {
    #[repr(C)]
    struct Sigaction {
        sa_handler: usize,
        sa_flags: u32,
        sa_restorer: usize,
    }
    let act = Sigaction {
        sa_handler: handler,
        sa_flags: 0,
        sa_restorer: restorer,
    };
    unsafe { syscall(15, sig as usize, &act as *const Sigaction as usize, 0, 0, 0, 0) }
}

pub fn kill(pid: u32, sig: i32) -> isize {
    unsafe { syscall(16, pid as usize, sig as usize, 0, 0, 0, 0) }
}

pub fn kill_pgid(pgid: u32, sig: i32) -> isize {
    let neg = -(pgid as isize);
    unsafe { syscall(16, neg as usize, sig as usize, 0, 0, 0, 0) }
}

pub fn getpid() -> u32 {
    unsafe { syscall(32, 0, 0, 0, 0, 0, 0) as u32 }
}

pub fn getppid() -> u32 {
    unsafe { syscall(33, 0, 0, 0, 0, 0, 0) as u32 }
}

pub fn stat(path: &str, out: &mut StatBuf) -> isize {
    unsafe {
        syscall(
            34,
            path.as_ptr() as usize,
            path.len(),
            out as *mut StatBuf as usize,
            0,
            0,
            0,
        )
    }
}

pub fn lstat(path: &str, out: &mut StatBuf) -> isize {
    unsafe {
        syscall(
            35,
            path.as_ptr() as usize,
            path.len(),
            out as *mut StatBuf as usize,
            0,
            0,
            0,
        )
    }
}

pub fn symlink(target: &str, link_path: &str) -> isize {
    unsafe {
        syscall(
            36,
            target.as_ptr() as usize,
            target.len(),
            link_path.as_ptr() as usize,
            link_path.len(),
            0,
            0,
        )
    }
}

pub fn readlink(path: &str, buf: &mut [u8]) -> isize {
    unsafe {
        syscall(
            37,
            path.as_ptr() as usize,
            path.len(),
            buf.as_mut_ptr() as usize,
            buf.len(),
            0,
            0,
        )
    }
}

pub fn rename(old_path: &str, new_path: &str) -> isize {
    unsafe {
        syscall(
            38,
            old_path.as_ptr() as usize,
            old_path.len(),
            new_path.as_ptr() as usize,
            new_path.len(),
            0,
            0,
        )
    }
}

pub fn chmod(path: &str, mode: u32) -> isize {
    unsafe { syscall(39, path.as_ptr() as usize, path.len(), mode as usize, 0, 0, 0) }
}

pub fn chown(path: &str, uid: u32, gid: u32) -> isize {
    unsafe {
        syscall(
            40,
            path.as_ptr() as usize,
            path.len(),
            uid as usize,
            gid as usize,
            0,
            0,
        )
    }
}

pub fn chroot(path: &str) -> isize {
    unsafe { syscall(41, path.as_ptr() as usize, path.len(), 0, 0, 0, 0) }
}

pub fn flock(fd: i32, operation: u32) -> isize {
    unsafe { syscall(42, fd as usize, operation as usize, 0, 0, 0, 0) }
}

#[repr(C)]
struct MountReq {
    src_ptr: usize,
    src_len: usize,
    target_ptr: usize,
    target_len: usize,
    fstype_ptr: usize,
    fstype_len: usize,
}

pub fn mount(src: &str, target: &str, fstype: &str) -> isize {
    let req = MountReq {
        src_ptr: src.as_ptr() as usize,
        src_len: src.len(),
        target_ptr: target.as_ptr() as usize,
        target_len: target.len(),
        fstype_ptr: fstype.as_ptr() as usize,
        fstype_len: fstype.len(),
    };
    unsafe { syscall(43, &req as *const MountReq as usize, 0, 0, 0, 0, 0) }
}

pub fn umount(target: &str) -> isize {
    unsafe { syscall(44, target.as_ptr() as usize, target.len(), 0, 0, 0, 0) }
}

pub fn tcsetpgrp(pgid: u32) -> isize {
    unsafe { syscall(45, pgid as usize, 0, 0, 0, 0, 0) }
}

pub fn getuid() -> u16 {
    let raw = unsafe { syscall(46, 0, 0, 0, 0, 0, 0) as usize };
    (raw & 0xFFFF) as u16
}

pub fn getgid() -> u16 {
    let raw = unsafe { syscall(46, 0, 0, 0, 0, 0, 0) as usize };
    ((raw >> 16) & 0xFFFF) as u16
}

pub fn setuid(uid: u16, gid: u16) -> isize {
    unsafe { syscall(47, uid as usize, gid as usize, 0, 0, 0, 0) }
}

pub fn getuid_gid() -> (u32, u32) {
    let raw = unsafe { syscall(46, 0, 0, 0, 0, 0, 0) as usize };
    ((raw & 0xFFFF) as u32, ((raw >> 16) & 0xFFFF) as u32)
}

pub fn setuid_gid(uid: u32, gid: u32) -> isize {
    setuid(uid as u16, gid as u16)
}

pub fn getpriority(pid: u32) -> core::result::Result<i32, isize> {
    let r = unsafe { syscall(48, 0, pid as usize, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(20 - (r as i32))
    }
}

pub fn setpriority(pid: u32, nice: i32) -> isize {
    unsafe { syscall(48, 1, pid as usize, (nice as isize) as usize, 0, 0, 0) }
}

pub fn umask(mask: u16) -> u16 {
    (unsafe { syscall(49, mask as usize, 0, 0, 0, 0, 0) } & 0o0777) as u16
}

#[repr(C)]
struct PasswdReq {
    user_ptr: usize,
    user_len: usize,
    pass_ptr: usize,
    pass_len: usize,
}

pub fn set_user_password(user: &str, pass: &[u8]) -> isize {
    let fd = open("/dev/passwd", O_RDONLY);
    if fd < 0 {
        return fd;
    }
    let req = PasswdReq {
        user_ptr: user.as_ptr() as usize,
        user_len: user.len(),
        pass_ptr: pass.as_ptr() as usize,
        pass_len: pass.len(),
    };
    let r = ioctl(fd as i32, 0, &req as *const PasswdReq as usize);
    close(fd as i32);
    r
}

pub fn verify_user_password(user: &str, pass: &[u8]) -> bool {
    let fd = open("/dev/passwd", O_RDONLY);
    if fd < 0 {
        return false;
    }
    let req = PasswdReq {
        user_ptr: user.as_ptr() as usize,
        user_len: user.len(),
        pass_ptr: pass.as_ptr() as usize,
        pass_len: pass.len(),
    };
    let r = ioctl(fd as i32, 1, &req as *const PasswdReq as usize);
    close(fd as i32);
    r > 0
}

#[no_mangle]
pub extern "C" fn sigreturn_trampoline() {
    unsafe {
        syscall(17, 0, 0, 0, 0, 0, 0);
    }
}





struct SimpleBumpAllocator {
    heap: UnsafeCell<[u8; 32768]>,
    next: UnsafeCell<usize>,
}

unsafe impl Sync for SimpleBumpAllocator {}

impl SimpleBumpAllocator {
    const fn new() -> Self {
        Self {
            heap: UnsafeCell::new([0; 32768]),
            next: UnsafeCell::new(0),
        }
    }
}

unsafe impl GlobalAlloc for SimpleBumpAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align();
        let size = layout.size();
        let next = &mut *self.next.get();
        
        let aligned = (*next + align - 1) & !(align - 1);
        if aligned + size > 32768 {
            return core::ptr::null_mut();
        }
        
        *next = aligned + size;
        (self.heap.get() as *mut u8).add(aligned)
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static ALLOCATOR: SimpleBumpAllocator = SimpleBumpAllocator::new();





struct ConsoleWriter;

impl Write for ConsoleWriter {
    fn write_str(&mut self, s: &str) -> Result {
        let _ = write(1, s.as_bytes());
        Ok(())
    }
}

pub fn _print(args: core::fmt::Arguments) {
    let mut w = ConsoleWriter;
    let _ = w.write_fmt(args);
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::_print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! println {
    () => {
        $crate::print!("\n")
    };
    ($($arg:tt)*) => {{
        $crate::_print(format_args!($($arg)*));
        $crate::print!("\n");
    }};
}





#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    exit(-1);
}
