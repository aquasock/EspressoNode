//! An SFTP version 3 server for the SD card, served from the net task.
//!
//! Why it lives here and not in userland: the shell path spawns `/bin/sh` through
//! `SessionShell`, which takes a userland slot and expects a terminal. SFTP is a
//! request/response protocol with random-access reads, which a spawned shell
//! cannot express. So the channel gets a second mode and this module drives it
//! directly, sharing nothing with `SessionShell`.
//!
//! What works: open, read, write, close; creating a file and re-uploading over an
//! existing name (the client's CREAT, TRUNC and EXCL flags are honoured, and TRUNC
//! empties first in the order `FS-009` requires); REMOVE, MKDIR, RMDIR, and
//! RENAME within one directory; stat, lstat and readdir with real sizes; and the
//! `statvfs@openssh.com` extended request, so a client can show free space.
//!
//! What is refused, and why rather than by omission: APPEND needs the current
//! length and a seek the protocol does not express the same way; RENAME across
//! directories is not attempted, because FAT has no atomic rename and a move
//! would add a second interruption window to one that already has one; and
//! SETSTAT, FSETSTAT and SYMLINK are unsupported because FAT has no permissions
//! to set and no links to make.
//!
//! Every refusal is answered with a status rather than by closing the channel, so
//! a client shows a clear error instead of a dropped connection.
//!
//! Framing: every packet is `uint32 length` followed by `length` bytes of
//! payload, whose first byte is the type. A single SSH CHANNEL_DATA message may
//! carry several SFTP packets, or a fragment of one, so input is accumulated in
//! a buffer and only complete packets are consumed. Output is queued and drained
//! by the channel's normal pump, which honours the peer's window.
//!
//! This is protocol plumbing, not a security boundary: the account that opened
//! the channel is already authenticated, and the VFS enforces its own modes.

use crate::prelude::*;
use crate::vfs::{self, DirEntry, InodeKind, SeekFrom};
use crate::arch::xtensa::sync::Mutex;

// ---- packet types (SFTP v3, draft-ietf-secsh-filexfer-02) ------------------

const SSH_FXP_INIT: u8 = 1;
const SSH_FXP_VERSION: u8 = 2;
const SSH_FXP_OPEN: u8 = 3;
const SSH_FXP_CLOSE: u8 = 4;
const SSH_FXP_READ: u8 = 5;
const SSH_FXP_WRITE: u8 = 6;
const SSH_FXP_LSTAT: u8 = 7;
const SSH_FXP_FSTAT: u8 = 8;
const SSH_FXP_SETSTAT: u8 = 9;
const SSH_FXP_FSETSTAT: u8 = 10;
const SSH_FXP_OPENDIR: u8 = 11;
const SSH_FXP_READDIR: u8 = 12;
const SSH_FXP_REMOVE: u8 = 13;
const SSH_FXP_MKDIR: u8 = 14;
const SSH_FXP_RMDIR: u8 = 15;
const SSH_FXP_REALPATH: u8 = 16;
const SSH_FXP_STAT: u8 = 17;
const SSH_FXP_RENAME: u8 = 18;
const SSH_FXP_READLINK: u8 = 19;
const SSH_FXP_SYMLINK: u8 = 20;

const SSH_FXP_EXTENDED: u8 = 200;

const SSH_FXP_EXTENDED_REPLY: u8 = 201;

const SSH_FXP_STATUS: u8 = 101;
const SSH_FXP_HANDLE: u8 = 102;
const SSH_FXP_DATA: u8 = 103;
const SSH_FXP_NAME: u8 = 104;
const SSH_FXP_ATTRS: u8 = 105;

// ---- status codes ---------------------------------------------------------

const SSH_FX_OK: u32 = 0;
const SSH_FX_EOF: u32 = 1;
const SSH_FX_NO_SUCH_FILE: u32 = 2;
const SSH_FX_PERMISSION_DENIED: u32 = 3;
const SSH_FX_FAILURE: u32 = 4;
const SSH_FX_BAD_MESSAGE: u32 = 5;
const SSH_FX_OP_UNSUPPORTED: u32 = 8;

