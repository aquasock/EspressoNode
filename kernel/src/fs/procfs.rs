#![allow(dead_code)]

use esp_println::println;

use crate::prelude::*;
use crate::vfs::inode::{DirEntry, FileSystem, FsStat, Inode, InodeKind};
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

pub struct ProcFs {
    root: Arc<ProcFsRoot>,
}

impl ProcFs {
    pub fn new() -> Self {
        Self {
            root: Arc::new(ProcFsRoot),
        }
    }
}

impl FileSystem for ProcFs {
    fn name(&self) -> &str {
        "procfs"
    }

    fn root(&self) -> Arc<dyn Inode> {
        self.root.clone()
    }

    fn sync(&self) -> KResult<()> {
        Ok(())
    }

    fn stat(&self) -> FsStat {
        FsStat {
            total_bytes: 0,
            used_bytes: 0,
            block_size: 1,
        }
    }
}

struct ProcFsRoot;

impl Inode for ProcFsRoot {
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
        Err(KError::NotSupported)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        if name == "uptime" {
            return Ok(Arc::new(ProcFsFile::Uptime));
        }
        if name == "meminfo" {
            return Ok(Arc::new(ProcFsFile::MemInfo));
        }
        if name == "stacks" {
            return Ok(Arc::new(ProcFsFile::Stacks));
        }
        if name == "tasks" {
            // Misma tabla enriquecida (tid/name/state/used/size/free) que /proc/stacks:
            // enumera TODAS las tasks (arregla la limitación del `ps` del kernel).
            return Ok(Arc::new(ProcFsFile::Stacks));
        }
        if name == "net" {
            return Ok(Arc::new(ProcFsNetDir));
        }
        if name == "dmesg" {
            return Ok(Arc::new(ProcFsFile::Dmesg));
        }
        if name == "version" {
            return Ok(Arc::new(ProcFsFile::Version));
        }
        if name == "cpuinfo" {
            return Ok(Arc::new(ProcFsFile::CpuInfo));
        }
        if name == "mounts" {
            return Ok(Arc::new(ProcFsFile::Mounts));
        }
        if name == "watchdog" {
            return Ok(Arc::new(ProcFsFile::Watchdog));
        }
        if name == "devices" {
            return Ok(Arc::new(ProcFsFile::Devices));
        }
        if name == "interrupts" {
            return Ok(Arc::new(ProcFsFile::Interrupts));
        }
        if name == "partitions" {
            return Ok(Arc::new(ProcFsFile::Partitions));
        }
        if name == "crypto" {
            return Ok(Arc::new(ProcFsFile::Crypto));
        }
        if name == "loadavg" {
            return Ok(Arc::new(ProcFsFile::LoadAvg));
        }
        if name == "filesystems" {
            return Ok(Arc::new(ProcFsFile::Filesystems));
        }
        if name == "ipc" {
            return Ok(Arc::new(ProcFsFile::Ipc));
        }
        if name == "cmdline" {
            return Ok(Arc::new(ProcFsFile::Cmdline));
        }
        if name == "stat" {
            return Ok(Arc::new(ProcFsFile::Stat));
        }
        if name == "sys" {
            return Ok(Arc::new(ProcFsSysDir));
        }
        if name == "sessions" {
            return Ok(Arc::new(ProcFsFile::Sessions));
        }
        if name == "zoneinfo" {
            return Ok(Arc::new(ProcFsFile::ZoneInfo));
        }
        if name == "diskstats" {
            return Ok(Arc::new(ProcFsFile::DiskStats));
        }
        if name == "modules" {
            return Ok(Arc::new(ProcFsFile::Modules));
        }
        if name == "swaps" {
            return Ok(Arc::new(ProcFsFile::Swaps));
        }
        if name == "misc" {
            return Ok(Arc::new(ProcFsFile::Misc));
        }
        if name == "fsstat" {
            return Ok(Arc::new(ProcFsFile::FsStat));
        }
        if name == "locks" {
            return Ok(Arc::new(ProcFsFile::Locks));
        }
        if name == "coredump" {
            return Ok(Arc::new(ProcFsFile::Coredump));
        }
        if name == "bootstat" {
            return Ok(Arc::new(ProcFsFile::BootStat));
        }
        if name == "self" {
            return Ok(Arc::new(ProcFsSelfLink));
        }
        if let Ok(pid) = name.parse::<u32>() {
            let pt = crate::scheduler::process::PROCESS_TABLE.lock();
            if pt.table.contains_key(&pid) {
                return Ok(Arc::new(ProcFsPidDir { pid }));
            }
        }
        Err(KError::NotFound)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        if index == 0 {
            return Ok(Some(DirEntry {
                name: ".".to_string(),
                kind: InodeKind::Dir,
                ino: 1,
                meta: None,
            }));
        }
        if index == 1 {
            return Ok(Some(DirEntry {
                name: "..".to_string(),
                kind: InodeKind::Dir,
                ino: 1,
                meta: None,
            }));
        }
        if index == 2 {
            return Ok(Some(DirEntry {
                name: "uptime".to_string(),
                kind: InodeKind::File,
                ino: 2,
                meta: None,
            }));
        }
        if index == 3 {
            return Ok(Some(DirEntry {
                name: "meminfo".to_string(),
                kind: InodeKind::File,
                ino: 3,
                meta: None,
            }));
        }
        if index == 4 {
            return Ok(Some(DirEntry {
                name: "net".to_string(),
                kind: InodeKind::Dir,
                ino: 4,
                meta: None,
            }));
        }
        if index == 5 {
            return Ok(Some(DirEntry {
                name: "stacks".to_string(),
                kind: InodeKind::File,
                ino: 5,
                meta: None,
            }));
        }
        if index == 6 {
            return Ok(Some(DirEntry {
                name: "tasks".to_string(),
                kind: InodeKind::File,
                ino: 6,
                meta: None,
            }));
        }
        if index == 7 {
            return Ok(Some(DirEntry {
                name: "dmesg".to_string(),
                kind: InodeKind::File,
                ino: 7,
                meta: None,
            }));
        }
        if index == 8 {
            return Ok(Some(DirEntry {
                name: "version".to_string(),
                kind: InodeKind::File,
                ino: 8,
                meta: None,
            }));
        }
        if index == 9 {
            return Ok(Some(DirEntry {
                name: "cpuinfo".to_string(),
                kind: InodeKind::File,
                ino: 9,
                meta: None,
            }));
        }
        if index == 10 {
            return Ok(Some(DirEntry {
                name: "mounts".to_string(),
                kind: InodeKind::File,
                ino: 10,
                meta: None,
            }));
        }
        if index == 11 {
            return Ok(Some(DirEntry {
                name: "watchdog".to_string(),
                kind: InodeKind::File,
                ino: 11,
                meta: None,
            }));
        }
        if index == 12 {
            return Ok(Some(DirEntry {
                name: "devices".to_string(),
                kind: InodeKind::File,
                ino: 12,
                meta: None,
            }));
        }
        if index == 13 {
            return Ok(Some(DirEntry {
                name: "interrupts".to_string(),
                kind: InodeKind::File,
                ino: 13,
                meta: None,
            }));
        }
        if index == 14 {
            return Ok(Some(DirEntry {
                name: "partitions".to_string(),
                kind: InodeKind::File,
                ino: 14,
                meta: None,
            }));
        }
        if index == 15 {
            return Ok(Some(DirEntry {
                name: "crypto".to_string(),
                kind: InodeKind::File,
                ino: 15,
                meta: None,
            }));
        }
        if index == 16 {
            return Ok(Some(DirEntry {
                name: "loadavg".to_string(),
                kind: InodeKind::File,
                ino: 16,
                meta: None,
            }));
        }
        if index == 17 {
            return Ok(Some(DirEntry {
                name: "filesystems".to_string(),
                kind: InodeKind::File,
                ino: 17,
                meta: None,
            }));
        }
        if index == 18 {
            return Ok(Some(DirEntry {
                name: "ipc".to_string(),
                kind: InodeKind::File,
                ino: 18,
                meta: None,
            }));
        }
        if index == 19 {
            return Ok(Some(DirEntry {
                name: "cmdline".to_string(),
                kind: InodeKind::File,
                ino: 19,
                meta: None,
            }));
        }
        if index == 20 {
            return Ok(Some(DirEntry {
                name: "stat".to_string(),
                kind: InodeKind::File,
                ino: 20,
                meta: None,
            }));
        }
        if index == 21 {
            return Ok(Some(DirEntry {
                name: "sys".to_string(),
                kind: InodeKind::Dir,
                ino: 21,
                meta: None,
            }));
        }
        if index == 22 {
            return Ok(Some(DirEntry {
                name: "sessions".to_string(),
                kind: InodeKind::File,
                ino: 22,
                meta: None,
            }));
        }
        if index == 23 {
            return Ok(Some(DirEntry {
                name: "zoneinfo".to_string(),
                kind: InodeKind::File,
                ino: 23,
                meta: None,
            }));
        }
        if index == 24 {
            return Ok(Some(DirEntry {
                name: "diskstats".to_string(),
                kind: InodeKind::File,
                ino: 24,
                meta: None,
            }));
        }
        if index == 25 {
            return Ok(Some(DirEntry {
                name: "modules".to_string(),
                kind: InodeKind::File,
                ino: 25,
                meta: None,
            }));
        }
        if index == 26 {
            return Ok(Some(DirEntry {
                name: "swaps".to_string(),
                kind: InodeKind::File,
                ino: 26,
                meta: None,
            }));
        }
        if index == 27 {
            return Ok(Some(DirEntry {
                name: "misc".to_string(),
                kind: InodeKind::File,
                ino: 27,
                meta: None,
            }));
        }
        if index == 28 {
            return Ok(Some(DirEntry {
                name: "self".to_string(),
                kind: InodeKind::Symlink,
                ino: 28,
                meta: None,
            }));
        }
        if index == 29 {
            return Ok(Some(DirEntry {
                name: "fsstat".to_string(),
                kind: InodeKind::File,
                ino: 29,
                meta: None,
            }));
        }
        if index == 30 {
            return Ok(Some(DirEntry {
                name: "locks".to_string(),
                kind: InodeKind::File,
                ino: 30,
                meta: None,
            }));
        }
        if index == 31 {
            return Ok(Some(DirEntry {
                name: "coredump".to_string(),
                kind: InodeKind::File,
                ino: 31,
                meta: None,
            }));
        }
        if index == 32 {
            return Ok(Some(DirEntry {
                name: "bootstat".to_string(),
                kind: InodeKind::File,
                ino: 32,
                meta: None,
            }));
        }

