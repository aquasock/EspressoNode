#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]
#![allow(dead_code, unused_imports, unused_variables)]

extern crate alloc;

mod arch;
mod coredump;
mod drivers;
mod fs;
mod klog;
mod mm;
mod ota;
mod prelude;
mod scheduler;
mod session;
mod shell;
mod syscall;
mod vfs;

mod wifi_credentials;

mod userland_bin {
    include!(concat!(env!("OUT_DIR"), "/userland_bin.rs"));
}

use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::main;
use esp_println::println;

use crate::prelude::*;

const PRIO_DEFAULT: u8 = 20;

const HEARTBEAT_MS: u64 = 500;

pub static BOOT_VFS_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
pub static BOOT_USERLAND_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
pub static BOOT_READY_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

// El `net` task es el más profundo del sistema: hace el trabajo de radio bloqueante
// (scan_n / connect / DHCP) Y ahora, tras R2, drena la cola de ioctls de wifi (D-4). El
// watermark (D-10) lo midió en 12960/16384 = 21% libre bajo scan/connect — por debajo del
// umbral del 25% (ver DECISIONES.md, invariante de margen). Subido a 24K: ~47% libre.
const NET_STACK_SIZE: usize = 24 * 1024;

#[main]
fn main() -> ! {
    let peripherals = esp_hal::init(
        esp_hal::Config::default()
            .with_cpu_clock(CpuClock::max())
            .with_psram(esp_hal::psram::PsramConfig {
                size: esp_hal::psram::PsramSize::Size(8 * 1024 * 1024),
                ..Default::default()
            }),
    );

    let (psram_base, psram_len) = esp_hal::psram::psram_raw_parts(&peripherals.PSRAM);

    // 2 MB: 32 slots of 32 KB, text half on the instruction bus and data half
    // direct. See mm::psram_exec for why this is the size and not 1 MB.
    let user_psram_size = mm::psram_exec::USER_REGION_SIZE as usize;
    let heap_psram_base = unsafe { psram_base.add(user_psram_size) };
    let heap_psram_len = psram_len - user_psram_size;

    mm::heap::add_psram(heap_psram_base, heap_psram_len);
    mm::heap::init();

    mm::psram_exec::set_data_base(psram_base as usize as u32);
    println!(
        "[kernel] PSRAM added to heap: {} bytes @ {:p} ({} KB reserved for Userland @ {:p})",
        heap_psram_len, heap_psram_base, user_psram_size / 1024, psram_base
    );

    let user_pages = (user_psram_size / mm::psram_exec::MMU_PAGE_SIZE as usize) as u32;
    match mm::psram_exec::map_instruction(0, user_pages) {
        Ok(()) => {
            println!(
                "[psram-exec] reserved PSRAM mapped to the instruction bus @ {:#x} ({} pages)",
                mm::psram_exec::USER_IBUS_BASE,
                user_pages
            );
            let v = mm::psram_exec::selftest(psram_base as usize as u32);
            if v == 42 {
                println!(
                    "[psram-exec] OK: code EXECUTED from PSRAM returned {} (expected 42)",
                    v
                );
            } else {
                println!("[psram-exec] FAILED: returned {} (expected 42)", v);
            }
        }
        Err(code) => println!("[psram-exec] ERROR: Cache_Ibus_MMU_Set returned {}", code),
    }

    drivers::power::init(peripherals.LPWR);
    drivers::watchdog::init();
    drivers::device::init();

    if let Err(e) = drivers::uart::init() {
        println!("[kernel] warning: drivers::uart::init failed: {:?}", e);
    }

    banner();

    arch::xtensa::interrupts::init();

    mm::mpu::init();

    if let Err(e) = vfs::init() {
        println!("[kernel] warning: vfs::init failed: {:?}", e);
    }

    match vfs::devfs::init() {
        Ok(devfs) => {
            if let Err(e) = vfs::mount("/dev", devfs) {
                println!("[kernel] warning: mount /dev failed: {:?}", e);
            }
        }
        Err(e) => println!("[kernel] warning: devfs::init failed: {:?}", e),
    }

    // The BOOT button. Configured here rather than lazily so the counters
    // start from a known level: a first sample taken by `poll` while the pin
    // was still a strapping input would be indistinguishable from a settled
    // one, and a press held across boot would otherwise count as an edge the
    // moment sampling began.
    match drivers::button::init() {
        Ok(()) => println!(
            "[button] BOOT on GPIO{} ready as /dev/btn0",
            drivers::button::BTN_GPIO
        ),
        Err(e) => println!("[kernel] warning: button::init failed: {:?}", e),
    }

    let flash_cap = drivers::flash::capacity() as u32;
    println!("[kernel] flash: {} MB usable", flash_cap / (1024 * 1024));
    if flash_cap < layout::FLASH_SIZE {
        println!(
            "[kernel] warning: image header declares {} MB but layout needs {} MB; \
             espfs (0x{:X}) and ota_0 (0x{:X}) are unreachable. Reflash with espflash.toml (size = \"16MB\").",
            flash_cap / (1024 * 1024),
            layout::FLASH_SIZE / (1024 * 1024),
            layout::FS_OFFSET,
            layout::OTA0_OFFSET
        );
    }

    match fs::EspFs::mount() {
        Ok(espfs) => match vfs::mount("/", espfs) {
            Ok(()) => println!("[kernel] / mounted on flash (espfs)"),
            Err(e) => {
                println!(
                    "[kernel] warning: mount / (espfs) failed: {:?}; using ramfs",
                    e
                );
                let _ = vfs::mount("/", fs::ramfs::RamFs::new());
            }
        },
        Err(e) => {
            println!(
                "[kernel] warning: EspFs::mount failed: {:?}; using ramfs on /",
                e
            );
            if let Err(e2) = vfs::mount("/", fs::ramfs::RamFs::new()) {
                println!("[kernel] warning: mount / (ramfs) failed: {:?}", e2);
            }
        }
    }
    if let Err(e) = vfs::mount("/tmp", fs::ramfs::RamFs::new()) {
        println!("[kernel] warning: mount /tmp failed: {:?}", e);
    }
    if let Err(e) = vfs::mount("/run", fs::ramfs::RamFs::new()) {
        println!("[kernel] warning: mount /run failed: {:?}", e);
    }
    if let Err(e) = vfs::mount("/proc", alloc::sync::Arc::new(fs::ProcFs::new())) {
        println!("[kernel] warning: mount /proc failed: {:?}", e);
    }
    if let Err(e) = vfs::mount("/sys", alloc::sync::Arc::new(fs::SysFs::new())) {
        println!("[kernel] warning: mount /sys failed: {:?}", e);
    }
    if let Err(e) = vfs::mount("/mnt", fs::ramfs::RamFs::new()) {
        println!("[kernel] warning: mount /mnt failed: {:?}", e);
    }

    // The watchdog was armed before any of this. Every step from here to the
    // scheduler is individually shorter than its timeout, so each one that ends
    // feeds: a hang inside a step is then a hang the timer can still see, and a
    // slow boot is not mistaken for one.
    drivers::watchdog::feed();

    // Every task with no process of its own -- this boot code, the net task, the
    // heartbeat -- shares pid 0's fd table, via `get_current_pid().unwrap_or(0)` in
    // vfs. It used to spring into existence on first use, and conjuring it is exactly
    // what forced the VFS to resolve /dev/console while holding the fd lock. Seeding
    // it here makes it something that was decided instead of something that happened,
    // and it must be here: install_userland and init_etc_files below open files, and
    // a missing table is now BadFd rather than a fresh one.
    //
    // The resolve is deliberately out here, not inside seed_fd_table -- resolving a
    // path is what the fd lock must never be holding.
    match vfs::mount::resolve("/dev/console") {
        Ok(console) => {
            if let Err(e) = vfs::seed_fd_table(0, console) {
                println!("[kernel] warning: seeding the kernel fd table failed: {:?}", e);
            }
        }
        Err(e) => println!("[kernel] warning: no /dev/console for the kernel fd table: {:?}", e),
    }

    let _ = vfs::mkdir("/run/lock");
    let _ = vfs::mkdir("/run/systemd");
    let _ = vfs::mkdir("/root");
    let _ = vfs::mkdir("/sbin");
    let _ = vfs::mkdir("/var");
    let _ = vfs::mkdir("/var/tmp");
    let _ = vfs::mkdir("/var/log");
    let _ = vfs::mkdir("/var/lib");
    let _ = vfs::mkdir("/home");
    let _ = vfs::mkdir("/mnt");
    let _ = vfs::mkdir("/mnt/lfs");
    let _ = vfs::mkdir("/etc/services.d");
    let _ = vfs::mkdir("/etc/tmpfiles.d");
    coredump::init();

    match fs::littlefs::LittleFs::mount_default() {
        Ok(lfs) => {
            if let Err(e) = vfs::mount("/mnt/lfs", lfs) {
                println!("[kernel] warning: mount /mnt/lfs failed: {:?}", e);
            }
        }
        Err(e) => println!("[kernel] warning: LittleFs::mount_default failed: {:?}", e),
    }

    // LFS 13.1 §7.5 directory modes & canonical symlinks (/var/run -> /run, /var/lock -> /run/lock)
    let _ = vfs::chmod("/tmp", 0o1777);
    let _ = vfs::chmod("/var/tmp", 0o1777);
    let _ = vfs::chmod("/root", 0o0750);

    if let Ok(meta) = vfs::lstat("/var/run") {
        if meta.kind != 4 {
            let _ = vfs::unlink("/var/run");
        }
    }
    let _ = vfs::symlink("/run", "/var/run");

    if let Ok(meta) = vfs::lstat("/var/lock") {
        if meta.kind != 4 {
            let _ = vfs::unlink("/var/lock");
        }
    }
    let _ = vfs::symlink("/run/lock", "/var/lock");

    klog::log_msg("EspressoOS 0.2.0-dev (xtensa-esp32s3-none-elf) kernel initialized");
    klog::log_msg("Memory: 128 KB SRAM heap + 8 MB Octal PSRAM (32 x 32 KB PSRAM-Exec slots)");
    klog::log_msg("VFS: mounted devfs, espfs (/), littlefs (/mnt/lfs), ramfs (/tmp, /run, /mnt), procfs, sysfs");
    BOOT_VFS_MS.store(
        arch::xtensa::timer::uptime_ms() as u32,
        core::sync::atomic::Ordering::Relaxed,
    );

    install_userland();

    init_etc_files();
    drivers::watchdog::feed();
    BOOT_USERLAND_MS.store(
        arch::xtensa::timer::uptime_ms() as u32,
        core::sync::atomic::Ordering::Relaxed,
    );

    // I2C moved off the carrier's GPIO 11/12. GPIO 12 is not broken out on this
    // board at all, so SCL had to move whatever else happened. These two are on
    // the J2 header directly beside 3.3 V and GND, and neither is a strapping
    // pin, a JTAG pin, nor used by the display, the TF slot, the RGB LED or USB.
    // GPIO 10 and 11 were avoided deliberately: the board carries a QMI8658 IMU
    // on I2C and Waveshare does not document which pair it sits on, so wiring
    // there would be a guess at its SDA/SCL orientation.
    if let Err(e) = drivers::i2c::init(peripherals.I2C0, peripherals.GPIO4, peripherals.GPIO5) {
        println!("[kernel] warning: i2c::init failed: {:?}", e);
    }

    // Telemetry sources. A failure is reported and leaves the fields absent.
    drivers::sensors::init();
    // SPI2 now serves the Waveshare's own TF slot rather than the carrier's
    // harness: SCK 14, CMD/MOSI 15, D0/MISO 16, with CS on 21. The carrier's
    // SCLK/MOSI/MISO at 48/38/47 are not broken out on this board's headers at
    // all, which is why nothing answered when it probed them.
    if let Err(e) = drivers::spi::init(
        peripherals.SPI2,
        peripherals.GPIO14,
        peripherals.GPIO15,
        peripherals.GPIO16,
    ) {
        println!("[kernel] warning: spi::init failed: {:?}", e);
    }

    // The board's own display. Separate bus from the card, so a transfer here
    // cannot interleave with storage traffic.
    drivers::st7789::init(
        peripherals.SPI3,
        peripherals.GPIO40,
        peripherals.GPIO45,
        peripherals.GPIO46,
    );
    match drivers::st7789::bring_up() {
        Ok(()) => {
            let _ = drivers::st7789::bands();
            let _ = drivers::st7789::set_backlight(true);
            println!("[lcd] ST7789 {}x{} up, bands drawn", 172, 320);
        }
        Err(e) => println!("[lcd] not brought up ({:?})", e),
    }

    // The RGB bead on GPIO 38, a single WS2812B-class pixel driven by RMT
    // channel 0. init sends one black frame, so a failure here means the RMT
    // path itself did not complete a frame.
    match drivers::rgb::init(peripherals.RMT, peripherals.GPIO38) {
        Ok(()) => println!("[rgb] bead on GPIO{} ready as /dev/rgb0", drivers::rgb::RGB_GPIO),
        Err(e) => println!("[kernel] warning: rgb::init failed: {:?}", e),
    }

    // No panel is brought up, and no panel pin is touched.
    //
    // On the carrier the SSD1351 shared SCLK and MOSI with the card, so its
    // select and reset had to be driven to keep it off the bus. That wiring is
    // gone with the carrier, and on this board the two pins it used are the TF
    // slot's own data lines -- GPIO 18 is D1 and GPIO 17 is D2. Driving them
    // would be driving the card, so neither is configured and the panel driver
    // is not called. SPI mode leaves D1 and D2 unused, which is why the probe
    // still passes, but that is no reason to hold a data line at a fixed level.
    //
    // The display this board actually has is an ST7789 on GPIO 45/40/42/41/39
    // with its backlight on GPIO 46. It needs a driver of its own rather than a
    // port of the SSD1351 one, and it stays dark until it gets one.
    println!("[panel] no panel driver on this board; ST7789 not yet supported");

    // The card is brought up here rather than on first use so a boot log says
    // whether storage exists. A missing card is not a warning: the socket is
    // empty by design most of the time, and a node with no card is a normal node.
    match drivers::sd::init() {
        Ok(g) => {
            let mode = if g.high_capacity {
                "SDHC/SDXC"
            } else {
                "SDSC"
            };
            if g.sectors != 0 {
                println!(
                    "[sd] card ready: {}, {} sectors of 512 B ({} MiB)",
                    mode,
                    g.sectors,
                    (g.sectors as u64 * 512) / (1024 * 1024)
                );
            } else {
                println!("[sd] card ready: {}, capacity not reported", mode);
            }
        }
        Err(e) => println!("[sd] no card ({:?})", e),
    }

    // The volume goes up only if the card did. Trying it without a card would
    // read garbage from an absent bus and report a corrupt filesystem, which
    // would send the next person looking at the wrong layer.
    drivers::watchdog::feed();
    if drivers::sd::is_ready() {
        match crate::fs::Fat32::mount() {
            Ok(fs) => {
                let st = crate::vfs::inode::FileSystem::stat(&*fs);
                match crate::vfs::mount::mount("/mnt/sd", fs) {
                    Ok(()) => println!(
                        "[fat32] mounted on /mnt/sd, {} MiB",
                        st.total_bytes / (1024 * 1024)
                    ),
                    Err(e) => println!("[fat32] mount failed: {:?}", e),
                }
            }
            Err(e) => println!("[fat32] no volume ({:?})", e),
        }
    }

    drivers::watchdog::feed();
    scheduler::init();

    println!("[kernel] starting interactive console (kernel shell) on UART0...");

    // The serial console is session 0, built before the scheduler runs so the
    // shell task can be seeded with it. This is what makes the serial shell and
    // an SSH shell structurally identical: both own a pid, both own an fd table
    // whose 0/1/2 point at their own channel, and both hand that channel to their
    // children through clone_fd_table. The only difference left is which arm of
    // SessionChannel::write runs.
    let uart_chan = session::create(session::ChannelKind::Uart, None);
    match scheduler::spawn_blocked(
        "init-sup",
        init_supervisor_task,
        uart_chan.id as usize,
        layout::DEFAULT_STACK_SIZE,
        PRIO_DEFAULT,
        false,
    ) {
        Ok(tid) => {
            let pid = scheduler::process::register_process("init-sup", tid, false, None);
            scheduler::process::set_process_session(pid, uart_chan.id);
            if let Err(e) = vfs::seed_fd_table(pid, session::SessionConsole::new(uart_chan)) {
                println!("[kernel] warning: could not seed supervisor fd table: {:?}", e);
            }
            scheduler::unblock_task(tid);
            println!("[kernel] task 'init-sup' created (tid={}, pid={})", tid, pid);
            klog::log_msg("Process: init-sup registered as PID 1 with console session 0");
        }
        Err(e) => println!("[kernel] ERROR: could not create init supervisor: {:?}", e),
    }

    match scheduler::spawn(
        "heartbeat",
        heartbeat_task,
        0,
        layout::DEFAULT_STACK_SIZE,
        PRIO_DEFAULT,
        false,
    ) {
        Ok(tid) => println!("[kernel] task 'heartbeat' created (tid={})", tid),
        Err(e) => println!("[kernel] warning: could not create heartbeat: {:?}", e),
    }

    // The status heartbeat on the RGB bead: one 0.25 s flash per status bit
    // every 10 s (drivers::statusled). Only started if the bead came up, so a
    // dark bead after boot with `rgb::init failed` above is the driver, not
    // this task.
    if drivers::rgb::is_ready() {
        match scheduler::spawn(
            "statusled",
            drivers::statusled::task,
            0,
            layout::DEFAULT_STACK_SIZE,
            PRIO_DEFAULT,
            false,
        ) {
            Ok(tid) => println!("[kernel] task 'statusled' created (tid={})", tid),
            Err(e) => println!("[kernel] warning: could not create statusled: {:?}", e),
        }
    }

    // Nodo Reticulum: identidad y announce. Va ANTES de ceder `peripherals.RNG`
    // a la pila Wi-Fi porque `drivers::rns` toma su propio handle de RNG con
    // `steal` (fuente sin estado, no colisiona). No necesita red todavía: este
    // ciclo solo construye y valida el paquete.
    drivers::rns::init();

    drivers::wifi::provide_peripherals(
        peripherals.TIMG0,
        peripherals.RNG,
        peripherals.RADIO_CLK,
        peripherals.WIFI,
        peripherals.BT,
    );
    match scheduler::spawn(
        "net",
        drivers::wifi::net_task,
        0,
        NET_STACK_SIZE,
        PRIO_DEFAULT,
        false,
    ) {
        Ok(tid) => println!("[kernel] task 'net' created (tid={})", tid),
        Err(e) => println!("[kernel] warning: could not create net: {:?}", e),
    }

    let _ = arch::xtensa::interrupts::disable();
    arch::xtensa::timer::init();

    #[cfg(feature = "smp")]
    {
        let _ = scheduler::spawn_core1(
            "core1-worker",
            scheduler::core_sync::worker_entry,
            0,
            layout::DEFAULT_STACK_SIZE,
            PRIO_DEFAULT,
        );
        scheduler::core_sync::start_secondary_core(peripherals.CPU_CTRL);
    }

    // Seat0: the panel and the BLE keyboard as one terminal, separate from the
    // serial console and from any SSH channel. Started here rather than with the
    // other tasks because it needs both the panel driver and a scheduler, and a
    // failure leaves the machine reachable over serial rather than dead.
    match drivers::panelterm::start() {
        Ok(id) => {
            drivers::panelterm::draw_status();
            println!("[panel] seat0 up as session {}", id);
        }
        Err(e) => println!("[kernel] warning: panel seat not started: {:?}", e),
    }

    println!("[kernel] starting the scheduler...");
    // Last feed before the heartbeat task takes over as the steady-state feeder.
    drivers::watchdog::feed();
    BOOT_READY_MS.store(
        arch::xtensa::timer::uptime_ms() as u32,
        core::sync::atomic::Ordering::Relaxed,
    );

    scheduler::run();
}