// ---- ATTRS flags ----------------------------------------------------------

const ATTR_SIZE: u32 = 0x0000_0001;
const ATTR_UIDGID: u32 = 0x0000_0002;
const ATTR_PERMISSIONS: u32 = 0x0000_0004;
const ATTR_ACMODTIME: u32 = 0x0000_0008;

// ---- OPEN pflags ----------------------------------------------------------

const FXF_WRITE: u32 = 0x0000_0002;
const FXF_APPEND: u32 = 0x0000_0004;
const FXF_CREAT: u32 = 0x0000_0008;
const FXF_TRUNC: u32 = 0x0000_0010;

const FXF_EXCL: u32 = 0x0000_0020;

/// Largest READ payload returned in one packet. The peer advertises a maximum
/// packet size and a channel packet carrying more than it would be dropped, so
/// a read is capped here rather than failing; this is this server's choice, not
/// an SFTP limit.
const MAX_READ: usize = 16 * 1024;
/// Entries returned per READDIR before the client asks again.
const MAX_READDIR_BATCH: usize = 16;
/// Incoming bytes buffered before a complete packet arrives.
const MAX_INPUT: usize = 64 * 1024;
/// Open handles or directories a single channel may hold.
const MAX_HANDLES: usize = 8;

enum Handle {
    /// `writable` is false for every existing file, which this server opens
    /// read-only; only a file created by this session can be written.
    File { fd: vfs::Fd, writable: bool },
    Dir {
        entries: Vec<DirEntry>,
        pos: usize,
        /// Directory the entries came from, so each name can be stat-ed for a
        /// real size instead of being reported as zero.
        path: String,
    },
}

pub struct Sftp {
    input: Vec<u8>,
    output: Mutex<Vec<u8>>,
    handles: Vec<Option<Handle>>,
    /// Set once the client's INIT has been answered, so a later INIT is rejected
    /// rather than silently re-handshaking mid-session.
    versioned: bool,
    /// Whether this session may create and write files. Always true today: the
    /// channel is already authenticated. It exists as a single place to disable
    /// writes if a later cycle needs a read-only mode.
    writes_allowed: bool,
}

/// POSIX `st_mode` for a VFS entry.
///
/// The VFS keeps the permission bits in `mode` and the file type in a separate
/// `kind` field, but SFTP clients read ATTR_PERMISSIONS as a whole `st_mode` and
/// decide directory versus file with `S_ISDIR`. Sending bare permissions made
/// every directory look like a regular file, which is why a client listed the
/// path itself instead of its contents.
fn posix_mode(meta: &vfs::StatMeta) -> u32 {
    const S_IFIFO: u32 = 0o010000;
    const S_IFCHR: u32 = 0o020000;
    const S_IFDIR: u32 = 0o040000;
    const S_IFREG: u32 = 0o100000;
    const S_IFLNK: u32 = 0o120000;

    let type_bits = if meta.kind == vfs::inode::kind_code(InodeKind::Dir) {
        S_IFDIR
    } else if meta.kind == vfs::inode::kind_code(InodeKind::Symlink) {
        S_IFLNK
    } else if meta.kind == vfs::inode::kind_code(InodeKind::Device) {
        S_IFCHR
    } else if meta.kind == vfs::inode::kind_code(InodeKind::Fifo) {
        S_IFIFO
    } else {
        S_IFREG
    };
    type_bits | (meta.mode as u32 & 0o7777)
}

/// Permission bits a directory or file of this kind reports before its own modes
/// are known, matching the VFS defaults.
fn kind_default_mode(kind: InodeKind) -> u16 {
    match kind {
        InodeKind::Dir => 0o755,
        InodeKind::Symlink => 0o777,
        InodeKind::Device => 0o666,
        InodeKind::Fifo => 0o660,
        InodeKind::File => 0o644,
    }
}

impl Sftp {
    pub fn new() -> Self {
        Self {
            input: Vec::new(),
            output: Mutex::new(Vec::new()),
            handles: Vec::new(),
            versioned: false,
            writes_allowed: true,
        }
    }

