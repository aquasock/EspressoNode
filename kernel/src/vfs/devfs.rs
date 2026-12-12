#![allow(dead_code)]

use super::inode::{DirEntry, FileSystem, FsStat, Inode, InodeKind};
use super::mount::MAX_NAME_LEN;
use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

pub trait Device: Send + Sync {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize>;

    fn write(&self, off: u64, buf: &[u8]) -> KResult<usize>;

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        let _ = (cmd, arg);
        Err(KError::NotSupported)
    }
}

/// What `/dev` holds, one entry per name.
///
/// Nodes and not devices, so that `/dev/pts` can be a directory beside the
/// character devices. A table of `Arc<dyn Device>` was enough while everything in
/// here was flat, and the first thing that is not -- the pty directory -- cannot be
/// expressed as one: a device has no `lookup`, so a name beneath it can never be
/// resolved. `register` still takes a `Device` and wraps it, so nothing that
/// already calls it had to change.
type DevTable = Arc<Mutex<Vec<(String, Arc<dyn Inode>)>>>;

pub struct DevFs {
    table: DevTable,

    root: Arc<DevRoot>,
}

impl DevFs {
    pub fn new() -> Arc<DevFs> {
        let table: DevTable = Arc::new(Mutex::new(Vec::new()));
        let root = Arc::new(DevRoot {
            table: table.clone(),
        });
        Arc::new(DevFs { table, root })
    }
}

impl FileSystem for DevFs {
    fn name(&self) -> &str {
        "devfs"
    }

    fn root(&self) -> Arc<dyn Inode> {
        self.root.clone()
    }

    fn sync(&self) -> KResult<()> {
        Ok(())
    }

    fn stat(&self) -> FsStat {
        FsStat::default()
    }
}

struct DevRoot {
    table: DevTable,
}

impl Inode for DevRoot {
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

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        let table = self.table.lock();
        match table.get(index) {
            Some((name, node)) => Ok(Some(DirEntry {
                name: name.clone(),
                kind: node.kind(),
                ino: (index as u64).saturating_add(1),
                meta: None,
            })),
            None => Ok(None),
        }
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        let table = self.table.lock();
        for (n, node) in table.iter() {
            if n == name {
                return Ok(node.clone());
            }
        }
        Err(KError::NotFound)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::PermissionDenied)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::PermissionDenied)
    }
}

struct DevNode {
    dev: Arc<dyn Device>,
}

impl Inode for DevNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        self.dev.read(off, buf)
    }

    fn write_at(&self, off: u64, buf: &[u8]) -> KResult<usize> {
        self.dev.write(off, buf)
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Ok(())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        self.dev.ioctl(cmd, arg)
    }
}

/// Adds a node under `/dev` by name.
///
/// Used for things that are not plain devices, such as the pty directory.
pub fn register_node(devfs: &Arc<DevFs>, name: &str, node: Arc<dyn Inode>) -> KResult<()> {
    if name.len() > MAX_NAME_LEN {
        return Err(KError::NameTooLong);
    }
    let mut table = devfs.table.lock();
    if table.iter().any(|(n, _)| n == name) {
        return Err(KError::AlreadyExists);
    }
    table.push((String::from(name), node));
    Ok(())
}

pub fn register(devfs: &Arc<DevFs>, name: &str, dev: Arc<dyn Device>) -> KResult<()> {
    register_node(devfs, name, Arc::new(DevNode { dev }))
}

pub fn init() -> KResult<Arc<DevFs>> {
    let devfs = DevFs::new();
    register(&devfs, "null", Arc::new(NullDevice))?;
    register(&devfs, "zero", Arc::new(ZeroDevice))?;
    register(&devfs, "console", Arc::new(ConsoleDevice))?;

    register(&devfs, "i2c0", crate::drivers::i2c::devfs_device())?;
    register(&devfs, "spi0", crate::drivers::spi::devfs_device())?;
    register(&devfs, "sd0", crate::drivers::sd::devfs_device())?;
    register(&devfs, "wlan0", crate::drivers::wifi::wlan_devfs_device())?;
    register(&devfs, "sha0", crate::drivers::crypto::devfs_device())?;
    register(&devfs, "passwd", crate::drivers::passwd::devfs_device())?;
    register(&devfs, "power", crate::drivers::power::devfs_device())?;
    register(&devfs, "ble0", crate::drivers::ble::devfs_device())?;
    register(&devfs, "gpio", crate::drivers::gpio::devfs_device())?;
    register(&devfs, "watchdog", crate::drivers::watchdog::devfs_device())?;
    register(&devfs, "pwm0", crate::drivers::pwm::devfs_device())?;
    register(&devfs, "btn0", crate::drivers::button::devfs_device())?;
    register(&devfs, "lcd0", crate::drivers::st7789::devfs_device())?;
    register(&devfs, "rgb0", crate::drivers::rgb::devfs_device())?;
    register(&devfs, "adc0", crate::drivers::adc::devfs_device())?;
    register(&devfs, "fb0", crate::drivers::fb::devfs_device())?;

    let rand_dev = Arc::new(RandomDevice);
    register(&devfs, "random", rand_dev.clone())?;
    register(&devfs, "urandom", rand_dev)?;
    register(&devfs, "log", Arc::new(LogDevice))?;

    // `/dev/ptmx` and `/dev/pts`. Registered as nodes rather than devices because
    // `/dev/pts` is a directory, and ptmx is a factory that mints a pair per open.
    crate::drivers::pty::init(&devfs)?;
    Ok(devfs)
}

struct LogDevice;
impl Device for LogDevice {
    fn read(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Ok(0)
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if let Ok(s) = core::str::from_utf8(buf) {
            let trimmed = s.trim_end();
            if !trimmed.is_empty() {
                crate::klog::log_msg(trimmed);
                crate::println!("[syslog] {}", trimmed);
                if let Ok(inode) = crate::vfs::mount::resolve("/var/log/messages") {
                    let mut line = String::from(trimmed);
                    line.push('\n');
                    let off = inode.size();
                    let _ = inode.write_at(off, line.as_bytes());
                }
            }
        }
        Ok(buf.len())
    }
}

struct RandomDevice;
impl Device for RandomDevice {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        use rand_core::RngCore;
        let rng = esp_hal::rng::Rng::new(unsafe { esp_hal::peripherals::RNG::steal() });
        let mut hw = crate::drivers::ssh::crypto_rng::HwRng::new(rng);
        hw.fill_bytes(buf);
        Ok(buf.len())
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Ok(buf.len())
    }
}

struct NullDevice;
impl Device for NullDevice {
    fn read(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Ok(0)
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Ok(buf.len())
    }
}

struct ZeroDevice;
impl Device for ZeroDevice {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        for b in buf.iter_mut() {
            *b = 0;
        }
        Ok(buf.len())
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Ok(buf.len())
    }
}

struct ConsoleDevice;
impl Device for ConsoleDevice {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        Ok(crate::drivers::uart::read(buf))
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Ok(crate::drivers::uart::write(buf))
    }
}