fn banner() {
    println!();
    println!("========================================");
    println!("   EspressoOS   ·   kernel");
    println!("   Live console. Starting subsystems.");
    println!("   Kernel heap: {} bytes", mm::heap::size());
    println!("========================================");
}

fn init_supervisor_task(_arg: usize) {
    // Consola primaria de userland: corre /bin/init de forma permanente. Si init sale,
    // se reinicia automáticamente sin necesidad del shell del kernel.
    loop {
        // Drena zombies huérfanos adoptados por PID 1 y limpia huérfanos sin padre
        while let Some((child_pid, _, slot)) = scheduler::process::take_zombie_child(1) {
            if let Some(s) = slot {
                mm::psram_exec::slot_free(s);
            }
            vfs::cleanup_process_fds(child_pid);
        }
        scheduler::process::reap_orphans();

        let _ = shell::commands::run_program("init", &[]);
        scheduler::yield_now();
    }
}

/// Feeds the watchdog and runs the housekeeping below every 500 ms.
///
/// Upstream EspressoOS also toggled an LED on GPIO 2 here. On the Waveshare
/// ESP32-S3-LCD-1.47B GPIO 2 is a header pin (BRD-001), so the toggle drove a
/// 1 Hz square wave into whatever was wired to it; it was removed in core-log
/// entry 78, and the visible heartbeat is now the RGB bead's
/// (drivers::statusled).
fn heartbeat_task(_arg: usize) {
    loop {
        drivers::watchdog::feed();

        // Deferred chain freeing also runs here, not only in the net task.
        // The net task is where deletions come from, but it only exists once the
        // radio is up, and a `rm` typed at the serial console with no WiFi must
        // still release its clusters. This task always runs.
        crate::fs::fat32::service_pending_frees(20);

        // GNSS time is offered here for the same reason, and this is the only
        // place it works. The offer used to live in `transport::pump`, which the
        // net task calls behind `if associated && have_ip`, and the net task does
        // not even reach its main loop without a successful association: it spins
        // waiting for one first. So on a board with no credentials the receiver's
        // clock was never read and wall time sat at 1970, which defeats RNS-013 --
        // time available at boot with no network. Offering it from the heartbeat
        // costs a few I2C reads twice a second and happens whether or not the
        // radio is up. The clock ladder ranks GpsFix above Ntp, so a later SNTP
        // reply cannot displace a fix, and `submit_time` itself ignores a repeat
        // of the same second, so this cannot fight the correction in progress.
        crate::drivers::gps::submit_time();

        sleep_ms(HEARTBEAT_MS);
    }
}