    /// Queues a response packet: the 4-byte length prefix then the payload.
    fn emit(&self, payload: &[u8]) {
        let mut out = self.output.lock();
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
    }

    pub fn has_output(&self) -> bool {
        !self.output.lock().is_empty()
    }

    pub fn pending_output(&self) -> usize {
        self.output.lock().len()
    }

    /// Removes up to `max` bytes of queued response data.
    pub fn take_output(&self, max: usize) -> Vec<u8> {
        let mut out = self.output.lock();
        if out.is_empty() {
            return Vec::new();
        }
        let n = core::cmp::min(max, out.len());
        let taken: Vec<u8> = out.drain(0..n).collect();
        taken
    }

    /// Accepts channel bytes and answers every complete request they contain.
    pub fn on_data(&mut self, data: &[u8]) {
        if self.input.len() + data.len() > MAX_INPUT {
            // A client that outruns the parser is wrong or hostile; drop the
            // backlog rather than grow the heap without bound.
            self.input.clear();
            return;
        }
        self.input.extend_from_slice(data);
        loop {
            if self.input.len() < 4 {
                return;
            }
            let len = u32::from_be_bytes([self.input[0], self.input[1], self.input[2], self.input[3]])
                as usize;
            // Reject an implausible length before waiting for it forever.
            if len == 0 || len > MAX_INPUT {
                self.input.clear();
                return;
            }
            if self.input.len() < 4 + len {
                return;
            }
            let packet: Vec<u8> = self.input[4..4 + len].to_vec();
            self.input.drain(0..4 + len);
            // A malformed request must be answered, not swallowed: a client that
            // gets nothing back waits until it times out, which looks exactly
            // like a stall. The id is unknown when the parse failed this early,
            // so 0 is used, which SFTP treats as an unmatched response.
            if self.handle_packet(&packet).is_err() {
                self.status(0, SSH_FX_BAD_MESSAGE, "malformed request");
            }
        }
    }

    fn status(&self, req_id: u32, code: u32, msg: &str) {
        let mut w = crate::drivers::ssh::proto::Writer::new();
        w.put_u8(SSH_FXP_STATUS)
            .put_u32(req_id)
            .put_u32(code)
            .put_string(msg.as_bytes())
            .put_string(b"");
        self.emit(w.as_slice());
    }

    fn status_for(&self, req_id: u32, e: KError) {
        let (code, msg) = match e {
            KError::NotFound => (SSH_FX_NO_SUCH_FILE, "no such file"),
            KError::PermissionDenied => (SSH_FX_PERMISSION_DENIED, "permission denied"),
            KError::NotSupported => (SSH_FX_OP_UNSUPPORTED, "operation unsupported"),
            KError::InvalidArgument => (SSH_FX_BAD_MESSAGE, "bad message"),
            _ => (SSH_FX_FAILURE, "failure"),
        };
        self.status(req_id, code, msg);
    }

    fn alloc_handle(&mut self, h: Handle) -> Vec<u8> {
        // Reuse a free slot so a long session does not exhaust the table.
        if let Some(idx) = self.handles.iter().position(|s| s.is_none()) {
            self.handles[idx] = Some(h);
            return alloc::format!("h{}", idx).into_bytes();
        }
        if self.handles.len() >= MAX_HANDLES {
            return Vec::new();
        }
        self.handles.push(Some(h));
        alloc::format!("h{}", self.handles.len() - 1).into_bytes()
    }

    fn handle_index(bytes: &[u8]) -> Option<usize> {
        let s = core::str::from_utf8(bytes).ok()?;
        let digits = s.strip_prefix('h')?;
        digits.parse::<usize>().ok()
    }

    fn write_attrs(w: &mut crate::drivers::ssh::proto::Writer, meta: &vfs::StatMeta) {
        w.put_u32(ATTR_SIZE | ATTR_UIDGID | ATTR_PERMISSIONS | ATTR_ACMODTIME)
            .put_u64(meta.size)
            .put_u32(meta.uid as u32)
            .put_u32(meta.gid as u32)
            .put_u32(posix_mode(meta))
            .put_u32(meta.mtime as u32)
            .put_u32(meta.mtime as u32);
    }