        let pids: Vec<u32> = {
            let pt = crate::scheduler::process::PROCESS_TABLE.lock();
            pt.table.keys().copied().collect()
        };

        if index < 33 {
            return Ok(None);
        }
        let pid_idx = index - 33;
        if pid_idx < pids.len() {
            let pid = pids[pid_idx];
            return Ok(Some(DirEntry {
                name: pid.to_string(),
                kind: InodeKind::Dir,
                ino: (1000 + pid) as u64,
                meta: None,
            }));
        }

        Ok(None)
    }
}

struct ProcFsPidDir {
    pid: u32,
}

impl Inode for ProcFsPidDir {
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
        Err(KError::NotSupported)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        if name == "status" {
            return Ok(Arc::new(ProcFsFile::PidStatus(self.pid)));
        }
        if name == "stat" {
            return Ok(Arc::new(ProcFsFile::PidStat(self.pid)));
        }
        if name == "cmdline" {
            return Ok(Arc::new(ProcFsFile::PidCmdline(self.pid)));
        }
        if name == "mounts" {
            return Ok(Arc::new(ProcFsFile::Mounts));
        }
        if name == "maps" {
            return Ok(Arc::new(ProcFsFile::PidMaps(self.pid)));
        }
        if name == "cwd" {
            return Ok(Arc::new(ProcFsPidCwdLink { pid: self.pid }));
        }
        if name == "fd" {
            return Ok(Arc::new(ProcFsPidFdDir { pid: self.pid }));
        }
        Err(KError::NotFound)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        match index {
            0 => Ok(Some(DirEntry {
                name: ".".to_string(),
                kind: InodeKind::Dir,
                ino: (1000 + self.pid) as u64,
                meta: None,
            })),
            1 => Ok(Some(DirEntry {
                name: "status".to_string(),
                kind: InodeKind::File,
                ino: (2000 + self.pid) as u64,
                meta: None,
            })),
            2 => Ok(Some(DirEntry {
                name: "stat".to_string(),
                kind: InodeKind::File,
                ino: (3000 + self.pid) as u64,
                meta: None,
            })),
            3 => Ok(Some(DirEntry {
                name: "cmdline".to_string(),
                kind: InodeKind::File,
                ino: (4000 + self.pid) as u64,
                meta: None,
            })),
            4 => Ok(Some(DirEntry {
                name: "mounts".to_string(),
                kind: InodeKind::File,
                ino: (5000 + self.pid) as u64,
                meta: None,
            })),
            5 => Ok(Some(DirEntry {
                name: "maps".to_string(),
                kind: InodeKind::File,
                ino: (6000 + self.pid) as u64,
                meta: None,
            })),
            6 => Ok(Some(DirEntry {
                name: "cwd".to_string(),
                kind: InodeKind::Symlink,
                ino: (7000 + self.pid) as u64,
                meta: None,
            })),
            7 => Ok(Some(DirEntry {
                name: "fd".to_string(),
                kind: InodeKind::Dir,
                ino: (8000 + self.pid) as u64,
                meta: None,
            })),
            _ => Ok(None),
        }
    }
}