fn sleep_ms(ms: u64) {
    let inicio = arch::xtensa::timer::uptime_ms();
    while arch::xtensa::timer::uptime_ms().saturating_sub(inicio) < ms {
        session::poll_uart_signals();
        // Sampled here, not once per sleep: the heartbeat's period is 500 ms
        // and a press on this board measured as short as 90 ms, so a sample
        // per period would miss real presses. This loop runs whenever the
        // heartbeat is idle, which is most of the time, and the poll is one
        // register read plus arithmetic.
        drivers::button::poll();
        scheduler::yield_now();
    }
}

/// Whether the file open at `fd` is byte-for-byte `want`, read from wherever its
/// offset currently sits.
///
/// The caller checks the length first, so this only has to walk it. 512 bytes at a
/// time: the boot task's stack has to hold this, and the alternative -- one buffer the
/// size of the biggest binary -- would be 16 KB of it.
fn content_matches(fd: vfs::Fd, want: &[u8]) -> bool {
    let mut off = 0usize;
    let mut buf = [0u8; 512];
    while off < want.len() {
        let n = match vfs::read(fd, &mut buf) {
            // Short of `want` and out of file: a mismatch, not a match by exhaustion.
            Ok(0) => return false,
            Ok(n) => n,
            Err(_) => return false,
        };
        let end = off + n;
        if end > want.len() || buf[..n] != want[off..end] {
            return false;
        }
        off = end;
    }
    true
}

