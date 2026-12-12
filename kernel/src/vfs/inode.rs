#![allow(dead_code)]

use crate::prelude::*;

pub type VfsError = KError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InodeKind {
    File,

    Dir,

    Device,

    Symlink,

    Fifo,
}

#[derive(Clone, Debug)]
pub struct DirEntry {
    pub name: String,

    pub kind: InodeKind,

    pub ino: u64,

    /// Full metadata for this entry, when the filesystem already had it while
    /// reading the directory.
    ///
    /// Present so a listing does not have to look each name up a second time. On
    /// FAT that second lookup re-scans the directory from its first entry to
    /// resolve the name, so a listing cost the square of its own entry count: the
    /// directory walk was made linear while the protocol layer above it stayed
    /// quadratic, and forty entries took four seconds against a quarter of a
    /// second on the console.
    ///
    /// `None` means the filesystem did not have the metadata at hand, and a caller
    /// that needs it must fall back to a lookup. That fallback is deliberately not
    /// replaced with a default, because a listing that reported size zero for
    /// everything would be plausible and false.
    pub meta: Option<StatMeta>,
}

pub const fn kind_code(kind: InodeKind) -> u8 {
    match kind {
        InodeKind::File => 1,
        InodeKind::Dir => 2,
        InodeKind::Device => 3,
        InodeKind::Symlink => 4,
        InodeKind::Fifo => 5,
    }
}

pub const fn default_mode(kind: InodeKind) -> u16 {
    match kind {
        InodeKind::Dir => 0o0755,
        InodeKind::Symlink => 0o0777,
        InodeKind::Device => 0o0666,
        InodeKind::Fifo => 0o0660,
        InodeKind::File => 0o0644,
    }
}

/// Fixed 32-byte metadata layout shared across kernel VFS and userland `stat`/`lstat`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StatMeta {
    pub ino: u64,
    pub size: u64,
    pub mode: u16,
    pub kind: u8,
    pub nlink: u8,
    pub uid: u16,
    pub gid: u16,
    pub mtime: u64,
}

pub trait Inode: Send + Sync {
    fn kind(&self) -> InodeKind;

    fn size(&self) -> u64;

    fn inode_key(&self) -> (usize, u64) {
        (self as *const Self as *const () as usize, 0)
    }

    fn meta(&self) -> StatMeta {
        let k = self.kind();
        StatMeta {
            ino: 1,
            size: self.size(),
            mode: default_mode(k),
            kind: kind_code(k),
            nlink: if k == InodeKind::Dir { 2 } else { 1 },
            uid: 0,
            gid: 0,
            mtime: 0,
        }
    }

    fn readlink(&self) -> KResult<String> {
        Err(KError::InvalidArgument)
    }

    fn create_symlink(&self, _name: &str, _target: &str) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotSupported)
    }

    /// A stable identity for this file, used to tell whether some other fd
    /// already refers to it.
    ///
    /// `Arc::ptr_eq` cannot answer that in general: a filesystem that builds a
    /// fresh inode per lookup -- FAT32 does -- returns a different Arc for the same
    /// file every time, so pointer identity is false for an open file. The default
    /// falls back to pointer identity, which is correct for filesystems that cache
    /// their inodes; a filesystem that does not must override this with something
    /// derived from the on-disk location.
    fn open_identity(&self) -> Option<u64> {
        Some(self as *const Self as *const () as usize as u64)
    }

    /// A fresh inode to use instead of this one, for a node that hands out a new
    /// object per open.
    ///
    /// `/dev/ptmx` is the reason: every open of it must create a *new* pty pair, so
    /// the inode the path resolves to cannot be the thing the fd ends up pointing
    /// at. Until now `open` had no per-open step at all -- it resolved a path,
    /// wrapped the result and inserted it -- which is right for a file and for a
    /// device with no per-open state, and wrong for a multiplexer.
    ///
    /// `None` means "use me", which is every existing filesystem. Doing this as a
    /// hook rather than a special case in `vfs::open` keeps the knowledge of what
    /// ptmx means inside the driver that implements it, where the rest of pty is.
    fn open_fresh(&self) -> KResult<Option<Arc<dyn Inode>>> {
        Ok(None)
    }

    /// Called when the last fd referring to this inode is closed.
    ///
    /// Exists so a filesystem can settle whatever it deferred while the file was
    /// open: FAT32 uses it to declare the volume clean again, which it must not do
    /// between chunks of the same upload.
    fn on_close(&self) -> KResult<()> {
        Ok(())
    }

    fn set_mode(&self, _mode: u16) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn set_owner(&self, _uid: Option<u16>, _gid: Option<u16>) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn as_socket(&self) -> Option<smoltcp::iface::SocketHandle> {
        None
    }

    fn is_udp_socket(&self) -> bool {
        false
    }

    fn is_icmp_socket(&self) -> bool {
        false
    }

    fn set_socket_remote_endpoint(&self, _endpoint: smoltcp::wire::IpEndpoint) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize>;

    fn write_at(&self, off: u64, buf: &[u8]) -> KResult<usize>;

    fn truncate(&self, _len: u64) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn ioctl(&self, _cmd: u32, _arg: usize) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn bind(&self, _port: u16) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn listen(&self, _backlog: i32) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn accept(&self) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotSupported)
    }

    fn readdir(&self, _index: usize) -> KResult<Option<DirEntry>> {
        Err(KError::NotADirectory)
    }

    fn lookup(&self, _name: &str) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotADirectory)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotADirectory)
    }

    /// Renames a child of this directory to another name in the same directory.
    ///
    /// Takes names rather than paths because the caller has already resolved the
    /// parent, and because a same-directory rename is the only form FAT can perform
    /// without inventing an ordering that loses data.
    fn rename_child(&self, _old_name: &str, _new_name: &str) -> KResult<()> {
        Err(KError::NotSupported)
    }

    /// Removes a subdirectory from this directory, which must be empty.
    ///
    /// Separate from `unlink` because the emptiness rule belongs to the
    /// filesystem: it is the only layer that can see whether a directory holds
    /// anything, and a caller that removed a non-empty one would strand its
    /// contents with no name to reach them by.
    fn rmdir(&self, _name: &str) -> KResult<()> {
        Err(KError::NotSupported)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::NotADirectory)
    }

    fn sync(&self) -> KResult<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FsStat {
    pub total_bytes: u64,

    pub used_bytes: u64,

    pub block_size: u32,
}

pub trait FileSystem: Send + Sync {
    fn name(&self) -> &str;

    fn root(&self) -> Arc<dyn Inode>;

    fn sync(&self) -> KResult<()>;

    fn stat(&self) -> FsStat;

    fn rename(&self, _old_rel: &str, _new_rel: &str) -> KResult<()> {
        Err(KError::NotSupported)
    }
}
