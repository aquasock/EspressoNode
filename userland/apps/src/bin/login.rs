#![no_std]
#![no_main]

use libc::{
    arg, chdir, close, getuid, open, print, println, read, setuid_gid, spawn, uptime_ms,
    verify_user_password, waitpid, write, yield_now, O_APPEND, O_CREATE, O_RDONLY, O_WRONLY,
};

fn read_input(echo: bool, out: &mut [u8]) -> usize {
    let mut len = 0usize;
    loop {
        let mut c = [0u8; 1];
        if read(0, &mut c) <= 0 {
            yield_now();
            continue;
        }
        match c[0] {
            b'\r' | b'\n' => {
                println!();
                return len;
            }
            0x08 | 0x7f => {
                if len > 0 {
                    len -= 1;
                    if echo {
                        let _ = write(1, b"\x08 \x08");
                    }
                }
            }
            0x03 | 0x04 => {
                println!();
                return 0;
            }
            b if b >= 0x20 && b < 0x7f && len < out.len() => {
                out[len] = b;
                len += 1;
                if echo {
                    let _ = write(1, &[b]);
                }
            }
            _ => {}
        }
    }
}

fn log_event(path: &str, user: &str, status: &str) {
    let fd = open(path, O_WRONLY | O_CREATE | O_APPEND);
    if fd >= 0 {
        let secs = uptime_ms() / 1000;
        let _ = write(fd as i32, user.as_bytes());
        let _ = write(fd as i32, b"\tttyS0\t+");
        let mut nbuf = [0u8; 16];
        let mut v = secs;
        let mut k = 0;
        if v == 0 {
            nbuf[0] = b'0';
            k = 1;
        } else {
            let mut tmp = [0u8; 16];
            while v > 0 {
                tmp[k] = b'0' + (v % 10) as u8;
                v /= 10;
                k += 1;
            }
            for i in 0..k {
                nbuf[i] = tmp[k - 1 - i];
            }
        }
        let _ = write(fd as i32, &nbuf[..k]);
        let _ = write(fd as i32, b"s\t");
        let _ = write(fd as i32, status.as_bytes());
        let _ = write(fd as i32, b"\n");
        close(fd as i32);
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc > 1 {
        let a1 = unsafe { arg(argv, 1) };
        if a1 == "-h" || a1 == "--help" {
            println!("Usage: login [USERNAME]");
            return 0;
        }
    }
    if getuid() != 0 {
        println!("login: must be invoked as root");
        return 1;
    }

    let mut hbuf = [0u8; 32];
    let host = {
        let fd = open("/etc/hostname", O_RDONLY);
        if fd >= 0 {
            let n = read(fd as i32, &mut hbuf);
            close(fd as i32);
            if n > 0 {
                core::str::from_utf8(&hbuf[..n as usize]).unwrap_or("esp32s3").trim()
            } else {
                "esp32s3"
            }
        } else {
            "esp32s3"
        }
    };

    let mut ubuf = [0u8; 32];
    let user = if argc > 1 && !unsafe { arg(argv, 1) }.starts_with('-') {
        unsafe { arg(argv, 1) }
    } else {
        print!("{} login: ", host);
        let ulen = read_input(true, &mut ubuf);
        if ulen == 0 {
            return 1;
        }
        core::str::from_utf8(&ubuf[..ulen]).unwrap_or("")
    };

    print!("Password: ");
    let mut pbuf = [0u8; 64];
    let plen = read_input(false, &mut pbuf);
    if plen == 0 || !verify_user_password(user, &pbuf[..plen]) {
        log_event("/var/log/faillog", user, "FAILED");
        println!("Login incorrect");
        return 1;
    }

    let mut uid = 0u32;
    let mut gid = 0u32;
    let mut home = [0u8; 64];
    home[..5].copy_from_slice(b"/root");
    let mut home_len = 5usize;
    let mut shell = [0u8; 64];
    shell[..7].copy_from_slice(b"/bin/sh");
    let mut shell_len = 7usize;

    let fd = open("/etc/passwd", O_RDONLY);
    if fd >= 0 {
        let mut doc = [0u8; 512];
        let n = read(fd as i32, &mut doc);
        close(fd as i32);
        if n > 0 {
            if let Ok(txt) = core::str::from_utf8(&doc[..n as usize]) {
                for line in txt.lines() {
                    let mut p = line.trim().split(':');
                    if p.next() == Some(user) {
                        let _ = p.next();
                        uid = p.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                        gid = p.next().and_then(|s| s.parse().ok()).unwrap_or(uid);
                        let _ = p.next();
                        if let Some(h) = p.next() {
                            let c = h.len().min(home.len());
                            home[..c].copy_from_slice(&h.as_bytes()[..c]);
                            home_len = c;
                        }
                        if let Some(sh) = p.next() {
                            let c = sh.len().min(shell.len());
                            shell[..c].copy_from_slice(&sh.as_bytes()[..c]);
                            shell_len = c;
                        }
                        break;
                    }
                }
            }
        }
    }

    log_event("/var/log/wtmp", user, "LOGIN");
    log_event("/run/utmp", user, "ACTIVE");

    if setuid_gid(uid, gid) < 0 {
        println!("login: cannot drop privileges");
        return 1;
    }
    if let Ok(hstr) = core::str::from_utf8(&home[..home_len]) {
        let _ = chdir(hstr);
    }
    let sh_str = core::str::from_utf8(&shell[..shell_len]).unwrap_or("/bin/sh");
    let mut uarg = [0u8; 32];
    let ul = user.len().min(31);
    uarg[..ul].copy_from_slice(&user.as_bytes()[..ul]);
    uarg[ul] = 0;

    // The home has to be handed to the shell explicitly. `login` already chdirs
    // into it, but `sh` builds its own environment from its own table and would
    // otherwise report the compiled-in default, which is how a logged-in vash
    // ended up with HOME set for root while sitting in its own directory.
    let mut harg = [0u8; 96];
    let hl = home_len.min(95);
    harg[..hl].copy_from_slice(&home[..hl]);
    harg[hl] = 0;

    let child_argv = [
        b"sh\0".as_ptr(),
        b"--user\0".as_ptr(),
        uarg.as_ptr(),
        b"--home\0".as_ptr(),
        harg.as_ptr(),
        core::ptr::null(),
    ];
    let pid = spawn(sh_str, child_argv.as_ptr());
    if pid >= 0 {
        let mut st = 0;
        let _ = waitpid(pid as i32, &mut st, 0);
        st
    } else {
        println!("login: cannot execute '{}'", sh_str);
        1
    }
}