    /// A POSIX-style long name for the NAME response. Clients display it; the
    /// short name beside it is what they actually open.
    fn long_name(name: &str, meta: &vfs::StatMeta) -> String {
        let type_char = match meta.kind {
            k if k == vfs::inode::kind_code(InodeKind::Dir) => 'd',
            k if k == vfs::inode::kind_code(InodeKind::Symlink) => 'l',
            k if k == vfs::inode::kind_code(InodeKind::Device) => 'c',
            _ => '-',
        };
        let mode = meta.mode as u32;
        let mut perms = alloc::string::String::new();
        for shift in [6u32, 3, 0] {
            let bits = (mode >> shift) & 0o7;
            perms.push(if bits & 0o4 != 0 { 'r' } else { '-' });
            perms.push(if bits & 0o2 != 0 { 'w' } else { '-' });
            perms.push(if bits & 0o1 != 0 { 'x' } else { '-' });
        }
        alloc::format!(
            "{}{} {:>3} {:>5} {:>5} {:>8} Jan  1 00:00 {}",
            type_char,
            perms,
            meta.nlink,
            meta.uid,
            meta.gid,
            meta.size,
            name
        )
    }

    /// Makes a client-supplied path absolute. The net task has no working
    /// directory, so a relative path is taken relative to the filesystem root;
    /// the VFS then resolves it and enforces its own rules.
    fn absolute(path: &str) -> String {
        if path.starts_with('/') {
            String::from(path)
        } else if path.is_empty() {
            String::from("/")
        } else {
            alloc::format!("/{}", path)
        }
    }