fn install_userland() {
    if userland_bin::USERLAND_BINARIES.is_empty() {
        println!("[kernel] userland not embedded");
        return;
    }

    let _ = vfs::mkdir("/bin");

    let mut n = 0u32;
    for (name, bytes) in userland_bin::USERLAND_BINARIES {
        let path = alloc::format!("/bin/{}", name);

        let mut match_exists = false;
        let read_flags = vfs::OpenFlags(vfs::OpenFlags::RDONLY.0);
        if let Ok(fd) = vfs::open(&path, read_flags) {
            // Length first because it is free and rules out most of the work -- but
            // length was the ENTIRE test, and it is blind to every change that does not
            // move it, which is most of them. Changing list("/") to list(".") in ls.rs
            // builds a 13440-byte binary either way (measured, both ways), so /bin/ls
            // went on running the previous build across reflash after reflash. EspFs
            // persists, so "for now" meant "until someone erases the flash".
            //
            // A deployer that silently ships the last build is worse than one that
            // always rewrites: it makes every test downstream a test of the wrong code,
            // and says nothing.
            let size_ok = vfs::get_inode(fd)
                .map(|i| i.size() == bytes.len() as u64)
                .unwrap_or(false);
            match_exists = size_ok && content_matches(fd, bytes);
            let _ = vfs::close(fd);
        }

        // The diagnostic forced-redeploy that lived here has done its job: two boots of
        // rewriting all twelve binaries showed every one passing read-back verification
        // and never triggered a compaction. The write path is exonerated. Leaving it on
        // was actively harmful -- it appended ~180 KB to the log every boot, marching the
        // active half toward the compaction that is the remaining suspect.
        // One binary is a bounded step: a full rewrite on a fresh espfs is a
        // couple of thousand erase-and-write calls, and no single one of them
        // may be what the watchdog sees as a stall. Only a rewrite feeds: the
        // up-to-date path is a read and a compare per binary, which is bounded
        // as a whole and would otherwise inflate the feed count by the size of
        // the userland set on every boot.
        if match_exists {
            continue;
        }
        drivers::watchdog::feed();

        let _ = vfs::unlink(&path);

        let flags = vfs::OpenFlags(
            vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::TRUNC.0,
        );
        match vfs::open(&path, flags) {
            Ok(fd) => {
                // The write result used to be discarded. A short write -- a record that
                // did not fit, a NoSpace after a compaction -- left the binary truncated
                // and still logged "Deployed", and a truncated ELF is exactly the kind
                // of thing that loads far enough to jump into and then wanders off into
                // an instruction that neither faults nor returns.
                let wrote = vfs::write(fd, bytes);
                let _ = vfs::close(fd);
                match wrote {
                    Ok(w) if w == bytes.len() => {}
                    Ok(w) => {
                        println!(
                            "[kernel] ERROR: /bin/{} short write: {} of {} bytes -- removing",
                            name, w, bytes.len()
                        );
                        let _ = vfs::unlink(&path);
                        continue;
                    }
                    Err(e) => {
                        println!("[kernel] ERROR: /bin/{} write failed: {:?} -- removing", name, e);
                        let _ = vfs::unlink(&path);
                        continue;
                    }
                }

                // Read it straight back. If what the filesystem returns now is not what
                // was just written, the file on flash is corrupt, and running it would
                // hang or fault. Better to find that here, loudly, at boot, than to hand
                // load_elf a bad image. Removing it turns a silent hang into an honest
                // "command not found".
                let verified = match vfs::open(&path, read_flags) {
                    Ok(vfd) => {
                        let ok = vfs::get_inode(vfd)
                            .map(|i| i.size() == bytes.len() as u64)
                            .unwrap_or(false)
                            && content_matches(vfd, bytes);
                        let _ = vfs::close(vfd);
                        ok
                    }
                    Err(_) => false,
                };
                if !verified {
                    println!(
                        "[kernel] ERROR: /bin/{} FAILED read-back verification -- removing. \
                         The write reached flash wrong; this is the deploy corruption.",
                        name
                    );
                    let _ = vfs::unlink(&path);
                    continue;
                }

                n += 1;
                println!(
                    "[kernel] Deployed /bin/{} ({} bytes) to EspFs [verified]",
                    name,
                    bytes.len()
                );
            }
            Err(e) => println!("[kernel] warning: install {} failed: {:?}", path, e),
        }
    }
    if n > 0 {
        println!(
            "[kernel] userland: {} binaries installed/updated in EspFs",
            n
        );
    } else {
        println!("[kernel] userland: all binaries are up to date in EspFs");
    }

    // LFS 13.1 canonical /bin symlinks ([ -> test, gunzip/zcat -> gzip, lastb -> last, egrep/fgrep -> grep)
    for (link, target) in [
        ("/bin/[", "/bin/test"),
        ("/bin/gunzip", "/bin/gzip"),
        ("/bin/zcat", "/bin/gzip"),
        ("/bin/lastb", "/bin/last"),
        ("/bin/egrep", "/bin/grep"),
        ("/bin/fgrep", "/bin/grep"),
    ] {
        let _ = vfs::symlink(target, link);
    }
}