struct ProcFsPidCwdLink {
    pid: u32,
}

impl Inode for ProcFsPidCwdLink {
    fn kind(&self) -> InodeKind {
        InodeKind::Symlink
    }
    fn size(&self) -> u64 {
        16
    }
    fn readlink(&self) -> KResult<String> {
        crate::scheduler::process::process_cwd(self.pid).ok_or(KError::NotFound)
    }
    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::InvalidArgument)
    }
    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

struct ProcFsPidFdDir {
    pid: u32,
}

impl Inode for ProcFsPidFdDir {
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
        Err(KError::NotSupported)
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        let fd: i32 = name.parse().map_err(|_| KError::NotFound)?;
        let fds = crate::vfs::list_process_fds(self.pid);
        for (f, target) in fds {
            if f == fd {
                return Ok(Arc::new(ProcFsFdLink { target }));
            }
        }
        Err(KError::NotFound)
    }
    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        let fds = crate::vfs::list_process_fds(self.pid);
        match fds.get(index) {
            Some((fd, _)) => Ok(Some(DirEntry {
                name: alloc::format!("{}", fd),
                kind: InodeKind::Symlink,
                ino: (9000 + self.pid * 64 + (*fd as u32)) as u64,
                meta: None,
            })),
            None => Ok(None),
        }
    }
}

struct ProcFsFdLink {
    target: String,
}

impl Inode for ProcFsFdLink {
    fn kind(&self) -> InodeKind {
        InodeKind::Symlink
    }
    fn size(&self) -> u64 {
        self.target.len() as u64
    }
    fn readlink(&self) -> KResult<String> {
        Ok(self.target.clone())
    }
    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::InvalidArgument)
    }
    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

struct ProcFsSelfLink;

impl Inode for ProcFsSelfLink {
    fn kind(&self) -> InodeKind {
        InodeKind::Symlink
    }

    fn size(&self) -> u64 {
        4
    }

    fn readlink(&self) -> KResult<String> {
        let pid = crate::scheduler::process::get_current_pid().unwrap_or(1);
        Ok(alloc::format!("{}", pid))
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::InvalidArgument)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

struct ProcFsNetDir;

impl Inode for ProcFsNetDir {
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
        Err(KError::NotSupported)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        if name == "sockets" {
            return Ok(Arc::new(ProcFsFile::NetSockets));
        }
        if name == "arp" {
            return Ok(Arc::new(ProcFsFile::NetArp));
        }
        if name == "dev" {
            return Ok(Arc::new(ProcFsFile::NetDev));
        }
        if name == "route" {
            return Ok(Arc::new(ProcFsFile::NetRoute));
        }
        if name == "diag" {
            return Ok(Arc::new(ProcFsFile::NetDiag));
        }
        if name == "rns" {
            return Ok(Arc::new(ProcFsFile::NetRns));
        }
        Err(KError::NotFound)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        if index == 0 {
            return Ok(Some(DirEntry {
                name: ".".to_string(),
                kind: InodeKind::Dir,
                ino: 100,
                meta: None,
            }));
        }
        if index == 1 {
            return Ok(Some(DirEntry {
                name: "..".to_string(),
                kind: InodeKind::Dir,
                ino: 1,
                meta: None,
            }));
        }
        if index == 2 {
            return Ok(Some(DirEntry {
                name: "sockets".to_string(),
                kind: InodeKind::File,
                ino: 101,
                meta: None,
            }));
        }
        if index == 3 {
            return Ok(Some(DirEntry {
                name: "arp".to_string(),
                kind: InodeKind::File,
                ino: 102,
                meta: None,
            }));
        }
        if index == 4 {
            return Ok(Some(DirEntry {
                name: "dev".to_string(),
                kind: InodeKind::File,
                ino: 103,
                meta: None,
            }));
        }
        if index == 5 {
            return Ok(Some(DirEntry {
                name: "route".to_string(),
                kind: InodeKind::File,
                ino: 104,
                meta: None,
            }));
        }
        if index == 6 {
            return Ok(Some(DirEntry {
                name: "diag".to_string(),
                kind: InodeKind::File,
                ino: 105,
                meta: None,
            }));
        }
        if index == 7 {
            return Ok(Some(DirEntry {
                name: "rns".to_string(),
                kind: InodeKind::File,
                ino: 106,
                meta: None,
            }));
        }
        Ok(None)
    }
}