    fn handle_packet(&mut self, packet: &[u8]) -> KResult<()> {
        use crate::drivers::ssh::proto::Reader;

        let mut r = Reader::new(packet);
        let ty = r.get_u8()?;

        if ty == SSH_FXP_INIT {
            let _client_version = r.get_u32()?;
            if self.versioned {
                return Ok(());
            }
            self.versioned = true;
            // Version 3 with no extensions: every extension is optional, and
            // advertising none keeps a client from asking for one this does not
            // implement.
            let mut w = crate::drivers::ssh::proto::Writer::new();
            w.put_u8(SSH_FXP_VERSION).put_u32(3);
            self.emit(w.as_slice());
            return Ok(());
        }

        if !self.versioned {
            // Anything before INIT cannot be answered meaningfully.
            return Ok(());
        }

        let req_id = r.get_u32()?;

        match ty {
            SSH_FXP_REALPATH => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                // Normalise a trailing slash and "." so a client that asks for
                // "." or "/" gets a stable answer.
                let norm = if p.len() > 1 { String::from(p.trim_end_matches('/')) } else { p };
                let norm = if norm.is_empty() { String::from("/") } else { norm };
                let meta = vfs::stat(&norm);
                let mut w = crate::drivers::ssh::proto::Writer::new();
                w.put_u8(SSH_FXP_NAME).put_u32(req_id).put_u32(1);
                w.put_string(norm.as_bytes()).put_string(norm.as_bytes());
                match meta {
                    Ok(m) => Self::write_attrs(&mut w, &m),
                    Err(_) => {
                        w.put_u32(0);
                    }
                }
                self.emit(w.as_slice());
            }

            SSH_FXP_STAT | SSH_FXP_LSTAT => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                let meta = if ty == SSH_FXP_STAT { vfs::stat(&p) } else { vfs::lstat(&p) };
                match meta {
                    Ok(m) => {
                        let mut w = crate::drivers::ssh::proto::Writer::new();
                        w.put_u8(SSH_FXP_ATTRS).put_u32(req_id);
                        Self::write_attrs(&mut w, &m);
                        self.emit(w.as_slice());
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_OPEN => {
                let path = r.get_string()?;
                let pflags = r.get_u32()?;
                let wants_write = pflags & FXF_WRITE != 0;
                let wants_append = pflags & FXF_APPEND != 0;
                let p = Self::absolute(&String::from_utf8_lossy(path));

                // Append still needs a read of the current length and a seek the
                // protocol does not express, so it is refused rather than
                // half-supported.
                if wants_append {
                    self.status(req_id, SSH_FX_OP_UNSUPPORTED, "append not supported");
                    return Ok(());
                }
                if wants_write {
                    if !self.writes_allowed {
                        self.status(req_id, SSH_FX_PERMISSION_DENIED, "write disabled");
                        return Ok(());
                    }
                    // The client's own flags are honoured instead of being
                    // narrowed to exclusive-create. Re-uploading a name is the
                    // commonest thing anyone does over SFTP, and it used to fail
                    // with "overwriting an existing file is not supported" because
                    // every write-open was forced to EXCL. Translating the flags
                    // is the whole fix: CREAT creates, TRUNC empties first, and
                    // EXCL is still passed through for a client that explicitly
                    // asked to fail on an existing name.
                    //
                    // OpenFlags is a bitfield wrapper without BitOr, so the bits
                    // are combined directly.
                    let mut bits = vfs::OpenFlags::WRONLY.0;
                    if pflags & FXF_CREAT != 0 {
                        bits |= vfs::OpenFlags::CREATE.0;
                    }
                    if pflags & FXF_TRUNC != 0 {
                        bits |= vfs::OpenFlags::TRUNC.0;
                    }
                    if pflags & FXF_EXCL != 0 {
                        bits |= vfs::OpenFlags::EXCL.0;
                    }
                    let flags = vfs::OpenFlags(bits);
                    match vfs::open(&p, flags) {
                        Ok(fd) => {
                            let h = self.alloc_handle(Handle::File { fd, writable: true });
                            if h.is_empty() {
                                let _ = vfs::close(fd);
                                self.status(req_id, SSH_FX_FAILURE, "too many open handles");
                                return Ok(());
                            }
                            let mut w = crate::drivers::ssh::proto::Writer::new();
                            w.put_u8(SSH_FXP_HANDLE).put_u32(req_id).put_string(&h);
                            self.emit(w.as_slice());
                        }
                        Err(KError::AlreadyExists) => {
                            // Only reachable when the client asked for EXCL.
                            self.status(req_id, SSH_FX_FAILURE, "file already exists");
                        }
                        Err(e) => self.status_for(req_id, e),
                    }
                    return Ok(());
                }
                match vfs::open(&p, vfs::OpenFlags::RDONLY) {
                    Ok(fd) => {
                        let h = self.alloc_handle(Handle::File {
                            fd,
                            writable: false,
                        });
                        if h.is_empty() {
                            let _ = vfs::close(fd);
                            self.status(req_id, SSH_FX_FAILURE, "too many open handles");
                            return Ok(());
                        }
                        let mut w = crate::drivers::ssh::proto::Writer::new();
                        w.put_u8(SSH_FXP_HANDLE).put_u32(req_id).put_string(&h);
                        self.emit(w.as_slice());
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_READ => {
                let h = r.get_string()?;
                let off_hi = r.get_u32()?;
                let off_lo = r.get_u32()?;
                let want = r.get_u32()? as usize;
                let offset = ((off_hi as u64) << 32) | off_lo as u64;
                let idx = match Self::handle_index(h) {
                    Some(i) => i,
                    None => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                };
                let fd = match self.handles.get(idx) {
                    Some(Some(Handle::File { fd, .. })) => *fd,
                    _ => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                };
                // SFTP READ carries an absolute offset, so position explicitly
                // rather than assuming sequential reads.
                if vfs::seek(fd, SeekFrom::Start(offset)).is_err() {
                    self.status(req_id, SSH_FX_FAILURE, "seek failed");
                    return Ok(());
                }
                let cap = core::cmp::min(want, MAX_READ);
                if cap == 0 {
                    self.status(req_id, SSH_FX_EOF, "eof");
                    return Ok(());
                }
                let mut buf = alloc::vec![0u8; cap];
                match vfs::read(fd, &mut buf) {
                    Ok(0) => self.status(req_id, SSH_FX_EOF, "eof"),
                    Ok(n) => {
                        let mut w = crate::drivers::ssh::proto::Writer::new();
                        w.put_u8(SSH_FXP_DATA).put_u32(req_id).put_string(&buf[..n]);
                        self.emit(w.as_slice());
                    }
                    Err(KError::WouldBlock) => self.status(req_id, SSH_FX_EOF, "eof"),
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_OPENDIR => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                match vfs::readdir(&p) {
                    Ok(entries) => {
                        let h = self.alloc_handle(Handle::Dir {
                            entries,
                            pos: 0,
                            path: p.clone(),
                        });
                        if h.is_empty() {
                            self.status(req_id, SSH_FX_FAILURE, "too many open handles");
                            return Ok(());
                        }
                        let mut w = crate::drivers::ssh::proto::Writer::new();
                        w.put_u8(SSH_FXP_HANDLE).put_u32(req_id).put_string(&h);
                        self.emit(w.as_slice());
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_READDIR => {
                let h = r.get_string()?;
                let idx = match Self::handle_index(h) {
                    Some(i) => i,
                    None => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                };
                // Collect the batch and the parent path out of the borrow first,
                // then build the response, so the handle table is not borrowed
                // across the emit.
                let mut batch: Vec<(String, vfs::StatMeta)> = Vec::new();
                match self.handles.get_mut(idx) {
                    Some(Some(Handle::Dir { entries, pos, path })) => {
                        let dir = path.clone();
                        let mut taken = 0;
                        while *pos < entries.len() && taken < MAX_READDIR_BATCH {
                            let e = &entries[*pos];
                            *pos += 1;
                            taken += 1;
                            // Sizes and modes must be real: a listing that reported
                            // size 0 for every file would be exactly the kind of
                            // plausible-but-false output this project has already
                            // had to remove once. Where the filesystem supplied the
                            // metadata while reading the directory, use it; that is
                            // the whole point of carrying it, because looking the
                            // name up again re-scans the directory from its first
                            // entry and made listing cost the square of its entry
                            // count. Only a filesystem that did not supply it pays
                            // for the lookup, and it gets exactly what it got before.
                            let meta = match e.meta {
                                Some(m) => m,
                                None => {
                                    let full = if dir.ends_with('/') {
                                        alloc::format!("{}{}", dir, e.name)
                                    } else {
                                        alloc::format!("{}/{}", dir, e.name)
                                    };
                                    match vfs::stat(&full) {
                                        Ok(m) => m,
                                        Err(_) => vfs::StatMeta {
                                            ino: e.ino,
                                            size: 0,
                                            mode: kind_default_mode(e.kind),
                                            kind: vfs::inode::kind_code(e.kind),
                                            nlink: 1,
                                            uid: 0,
                                            gid: 0,
                                            mtime: 0,
                                        },
                                    }
                                }
                            };
                            batch.push((e.name.clone(), meta));
                        }
                    }
                    _ => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                }
                if batch.is_empty() {
                    self.status(req_id, SSH_FX_EOF, "eof");
                    return Ok(());
                }
                let mut w = crate::drivers::ssh::proto::Writer::new();
                w.put_u8(SSH_FXP_NAME).put_u32(req_id).put_u32(batch.len() as u32);
                for (name, meta) in &batch {
                    let long = Self::long_name(name, meta);
                    w.put_string(name.as_bytes()).put_string(long.as_bytes());
                    Self::write_attrs(&mut w, meta);
                }
                self.emit(w.as_slice());
            }

            SSH_FXP_CLOSE => {
                let h = r.get_string()?;
                if let Some(idx) = Self::handle_index(h) {
                    if let Some(slot) = self.handles.get_mut(idx) {
                        if let Some(entry) = slot.take() {
                            if let Handle::File { fd, .. } = entry {
                                let _ = vfs::close(fd);
                            }
                            self.status(req_id, SSH_FX_OK, "ok");
                            return Ok(());
                        }
                    }
                }
                self.status(req_id, SSH_FX_FAILURE, "bad handle");
            }

            SSH_FXP_FSTAT => {
                let h = r.get_string()?;
                let idx = match Self::handle_index(h) {
                    Some(i) => i,
                    None => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                };
                match self.handles.get(idx) {
                    Some(Some(Handle::File { fd, .. })) => match vfs::get_inode(*fd) {
                        Ok(inode) => {
                            let size = inode.size();
                            let meta = vfs::StatMeta {
                                ino: 0,
                                size,
                                mode: 0o644,
                                kind: vfs::inode::kind_code(inode.kind()),
                                nlink: 1,
                                uid: 0,
                                gid: 0,
                                mtime: 0,
                            };
                            let mut w = crate::drivers::ssh::proto::Writer::new();
                            w.put_u8(SSH_FXP_ATTRS).put_u32(req_id);
                            Self::write_attrs(&mut w, &meta);
                            self.emit(w.as_slice());
                        }
                        Err(e) => self.status_for(req_id, e),
                    },
                    _ => self.status(req_id, SSH_FX_FAILURE, "bad handle"),
                }
            }

            SSH_FXP_WRITE => {
                let h = r.get_string()?;
                let off_hi = r.get_u32()?;
                let off_lo = r.get_u32()?;
                let data = r.get_string()?;
                let offset = ((off_hi as u64) << 32) | off_lo as u64;
                let idx = match Self::handle_index(h) {
                    Some(i) => i,
                    None => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                };
                let fd = match self.handles.get(idx) {
                    Some(Some(Handle::File { fd, writable: true })) => *fd,
                    Some(Some(Handle::File { .. })) => {
                        self.status(req_id, SSH_FX_PERMISSION_DENIED, "handle is read-only");
                        return Ok(());
                    }
                    _ => {
                        self.status(req_id, SSH_FX_FAILURE, "bad handle");
                        return Ok(());
                    }
                };
                // SFTP WRITE carries an absolute offset, so position first.
                match vfs::seek(fd, SeekFrom::Start(offset)) {
                    Ok(_) => {}
                    Err(e) => {
                        self.status_for(req_id, e);
                        return Ok(());
                    }
                }
                match vfs::write(fd, data) {
                    Ok(n) if n == data.len() => self.status(req_id, SSH_FX_OK, "ok"),
                    Ok(_) => self.status(req_id, SSH_FX_FAILURE, "short write"),
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_REMOVE => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                match vfs::unlink(&p) {
                    Ok(()) => self.status(req_id, SSH_FX_OK, "ok"),
                    // A directory needs RMDIR, and an open file cannot have its
                    // chain freed under a live descriptor. Both are reported as
                    // themselves rather than as a generic failure, because the
                    // client shows the text.
                    Err(KError::IsADirectory) => {
                        self.status(req_id, SSH_FX_FAILURE, "is a directory")
                    }
                    Err(KError::Busy) => {
                        self.status(req_id, SSH_FX_FAILURE, "file is open")
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_MKDIR => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                // The attributes a client sends for a new directory are ignored:
                // FAT has no per-directory permissions, so honouring a mode would
                // be pretending.
                let _attrs = r.remaining();
                match vfs::mkdir(&p) {
                    Ok(()) => self.status(req_id, SSH_FX_OK, "ok"),
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_RMDIR => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                match vfs::rmdir(&p) {
                    Ok(()) => self.status(req_id, SSH_FX_OK, "ok"),
                    // Named separately because a client that sees "failure" alone
                    // cannot tell an empty-directory mistake from anything else.
                    Err(KError::NotEmpty) => {
                        self.status(req_id, SSH_FX_FAILURE, "directory not empty")
                    }
                    Err(KError::NotFound) => {
                        self.status(req_id, SSH_FX_NO_SUCH_FILE, "no such file")
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            SSH_FXP_RENAME => {
                let old = r.get_string()?;
                let new = r.get_string()?;
                let from = Self::absolute(&String::from_utf8_lossy(old));
                let to = Self::absolute(&String::from_utf8_lossy(new));
                match vfs::rename(&from, &to) {
                    Ok(()) => self.status(req_id, SSH_FX_OK, "ok"),
                    // Named separately so a client can tell the two apart: a
                    // cross-directory move is unsupported, an occupied target is a
                    // clash the caller can resolve by choosing another name.
                    Err(KError::NotSupported) => self.status(
                        req_id,
                        SSH_FX_OP_UNSUPPORTED,
                        "moving between directories is not supported",
                    ),
                    Err(KError::AlreadyExists) => {
                        self.status(req_id, SSH_FX_FAILURE, "target already exists")
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            // Mutating operations still outside this cycle. Answered explicitly so
            // a client shows a clear failure instead of a dropped channel.
            SSH_FXP_SETSTAT | SSH_FXP_FSETSTAT | SSH_FXP_SYMLINK => {
                let _ = r.remaining();
                self.status(req_id, SSH_FX_OP_UNSUPPORTED, "not supported yet");
            }

            SSH_FXP_READLINK => {
                let path = r.get_string()?;
                let p = Self::absolute(&String::from_utf8_lossy(path));
                match vfs::readlink(&p) {
                    Ok(target) => {
                        let mut w = crate::drivers::ssh::proto::Writer::new();
                        w.put_u8(SSH_FXP_NAME).put_u32(req_id).put_u32(1);
                        w.put_string(target.as_bytes()).put_string(target.as_bytes());
                        w.put_u32(0);
                        self.emit(w.as_slice());
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            // The one extended request worth answering. A client asks for it to
            // show free space, and without it FileZilla and OpenSSH's `df` both
            // report a volume of unknown size -- which is what this server used to
            // do, since nothing here handled EXTENDED at all and the catch-all
            // below answered every extended request as unsupported.
            SSH_FXP_EXTENDED => {
                let name = match r.get_string() {
                    Ok(n) => n,
                    Err(_) => {
                        self.status(req_id, SSH_FX_BAD_MESSAGE, "malformed extended request");
                        return Ok(());
                    }
                };
                if name != b"statvfs@openssh.com" {
                    self.status(req_id, SSH_FX_OP_UNSUPPORTED, "unsupported extended request");
                    return Ok(());
                }
                let path = match r.get_string() {
                    Ok(p) => p,
                    Err(_) => {
                        self.status(req_id, SSH_FX_BAD_MESSAGE, "malformed extended request");
                        return Ok(());
                    }
                };
                let p = Self::absolute(&String::from_utf8_lossy(path));
                match vfs::statfs(&p) {
                    Ok(st) => {
                        let unit = st.block_size.max(1) as u64;
                        let blocks = st.total_bytes / unit;
                        let bfree = st.total_bytes.saturating_sub(st.used_bytes) / unit;
                        let mut w = crate::drivers::ssh::proto::Writer::new();
                        w.put_u8(SSH_FXP_EXTENDED_REPLY).put_u32(req_id);
                        // f_bsize, f_frsize: both the allocation unit, since FAT
                        // allocates whole clusters and the two are the same thing
                        // here.
                        w.put_u64(unit).put_u64(unit);
                        // f_blocks, f_bfree, f_bavail: bfree and bavail are equal
                        // because nothing is reserved from anyone's point of view.
                        w.put_u64(blocks).put_u64(bfree).put_u64(bfree);
                        // f_files and friends: FAT has no inode table, so there is
                        // no file count to report. Zero says unknown, which is
                        // honest; a fabricated number would be worse.
                        w.put_u64(0).put_u64(0).put_u64(0);
                        // f_fsid: no stable volume identifier is exposed, so zero.
                        w.put_u64(0);
                        // f_flag: ST_RDONLY is 0x1. The volume is writable because
                        // this server accepts writes, so the flag is clear.
                        w.put_u64(0);
                        // f_namemax: the longest name this filesystem accepts.
                        w.put_u64(crate::vfs::mount::MAX_NAME_LEN as u64);
                        self.emit(w.as_slice());
                    }
                    Err(e) => self.status_for(req_id, e),
                }
            }

            _ => {
                self.status(req_id, SSH_FX_OP_UNSUPPORTED, "unsupported operation");
            }
        }
        Ok(())
    }
}

impl Drop for Sftp {
    fn drop(&mut self) {
        // A channel that goes away must not leak descriptors.
        for slot in self.handles.iter_mut() {
            if let Some(Handle::File { fd, .. }) = slot.take() {
                let _ = vfs::close(fd);
            }
        }
    }
}
