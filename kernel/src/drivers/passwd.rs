#![allow(dead_code)]

// /dev/passwd: sets the SSH login credential with the password salted+hashed before it
// ever touches flash (SP2 known-issue #3, see README §9). Hashing happens here, in the
// kernel, and nowhere else: userland has no crypto/RNG surface, so `passwd(1)` hands the
// raw password across the ioctl boundary (unavoidable -- it has to cross *somewhere*) and
// this driver is the only thing that reads it. It never writes the plaintext to
// `/etc/passwd`; only the salt+hash line does. See `ssh::auth::check_password` for the
// read side.

use crate::prelude::*;
use crate::vfs::file::OpenFlags;
use esp_hal::rng::Rng;
use rand_core::RngCore;
use sha2::{Digest, Sha256};

use super::ssh::crypto_rng::HwRng;

pub const SET_PASSWORD_CMD: u32 = 0;
pub const VERIFY_PASSWORD_CMD: u32 = 1;

const USER_MAX: usize = 64;
const PASS_MAX: usize = 128;
const SALT_LEN: usize = 16;

const O_WRONLY_CREATE_TRUNC: u32 = 0x0002 | 0x0100 | 0x0400;

/// Mirrors `passwd(1)`'s userland struct: `{user_ptr, user_len, pass_ptr, pass_len}`.
#[repr(C)]
struct PasswdReq {
    user_ptr: usize,
    user_len: usize,
    pass_ptr: usize,
    pass_len: usize,
}

const HEX: &[u8; 16] = b"0123456789abcdef";

fn hex_push(byte: u8, out: &mut String) {
    out.push(HEX[(byte >> 4) as usize] as char);
    out.push(HEX[(byte & 0xf) as usize] as char);
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let kh = Sha256::digest(key);
        k[..32].copy_from_slice(&kh);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    let out = outer.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut salt_and_int = Vec::with_capacity(salt.len() + 4);
    salt_and_int.extend_from_slice(salt);
    salt_and_int.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &salt_and_int);
    let mut out = u;

    for _ in 1..iterations {
        u = hmac_sha256(password, &u);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

pub const PBKDF2_ROUNDS: u32 = 1000;

fn hash_field(password: &[u8]) -> KResult<String> {
    if password.is_empty() || password.contains(&b':') || password.contains(&b'\n') {
        return Err(KError::InvalidArgument);
    }

    let mut salt = [0u8; SALT_LEN];
    let rng_periph = unsafe { esp_hal::peripherals::RNG::steal() };
    HwRng::new(Rng::new(rng_periph)).fill_bytes(&mut salt);

    let hash = pbkdf2_hmac_sha256(password, &salt, PBKDF2_ROUNDS);

    let mut field = String::from("$pbkdf2-sha256$i=1000$");
    for b in salt {
        hex_push(b, &mut field);
    }
    field.push('$');
    for b in hash {
        hex_push(b, &mut field);
    }
    Ok(field)
}

/// Upserts `user`'s password hash in `/etc/passwd` while preserving all other accounts
/// and existing POSIX 7-field metadata (`uid:gid:gecos:home:shell`).
fn update_passwd_content(existing: &str, user: &str, hashed_field: &str) -> KResult<String> {
    if user.is_empty() || user.contains(':') || user.contains('\n') {
        return Err(KError::InvalidArgument);
    }
    let mut out = String::new();
    let mut updated = false;
    let mut max_uid: u32 = 999;

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            out.push_str(trimmed);
            out.push('\n');
            continue;
        }
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() >= 3 {
            if let Ok(u) = parts[2].parse::<u32>() {
                if u >= 1000 && u < 65000 && u > max_uid {
                    max_uid = u;
                }
            }
        }
        if !parts.is_empty() && parts[0].trim() == user {
            out.push_str(user);
            out.push(':');
            out.push_str(hashed_field);
            if parts.len() >= 7 {
                for p in &parts[2..7] {
                    out.push(':');
                    out.push_str(p);
                }
            } else if user == "root" {
                out.push_str(":0:0:root:/root:/bin/sh");
            } else {
                let uid = max_uid + 1;
                max_uid = uid;
                out.push_str(&alloc::format!(":{}:{}:{}:/home/{}:/bin/sh", uid, uid, user, user));
            }
            out.push('\n');
            updated = true;
        } else {
            out.push_str(trimmed);
            out.push('\n');
        }
    }

    if !updated {
        out.push_str(user);
        out.push(':');
        out.push_str(hashed_field);
        if user == "root" {
            out.push_str(":0:0:root:/root:/bin/sh\n");
        } else {
            let uid = max_uid + 1;
            out.push_str(&alloc::format!(":{}:{}:{}:/home/{}:/bin/sh\n", uid, uid, user, user));
        }
    }

    Ok(out)
}