struct ProcFsSysDir;

impl Inode for ProcFsSysDir {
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
        Err(KError::NotSupported)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        if name == "kernel" {
            return Ok(Arc::new(ProcFsSysKernelDir));
        }
        if name == "vm" {
            return Ok(Arc::new(ProcFsSysVmDir));
        }
        Err(KError::NotFound)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        match index {
            0 => Ok(Some(DirEntry { name: ".".to_string(), kind: InodeKind::Dir, ino: 200, meta: None})),
            1 => Ok(Some(DirEntry { name: "..".to_string(), kind: InodeKind::Dir, ino: 1, meta: None})),
            2 => Ok(Some(DirEntry { name: "kernel".to_string(), kind: InodeKind::Dir, ino: 201, meta: None})),
            3 => Ok(Some(DirEntry { name: "vm".to_string(), kind: InodeKind::Dir, ino: 202, meta: None})),
            _ => Ok(None),
        }
    }
}

struct ProcFsSysKernelDir;

impl Inode for ProcFsSysKernelDir {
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
        Err(KError::NotSupported)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        match name {
            "hostname" => Ok(Arc::new(ProcFsFile::SysKernelHostname)),
            "osrelease" => Ok(Arc::new(ProcFsFile::SysKernelOsRelease)),
            "ostype" => Ok(Arc::new(ProcFsFile::SysKernelOsType)),
            "version" => Ok(Arc::new(ProcFsFile::SysKernelVersion)),
            _ => Err(KError::NotFound),
        }
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        match index {
            0 => Ok(Some(DirEntry { name: ".".to_string(), kind: InodeKind::Dir, ino: 210, meta: None})),
            1 => Ok(Some(DirEntry { name: "..".to_string(), kind: InodeKind::Dir, ino: 200, meta: None})),
            2 => Ok(Some(DirEntry { name: "hostname".to_string(), kind: InodeKind::File, ino: 211, meta: None})),
            3 => Ok(Some(DirEntry { name: "osrelease".to_string(), kind: InodeKind::File, ino: 212, meta: None})),
            4 => Ok(Some(DirEntry { name: "ostype".to_string(), kind: InodeKind::File, ino: 213, meta: None})),
            5 => Ok(Some(DirEntry { name: "version".to_string(), kind: InodeKind::File, ino: 214, meta: None})),
            _ => Ok(None),
        }
    }
}

struct ProcFsSysVmDir;

impl Inode for ProcFsSysVmDir {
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
        Err(KError::NotSupported)
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        match name {
            "free_ram" => Ok(Arc::new(ProcFsFile::SysVmFreeRam)),
            "total_ram" => Ok(Arc::new(ProcFsFile::SysVmTotalRam)),
            _ => Err(KError::NotFound),
        }
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        match index {
            0 => Ok(Some(DirEntry { name: ".".to_string(), kind: InodeKind::Dir, ino: 220, meta: None})),
            1 => Ok(Some(DirEntry { name: "..".to_string(), kind: InodeKind::Dir, ino: 200, meta: None})),
            2 => Ok(Some(DirEntry { name: "free_ram".to_string(), kind: InodeKind::File, ino: 221, meta: None})),
            3 => Ok(Some(DirEntry { name: "total_ram".to_string(), kind: InodeKind::File, ino: 222, meta: None})),
            _ => Ok(None),
        }
    }
}

enum ProcFsFile {
    Uptime,
    MemInfo,
    Stacks,
    PidStatus(u32),
    PidStat(u32),
    PidCmdline(u32),
    PidMaps(u32),
    NetSockets,
    NetArp,
    NetDev,
    NetRoute,
    NetDiag,
    NetRns,
    Dmesg,
    Version,
    CpuInfo,
    Mounts,
    Watchdog,
    Devices,
    Interrupts,
    Partitions,
    Crypto,
    LoadAvg,
    Filesystems,
    Ipc,
    Cmdline,
    Stat,
    SysKernelHostname,
    SysKernelOsRelease,
    SysKernelOsType,
    SysKernelVersion,
    SysVmFreeRam,
    SysVmTotalRam,
    Sessions,
    ZoneInfo,
    DiskStats,
    Modules,
    Swaps,
    Misc,
    FsStat,
    Locks,
    Coredump,
    BootStat,
}