fn init_etc_files() {
    let _ = vfs::mkdir("/etc");

    // /etc/rc es PROPIEDAD DEL SISTEMA: se REESCRIBE en cada boot (CREATE|WRONLY|TRUNC),
    // versionado con la imagen. La lección de /etc/passwd fue que seed-if-absent deja
    // copias obsoletas vivas tras el reflasheo (aquella traía root:root); por eso el rc
    // del sistema se sobreescribe, no se siembra-si-falta. El hook editable del usuario
    // es /etc/rc.local, que este kernel NUNCA escribe: si existe, es porque el usuario
    // lo creó (mismo principio que /etc/passwd). La última línea del rc lo invoca; si no
    // existe, sh imprime "sh: cannot open /etc/rc.local" y el arranque sigue — esa línea
    // es, de paso, cómo el usuario descubre que el hook existe.
    if let Ok(fd) = vfs::open(
        "/etc/rc",
        vfs::OpenFlags(
            vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
        ),
    ) {
        let rc_content = b"# EspressoOS Startup Script (system-owned, rewritten every boot)\n/bin/echo [rc] System started!\nsh /etc/profile\nsh /etc/rc.local\n";
        let _ = vfs::write(fd, rc_content);
        let _ = vfs::close(fd);
    }

    if vfs::mount::resolve("/etc/rc.local").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/rc.local",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"# EspressoOS User Startup Hook (/etc/rc.local)\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/hostname").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/hostname",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            // The prompt shows this, with PS1's `\h` semantics: everything
            // before the first dot. `esp32s3` is the operator's choice; it names
            // the chip family, and on a board whose whole identity is that chip
            // the hostname is one more place to say so rather than to invent a
            // second name for the same thing.
            let _ = vfs::write(fd, b"esp32s3\n");
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/profile").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/profile",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"# EspressoOS Default System Profile (/etc/profile)\nexport PATH=/bin:/sbin\nexport OS=EspressoOS\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/crontab").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/crontab",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"# EspressoOS Scheduled Tasks Table (/etc/crontab)\n# interval_sec command\n60 /bin/wdt ping\n300 /bin/sntp\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/hosts").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/hosts",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"# EspressoOS Static Host Table (/etc/hosts)\n127.0.0.1 localhost\n192.168.4.1 espressoos\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/resolv.conf").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/resolv.conf",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"# EspressoOS DNS Configuration (/etc/resolv.conf)\nnameserver 8.8.8.8\nnameserver 1.1.1.1\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/os-release").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/os-release",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"NAME=\"EspressoOS\"\nID=espressoos\nPRETTY_NAME=\"EspressoOS 0.2.0-dev (ESP32-S3 Xtensa LX7)\"\nVERSION=\"0.2.0-dev\"\nVERSION_ID=\"0.2.0\"\nARCH=\"xtensa\"\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/issue").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/issue",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"EspressoOS 0.2.0-dev (\\n) (\\l)\n\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/group").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/group",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"root:x:0:\ndaemon:x:1:\nbin:x:2:\nsys:x:3:\nadm:x:4:\nwheel:x:10:root,youareme\nusers:x:100:youareme\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/shells").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/shells",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(fd, b"/bin/sh\n/bin/bash\n");
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/etc/fstab").is_err() {
        if let Ok(fd) = vfs::open(
            "/etc/fstab",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"# /etc/fstab: static file system information\n/dev/flash0 /        espfs    defaults 0 0\n/dev/flash1 /mnt/lfs littlefs defaults 0 0\nramfs       /tmp     tmpfs    defaults 0 0\nramfs       /run     tmpfs    defaults 0 0\nprocfs      /proc    procfs   defaults 0 0\nsysfs       /sys     sysfs    defaults 0 0\ndevfs       /dev     devfs    defaults 0 0\n",
            );
            let _ = vfs::close(fd);
        }
    }

    // LFS 13.1 §7.6: /etc/mtab -> /proc/self/mounts symbolic link
    if let Ok(meta) = vfs::lstat("/etc/mtab") {
        if meta.kind != 4 {
            let _ = vfs::unlink("/etc/mtab");
        }
    }
    let _ = vfs::symlink("/proc/self/mounts", "/etc/mtab");

    let seed_if_missing = |path: &str, content: &[u8]| {
        if vfs::mount::resolve(path).is_err() {
            if let Ok(fd) = vfs::open(
                path,
                vfs::OpenFlags(
                    vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
                ),
            ) {
                let _ = vfs::write(fd, content);
                let _ = vfs::close(fd);
            }
        }
    };

    seed_if_missing(
        "/etc/nsswitch.conf",
        b"# /etc/nsswitch.conf (LFS 13.1)\npasswd: files\ngroup: files\nhosts: files dns\n",
    );
    seed_if_missing(
        "/etc/locale.conf",
        b"LANG=C.UTF-8\n",
    );
    seed_if_missing(
        "/etc/inputrc",
        b"# /etc/inputrc (LFS 13.1)\nset horizontal-scroll-mode Off\nset meta-flag On\nset input-meta On\nset convert-meta Off\nset output-meta On\nset bell-style none\n",
    );
    seed_if_missing(
        "/etc/network.conf",
        b"# EspressoOS Network Configuration (/etc/network.conf)\nIFACE=wlan0\nMODE=dhcp\nHOSTNAME=esp32s3\n",
    );
    seed_if_missing(
        "/etc/services.conf",
        b"# Enabled Micro-Systemd units at boot (one unit per line)\nsyslog.service\n",
    );
    seed_if_missing(
        "/etc/adjtime",
        b"0.0 0 0.0\n0\nUTC\n",
    );
    seed_if_missing(
        "/etc/timezone",
        b"UTC\n",
    );
    seed_if_missing(
        "/etc/tmpfiles.d/tmp.conf",
        b"# /etc/tmpfiles.d/tmp.conf (LFS 13.1-systemd)\nd /tmp 1777 root root -\nd /var/tmp 1777 root root -\nd /run/lock 0755 root root -\nd /run/systemd 0755 root root -\n",
    );
    seed_if_missing(
        "/etc/protocols",
        b"# /etc/protocols (LFS 13.1 Iana-Etc subset)\nip\t0\tIP\nicmp\t1\tICMP\ntcp\t6\tTCP\nudp\t17\tUDP\nipv6\t41\tIPv6\n",
    );
    seed_if_missing(
        "/etc/services",
        b"# /etc/services (LFS 13.1 Iana-Etc subset)\nssh\t\t22/tcp\ndomain\t\t53/udp\ndomain\t\t53/tcp\nhttp\t\t80/tcp\nntp\t\t123/udp\nhttps\t\t443/tcp\nsyslog\t\t514/udp\n",
    );

    seed_if_missing(
        "/etc/services.d/syslog.service",
        b"[Unit]\nDescription=EspressoOS Kernel & System Logger\n\n[Service]\nType=oneshot\nExecStart=/bin/logger -t systemd boot-journal-online\nRestart=no\n\n[Install]\nWantedBy=multi-user.target\n",
    );
    seed_if_missing(
        "/etc/services.d/cron.service",
        b"[Unit]\nDescription=Periodic Command Scheduler\nAfter=syslog.service\nRequires=syslog.service\n\n[Service]\nExecStart=/bin/cron\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n",
    );
    seed_if_missing(
        "/etc/services.d/sntp.service",
        b"[Unit]\nDescription=SNTP Clock Synchronization\nAfter=syslog.service\n\n[Service]\nType=oneshot\nExecStart=/bin/sntp\nRestart=no\n\n[Install]\nWantedBy=multi-user.target\n",
    );
    seed_if_missing(
        "/etc/services.d/httpd.service",
        b"[Unit]\nDescription=Embedded HTTP Server (:80)\nAfter=syslog.service\nRequires=syslog.service\n\n[Service]\nExecStart=/bin/httpd\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
    );
    seed_if_missing(
        "/etc/services.d/ble.service",
        b"[Unit]\nDescription=BLE Advertising Daemon\nAfter=syslog.service\n\n[Service]\nExecStart=/bin/ble adv on\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n",
    );

    if vfs::mount::resolve("/var/log/messages").is_err() {
        if let Ok(fd) = vfs::open(
            "/var/log/messages",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"[system] EspressoOS syslog service initialized\n",
            );
            let _ = vfs::close(fd);
        }
    }

    if vfs::mount::resolve("/var/log/dmesg").is_err() {
        if let Ok(fd) = vfs::open(
            "/var/log/dmesg",
            vfs::OpenFlags(
                vfs::OpenFlags::CREATE.0 | vfs::OpenFlags::WRONLY.0 | vfs::OpenFlags::TRUNC.0,
            ),
        ) {
            let _ = vfs::write(
                fd,
                b"[boot] EspressoOS kernel initialized\n[boot] VFS mounted: /dev, /, /tmp, /proc, /sys, /mnt\n[boot] Userland applications ready\n",
            );
            let _ = vfs::close(fd);
        }
    }

    // Never seed /etc/passwd, and never remove one. drivers/ssh/auth.rs answers
    // password logins ONLY from this file, with no compiled-in fallback, so a board
    // without it cannot be reached over SSH at all -- which is the safe default for
    // a fresh image, and why the console is the provisioning path.
    //
    // Seeding it was previously forbidden because the compiled credential was the
    // fallback and a seeded file would shadow it. Now the reason is the opposite and
    // stronger: a seeded default would be a working account on every board that
    // nobody chose. Say what the state is, and how to fix it, without suggesting
    // anything that would remove access.
    if vfs::mount::resolve("/etc/passwd").is_ok() {
        println!("[kernel] SSH password login: enabled from /etc/passwd");
    } else {
        println!(
            "[kernel] SSH password login: DISABLED, no /etc/passwd. \
             Provision from this console with 'useradd' or 'passwd', or log in by key"
        );
    }
    if vfs::mount::resolve("/etc/authorized_keys").is_ok() {
        println!(
            "[kernel] NOTICE: /etc/authorized_keys exists and enables SSH public-key authentication"
        );
    }

    let slot = crate::ota::active_slot();
    let state = crate::ota::get_state().unwrap_or(crate::ota::OtaImgState::Undefined);
    println!("[kernel] OTA boot slot: {:?}, state: {:?}", slot, state);
    if state == crate::ota::OtaImgState::PendingVerify {
        println!(
            "[kernel] NOTICE: candidate image in PendingVerify state; run 'ota mark-valid' to confirm"
        );
    }
}