struct PasswdDevice;

/// One account's POSIX identity, as `/etc/passwd` records it.
///
/// Only the four fields a session needs are kept. The password hash is not read
/// here: this is the lookup for *who is this account*, and authentication is
/// `ssh::auth`'s job.
pub struct Account {
    pub uid: u16,
    pub gid: u16,
    pub home: String,
}

/// Returns the `/etc/passwd` entry for `user`, or None if there is not one.
///
/// This exists because a session has no parent to inherit an identity from. The
/// SSH session is registered by the net task, so `register_process` falls back
/// to its root defaults and the account's own uid, gid and home have to come
/// from the file itself.
///
/// A line that does not parse as seven colon-separated fields is skipped rather
/// than trusted, and a uid or gid that is not a number means the account does
/// not resolve. Returning None is a safe answer at the call site -- the session
/// keeps the identity it already has -- whereas inventing a uid 0 would silently
/// promote an account whose record is damaged.
pub fn lookup(user: &str) -> Option<Account> {
    let fd = crate::vfs::open("/etc/passwd", OpenFlags::RDONLY).ok()?;
    let mut buf = [0u8; 512];
    let mut doc = String::new();
    loop {
        match crate::vfs::read(fd, &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Ok(chunk) = core::str::from_utf8(&buf[..n]) {
                    doc.push_str(chunk);
                }
                if doc.len() > 8192 {
                    break;
                }
            }
        }
    }
    let _ = crate::vfs::close(fd);

    for line in doc.lines() {
        let mut field = line.split(':');
        let (Some(name), Some(_hash), Some(uid), Some(gid)) =
            (field.next(), field.next(), field.next(), field.next())
        else {
            continue;
        };
        if name != user {
            continue;
        }
        let (Ok(uid), Ok(gid)) = (uid.parse::<u16>(), gid.parse::<u16>()) else {
            continue;
        };
        let _gecos = field.next();
        let home = field.next().unwrap_or("/");
        let home = if home.starts_with('/') { home } else { "/" };
        return Some(Account {
            uid,
            gid,
            home: String::from(home),
        });
    }
    None
}

impl crate::vfs::devfs::Device for PasswdDevice {
    fn read(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            SET_PASSWORD_CMD | VERIFY_PASSWORD_CMD => {
                if cmd == SET_PASSWORD_CMD && crate::scheduler::process::caller_creds().0 != 0 {
                    return Err(KError::PermissionDenied);
                }
                crate::syscall::handler::validate_user(arg, core::mem::size_of::<PasswdReq>())?;
                let req = unsafe { &*(arg as *const PasswdReq) };
                if req.user_len == 0
                    || req.user_len > USER_MAX
                    || req.pass_len == 0
                    || req.pass_len > PASS_MAX
                {
                    return Err(KError::InvalidArgument);
                }
                crate::syscall::handler::validate_user(req.user_ptr, req.user_len)?;
                crate::syscall::handler::validate_user(req.pass_ptr, req.pass_len)?;

                let mut ubuf = [0u8; USER_MAX];
                let mut pbuf = [0u8; PASS_MAX];
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        req.user_ptr as *const u8,
                        ubuf.as_mut_ptr(),
                        req.user_len,
                    );
                    core::ptr::copy_nonoverlapping(
                        req.pass_ptr as *const u8,
                        pbuf.as_mut_ptr(),
                        req.pass_len,
                    );
                }
                let user = core::str::from_utf8(&ubuf[..req.user_len])
                    .map_err(|_| KError::InvalidArgument)?;
                let pass = &pbuf[..req.pass_len];

                if cmd == VERIFY_PASSWORD_CMD {
                    return match super::ssh::auth::check_password(user, pass) {
                        super::ssh::auth::AuthResult::Success => Ok(1),
                        _ => Err(KError::PermissionDenied),
                    };
                }

                let hashed = hash_field(pass)?;
                let mut existing = String::new();
                if let Ok(rfd) = crate::vfs::open("/etc/passwd", OpenFlags::RDONLY) {
                    let mut rbuf = [0u8; 512];
                    loop {
                        match crate::vfs::read(rfd, &mut rbuf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if let Ok(chunk) = core::str::from_utf8(&rbuf[..n]) {
                                    existing.push_str(chunk);
                                }
                                if existing.len() > 4096 {
                                    break;
                                }
                            }
                        }
                    }
                    let _ = crate::vfs::close(rfd);
                }

                let updated_doc = update_passwd_content(&existing, user, &hashed)?;

                let fd = crate::vfs::open("/etc/passwd", OpenFlags(O_WRONLY_CREATE_TRUNC))?;
                let res = crate::vfs::write(fd, updated_doc.as_bytes());
                let _ = crate::vfs::close(fd);
                res
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(PasswdDevice)
}