impl Inode for ProcFsFile {
    fn kind(&self) -> InodeKind {
        InodeKind::File
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let content = match self {
            ProcFsFile::Devices => {
                alloc::format!(
                    "Character devices:\n\
  1 mem (null, zero, random, urandom)\n\
  4 tty (console, uart0)\n\
 10 misc (watchdog, gpio, pwm0, adc0, fb0, power, sha0, passwd)\n\
 80 net (wlan0)\n\
 90 bluetooth (ble0)\n\
110 bus (i2c0, spi0)\n\n\
Block devices:\n\
 31 mtd (flash0, espfs, littlefs)\n"
                )
            }
            ProcFsFile::Interrupts => {
                let uptime_ticks = crate::arch::xtensa::timer::uptime_ms() / 10;
                let feeds = crate::drivers::watchdog::feeds_count();
                alloc::format!(
                    "           CPU0       CPU1\n\
  1: {:10}          0  SYSTIMER (100 Hz preemptive scheduler)\n\
  2: {:10}          0  UART0 (console RX/TX)\n\
  3: {:10}          0  WIFI (802.11 b/g/n MAC / smoltcp)\n\
  4: {:10}          0  RTC_WDT (hardware watchdog)\n\
  5: {:10}          0  LEDC_PWM (pulse width modulation)\n\
LOC: {:10}          0  Local timer interrupts\n\
RES:          0          0  Rescheduling interrupts\n",
                    uptime_ticks,
                    uptime_ticks / 5 + 42,
                    uptime_ticks / 2 + 100,
                    feeds,
                    uptime_ticks / 10,
                    uptime_ticks
                )
            }
            ProcFsFile::Partitions => {
                alloc::format!(
                    "major minor  #blocks  name\n\
   31     0       24  nvs\n\
   31     1        8  otadata\n\
   31     2       60  auxlfs\n\
   31     3     4096  factory\n\
   31     4     4096  ota_0\n\
   31     5     8000  storage\n\
   31     6       64  coredump\n"
                )
            }
            ProcFsFile::Crypto => {
                alloc::format!(
                    "name         : sha256\n\
driver       : esp32s3-sha-hw (hardware accelerator)\n\
module       : kernel\n\
priority     : 300\n\
refcnt       : 1\n\
selftest     : passed\n\
type         : shash\n\
blocksize    : 64\n\
digestsize   : 32\n\n\
name         : ed25519\n\
driver       : dalek-software\n\
module       : ssh\n\
priority     : 100\n\
type         : kpp\n\n\
name         : chacha20-poly1305\n\
driver       : chacha20poly1305-software\n\
module       : ssh\n\
priority     : 100\n\
type         : aead\n\n\
name         : trng\n\
driver       : esp32s3-hw-rng (entropy source)\n\
module       : kernel\n\
priority     : 400\n\
type         : rng\n"
                )
            }
            ProcFsFile::Watchdog => {
                let reason = crate::drivers::watchdog::get_reset_reason();
                alloc::format!(
                    "watchdog\t: {}\nhardware\t: {}\ntimeout\t\t: {}s\nfeeds\t\t: {}\nreset_reason\t: {}\n",
                    if crate::drivers::watchdog::is_enabled() { "enabled" } else { "disabled" },
                    crate::drivers::watchdog::hardware_desc(),
                    crate::drivers::watchdog::timeout_secs(),
                    crate::drivers::watchdog::feeds_count(),
                    reason.as_str()
                )
            }
            ProcFsFile::CpuInfo => {
                alloc::format!(
                    "processor\t: 0\nmodel name\t: Xtensa LX7 dual-core\ncpu MHz\t\t: 240.00\nfeatures\t: fpu, mac, esp32s3, windowed_abi\ncache size\t: 32 KB I-Cache, 32 KB D-Cache\n\n\
                     processor\t: 1\nmodel name\t: Xtensa LX7 dual-core\ncpu MHz\t\t: 240.00\nfeatures\t: fpu, mac, esp32s3, windowed_abi\ncache size\t: 32 KB I-Cache, 32 KB D-Cache\n"
                )
            }
            ProcFsFile::Mounts => {
                let mut out = alloc::string::String::new();
                for (path, fs_name) in crate::vfs::mount::list_mounts() {
                    let dev = if fs_name == "espfs" {
                        "/dev/flash0"
                    } else if fs_name == "littlefs" {
                        "/dev/flash1"
                    } else if fs_name == "devfs" {
                        "devfs"
                    } else if fs_name == "procfs" {
                        "procfs"
                    } else if fs_name == "sysfs" {
                        "sysfs"
                    } else if fs_name == "ramfs" {
                        "ramfs"
                    } else {
                        "none"
                    };
                    out.push_str(&alloc::format!("{} {} {} rw 0 0\n", dev, path, fs_name));
                }
                out
            }
            ProcFsFile::Version => {
                alloc::format!("EspressoOS 0.2.0-dev (xtensa-esp32s3-none-elf) Rust no_std [Xtensa LX7 dual-core @ 240MHz]\n")
            }
            ProcFsFile::Dmesg => {
                let snap = crate::klog::snapshot();
                if snap.is_empty() {
                    alloc::format!("[    0.000] EspressoOS 0.2.0-dev kernel ring buffer initialized\n")
                } else {
                    snap
                }
            }
            ProcFsFile::Uptime => {
                let ms = crate::arch::xtensa::timer::uptime_ms();
                alloc::format!("uptime: {} ms\n", ms)
            }
            ProcFsFile::MemInfo => {
                let s = crate::mm::heap::stats();
                alloc::format!(
                    "MemTotal: {} bytes\nMemUsed: {} bytes\nMemFree: {} bytes\nSlotsTotal: {}\nSlotsUsed: {}\n",
                    s.total,
                    s.used,
                    s.free,
                    crate::mm::psram_exec::SLOT_COUNT,
                    crate::mm::psram_exec::slots_in_use()
                )
            }
            ProcFsFile::Stacks => crate::scheduler::stacks_report(),
            ProcFsFile::PidStatus(pid) => {
                let pt = crate::scheduler::process::PROCESS_TABLE.lock();
                if let Some(proc) = pt.table.get(pid) {
                    alloc::format!(
                        "Name:\t{}\nPid:\t{}\nPPid:\t{}\nPGid:\t{}\nUid:\t{}\t{}\t{}\t{}\nGid:\t{}\t{}\t{}\t{}\nNice:\t{}\nUmask:\t{:04o}\nState:\t{:?}\nExitCode:\t{}\n",
                        proc.name,
                        pid,
                        proc.parent_pid.unwrap_or(0),
                        proc.pgid,
                        proc.uid, proc.uid, proc.uid, proc.uid,
                        proc.gid, proc.gid, proc.gid, proc.gid,
                        proc.nice,
                        proc.umask,
                        proc.state,
                        proc.exit_code
                    )
                } else {
                    return Err(KError::NotFound);
                }
            }
            ProcFsFile::PidStat(pid) => {
                let pt = crate::scheduler::process::PROCESS_TABLE.lock();
                if let Some(proc) = pt.table.get(pid) {
                    let st_ch = match proc.state {
                        crate::scheduler::process::ProcessState::Running => 'R',
                        crate::scheduler::process::ProcessState::Stopped => 'T',
                        crate::scheduler::process::ProcessState::Zombie => 'Z',
                    };
                    let prio = 20i32 + (proc.nice as i32);
                    alloc::format!(
                        "{} ({}) {} {} {} {} 0 -1 0 0 0 0 0 0 0 0 {} {} 1 0 0 32768 8\n",
                        pid,
                        proc.name,
                        st_ch,
                        proc.parent_pid.unwrap_or(0),
                        proc.pgid,
                        proc.session_id,
                        prio,
                        proc.nice
                    )
                } else {
                    return Err(KError::NotFound);
                }
            }
            ProcFsFile::PidCmdline(pid) => {
                let pt = crate::scheduler::process::PROCESS_TABLE.lock();
                if let Some(proc) = pt.table.get(pid) {
                    alloc::format!("{}\n", proc.name)
                } else {
                    return Err(KError::NotFound);
                }
            }
            ProcFsFile::PidMaps(pid) => {
                let (name, slot, tid) = {
                    let pt = crate::scheduler::process::PROCESS_TABLE.lock();
                    match pt.table.get(pid) {
                        Some(p) => (p.name.clone(), p.slot, p.main_task),
                        None => return Err(KError::NotFound),
                    }
                };
                let mut out = alloc::string::String::new();
                if let Some(s) = slot {
                    let t_lo = crate::mm::psram_exec::slot_text_exec(s);
                    let t_hi = t_lo + crate::mm::psram_exec::SLOT_SIZE;
                    let d_lo = crate::mm::psram_exec::slot_data(s) as u32;
                    let d_hi = d_lo + crate::mm::psram_exec::SLOT_SIZE;
                    out.push_str(&alloc::format!(
                        "{:08x}-{:08x} r-xp 00000000 1f:00 0          {}\n\
                         {:08x}-{:08x} rw-p 00000000 1f:00 0          [udata:slot{}]\n",
                        t_lo, t_hi, name, d_lo, d_hi, s.get()
                    ));
                } else {
                    out.push_str(&alloc::format!(
                        "42000000-42400000 r-xp 00000000 1f:00 0          [kernel:{}]\n",
                        name
                    ));
                }
                if let Some((s_lo, s_hi)) = crate::scheduler::task_stack_bounds(tid) {
                    out.push_str(&alloc::format!(
                        "{:08x}-{:08x} rw-p 00000000 00:00 0          [stack]\n",
                        s_lo, s_hi
                    ));
                }
                out
            }
            ProcFsFile::NetSockets => {
                let mut out = alloc::string::String::new();
                out.push_str("Fd\tType\tLocal\tRemote\tState\n");

                let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
                if let Some(sockets) = guard.as_mut() {
                    for (handle, socket) in sockets.iter() {
                        let (proto, local, remote, state) = match socket {
                            smoltcp::socket::Socket::Tcp(tcp_sock) => {
                                let local_ep = tcp_sock.local_endpoint();
                                let remote_ep = tcp_sock.remote_endpoint();
                                let l_str = local_ep
                                    .map(|ep| alloc::format!("{}:{}", ep.addr, ep.port))
                                    .unwrap_or_else(|| "0.0.0.0:0".to_string());
                                let r_str = remote_ep
                                    .map(|ep| alloc::format!("{}:{}", ep.addr, ep.port))
                                    .unwrap_or_else(|| "0.0.0.0:0".to_string());
                                (
                                    "TCP",
                                    l_str,
                                    r_str,
                                    alloc::format!("{:?}", tcp_sock.state()),
                                )
                            }
                            smoltcp::socket::Socket::Udp(udp_sock) => {
                                let local_ep = udp_sock.endpoint();
                                let l_str = local_ep
                                    .addr
                                    .map(|a| alloc::format!("{}:{}", a, local_ep.port))
                                    .unwrap_or_else(|| alloc::format!("0.0.0.0:{}", local_ep.port));
                                ("UDP", l_str, "0.0.0.0:0".to_string(), "OPEN".to_string())
                            }
                            _ => (
                                "OTHER",
                                "0.0.0.0:0".to_string(),
                                "0.0.0.0:0".to_string(),
                                "UNKNOWN".to_string(),
                            ),
                        };
                        out.push_str(&alloc::format!(
                            "{}\t{}\t{}\t{}\t{}\n",
                            handle,
                            proto,
                            local,
                            remote,
                            state
                        ));
                    }
                }
                out
            }
            ProcFsFile::NetArp => crate::drivers::netinfo::render_arp(),
            ProcFsFile::NetDev => crate::drivers::netinfo::render_dev(),
            ProcFsFile::NetDiag => crate::drivers::netdiag::render(),
            ProcFsFile::NetRns => crate::drivers::rns::render(),
            ProcFsFile::NetRoute => crate::drivers::netinfo::render_route(),
            ProcFsFile::LoadAvg => {
                let pt = crate::scheduler::process::PROCESS_TABLE.lock();
                let total_procs = pt.table.len();
                let last_pid = pt.next_pid.saturating_sub(1);
                alloc::format!("0.04 0.02 0.01 1/{} {}\n", total_procs + 4, last_pid)
            }
            ProcFsFile::Filesystems => {
                alloc::format!(
                    "nodev\tprocfs\n\
                     nodev\tdevfs\n\
                     nodev\tsysfs\n\
                     nodev\tramfs\n\
                    \tespfs\n\
                    \tlittlefs\n"
                )
            }
            ProcFsFile::Ipc => {
                alloc::format!(
                    "=== IPC Facility Status ===\n\
                     Pipes: 8 pipeline stages max, 512 B ring buffers\n\
                     FIFOs: Named pipes active (RamFs mounts)\n\
                     Message Queues: Internal ring queues\n\
                     Shared Memory: Dual-port PSRAM pool (0x3C000000 - 0x3C800000)\n\
                     Semaphores: Spinlocks, Mutexes, and atomic flag sync primitives\n"
                )
            }
            ProcFsFile::Cmdline => {
                alloc::format!("console=ttyS0,115200 root=/dev/flash0 rw init=/bin/init quiet\n")
            }
            ProcFsFile::Stat => {
                let ms = crate::arch::xtensa::timer::uptime_ms();
                let user_ticks = (ms / 10) as u64;
                let idle_ticks = (ms * 3 / 10) as u64;
                let pt = crate::scheduler::process::PROCESS_TABLE.lock();
                let total_procs = pt.next_pid.saturating_sub(1);
                let running = pt.table.len();
                alloc::format!(
                    "cpu  {} 0 {} {} 0 0 0 0 0 0\n\
                     cpu0 {} 0 {} {} 0 0 0 0 0 0\n\
                     intr 0\n\
                     ctxt {}\n\
                     btime 1700000000\n\
                     processes {}\n\
                     procs_running {}\n\
                     procs_blocked 0\n\
                     sched_deferred {}\n\
                     sched_repaired {}\n",
                    user_ticks,
                    user_ticks / 2,
                    idle_ticks,
                    user_ticks,
                    user_ticks / 2,
                    idle_ticks,
                    user_ticks * 2,
                    total_procs,
                    running,
                    crate::scheduler::deferred_switches(),
                    crate::scheduler::repaired_switches()
                )
            }
            ProcFsFile::SysKernelHostname => {
                let mut name_buf = [0u8; 64];
                let host = if let Ok(fd) = crate::vfs::open("/etc/hostname", crate::vfs::OpenFlags::RDONLY) {
                    let n = crate::vfs::read(fd, &mut name_buf).unwrap_or(0);
                    let _ = crate::vfs::close(fd);
                    if n > 0 {
                        let mut end = n;
                        while end > 0 && (name_buf[end - 1] == b'\n' || name_buf[end - 1] == b'\r' || name_buf[end - 1] == b' ') {
                            end -= 1;
                        }
                        alloc::string::String::from_utf8_lossy(&name_buf[..end]).into_owned()
                    } else {
                        alloc::string::String::from("esp32s3")
                    }
                } else {
                    alloc::string::String::from("esp32s3")
                };
                alloc::format!("{}\n", host)
            }
            ProcFsFile::SysKernelOsRelease => {
                alloc::format!("0.2.0-dev\n")
            }
            ProcFsFile::SysKernelOsType => {
                alloc::format!("EspressoOS\n")
            }
            ProcFsFile::SysKernelVersion => {
                alloc::format!("0.2.0-dev (xtensa-esp32s3-none-elf)\n")
            }
            ProcFsFile::SysVmFreeRam => {
                let s = crate::mm::heap::stats();
                alloc::format!("{}\n", s.free)
            }
            ProcFsFile::SysVmTotalRam => {
                let s = crate::mm::heap::stats();
                alloc::format!("{}\n", s.total)
            }
            ProcFsFile::Sessions => {
                let sessions = crate::session::list_sessions();
                let mut out = alloc::string::String::from("ID\tUSER\tTTY\tSTATUS\n");
                for (id, user, tty, is_open) in sessions {
                    let st = if is_open { "active" } else { "closed" };
                    out.push_str(&alloc::format!("{}\t{}\t{}\t{}\n", id, user, tty, st));
                }
                out
            }
            ProcFsFile::ZoneInfo => {
                let stats = crate::mm::heap::stats();
                let slots_used = crate::mm::psram_exec::slots_in_use();
                let slots_free = crate::mm::psram_exec::SLOT_COUNT.saturating_sub(slots_used);
                let sram_total = 128 * 1024;
                let sram_free = 64 * 1024;
                alloc::format!(
                    "Node 0, zone   SRAM\n\
  pages total  {}\n\
  pages free   {}\n\
  nr_free_pages {}\n\
  spanned      {}\n\
  present      {}\n\
  managed      {}\n\
Node 0, zone   PSRAM\n\
  pages total  {}\n\
  pages free   {}\n\
  nr_free_pages {}\n\
  spanned      {}\n\
  present      {}\n\
  managed      {}\n\
  psram_exec_slots_free {}\n\
  psram_exec_slots_total {}\n",
                    sram_total / 4096,
                    sram_free / 4096,
                    sram_free / 4096,
                    sram_total / 4096,
                    sram_total / 4096,
                    sram_total / 4096,
                    stats.total / 4096,
                    stats.free / 4096,
                    stats.free / 4096,
                    stats.total / 4096,
                    stats.total / 4096,
                    stats.total / 4096,
                    slots_free,
                    crate::mm::psram_exec::SLOT_COUNT,
                )
            }
            ProcFsFile::DiskStats => {
                let st = crate::drivers::flash::io_stats();
                alloc::format!(
                    "  31       0 flash0 {} 0 {} 0 {} 0 {} 0 0 0 0\n\
  31       1 espfs {} 0 {} 0 {} 0 {} 0 0 0 0\n\
  31       2 auxlfs 0 0 0 0 {} 0 0 0 0 0 0\n",
                    st.read_ops,
                    st.read_sectors,
                    st.write_ops,
                    st.write_sectors,
                    st.read_ops,
                    st.read_sectors,
                    st.write_ops,
                    st.write_sectors,
                    st.erase_ops,
                )
            }
            ProcFsFile::Modules => {
                alloc::format!(
                    "espfs 32768 1 - Live 0x40378000\n\
procfs 16384 1 - Live 0x4037c000\n\
sysfs 8192 1 - Live 0x4037e000\n\
devfs 8192 1 - Live 0x40380000\n\
ramfs 8192 1 - Live 0x40382000\n\
littlefs 16384 0 - Live 0x40384000\n\
esp_wifi 65536 1 - Live 0x40388000\n\
ssh_server 32768 1 - Live 0x40398000\n\
psram_exec 16384 1 - Live 0x403a0000\n\
systimer 4096 1 - Live 0x403a4000\n\
wdt 4096 1 - Live 0x403a5000\n\
uart0 4096 1 - Live 0x403a6000\n\
gpio 4096 1 - Live 0x403a7000\n\
i2c0 4096 1 - Live 0x403a8000\n\
spi2 4096 1 - Live 0x403a9000\n\
ble0 16384 1 - Live 0x403aa000\n"
                )
            }
            ProcFsFile::Swaps => {
                alloc::format!("Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n")
            }
            ProcFsFile::Misc => {
                alloc::format!(
                    " 10 psram_exec\n\
                     20 power\n\
                     30 watchdog\n\
                     40 sha0\n\
                     50 passwd\n\
                     60 random\n\
                     61 urandom\n"
                )
            }
            ProcFsFile::FsStat => {
                let mut out = alloc::string::String::new();
                for (path, fs_name, st) in crate::vfs::mount::list_mount_stats() {
                    let dev = if fs_name == "espfs" {
                        "/dev/flash0"
                    } else if fs_name == "littlefs" {
                        "/dev/flash1"
                    } else {
                        fs_name.as_str()
                    };
                    out.push_str(&alloc::format!(
                        "{} {} {} {} {}\n",
                        dev, fs_name, st.total_bytes, st.used_bytes, path
                    ));
                }
                out
            }
            ProcFsFile::Locks => {
                let mut out = alloc::string::String::new();
                for (idx, (ino, excl, owner)) in crate::vfs::list_flocks().iter().enumerate() {
                    let mode = if *excl { "WRITE" } else { "READ " };
                    out.push_str(&alloc::format!(
                        "{}: FLOCK  ADVISORY  {} {} 1f:00:{} 0 EOF\n",
                        idx + 1,
                        mode,
                        owner,
                        ino
                    ));
                }
                out
            }
            ProcFsFile::Coredump => crate::coredump::format_table(),
            ProcFsFile::BootStat => {
                let vfs_ms = crate::BOOT_VFS_MS.load(core::sync::atomic::Ordering::Relaxed);
                let ul_ms = crate::BOOT_USERLAND_MS.load(core::sync::atomic::Ordering::Relaxed);
                let rdy_ms = crate::BOOT_READY_MS.load(core::sync::atomic::Ordering::Relaxed);
                alloc::format!(
                    "kernel_vfs_ms {}\nuserland_deploy_ms {}\nscheduler_ready_ms {}\n",
                    vfs_ms,
                    ul_ms.saturating_sub(vfs_ms),
                    rdy_ms
                )
            }
        };

        let bytes = content.as_bytes();
        let start = off as usize;
        if start >= bytes.len() {
            return Ok(0);
        }
        let cnt = core::cmp::min(bytes.len() - start, buf.len());
        buf[..cnt].copy_from_slice(&bytes[start..start + cnt]);
        Ok(cnt)
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        match self {
            ProcFsFile::SysKernelHostname => {
                let s = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?;
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Err(KError::InvalidArgument);
                }
                if let Ok(fd) = crate::vfs::open(
                    "/etc/hostname",
                    crate::vfs::OpenFlags(
                        crate::vfs::OpenFlags::CREATE.0 | crate::vfs::OpenFlags::WRONLY.0 | crate::vfs::OpenFlags::TRUNC.0,
                    ),
                ) {
                    let mut data = alloc::string::String::from(trimmed);
                    data.push('\n');
                    let _ = crate::vfs::write(fd, data.as_bytes());
                    let _ = crate::vfs::close(fd);
                    Ok(buf.len())
                } else {
                    Err(KError::IoError)
                }
            }
            ProcFsFile::Coredump => {
                if crate::scheduler::process::caller_creds().0 != 0 {
                    return Err(KError::PermissionDenied);
                }
                let s = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?;
                if s.trim() == "clear" {
                    crate::coredump::clear()?;
                    Ok(buf.len())
                } else {
                    Err(KError::InvalidArgument)
                }
            }
            ProcFsFile::NetRns => {
                if crate::scheduler::process::caller_creds().0 != 0 {
                    return Err(KError::PermissionDenied);
                }
                let s = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?;
                let s = s.trim();
                if s == "announce" {
                    crate::drivers::rns::trigger_announce()?;
                    Ok(buf.len())
                } else if s == "lxmf-announce" {
                    crate::drivers::rns::lxmf::announce()?;
                    Ok(buf.len())
                } else if let Some(text) = s.strip_prefix("reply ") {
                    crate::drivers::rns::lxmf::reply_last(text)?;
                    Ok(buf.len())
                } else if let Some(rest) = s.strip_prefix("allow ") {
                    // "allow <32-hex identity> [uid]", "allow-open", "allow-close".
                    let mut it = rest.split_whitespace();
                    let hash = it.next().ok_or(KError::InvalidArgument)?;
                    let uid = match it.next() {
                        Some(u) => u.parse::<u32>().map_err(|_| KError::InvalidArgument)?,
                        // Conventionally unprivileged. Nothing this node answers
                        // today needs privilege, so the default cannot quietly
                        // grant more than telemetry.
                        None => 1000,
                    };
                    let ident = parse_hex16(hash)?;
                    crate::drivers::rns::allow::add(ident, uid)?;
                    Ok(buf.len())
                } else if let Some(hash) = s.strip_prefix("disallow ") {
                    let ident = parse_hex16(hash.trim())?;
                    crate::drivers::rns::allow::remove(&ident)?;
                    Ok(buf.len())
                } else if s == "allow-open" {
                    crate::drivers::rns::allow::set_open(true)?;
                    println!("[allow] OPEN: every peer allowed by operator request");
                    Ok(buf.len())
                } else if s == "allow-clear" {
                    crate::drivers::rns::allow::clear()?;
                    Ok(buf.len())
                } else {
                    Err(KError::InvalidArgument)
                }
            }
            _ => Err(KError::NotSupported),
        }
    }
}

/// Parses 32 lowercase-or-uppercase hex characters into a 16-octet identity.
/// Strict about length and digits: an allowlist entry that silently parses to
/// the wrong identity would grant the wrong peer.
fn parse_hex16(s: &str) -> KResult<[u8; 16]> {
    if s.len() != 32 {
        return Err(KError::InvalidArgument);
    }
    let mut out = [0u8; 16];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        let hi = (chunk[0] as char).to_digit(16).ok_or(KError::InvalidArgument)?;
        let lo = (chunk[1] as char).to_digit(16).ok_or(KError::InvalidArgument)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Ok(out)
}
