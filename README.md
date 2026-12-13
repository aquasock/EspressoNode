# EspressoOS — A `no_std` Unix-like Operating System in Rust for ESP32-S3

[![Rust Version](https://img.shields.io/badge/Rust-Xtensa%20(esp)-orange?logo=rust)](https://github.com/esp-rs/rust)
[![Target Platform](https://img.shields.io/badge/Platform-ESP32--S3%20LCD%201.47B-blue?logo=espressif)](https://www.espressif.com/en/products/socs/esp32-s3)
[![License](https://img.shields.io/badge/License-GPLv3-blue)](LICENSE)
[![Status](https://img.shields.io/badge/Status-Interactive%20shell%20%2B%20WiFi%20%2B%20SSH%20on%20hardware-brightgreen)](#2-status--running-on-hardware)
[![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/JorgeGBeltre/EspressoOS)


---

**EspressoOS** is a Unix-like operating system written from scratch in `no_std` Rust for the **Waveshare ESP32-S3-LCD-1.47B** (Xtensa LX7 dual-core, 16 MB external flash, 8 MB Octal PSRAM, and a fitted 172x320 ST7789 panel).

It operates under the Unix philosophy ("everything is a file"): preemptive multitasking with a handwritten Xtensa context switch, a Virtual File System (VFS) with `/dev`, `/proc`, `/sys`, `/run`, `/tmp`, and `/mnt/lfs` mount points, kernel device drivers reached through a unified `ioctl` pattern, an extended 50-call syscall ABI (`0..=49`), **ELF userland binaries executing from PSRAM** (relocated at load time to bypass LLVM's lack of PIC support for Xtensa and compacted at build time), a Wi-Fi and TCP/IP stack (`esp-wifi` + `smoltcp`), an **SSH-2.0 server**, a BLE advertiser, declarative Micro-Systemd service supervision (`/bin/init` + `/bin/systemctl` + `journalctl`/`coredumpctl`), interactive shells over the serial console, SSH, the on-board panel and Reticulum, and **pseudoterminals** with a kernel line discipline and full job control (`^C`, `^Z`, `SIGCONT`, `SIGWINCH`).

All runtime output and shells are in **English**, identifying the system as **EspressoOS** (SSH ident `SSH-2.0-EspressoOS_0.1`, BLE advertising name `EspressoOS`).

---

## Table of Contents

- [1. Hardware Target](#1-hardware-target)
- [2. Status — Running on Hardware](#2-status--running-on-hardware)
- [3. Architecture by Subsystem](#3-architecture-by-subsystem)
  - [3.1 Boot Sequence](#31-boot-sequence)
  - [3.2 Memory Architecture (Heap, PSRAM Exec Pool, Stacks & Protection)](#32-memory-architecture-heap-psram-exec-pool-stacks--protection)
  - [3.3 Scheduler, Processes & Signals](#33-scheduler-processes--signals)
  - [3.4 Syscall ABI (Full Table)](#34-syscall-abi-full-table)
  - [3.5 Virtual File System (VFS), /dev, /proc, /sys, Pipes & Sockets](#35-virtual-file-system-vfs-dev-proc-sys-pipes--sockets)
  - [3.6 Device Drivers & ioctl Bus Pattern](#36-device-drivers--ioctl-bus-pattern)
  - [3.7 Authentication System & passwd Command](#37-authentication-system--passwd-command)
  - [3.8 Userland, ELF Loader & /bin/sh Shell](#38-userland-elf-loader--binsh-shell)
  - [3.9 Terminal Stack: Pseudoterminals, Panel Console & Job Control](#39-terminal-stack-pseudoterminals-panel-console--job-control)
- [4. Build & Flash Guide](#4-build--flash-guide)
- [5. Complete Command Reference](#5-complete-command-reference)
- [6. The Shells — Prompts, Redirection, Pipes & Sessions](#6-the-shells--prompts-redirection-pipes--sessions)
- [7. Repository Structure](#7-repository-structure)
- [8. Memory Map & Partition Table](#8-memory-map--partition-table)
- [9. Known Issues & Technical Debt](#9-known-issues--technical-debt)
- [10. Changelog & Implementation History](#10-changelog--implementation-history)
- [License](#license)
- [Contact](#contact)
- [Support](#support)
---

## 1. Hardware Target

| Item | Value |
| :--- | :--- |
| Board | Waveshare ESP32-S3-LCD-1.47B (ESP32-S3, 16 MB flash, 8 MB Octal PSRAM) |
| CPU | Xtensa LX7 dual-core (ProCpu + AppCpu), max frequency `CpuClock::max()` |
| Flash | 16 MB external SPI NOR |
| PSRAM | 8 MB Octal (`octal-psram`) — requires a release build (`--release`) |
| Console | Native USB Serial/JTAG (`303a:1001`), no UART bridge fitted |
| Display | ST7789 172x320 on SPI3 (SCLK 40, MOSI 45, CS 42, DC 41, RST 39, column offset 34) |
| Input | BLE HID keyboard as the panel's seat keyboard; GPIO 0, 2-11, 43, 44 on header U2 |
| Radio | 2.4 GHz Wi-Fi (STA mode) + Bluetooth Low Energy (BLE) via `esp-wifi` |
| Toolchain | Espressif `esp` Rust toolchain (`xtensa-esp32s3-none-elf`), `esp-hal 0.23.1`, `espflash 3.3.0` |

> Note on serial port: the console is the ESP32-S3's native USB Serial/JTAG, and `kernel/Cargo.toml` selects `jtag-serial` in `esp-println`. There is no UART bridge on this board, so `uart` is not the path here — `esp-println` admits exactly one of `jtag-serial`, `uart` or `auto`, and this tree takes the first. Asserting DTR on the port resets the chip, which is why a raw `termios` open that leaves DTR alone does not.

---

## 2. Status — Running on Hardware

EspressoOS boots and executes on physical ESP32-S3 hardware. The system acquires an IP address via DHCP over Wi-Fi, accepts SSH connections, and drives interactive shells over serial and network connections.

### Hardware-Verified Capabilities

- **Compilation & Linking**: Clean compilation in `--release` mode for `xtensa-esp32s3-none-elf`, and **553 host unit tests passing** across 11 harnesses (`python3 tools/tests/run_all.py`).
- **Kernel Boot**: HAL initialization, 128 KB SRAM internal heap, VFS mounts (`/` EspFs on flash, `/tmp` and `/run` ramfs in RAM, `/mnt/lfs` LittleFs on NOR flash, `/dev` devfs, `/proc` procfs, `/sys` sysfs), and Linux From Scratch (LFS 13.1) FHS symlinks (`/var/run -> /run`, `/var/lock -> /run/lock`, `/etc/mtab -> /proc/self/mounts`).
- **PSRAM Execution (PSRAM-Exec)**: 8 MB PSRAM carve-up with 2 MB reserved for userland execution (`0x42800000` on the instruction bus). Boot selftest verifies instruction execution in PSRAM returning code 42.
- **Preemptive Multitasking & Deterministic Scheduling**: Scheduler driven by SYSTIMER at 100 Hz, 50 ms quantum, and Model B in-ISR context switching. By default, the scheduler operates on Core 0 (ProCpu), ensuring deterministic, jitter-free timing for `esp-wifi` MAC/PHY interrupts and avoiding cross-core bus contention. Opt-in dual-core SMP dispatching is available via `--features smp`. Automatic reparenting of orphan processes to PID 1 (`init-sup`) and non-blocking zombie reaping with `waitpid` (`WNOHANG`), preventing PSRAM-Exec slot leaks.
- **Dynamic Userland ELFs**: Suite of **220 ELF binaries** (plus canonical `/bin` symlinks `[`, `gunzip`, `zcat`, `lastb`, `egrep`, `fgrep`) executing from PSRAM with `argv` support, 32-slot pool, build-time `PT_LOAD` + `SHF_ALLOC` ELF compaction (`61.32%` of the 4 MB `factory` partition), and load-time relocation without requiring Position Independent Code (PIC).
- **Wi-Fi + TCP/IP Stack**: Station (STA) mode, DHCP client, and active TCP/IP stack (`smoltcp`). Runtime Wi-Fi scan, connect, and disconnect. Credential persistence in flash NVS sector 0 (`0x0000_9000`).
- **Hardened SSH-2.0 Server**: Server supporting curve25519-sha256, ssh-ed25519, and chacha20-poly1305@openssh.com.
  - **Persistent Host Key**: Unique Ed25519 host key generated via hardware TRNG on first boot and persisted to NVS flash sector 1 (`0x0000_A000`, `ESHK` format).
  - **Public-Key Authentication**: Supports OpenSSH `ssh-ed25519` keys in `/etc/authorized_keys` with constant-time cryptographic verification (`ct_eq`).
  - **Connection Resilience**: 60s authentication deadline, 300s session idle timeout, and clean TCP socket teardown on remote FIN/RST (`CloseWait`).
- **`passwd` Command & Dedicated KDF**: Userland application `/bin/passwd` creates or updates `/etc/passwd` in persistent flash storage (EspFs) using a formal Key Derivation Function: **PBKDF2-HMAC-SHA256 (RFC 8018)** with 1,000 iterations and a 16-byte hardware TRNG salt (`$pbkdf2-sha256$i=1000$<salt-hex>$<hash-hex>`), with constant-time verification (`ct_eq`) and backward compatibility for legacy hashes.
- **Persistent EspFs & LittleFs Filesystems & VFS**: Log-structured `EspFs` on `/` (7.8 MB NOR flash) and hierarchical `LittleFs` auto-mounted on `/mnt/lfs` (60 KB NOR flash @ `0x0001_1000`, `ELFS` header + IEEE CRC32), both verified surviving physical hardware reboots (`RTC_SW_SYS_RST`) with symlinks, POSIX DAC modes, atomic rename, `chroot` root confinement, and advisory `flock`.
- **Micro-Systemd Supervision (`/bin/init` & `/bin/systemctl`)**: Declarative `.service` unit parsing under `/etc/services.d/` with Kahn DAG topological startup ordering, `systemd-tmpfiles --create` boot initialization, `Type=simple|oneshot` lifecycle management, exponential restart backoff, live runtime control over `/run/init.ctl`, and companion observability utilities (`journalctl`, `hostnamectl`, `timedatectl`, `localectl`, `systemd-analyze`, `coredumpctl`).
- **Persistent Userland Fault Coredumps (`ECDP`)**: Non-fatal userland CPU exceptions inside PSRAM-Exec `ITEXT` capture 64-byte CRC32-protected `ECDP` crash records into the NOR `coredump` partition (`0x00FF_0000`, exposed via `/proc/coredump` and `/bin/coredumpctl`) and terminate only the faulting process (`128 + sig`) without panicking the kernel.
- **Hardware Cryptography & TRNG**: Drivers `/dev/sha0` exposing the hardware SHA-256 accelerator, and `/dev/random` + `/dev/urandom` streaming entropy from the on-chip True Random Number Generator.
- **Power Management & Reboot**: Driver `/dev/power` with working software reboot.
- **BLE Advertising & HID Input**: Beacon advertisement as `EspressoOS` via `/bin/ble`, and the panel's BLE HID keyboard decoded into the key ring with the arrow keys carried as ANSI escape sequences.
- **Terminal Stack & Job Control**: `/dev/ptmx` and `/dev/pts/N` with a kernel line discipline (erase, kill, echo, `ISIG`, `MAX_CANON`), blocking reads that report end of file on close, `TC_WINSIZE` geometry from the client, the panel or nobody, `isatty`, and foreground process groups. `^C`, `^\`, `^Z`, `SIGCONT` and `SIGWINCH` are verified over SSH and Reticulum, which both run on an attached pty; the panel's session console delivers interrupt characters through the same `SessionChannel` path, though the panel has no size to change and so never raises `SIGWINCH`.
- **Panel Console (`seat0`)**: The fitted 172x320 ST7789 driven as the machine's own seat — 30 text rows over a 64-row scroll ring, a parallel colour plane, UTF-8 and ANSI CSI decoding (SGR, `ESC[K`, cursor left/right/up), and wrapped-line redraws that return to the first row the logical line occupied.
- **Interactive over Reticulum**: `rnsh` with no command serves `/bin/sh` over a Reticulum link on an attached pseudoterminal, with working arrows, `^C`, `^Z` and the client's window size.

> **Verified execution example on hardware (`ping` ICMP):**
> ```text
> esp32s3:~$ ping 192.168.2.1
> PING 192.168.2.1 (ICMP Echo Request)...
> 64 bytes from 192.168.2.1: icmp_seq=0 time=21 ms
> 64 bytes from 192.168.2.1: icmp_seq=1 time=18 ms
> 64 bytes from 192.168.2.1: icmp_seq=2 time=4 ms
> 64 bytes from 192.168.2.1: icmp_seq=3 time=57 ms
> 
> --- 192.168.2.1 ping statistics ---
> 4 packets transmitted, 4 received, 0% packet loss
> ```

### Partial or Feature-Gated Capabilities

- **I2C (`/dev/i2c0`) & SPI (`/dev/spi0`)**: Master drivers and `ioctl` interface implemented and verified on open bus.
- **Light Sleep**: Removed (`power sleep` no longer exists). esp-hal's `rtc.sleep_light()` hangs the CPU on this hardware/HAL generation; `power deep-sleep` and `power reboot` cover the same use cases without that risk.
- **Dual-Core Execution (SMP — `--features smp`)**: The physical ESP32-S3 SoC contains two Xtensa LX7 cores (ProCpu and AppCpu). By default, EspressoOS executes in uniprocessor mode on ProCpu to guarantee real-time Wi-Fi responsiveness and eliminate spinlock bus contention across shared peripherals. Dual-core execution is fully implemented and can be compiled in with `cargo run --release --features smp`.
- **Hardware Memory Protection (PMS — `--features pms`)**: Baseline memory isolation (32-slot PSRAM-Exec execution pools, stack watermarking with canary bounds checking, and syscall argument validation) is active by default. The ESP32-S3 hardware Peripheral & Memory Protection Unit (PMS) is feature-gated to avoid cross-world permission traps during zero-copy DMA transfers; enabling `--features pms` activates DRAM0/IRAM0 violation monitors and enables `pms world1` W^X execution enforcement.
- **littlefs**: Persistent hierarchical NOR flash filesystem in `kernel/src/fs/littlefs/mod.rs` backed by the 60 KB auxiliary NOR flash region (`0x0001_1000..0x0002_0000`, `ELFS` header + IEEE CRC32 integrity verification) and mounted at `/mnt/lfs`.

---

## 3. Architecture by Subsystem

Module tree declared in `kernel/src/main.rs`: `arch`, `coredump`, `drivers`, `fs`, `klog`, `mm`, `ota`, `prelude`, `scheduler`, `session`, `shell`, `syscall`, `vfs`, `wifi_credentials`.

### 3.1 Boot Sequence

Entry point located in `kernel/src/main.rs` (`#[esp_hal::main] fn main() -> !`):

1. **HAL Init**: `esp_hal::init` at max clock frequency (`CpuClock::max()`) and 8 MB Octal PSRAM initialization.
2. **PSRAM Carve-up**: 2 MB reserved at the PSRAM base for the userland executable slot pool (`psram_exec::set_data_base`). Remaining ~6 MB added to kernel heap (`mm::heap::add_psram`).
3. **PSRAM-Exec Verification**: Instruction mapping (`map_instruction`) and `selftest()` execution, copying a `movi a2, 42 / ret` template into a slot, syncing caches, and asserting return value 42.
4. **Core Driver Init**: Power management (`power`), UART (`uart`), interrupts (`arch::xtensa::interrupts::init`).
5. **VFS Mounts**:
   - Mount `/dev` (devfs).
   - Mount root `/` from NOR flash (`EspFs::mount()`). Falls back to `ramfs` if EspFs is unformatted or corrupt.
   - Mount `/tmp` (ramfs, `0o1777`), `/run` (ramfs), `/proc` (procfs), `/sys` (sysfs), `/mnt` (ramfs), and `/mnt/lfs` (`LittleFs` on NOR flash).
6. **PID 0 File Descriptor Table**: Seed `/dev/console` for standard streams (fd 0, 1, 2).
7. **Userland Deployment**: `install_userland()` inspects all 210 compacted embedded binaries, deploys or updates `/bin/*` on EspFs, and creates canonical `/bin` symlinks (`[`, `gunzip`, `zcat`, `lastb`, `egrep`, `fgrep`).
8. **System Files & CoreDump Setup**: `coredump::init()` scans `0x00FF_0000` for persisted `ECDP` fault records, and `init_etc_files()` seeds `/etc/rc`, canonical LFS 13.1 configuration files (`/etc/nsswitch.conf`, `/etc/locale.conf`, `/etc/inputrc`, `/etc/services.conf`, `/etc/adjtime`, `/etc/timezone`, `/etc/protocols`, `/etc/services`, `/etc/tmpfiles.d/tmp.conf`), declarative `.service` units under `/etc/services.d/`, and FHS symlinks (`/var/run -> /run`, `/var/lock -> /run/lock`, `/etc/mtab -> /proc/self/mounts`). If `/etc/passwd` exists, the kernel logs a warning noting custom SSH credentials are active.
9. **I2C and SPI Init**: Initialize `I2C0` and `SPI2`.
10. **Scheduler & Supervisor Bring-up**: Task creation:
    - `idle` (TID 0): System idle task.
    - `init-sup`: Supervisor task spawning `/bin/init` (which runs `/bin/sh`).
    - `heartbeat`: Blinks GPIO2 LED at 1 Hz as visual multitasking proof.
    - `net`: Network management task (`smoltcp` & Wi-Fi) with 24 KB stack.
11. **SYSTIMER & Scheduler Launch**: SYSTIMER started at 100 Hz, transferring execution to `scheduler::run()`.

---

### 3.2 Memory Architecture (Heap, PSRAM Exec Pool, Stacks & Protection)

Memory layout defined in `kernel/src/prelude.rs` (`layout`).

- **Kernel Heap** (`kernel/src/mm/heap.rs`): Uses `esp_alloc::HEAP` combining 128 KB internal SRAM and ~7 MB external PSRAM. Heap stats are exposed via `/bin/free` and `/proc/meminfo`.
- **PSRAM Executable Slot Pool** (`kernel/src/mm/psram_exec.rs`): Reserved 1 MB region split into:
  - 1 MB text region (mapped on the instruction bus at `0x42800000`).
  - 1 MB data region, directly above the text half in physical PSRAM.
  - Assigned as 32 independent slots of 32 KB each (32 KB ITEXT + 32 KB UDATA per slot). Managed via lock-free atomic bitmasks (`AtomicU32`).
  - Code is written through data alias and executed through instruction bus alias, maintaining cache coherence via `Cache_WriteBack_All` and `Cache_Invalidate_ICache_All`.
- **Memory Model & Architecture (NOMMU)**:
  - Operates on a single flat physical address space without MMU virtual paging.
  - Task stacks are dynamically allocated from the kernel heap and monitored for stack overflow via the hardware `ASSIST_DEBUG` peripheral (`core_0_sp_min` and `core_0_sp_max` registers).
  - Task stacks are painted with `0xDEADBEEF` at creation; `stack_high_water()` monitors peak stack usage, requiring at least a 25% free margin.
  - **PSRAM-Exec Slot Isolation**: 32 independent slots of 32 KB in PSRAM enforce execution boundaries for userland ELF binaries.
  - **Syscall Pointer Validation**: The `validate_user(ptr, len)` routine validates every pointer crossing the syscall boundary, guaranteeing user processes can only read and write within their designated stack range or their process PSRAM data slot.
- **Hardware PMS (Experimental)** (`kernel/src/mm/mpu.rs`):
  - Optional feature gated under `--features pms` for experimenting with Permission Management System / World Controller privilege separation.
- **Stack Configurations**:
  - General task stack size: 16 KB.
  - Network task (`net`) stack size: 24 KB.

---

### 3.3 Scheduler, Processes & Signals

- **Multitasking Scheduler** (`kernel/src/scheduler/mod.rs`):
  - Strategy: Priority-aware selection where the ready task with the highest priority is dispatched first, with Round-Robin fairness among tasks of identical priority.
  - Core Execution Model:
    - **Default (Single-Core ProCpu)**: The scheduler binds tasks to `Core 0` (ProCpu), ensuring deterministic, jitter-free timing for `esp-wifi` MAC/PHY interrupts and avoiding spinlock contention on memory-mapped peripheral registers.
    - **Dual-Core SMP (`--features smp`)**: Boots both ProCpu and AppCpu, assigning per-core idle loops and distributing ready userland processes across both cores.
  - Preemption: SYSTIMER generates 100 Hz ticks (10 ms). Quantum is set to 5 ticks (50 ms).
  - Context Switch (Model B): ISR frame dispatcher modifies the saved register frame (`save_frame`) in-place, swapping current and next task frame pointers.
- **Process Management** (`kernel/src/scheduler/process.rs`):
  - `Process` structure holds `pid`, `parent_pid`, `pgid`, `session_id`, `uid`, `gid`, `umask` (default `0o022`), `nice` (`-20..=19`, default `0` mapped to scheduler priority `20`), `main_task`, state, working directory `cwd`, chroot root `root_dir`, file descriptor table (`FdTable`), signal handlers, and assigned PSRAM slot.
  - Reaping releases file descriptors, advisory `flock` entries, and returns the PSRAM slot to the pool. Orphaned processes are swept by `reap_orphans()`.
- **Signal Handling & TTY Job Control**:
  - Internal signal support for `SIGINT` (2), `SIGKILL` (9), `SIGTERM` (15), `SIGCONT` (18), and `SIGTSTP` (20), including negative-PID process group delivery (`kill(-pgid, sig)`) and foreground TTY group routing via `tcsetpgrp`.
  - User/kernel guard: Pending signals are dispatched in `check_signals` before returning to user mode, protecting kernel routines from corruption.

---

### 3.4 Syscall ABI (Full Table)

The system call ABI spans 50 syscalls (`0..=49` in `kernel/src/syscall/table.rs`, preserving backward compatibility across `0..=47`). Userland invokes the trap through a 6-register `#[unsafe(naked)] extern "C"` Windowed-ABI trampoline (`sys5`: `entry a1, 32; syscall; retw.n`), passing the syscall number in `a2`, up to five register arguments in `a3..a7` (with zero stack-passed arguments to prevent `a7` frame-pointer clobbers under `-C force-frame-pointers`), and returning the result in `a2`.

| Number | Syscall | Description |
| :--- | :--- | :--- |
| 0 | `Read` | Read from file descriptor |
| 1 | `Write` | Write to file descriptor |
| 2 | `Open` | Open or create file |
| 3 | `Close` | Close file descriptor |
| 4 | `Ioctl` | Device input/output control (`/dev/*`) |
| 5 | `Exit` | Terminate current process |
| 6 | `Spawn` | Load and execute ELF binary in slot |
| 7 | `Wait` | Wait for child process termination |
| 8 | `Seek` | Reposition file offset |
| 9 | `Mkdir` | Create directory |
| 10 | `Unlink` | Remove file |
| 11 | `Readdir` | Read directory entry |
| 12 | `UptimeMs` | System uptime in milliseconds |
| 13 | `Sbrk` | Query available free memory |
| 14 | `Yield` | Yield CPU execution |
| 15 | `Signal` | Register signal handler (sigaction) |
| 16 | `Kill` | Send signal to process |
| 17 | `Sigreturn` | Return from signal handler |
| 18 | `Socket` | Create network socket |
| 19 | `Bind` | Bind socket to address/port |
| 20 | `Listen` | Listen for socket connections |
| 21 | `Accept` | Accept incoming socket connection |
| 22 | `Connect` | Connect socket to remote address |
| 23 | `GetTimeOfDay` | Read system clock |
| 24 | `SetTimeOfDay` | Set system clock |
| 25 | `OtaState` | Query and manage OTA partitions |
| 26 | `Pipe` | Create unidirectional IPC pipe |
| 27 | `Dup2` | Duplicate file descriptor |
| 28 | `Chdir` | Change working directory |
| 29 | `Getcwd` | Get current working directory |
| 30 | `Getpgid` | Query process group ID |
| 31 | `Setpgid` | Set process group ID |
| 32 | `Getpid` | Get calling process ID |
| 33 | `Getppid` | Get parent process ID |
| 34 | `Stat` | Query 32-byte POSIX inode metadata (follows symlinks) |
| 35 | `Lstat` | Query 32-byte POSIX inode metadata without following final symlink |
| 36 | `Symlink` | Create symbolic link |
| 37 | `Readlink` | Read symbolic link target string |
| 38 | `Rename` | Atomically rename or move directory entry within a mount |
| 39 | `Chmod` | Update POSIX file mode bits (including sticky bit `0o1000`) |
| 40 | `Chown` | Update file owner `uid` and `gid` (`uid == 0`) |
| 41 | `Chroot` | Confine process root directory (`uid == 0`) |
| 42 | `Flock` | Acquire or release advisory file lock (`LOCK_SH`, `LOCK_EX`, `LOCK_NB`, `LOCK_UN`) |
| 43 | `Mount` | Dynamically mount `ramfs`/`tmpfs`, `procfs`, `sysfs`, or `littlefs` via `MountReq*` (`uid == 0`) |
| 44 | `Umount` | Unmount secondary mount point (`uid == 0`) |
| 45 | `Tcsetpgrp` | Set foreground process group ID on the active TTY session |
| 46 | `Getuid` | Query packed `(gid << 16) \| uid` credentials |
| 47 | `Setuid` | Set process `uid` and `gid` credentials |
| 48 | `Priority` | Query (`op=0`) or set (`op=1`) process `nice` priority (`-20..=19` ↔ scheduler `1..=40`; non-root restricted to own UID and non-decreasing nice) |
| 49 | `Umask` | Atomically set and return per-process file creation mode mask (`0o777`) |

---

### 3.5 Virtual File System (VFS), /dev, /proc, /sys, Pipes & Sockets

- **Core VFS Architecture** (`kernel/src/vfs/`): Represented by the `Inode` trait with 32-byte POSIX `StatMeta` (`mode`, `uid`, `gid`, `size`, `ino`, `nlink`, `kind`, `mtime`), cross-mount symlink resolution (`MAX_SYMLINKS = 8` loop detection), `chroot`-confined path normalization (`normalize_rooted`), parent-directory `w+x` (`0o3`) write authorization for non-root callers (`create`, `symlink`, `unlink`, `rename`), caller `umask` and `(uid, gid)` ownership assignment on new entries, sticky-bit (`0o1000`) unlink protection on shared directories, and advisory file locking (`flock`). Open flags include `RDONLY` (0x1), `WRONLY` (0x2), `RDWR` (0x3), `CREATE` (0x100), `APPEND` (0x200), `TRUNC` (0x400), and `EXCL` (0x800). Per-process file descriptor table supports up to 64 open files per process.
- **DevFs Nodes (`/dev`)**:
  - `/dev/null`, `/dev/zero`: Null and zero generators.
  - `/dev/console`, `/dev/tty`, `/dev/ttyS0`: Interactive console (UART or SSH session).
  - `/dev/log`: Kernel syslog sink forwarding entries to the 4 KB `klog` circular buffer and `/var/log/messages`.
  - `/dev/i2c0`: Master I2C bus node.
  - `/dev/spi0`: Master SPI bus node.
  - `/dev/wlan0`: Wi-Fi adapter control interface.
  - `/dev/sha0`: Hardware SHA-256 accelerator.
  - `/dev/power`: System power and reset controller.
  - `/dev/ble0`: Bluetooth Low Energy controller.
  - `/dev/gpio`: GPIO controller for pins 0..48.
  - `/dev/watchdog`: Hardware Watchdog Timer interface (`RWDT` stage 0, reset on timeout); feeding and configuration are root-only.
  - `/dev/pwm0`: LEDC hardware PWM controller (8 channels).
  - `/dev/adc0`: SAR ADC analog reader (10 channels, GPIO 1..10).
- **ProcFs Synthesized Files (`/proc`)**:
  - `/proc/uptime`: Uptime in milliseconds.
  - `/proc/meminfo`: Memory usage breakdown (SRAM heap, PSRAM heap, PSRAM exec slots).
  - `/proc/swaps`: System swap partition configuration, allocation metrics, and zero-swap usage reporting.
  - `/proc/misc`: Miscellaneous system drivers, watchdog hooks, and hardware auxiliary interfaces.
  - `/proc/stacks`, `/proc/tasks`: Complete kernel task listing, states, and stack watermarks.
  - `/proc/net/sockets`: Active network socket table.
  - `/proc/watchdog`: Watchdog enabled status, hardware mode, timeout, feed count, and boot reset reason.
  - `/proc/devices`: Registered character and block device driver table.
  - `/proc/interrupts`: CPU interrupt lines, vectors, and scheduler tick counters.
  - `/proc/partitions`: Flash partition table matching hardware memory layout.
  - `/proc/crypto`: Hardware accelerators and cryptographic cipher engines.
  - `/proc/dmesg`, `/proc/diskstats`, `/proc/fsstat`, `/proc/locks`, `/proc/coredump`, `/proc/bootstat`: Live kernel circular log (`klog`), NOR flash read/write/erase counters, live per-mount `FileSystem::stat()` capacity/usage telemetry consumed by `/bin/df`, active advisory `flock` table, persistent `ECDP` userland fault coredump table (root `write "clear"` erases `0x00FF_0000`), and kernel boot milestone timestamps (`vfs_ms`, `userland_ms`, `ready_ms`).
  - `/proc/mounts`, `/proc/self`, `/proc/<pid>/{status,stat,cmdline,cwd,mounts,fd,maps}`: Active mount table (mapping `/dev/flash0` on `/` and `/dev/flash1` on `/mnt/lfs`), dynamic caller symlink, per-process hierarchy/credential/`Nice`/`Umask` metrics, open FD symlinks (`/proc/<pid>/fd/<n>`), and live PSRAM-Exec `ITEXT`/`UDATA`/`[stack]` memory mappings.
- **SysFs Synthesized Files (`/sys`)**:
  - `/sys/kernel`: Kernel identification and version string.
  - `/sys/smp`: Multiprocessing status.
  - `/sys/pms`: Hardware memory protection status.
  - `/sys/power`: CPU, APB, and XTAL clock frequencies and supported sleep modes.
- **Pipes** (`kernel/src/vfs/pipe.rs`): In-memory IPC pipes supporting blocking reads/writes and task notification.
- **Sockets** (`kernel/src/vfs/socket.rs`): Userland socket interface over `smoltcp` for TCP and UDP.
- **Flash & Memory Filesystems**:
  - **EspFs** (`kernel/src/fs/espfs/`): Log-structured filesystem on NOR flash with atomic superblocks, compaction ping-pong, symlinks (`MkSymlink`), DAC attributes (`SetAttr`), and atomic `Rename`.
  - **ramfs** (`kernel/src/fs/ramfs.rs`): In-memory volatile filesystem backing `/tmp`, `/run`, and `/mnt` with symlinks, DAC attributes, and atomic rename.
  - **LittleFs** (`kernel/src/fs/littlefs/`): Persistent NOR flash hierarchical filesystem (`0x0001_1000..0x0002_0000`, `ELFS` header + CRC32) mounted at `/mnt/lfs` supporting files, directories, symlinks, DAC metadata, and atomic rename.

---

### 3.6 Device Drivers & ioctl Bus Pattern

Data-carrying drivers follow a unified architecture pattern: `open("/dev/<node>")` followed by `ioctl(cmd, arg)` where `arg` points to a `#[repr(C)]` request struct. The kernel validates the struct and internal pointers using `validate_user(ptr, len)`.

| Node `/dev` | Init Hardware | ioctl Commands & Bounds | Status |
| :--- | :--- | :--- | :--- |
| `i2c0` | GPIO8 (SDA), GPIO9 (SCL) | `I2C_PROBE` (0), `I2C_READ` (1), `I2C_WRITE` (2). `I2cReq` struct (max 64 bytes buffer). | Functional |
| `spi0` | GPIO12 (MOSI), GPIO11 (MISO), GPIO13 (CLK) | `SPI_TRANSFER` (0). `SpiReq` struct (max 64 bytes buffer). | Functional |
| `sha0` | Hardware SHA engine | `SHA256_CMD` (0). `ShaReq` struct (max 512 bytes input, 32 bytes output). | Hardware-Verified |
| `power` | LPWR Controller | `POWER_DEEP_SLEEP` (1), `POWER_REBOOT` (2). ioctl 0 (former `POWER_SLEEP`) now returns `NotSupported` -- see Known Issues. | Reboot Functional |
| `passwd` | — (crypto only) | `SET_PASSWORD_CMD` (0, `uid == 0`) & `VERIFY_PASSWORD_CMD` (1). `PasswdReq` struct (max 64 bytes user, 128 bytes password); derives or verifies key in constant time via PBKDF2-HMAC-SHA256 (RFC 8018, 1000 iterations, 16-byte TRNG salt) against `/etc/passwd`. | Functional |
| `wlan0` | `esp-wifi` STA | `WLAN_NOP` (0), `WLAN_CONNECT` (1), `WLAN_DISCONNECT` (2), `WLAN_SCAN` (3). | Hardware-Verified |
| `ble0` | `esp-wifi` BLE | `BLE_ADVERTISE` (0). Queues atomic advertising request. | Hardware-Verified |
| `gpio` | GPIO Matrix (pins 0..48) | `GPIO_IOC_CONFIGURE` (0x4701), `GPIO_IOC_WRITE` (0x4702), `GPIO_IOC_READ` (0x4703), `GPIO_IOC_TOGGLE` (0x4704). Also accepts text commands on write. | Hardware-Verified |
| `watchdog` | RTC Watchdog (`RWDT`) stage 0, reset system | `WDT_IOC_FEED` (0x5701), `WDT_IOC_GET_STATUS` (0x5702), `WDT_IOC_SET_TIMEOUT` (0x5703), `WDT_IOC_ENABLE` (0x5704), `WDT_IOC_SELFTEST` (0x5705). Writing feeds watchdog. Feed, retime, arm/disarm and the self-test are root-only. | Hardware-Verified |
| `pwm0` | LEDC Peripheral (8 channels) | `PWM_IOC_CONFIG` (0x5001), `PWM_IOC_SET_DUTY` (0x5002), `PWM_IOC_ENABLE` (0x5003), `PWM_IOC_DISABLE` (0x5004), `PWM_IOC_GET_STATUS` (0x5005). | Hardware-Verified |
| `adc0` | SAR ADC1 (GPIO 1..10) | `ADC_IOC_READ` (0x4101), `ADC_IOC_GET_MV` (0x4102), `ADC_IOC_SAMPLE_AVG` (0x4103). Emits channel voltages and gauges on read. | Hardware-Verified |
| `fb0` | Monochrome Framebuffer (128x64) | `FBIO_GET_VSCREENINFO` (0x4600), `FBIO_CLEAR` (0x4601), `FBIO_FILL` (0x4602), `FBIO_INVERT` (0x4603). Direct byte read/write (1024 B). | Hardware-Verified |
| `ptmx` / `pts` | Pseudoterminal pairs (4 slots) | `TC_RAW` (0x7001), `TC_WINSIZE` (0x7002), `TC_SETWINSIZE` (0x7003), `TC_ISATTY` (0x7004), `TC_PTSNAME` (0x7005), `TC_SETPGRP` (0x7006), `TC_GETPGRP` (0x7007). Each open of `/dev/ptmx` mints a pair; `/dev/pts/N` resolves by name. | Hardware-Verified |
| `lcd0` | ST7789 172x320 (SPI3) | Panel control and text rendering; backs `seat0`. | Hardware-Verified |
| `sd0` | SD slot (1-bit SPI) | Block read/write; FAT32 volume mounted at `/mnt/sd`. | Hardware-Verified |
| `rgb0` | WS2812B on GPIO 38 (RMT) | Single-pixel colour frames. | Hardware-Verified |
| `btn0` | BOOT button on GPIO 0 | Press/hold reporting. | Hardware-Verified |
| `random` / `urandom` | Hardware TRNG | Read streams cryptographically secure entropy from on-chip TRNG. | Hardware-Verified |

---

### 3.7 Authentication System & passwd Command

The system integrates identity management and user authentication for the SSH server and user shell control:

#### `passwd` Command Implementation
- **Source Location**: `userland/apps/src/bin/passwd.rs` (client) + `kernel/src/drivers/passwd.rs` (`/dev/passwd`, executes kernel-side key derivation).
- **Usage Syntax**:
  - `passwd NEW_PASSWORD`: Sets the password for the default user (`youareme`).
  - `passwd USER NEW_PASSWORD`: Sets the password for the specified user name.
- **Input Validation**: enforced on both sides of the ioctl boundary (userland client and kernel driver) —
  - User and password strings must be non-empty.
  - User and password strings cannot contain `:` or newline `\n` characters.
- **Storage format & Dedicated KDF**: `passwd(1)` sends `{user, password}` to `/dev/passwd` via `ioctl(SET_PASSWORD_CMD)`; the kernel generates a 16-byte cryptographic salt from the hardware TRNG, derives the key using **PBKDF2-HMAC-SHA256** (RFC 8018) with 1,000 iterations, and non-destructively upserts the user's 7-field POSIX entry (`user:$pbkdf2-sha256$i=1000$<salt-hex>$<hash-hex>:uid:gid:gecos:home:shell`) in `/etc/passwd` while preserving all other accounts. The plaintext password is never written to flash, and key derivation occurs entirely in the kernel. Stored on EspFs flash storage, making the credential change **persistent across reboots and re-flashes**.

#### Kernel SSH Authentication & Host Key Management
- **Persistent Host Key**:
  - Generated on first boot via the hardware TRNG (`esp_hal::rng::Rng`).
  - Stored in dedicated NVS flash sector 1 (`0x0000_A000`, record magic `ESHK` + CRC checksum) so the host fingerprint is stable across reboots without throwing host key mismatch warnings on SSH clients.
  - Automatically announced on the serial console at boot: `[ssh] host key ssh-ed25519 fingerprint: SHA256:...`.
- **Public-Key Authentication (`/etc/authorized_keys`)**:
  - The SSH server parses `/etc/authorized_keys` via VFS.
  - Supports standard OpenSSH format (`ssh-ed25519 <base64-blob> [comment]`).
  - Decoded using the kernel's RFC 4648 Base64 engine (`drivers::ssh::base64`) and verified against the incoming client signature in constant time (`ct_eq`).
- **Password Authentication (`/etc/passwd`)**:
  - On SSH password login request, the server attempts to resolve `/etc/passwd` via VFS (`vfs::mount::resolve("/etc/passwd")`).
  - Matches the user in constant time (`ct_eq`). Empty password fields, shadow placeholders (`x`), disabled markers (`*`), and locked account prefixes (`!`) are unconditionally rejected before any comparison. If the stored field starts with `$pbkdf2-sha256$i=`, it parses iterations and salt, recomputes the PBKDF2-HMAC-SHA256 digest, and verifies in constant time. If it starts with legacy `$s5$`, it falls back to verify `SHA-256(salt || password)`. If un-prefixed, it compares against plaintext in constant time.
  - `/etc/passwd` is the only source of password authentication; there are no compiled-in credentials. A board with no `/etc/passwd` rejects every password login, so provision an account once from the serial console with `useradd` or `passwd` before relying on SSH. Key authentication via `/etc/authorized_keys` works independently of this. The console itself is never gated by `check_password`, so physical access is always enough to provision.
- **Cryptographic Key Hygiene & Zeroize**:
  - Symmetric session ciphers (`Aead` in `drivers/ssh/crypt.rs`) implement `zeroize::Zeroize` and wipe key material (`k1`, `k2`) upon drop. Intermediate key derivation arrays (`c_key`, `d_key`) are wiped immediately after handshake completion.
- **Connection Security & Resource Bounds**:
  - **Bounded RX Buffer**: Socket ingress is strictly bounded (`MAX_RX_BUFFER_SIZE = 8192`), preventing memory exhaustion and denial-of-service (OOM) attacks against the kernel heap.
  - **Auth Timeout**: Non-authenticated sessions terminate after 60 seconds of inactivity.
  - **Idle Timeout**: Interactive sessions terminate after 300 seconds (5 minutes) of silence.
  - **TCP FIN/RST Teardown**: Sockets in `CloseWait` or abruptly closed by the client are immediately torn down, freeing the session shell and channel.

#### Boot Warnings & Credentials Reset
- **Kernel Boot Behavior** (`kernel/src/main.rs`):
  - The system never seeds a default `/etc/passwd` or `/etc/authorized_keys` on boot.
  - If `/etc/passwd` is detected at boot, the kernel issues a serial console warning:
    `[kernel] WARNING: /etc/passwd exists and overrides the compiled SSH credential; 'rm /etc/passwd' to fall back to it`.
  - If `/etc/authorized_keys` is detected:
    `[kernel] NOTICE: /etc/authorized_keys exists and enables SSH public-key authentication`.
  - Executing `rm /etc/passwd` from the shell removes custom password credentials; `rm /etc/authorized_keys` disables public-key authentication.

---

### 3.8 Userland, ELF Loader & /bin/sh Shell

- **Userland Compilation**: Located in `userland/`. Compiled as an independent workspace with linker scripts generated by `kernel/build.rs`.
- **Load-Time Relocation & Build-Time ELF Compaction**: Xtensa LLVM backend lacks PIC/PIE support. EspressoOS compiles binaries as static executables and extracts `R_XTENSA_32` data relocations via `ld --emit-relocs`. After extracting relocations, `kernel/build.rs::compact_elf()` repacks each image into `Elf32Header` + tightly packed `PT_LOAD` segments + compact `SHF_ALLOC` section headers (`.text`, `.rodata`, `.data`, `.bss`, `.shstrtab`) before appending the `ESPF` fixup trailer — eliminating ~69% of non-loadable `.symtab`/`.strtab`/`.rela.*`/4 KB alignment bytes while preserving full `readelf -a` and `size` compatibility. On `spawn`, the loader (`kernel/src/fs/elf.rs`) copies the binary into a free PSRAM slot and patches data literal pointers without altering CPU instruction bytes.
- **Process Lifecycle & Reaping**:
  - When an exited process has live child processes, they are automatically reparented to `PID 1` (`init-sup`).
  - `sys_wait` (`syscall 7`) implements `WNOHANG`, exposed via `libc::waitpid(pid, status, options)`.
  - `/bin/sh` non-blockingly reaps background jobs (`&`) before displaying each interactive prompt, eliminating zombie accumulation and PSRAM slot leaks.
- **`libc` Library** (`userland/libc/`): Provides entry `_start`, panic handler, 32 KB non-reclaiming bump allocator, 6-register `#[unsafe(naked)]` Xtensa Windowed-ABI `syscall` trampoline (`sys5`), and typed wrappers for all 50 syscalls (`0..=49`, including `getpriority`, `setpriority`, `umask`, `set_user_password`, and `verify_user_password`).
- **Userland Shell (`/bin/sh`)**:
  - Interactive POSIX-oriented shell located at `/bin/sh` (`-c` batch command mode supported) with `O(1)` single-byte end-of-line echo (`pos == len`) coupled with full-duplex `UART0` RX FIFO draining and `rxfifo_ovf` hardware recovery so multi-command bursts pasted at 115200 baud never overflow or drop characters.
  - Supports multi-stage pipelines (`|`), input/output/stderr redirection (`<`, `>`, `>>`, `2>`, `2>&1`), conditional command chaining (`;`, `&&`, `||`), structured POSIX control-flow blocks (`if/then/[else/]fi`, `while/do/done`, `for VAR in ...; do ...; done` in both interactive one-liners and multi-line sourced/script files), variable expansion (`$VAR`, `${VAR}`, `$?`, `$$`), persistent history (`/root/.sh_history`), foreground TTY process-group job control (`setpgid` + `tcsetpgrp` for `Ctrl+C`/`Ctrl+Z`), background execution (`&`), and quote parsing.
  - Built-in commands: `cd`, `pwd`, `export`, `unset`, `umask`, `source` (`.`), `history`, `jobs`, `fg`, `bg`, `clear`, `sudo` (no-op prefix), `exit`, `help`.
- **Micro-Systemd Service Supervisor (`/bin/init`, `/bin/systemctl`, `/bin/service`)**:
  - PID 1 (`/bin/init`) runs `/bin/systemd-tmpfiles --create` and `/etc/rc`, parses declarative INI unit files under `/etc/services.d/*.service`, computes Kahn DAG topological startup order (`After=`, `Requires=`) with deterministic cycle breaking, records per-unit startup latencies to `/run/systemd/boot.blame`, supervises `Type=simple|oneshot` daemons with `Restart=no|always|on-failure` exponential backoff and `/var/log/<unit>.log` output capture, publishes live unit states to `/run/systemd/units.state`, and handles runtime lifecycle requests (`start`, `stop`, `restart`, `reload`, `enable`, `disable`) over `/run/init.ctl`.

---

### 3.9 Terminal Stack: Pseudoterminals, Panel Console & Job Control

The kernel implements terminals in the Unix sense rather than as pipes with a UI attached, and every interactive surface in the system — the on-board panel, the serial console, SSH and `rnsh` — runs the same userland shell on top of it.

**Sessions.** A `SessionChannel` is the stdio of a task: a pair of byte rings plus an optional attached pseudoterminal. The serial console is session 0 and the panel is session 1, both fixed ids; SSH channels and `rnsh` links get fresh ones. A channel whose stdio is an attached pty delegates `read`, `write`, `push_input` and `take_output` to the pair, so the fd table, the ELF loader and the shell never learn that a pty exists.

**Pseudoterminals.** `/dev/ptmx` mints a pair per open and `/dev/pts/N` resolves by name, drawn from a pool of four. The master is held by whoever owns the terminal (a shell, or the Reticulum link) and the slave is the program's stdin, stdout and stderr. Reads block until there is something to read, because an ordinary program treats `EAGAIN` as fatal, and report end of file once the other end is closed. The pool is released when the session ends, not when a program exits, so a session that runs a shell and then a command keeps its terminal.

**Line discipline.** In canonical mode the kernel owns input: erase (`0x7f`/`0x08`), kill-line (`0x15`), a line buffer that commits on newline, and echo back to whoever is typing. `ISIG` turns `^C` into `SIGINT`, `^\` into `SIGQUIT` and `^Z` into `SIGTSTP` instead of passing them through as data, and the line in progress is discarded because the interrupted command is not going to run. A disconnected master wakes the surviving end so its next read sees end of file rather than waiting forever. `MAX_CANON` (256 bytes) forces a line ending rather than growing without bound. Raw mode disables canonical processing and echo together, which is what a program that interprets its own keystrokes wants.

**Geometry.** `TC_WINSIZE` answers from three sources in order: what the far end reported, the panel's own display for the one console the kernel owns outright, and zero. Zero means *unknown*, not 80x24 — a program that is told nothing should decide for itself rather than wrap against a guess, and a pty with no size set reports zero on Linux too. SSH clients report their size in the `pty-req` of the channel request and a `window-change` updates a live session; `rnsh` clients report theirs inside the `ExecuteCommand` array.

**Job control.** `tcsetpgrp` names a process group as the terminal's owner, and the discipline delivers interrupt characters to that group and to nothing else. A `Stopped` process state exists that cannot be reaped, so `wait` can *report* a suspension without consuming it, using the POSIX encoding `signal << 8 | 0x7f`; `wifstopped` and `wstopsig` decode it. `SIGCONT` is acted on by the sender rather than the receiver, because a suspended process is never scheduled and so can never reach the code that drains its pending signals. `^C`, `^\`, `^Z`, `SIGCONT` and `SIGWINCH` all work on the panel, over SSH and over Reticulum.

**Panel console (`seat0`).** The 172x320 ST7789 is `seat0` by definition — the machine's own display and keyboard — so the serial console and SSH cannot be. The panel task drains the session's output ring into a 30-row text grid backed by a 64-row scroll ring, draws a parallel colour plane so a green prompt and default-coloured input can share a row, and decodes UTF-8 and ANSI CSI sequences: SGR colour, `ESC[K`, and cursor left, right and up. A logical line is not a row, so a wrapped input line tracks its span and a redraw asks for `ESC[nA` to return to the first row it occupied. The BLE HID keyboard is the seat's keyboard; decoded keystrokes, including the arrow keys as ANSI sequences, are pushed into the session's input queue as whole sequences so a consumer cannot take the `ESC` without the bytes behind it.

**Verified behaviour.** A program under a pty receives lines the kernel edited and never sees a backspace, which a pipe cannot do; `isatty` is true on both ends of a pair and false for `/dev/null`; a background job started from an interactive session can be interrupted with `^C` and resumed with `SIGCONT`; and an interactive `rnsh` session carries all of it over Reticulum.

---

## 4. Build & Flash Guide

### 4.1 Prerequisites

Install required Espressif Rust tools:

```bash
cargo install espup --locked
cargo install espflash@3.3.0 --locked
espup install
```

On Windows (PowerShell):
```powershell
. $HOME/export-esp.ps1
```

On Linux / macOS:
```bash
source $HOME/export-esp.sh
```

> IMPORTANT: `espflash` version 3.3.0 is required. Version 4.x requires ESP-IDF App Descriptors incompatible with the `esp-hal` version (0.23.1) used in this repository.

### 4.2 Fallback Wi-Fi Configuration (Optional)

To configure secondary compiled fallback Wi-Fi credentials:

```bash
cp kernel/src/wifi_credentials.rs.example kernel/src/wifi_credentials.rs
```

Edit `WIFI_SSID` and `WIFI_PASSWORD` in `kernel/src/wifi_credentials.rs`. Saved NVS credentials configured via `/bin/wifi connect` will always take precedence over compiled defaults.

### 4.3 Build and Flash

To build the kernel and flash the board:

```bash
cargo build --release
cargo run --release

# Or explicitly target a specific serial port (e.g. COM4 on Windows):
espflash flash --port COM4 target/xtensa-esp32s3-none-elf/release/kernel
```

`kernel/build.rs` automatically compiles all 210 userland binaries, extracts relocation fixup tables, compacts non-loadable ELF metadata (`compact_elf`), and embeds them into the kernel image.

### 4.4 Feature Gates & Build Configurations

The following feature flags are available in `kernel/Cargo.toml`:

| Feature Flag | Default State | Rationale & Architectural Description |
| :--- | :--- | :--- |
| `syscall-trap` | **Enabled** | Enables CPU trap handling for system calls via `syscall` instruction (EXCCAUSE=1). |
| `smp` | *Disabled* | Enables dual-core execution on ProCpu and AppCpu. *Disabled by default* to guarantee deterministic, jitter-free real-time servicing of the Wi-Fi PHY/MAC interrupt handlers in `esp-wifi` and eliminate spinlock bus contention across shared memory-mapped peripheral registers. |
| `pms` | *Disabled* | Enables hardware Peripheral & Memory Protection Unit (PMS) monitor and World-1 sandboxing. *Disabled by default* because baseline software memory protection (32 PSRAM-Exec execution slots and stack canary guards) is always active, while strict hardware World-1 traps would restrict unbuffered zero-copy DMA access used by peripheral drivers. |
| `diag-ble-sync` | *Disabled* | Diagnostic feature for synchronous BLE execution. |
| `diag-32k-stack` | *Disabled* | Increases default task stack size to 32 KB for diagnostic testing. |

#### Compiling with Custom Profiles:

```bash
# Standard Production Build (Single-core ProCpu determinism, baseline memory protection, 220 ELFs):
cargo run --release

# Dual-Core SMP Multiprocessing:
cargo run --release --features smp

# Hardware Memory Protection & World-1 Sandbox Enforcement:
cargo run --release --features pms

# Complete Subsystems Profile (Dual-core SMP + PMS Hardware Protection):
cargo run --release --features "smp pms"
```

### 4.5 Expected serial output

```text
[kernel] PSRAM added to heap: 7340032 bytes @ 0x3c1f0000 (1MB reserved for Userland @ 0x3c0f0000)
[psram-exec] reserved PSRAM mapped to the instruction bus @ 0x42800000 (16 pages)
[psram-exec] OK: code EXECUTED from PSRAM returned 42 (expected 42)

========================================
   EspressoOS   ·   kernel
   Live console. Starting subsystems.
========================================
[kernel] flash: 16 MB usable
[kernel] / mounted on flash (espfs)
[kernel] userland: 210 binaries installed/updated in EspFs
[net] connecting to SSID '...'
[net] associated with AP; negotiating DHCP...
[net] IP = 192.168.2.146
[ssh] host key ssh-ed25519 fingerprint: SHA256:d8Q+...
[net] SSH listening on port 22, ECHO on 2323, OTA on 3300

esp32s3:~$
```

---

## 5. Complete Command Reference

The system includes **210 userland binaries** in `/bin` (plus 6 canonical symlinks: `[`, `gunzip`, `zcat`, `lastb`, `egrep`, `fgrep`) alongside shell built-in commands.

### Userland Binaries (`/bin/*`)

1. **`init`**: PID 1 Micro-Systemd supervisor running `/bin/systemd-tmpfiles --create` and `/etc/rc`, supervising `/etc/services.d/*.service` units in DAG order with boot latency recording, and launching interactive `/bin/sh`.
2. **`sh`**: Primary interactive POSIX-oriented shell with pipes, `<`/`>`/`>>`/`2>`/`2>&1` redirection, `;`/`&&`/`||` chaining, `if/then/else/fi` + `while/do/done` + `for/in/do/done` control flow, `$VAR`/`$?`/`$$` expansion, `umask`, foreground TTY job control, and background jobs (`&`).
3. **`cat`**: Display file contents or stream standard input.
4. **`echo`**: Print text arguments (`echo [-n] TEXT`).
5. **`ls`**: List directory contents.
6. **`mkdir`**: Create new directories with optional recursive parent creation and mode mask (`mkdir [-p] [-m MODE] DIR...`).
7. **`touch`**: Create empty files or update file presence.
8. **`rm`**: Remove files or directory hierarchies (`rm [-f] [-r | -R] [-d] PATH...`).
9. **`write`**: Write text to file, overwriting existing contents.
10. **`passwd`**: Create or update `/etc/passwd` to modify SSH credentials (`passwd [USER] PASSWORD`).
11. **`wifi`**: Wi-Fi management utility (`wifi status`, `wifi scan`, `wifi connect "SSID" "PASS"`, `wifi disconnect`).
12. **`ip`**: Display `wlan0` IP address, SSID, and link status.
13. **`nmcli`**: Network control CLI compatible with nmcli syntax.
14. **`ping`**: Send ICMP Echo Requests to remote IPv4 target (`ping IP`).
15. **`tcping`**: Probe TCP connectivity and measure round-trip time (`tcping IP [PORT]`).
16. **`sntp`**: Synchronize system clock via SNTP protocol (`sntp [SERVER_IP]`).
17. **`httpd`**: HTTP/1.1 web server exposing `/proc/uptime` and `/proc/meminfo` metrics (`httpd [PORT]`).
18. **`netstat`**: Print active socket table from `/proc/net/sockets`.
19. **`uptime`**: Show system uptime in seconds.
20. **`free`**: Report heap memory usage and PSRAM execution slot metrics.
21. **`ps`**: List active tasks and processes with PID, state, and name.
22. **`kill`**: Send signals to running processes (`kill -SIGKILL PID`).
23. **`sha256`**: Calculate SHA-256 digest using hardware acceleration engine.
24. **`power`**: Manage system power modes (`power deep-sleep`, `power reboot`).
25. **`reboot`**: Trigger software reset.
26. **`ble`**: Control Bluetooth Low Energy advertiser (`ble status`, `ble advertise`).
27. **`i2c`**: I2C bus diagnostic tool (`i2c scan`, `i2c read`, `i2c write`).
28. **`spi`**: Full-duplex SPI transfer tool (`spi transfer`).
29. **`ota`**: OTA A/B firmware update utility (`ota status`, `ota mark-valid`, `ota rollback`).
30. **`smp`**: Display multiprocessor status.
31. **`pms`**: Display memory protection status.
32. **`sleep`**: Pause execution for specified duration (`sleep SECONDS`).
33. **`badptr`**: Test utility triggering invalid memory accesses to verify kernel fault handling.
34. **`cwdtest`**: Test utility verifying directory change and getcwd behavior.
35. **`ioctltest`**: Stress test and bounds check utility for `ioctl` interface.
36. **`cp`**: Copy files or recursive directory trees with optional attribute preservation (`cp [-r | -R] [-p] [-a] SRC DST`).
37. **`head`**: Print first N lines of standard input or files (`head [-n N] [FILE...]`).
38. **`tail`**: Print last N lines using a circular ring buffer (`tail [-n N] [FILE...]`).
39. **`wc`**: Print newline, word, and byte counts for files or stdin (`wc [FILE...]`).
40. **`grep`**: Print lines matching a specified pattern in files or stdin (`grep PATTERN [FILE...]`).
41. **`df`**: Report live filesystem disk space usage (`1K-blocks`, `Used`, `Available`, `Use%`), mount points via `/proc/fsstat`, and memory subsystem status (`df`).
42. **`dmesg`**: Dump kernel circular diagnostic ring buffer with microsecond timestamps (`dmesg`).
43. **`date`**: Format and display current system uptime clock (`date`).
44. **`sync`**: Explicitly flush in-memory buffers to persistent flash storage (`sync`).
45. **`nslookup`**: Query Internet domain name servers via UDP RFC 1035 (`nslookup HOSTNAME [DNS_SERVER]`).
46. **`curl`**: HTTP/1.1 client for fetching web endpoints over TCP (`curl [-i] IP [PORT] [PATH]`).
47. **`mv`**: Move or rename files across filesystem locations (`mv SOURCE DESTINATION`).
48. **`stat`**: Display file and directory metadata, byte size, and inode type (`stat PATH`).
49. **`tee`**: Duplicate standard input to standard output and files (`tee [-a] FILE`).
50. **`env`**: Print system environment variables, working directory, and OS release (`env`).
51. **`clear`**: Clear terminal screen and position cursor to origin using ANSI escape sequence (`clear`).
52. **`pwd`**: Print current working directory path from process context (`pwd`).
53. **`poweroff`**: Perform clean hardware shutdown by placing the board into deep sleep (`poweroff`).
54. **`mount`**: Display active VFS mount table or dynamically mount filesystems (`mount [-t TYPE] [SRC TARGET]`).
55. **`umount`**: Unmount filesystem or report busy/system-managed status (`umount PATH`).
56. **`less`**: Screen-by-screen file and stream pager with interactive navigation controls (`less [FILE]`).
57. **`find`**: Recursively search directory hierarchy with BFS queue and pattern matching (`find [PATH] [-name PATTERN]`).
58. **`du`**: Report recursive disk usage in blocks or human-readable format (`du [-h] [-s] [PATH]`).
59. **`service`**: System service and daemon manager with lifecycle commands (`service [list | status | start | stop | restart]`).
60. **`pkg`**: System package manager inspecting binaries, versions, and integrity (`pkg [list | info | check]`).
61. **`which`**: Locate executable binary in `/bin` command path (`which PROGRAM`).
62. **`true`**: Standard Unix utility returning exit code 0 (`true`).
63. **`false`**: Standard Unix utility returning exit code 1 (`false`).
64. **`wdt`**: Watchdog timer control and diagnostics (`wdt [status | ping | feed [N]]`).
65. **`gpio`**: GPIO pin mode configuration, digital read, write, and toggle (`gpio [mode | write | read | toggle | status] [PIN] [VAL]`).
66. **`ifconfig`**: Unix standard network interface status and configuration (`ifconfig [interface] [-a]`).
67. **`uname`**: Print system information, kernel release, and hardware architecture (`uname [-a | -s | -n | -r | -v | -m]`).
68. **`hostname`**: Print or set system network host name (`hostname [NAME]`).
69. **`top`**: Real-time system monitor reporting CPU clock, memory statistics, and task table (`top [-n ITERATIONS]`).
70. **`whoami`**: Print effective user identity name (`whoami`).
71. **`cut`**: Extract delimiter-separated fields from lines in files or stdin (`cut -d DELIM -f FIELD [FILE]`).
72. **`tr`**: Translate or delete characters from standard input stream (`tr [-d] SET1 [SET2]`).
73. **`base64`**: Encode or decode data using RFC 4648 standard (`base64 [-d] [FILE]`).
74. **`hexdump`**: Display file or stdin stream in canonical hexadecimal and ASCII representation (`hexdump [-C] [-n LENGTH] [FILE]`).
75. **`adc`**: ESP32-S3 SAR ADC reader for channels 0..9 (GPIO 1..10) with raw 12-bit readout, voltage conversion (mV), and ASCII level gauge (`adc [channel | -a]`).
76. **`pwm`**: LEDC hardware PWM controller for 8 channels (0..7) with frequency and duty cycle configuration (`pwm [status | config <ch> <pin> <hz> <duty> | duty <ch> <val> | off <ch>]`).
77. **`cal`**: Standard Unix calendar utility printing formatted month grids and calculating day-of-week alignment (`cal [month] [year]`).
78. **`basename`**: Strip directory and suffix from filenames (`basename <path> [suffix]`).
79. **`dirname`**: Strip last component from file name (`dirname <path>`).
80. **`lsof`**: List live open file descriptors across running processes from `/proc/<pid>/fd` (`lsof [-p PID]`).
81. **`mkfifo`**: Create named pipes (FIFOs) in the virtual filesystem (`mkfifo <path>`).
82. **`cmp`**: Byte-by-byte file comparison with divergence byte and line reporting (`cmp <file1> <file2>`).
83. **`sort`**: Sort lines of text files with reverse and numeric options (`sort [-r] [-n] [file]`).
84. **`uniq`**: Report or filter out repeated lines with count and duplicate flags (`uniq [-c] [-d] [file]`).
85. **`logger`**: Add structured entries to system log with facility and priority tags (`logger [-p pri] [-t tag] message...`).
86. **`xargs`**: Build and execute command lines from standard input streams (`xargs [-n max-args] [command [initial-args]]`).
87. **`cron`**: Periodic task scheduler and crontab manager (`cron [list | add <sec> <cmd> | run | help]`).
88. **`watch`**: Repeatedly execute a command at periodic intervals with ANSI screen refresh (`watch [-n interval] [-c count] <command>`).
89. **`strings`**: Extract printable ASCII character sequences from files and streams (`strings [-n min-len] [file]`).
90. **`mktemp`**: Generate unique temporary files and directories in `/tmp` (`mktemp [-d] [template]`).
91. **`ipcs`**: Report active Inter-Process Communication facilities, named pipes, and socket endpoints (`ipcs`).
92. **`timeout`**: Run a command with an execution time limit and SIGKILL termination (`timeout <duration_sec> <command> [args...]`).
93. **`ed`**: Interactive Unix line-oriented text editor (`ed [file]`).
94. **`id`**: Print real and effective user and group identification numbers (`id [-u | -g | -un | -gn]`).
95. **`su`**: Switch session user identity (verifying PBKDF2 password via `/dev/passwd` for non-root callers) and spawn user shell environment (`su [-] [username]`).
96. **`tar`**: Tape archive manipulation tool supporting creation, listing, and extraction (`tar [-c | -t | -x] <archive> [files...]`).
97. **`vmstat`**: Virtual memory, process scheduling, and system activity reporter (`vmstat [-d delay] [count]`).
98. **`diff`**: Compare files line-by-line with unified difference indicators (`diff <file1> <file2>`).
99. **`test`**: Evaluate POSIX conditional expressions, negation (`!`), and `stat`/`lstat` file attributes; enforces closing `]` when invoked via `/bin/[` (`test <expr>` or `[ <expr> ]`).
100. **`expr`**: Evaluate mathematical and logical expressions (`expr <num1> <op> <num2>`).
101. **`patch`**: Apply unified diff files directly to source files (`patch <file> <diff_file>`).
102. **`arp`**: Display or manipulate the system ARP neighbor table (`arp [-a] [-n] [-d <host>] [-s <host> <hw_addr>]`).
103. **`logrotate`**: Rotate and archive system log files based on file size thresholds (`logrotate [-f] [-v] [logfile]`).
104. **`fbtest`**: Framebuffer graphics diagnostic and rendering test utility (`fbtest`).
105. **`nc`**: Arbitrary TCP connection and listener utility (`nc [-l] [-p port] [host] [port]`).
106. **`printenv`**: Print all or specific environment variable values (`printenv [VAR...]`).
107. **`comm`**: Compare two sorted files line by line with three-column output (`comm [-123] <file1> <file2>`).
108. **`nl`**: Number lines of files with right-aligned formatting (`nl [-ba] [-bt] [-w width] [file]`).
109. **`fold`**: Wrap input lines to fit in a specified column width (`fold [-w width] [-s] [file]`).
110. **`split`**: Split a file into fixed-size byte or line pieces (`split [-b bytes] [-l lines] [file [prefix]]`).
111. **`yes`**: Repeatedly output a line with all specified strings, or 'y' (`yes [-n count] [string]`).
112. **`rev`**: Reverse lines character-wise (`rev [file]`).
113. **`paste`**: Merge lines of files side-by-side (`paste [-d delim] <file1> <file2>`).
114. **`expand`**: Convert tabs to spaces (`expand [-t tabstop] [file]`).
115. **`unexpand`**: Convert spaces to tabs (`unexpand [-t tabstop] [file]`).
116. **`factor`**: Print prime factors of numbers (`factor [number...]`).
117. **`seq`**: Print sequences of numbers with configurable increments, custom separators, and zero-padding (`seq [-s sep] [-w] [first [incr]] last`).
118. **`nohup`**: Run commands immune to hangups with output redirection to `nohup.out` (`nohup COMMAND [ARG...]`).
119. **`shuf`**: Generate random permutations of lines, arguments, or number ranges using Fisher-Yates shuffling (`shuf [-e] [-i lo-hi] [-n count] [file]`).
120. **`od`**: Dump files in octal, character, hex, or decimal representations (`od [-b | -c | -x | -d | -o] [file...]`).
121. **`realpath`**: Resolve and canonicalize relative file and directory paths against current working directory (`realpath [-q] [-s] file...`).
122. **`cksum`**: Compute POSIX standard 32-bit CRC checksum and byte counts for files or standard input (`cksum [file...]`).
123. **`time`**: Run programs and summarize real execution time in seconds (`time COMMAND [ARG...]`).
124. **`readlink`**: Print value of a symbolic link or canonical file name (`readlink [-f] [-n] [-q] FILE...`).
125. **`tty`**: Print the file name of the terminal connected to standard input (`tty [-s]`).
126. **`groups`**: Print group memberships for a user or current login session (`groups [USERNAME...]`).
127. **`hostid`**: Print the 32-bit numeric identifier in hexadecimal for the current host (`hostid`).
128. **`dc`**: Classic Unix Desk Calculator for reverse-Polish arithmetic evaluation (`dc [-e expr] [expr]`).
129. **`sysctl`**: Configure or view kernel parameters at runtime (`sysctl [-a] [-w name=value] [name...]`).
130. **`nproc`**: Print the number of processing units available to the current process (`nproc [--all]`).
131. **`logname`**: Print the user's login name (`logname`).
132. **`chroot`**: Run commands or shell with root directory set to a new path (`chroot NEWROOT [COMMAND [ARG...]]`).
133. **`pr`**: Paginate and format text files or streams for printing (`pr [-h header] [-l lines] [-t] [file...]`).
134. **`bc`**: Classic Unix infix arithmetic calculator supporting operator precedence, parentheses, and powers (`bc [-e expr] [expr...]`).
135. **`fmt`**: Reformat text paragraphs to specified column width (`fmt [-w width] [-s] [file...]`).
136. **`tsort`**: Topological sort utility for directed acyclic graphs and dependency pipelines (`tsort [file]`).
137. **`csplit`**: Context-based file splitter by line numbers or delimiter patterns (`csplit [-f prefix] [-n digits] file split_spec...`).
138. **`nice`**: Run commands with modified scheduling priority or query current niceness (`nice [-n increment] [command [args...]]`).
139. **`dos2unix`**: Convert DOS/Windows CRLF line breaks to Unix LF line breaks (`dos2unix [-q] [file...]`).
140. **`unix2dos`**: Convert Unix LF line breaks to DOS/Windows CRLF line breaks (`unix2dos [-q] [file...]`).
141. **`export`**: Set export attribute for shell environment variables (`export [NAME[=VALUE]...]`).
142. **`who`**: Show active user login sessions from the virtual process filesystem (`who [-H]`).
143. **`w`**: Show who is logged on, system uptime, load averages, and active session processes (`w [-h]`).
144. **`base32`**: Encode or decode files or standard input using standard RFC 4648 Base32 (`base32 [-d] [FILE]`).
145. **`chown`**: Change file owner and group associations (`chown [-R] [-v] USER[:GROUP] FILE...`).
146. **`chmod`**: Change file mode permissions bits and access rights (`chmod [-R] [-v] MODE FILE...`).
147. **`host`**: Look up IP addresses and domain names using local host definitions and DNS queries (`host [-t TYPE] NAME [SERVER]`).
148. **`unlink`**: Call the unlink system call directly to remove a single specified file (`unlink FILE`).
149. **`truncate`**: Shrink or extend the size of a file to a specified byte length (`truncate [-s SIZE] [-c] FILE...`).
150. **`usleep`**: Pause program execution for a specified duration in microseconds (`usleep MICROSECONDS`).
151. **`pathchk`**: Validate whether file pathnames are portable and conform to POSIX path and component limits (`pathchk [-p] [-P] PATH...`).
152. **`reset`**: Reinitialize terminal modes, restore text attributes, and clear the terminal screen (`reset`).
153. **`column`**: Columnate lists and format text streams or files into aligned tables (`column [-t] [-s DELIM] [FILE...]`).
154. **`users`**: Print the login names of currently logged-in users space-separated (`users`).
155. **`chgrp`**: Change group ownership of files and directories (`chgrp [-R] [-v] GROUP FILE...`).
156. **`ln`**: Create hard or symbolic links to target files (`ln [-s] [-f] [-v] TARGET LINK_NAME`).
157. **`sum`**: Compute 16-bit checksum and block count of files using BSD or System V algorithms (`sum [-r | -s] [FILE...]`).
158. **`dd`**: Copy and convert raw data blocks between files or streams with block counts and offsets (`dd [if=FILE] [of=FILE] [bs=BYTES] [count=N] [skip=N] [seek=N]`).
159. **`size`**: Inspect and display ELF binary section and segment sizes (`size [-d | -x] [FILE...]`).
160. **`lsmod`**: Show status and list of loaded kernel subsystems, filesystems, and device drivers (`lsmod`).
161. **`modinfo`**: Display metadata, descriptions, authorship, and licensing for kernel modules (`modinfo [-F field] MODULE...`).
162. **`getent`**: Query administrative databases including user accounts, groups, hosts, and network services (`getent DATABASE [KEY...]`).
163. **`join`**: Relational join on common key fields of two sorted files or streams (`join [-1 FIELD] [-2 FIELD] [-t CHAR] FILE1 FILE2`).
164. **`look`**: Search and display lines beginning with a given prefix in sorted files or system databases (`look [-f] PREFIX [FILE]`).
165. **`renice`**: Alter scheduling priority and niceness of running processes (`renice [-n] PRIORITY [[-p] PID...]`).
166. **`file`**: Determine file type and format via magic bytes and header inspection (`file [-b] [FILE...]`).
167. **`readelf`**: Display detailed internal structure and headers of ELF binaries (`readelf [-h] [-l] [-S] [-a] FILE`).
168. **`tac`**: Concatenate and output lines of files or standard input in reverse order (`tac [FILE...]`).
169. **`pgrep`**: Search for active processes matching name patterns or exact command strings (`pgrep [-l] [-x] PATTERN`).
170. **`pkill`**: Signal processes matching specified process names or patterns (`pkill [-SIGNAL] [-e] PATTERN`).
171. **`shred`**: Securely overwrite and destroy files to prevent recovery (`shred [-u] [-z] [-n N] FILE...`).
172. **`sed`**: Stream editor supporting `-n`, `-e`, atomic in-place `-i` editing, line deletion/printing (`d`, `p`), and regex/literal substitutions (`s/PAT/REPL/[gp]`).
173. **`lscpu`**: Display live Xtensa LX7 CPU architecture, clock speed, SMP/PMS status, and memory hierarchy from `/proc` and `/sys`.
174. **`useradd`**: Create new POSIX user accounts in `/etc/passwd` and `/etc/group` with locked initial credentials (`:!:`), automatic UID/GID allocation (`>= 1000`), and home directory provisioning (`useradd [-m] [-u UID] [-s SHELL] USER`).
175. **`flock`**: Acquire shared or exclusive kernel advisory file locks around command execution (`flock [-s | -x] [-n] LOCKFILE COMMAND [ARGS...]`).
176. **`userdel`**: Remove user accounts from `/etc/passwd` and `/etc/group`, optionally purging home directories (`userdel [-r] USER`).
177. **`groupadd`**: Register new POSIX groups in `/etc/group` with explicit or automatic GID assignment (`groupadd [-g GID] GROUP`).
178. **`systemctl`**: Micro-Systemd control client inspecting and managing declarative `.service` units (`systemctl [list-units | status | start | stop | restart | reload | enable | disable | is-active | daemon-reload] [UNIT]`).
179. **`journalctl`**: Query and filter kernel (`klog`), system (`/var/log/messages`), and per-unit service logs (`journalctl [-b] [-k] [-u UNIT] [-n LINES] [--no-pager]`).
180. **`hostnamectl`**: Inspect or update system hostname, chassis, kernel, and OS release metadata (`hostnamectl [status | set-hostname NAME]`).
181. **`timedatectl`**: Inspect or configure system UTC clock, RTC synchronization status, and `/etc/timezone` (`timedatectl [status | set-time EPOCH | set-timezone TZ]`).
182. **`localectl`**: Inspect or configure system locale variables in `/etc/locale.conf` (`localectl [status | set-locale LANG=VAL]`).
183. **`systemd-tmpfiles`**: Create, clean, and set permissions on volatile directories and files declared in `/etc/tmpfiles.d/*.conf` (`systemd-tmpfiles [--create] [--clean]`).
184. **`systemd-analyze`**: Report kernel/userspace boot milestone durations and per-service startup latencies (`systemd-analyze [time | blame]`).
185. **`coredumpctl`**: List, inspect register frames (`PC`, `EXCVADDR`, `SP`, `CAUSE`, `SIG`), or clear persisted NOR flash `ECDP` userland crash records (`coredumpctl [list | info [SEQ|PID] | clear]`).
186. **`printf`**: Format and print arguments according to POSIX `%s`, `%d`/`%i`, `%u`, `%x`/`%X`, `%o`, `%c` specifiers and backslash escapes (`printf FORMAT [ARG...]`).
187. **`rmdir`**: Remove empty directories with optional parent chain pruning (`rmdir [-p] DIR...`).
188. **`install`**: Copy files or create directories while setting permission modes and ownership (`install [-d] [-m MODE] [-o UID] [-g GID] SRC... DST`).
189. **`stty`**: Report terminal line discipline settings and dimensions (`stty [-a | size]`).
190. **`sha256sum`**: Compute or verify SHA-256 cryptographic file digests (`sha256sum [-c] [FILE...]`).
191. **`md5sum`**: Compute or verify RFC 1321 MD5 128-bit file digests (`md5sum [-c] [FILE...]`).
192. **`login`**: Authenticate user credentials against `/etc/passwd`, record login session in `/var/log/wtmp`, and launch user shell (`login [USERNAME]`).
193. **`usermod`**: Modify existing POSIX account shell, home directory, UID/GID, GECOS, or lock/unlock status (`usermod [-s SHELL] [-d HOME] [-u UID] [-g GID] [-c COMMENT] [-L | -U] USER`).
194. **`groupdel`**: Remove a POSIX group entry from `/etc/group` (`groupdel GROUP`).
195. **`chpasswd`**: Batch-update user passwords from `user:password` standard input lines via kernel PBKDF2-HMAC-SHA256 (`chpasswd`).
196. **`nologin`**: Politely refuse interactive login for disabled system accounts, printing `/etc/nologin.txt` if present (`nologin`).
197. **`last`**: Display user login and failed login (`lastb`) audit history from `/var/log/wtmp` and `/var/log/btmp` (`last [-n N]`).
198. **`pstree`**: Display running processes as a parent-child hierarchy tree (`pstree [-p]`).
199. **`pidof`**: Find the process IDs of running programs by name (`pidof [-s] NAME...`).
200. **`killall`**: Send signals to all running processes matching an executable name (`killall [-s SIG | -SIG] [-v] NAME...`).
201. **`pmap`**: Report PSRAM-Exec `ITEXT`, `UDATA`, and `[stack]` memory map of a process from `/proc/<pid>/maps` (`pmap PID...`).
202. **`pwdx`**: Report current working directory of running processes via `/proc/<pid>/cwd` (`pwdx PID...`).
203. **`findmnt`**: Display mounted filesystems in tabular tree view with target/fstype filters (`findmnt [-t FSTYPE] [TARGET]`).
204. **`mountpoint`**: Test whether a directory is an active VFS mount point (`mountpoint [-q] PATH`).
205. **`lsblk`**: List NOR flash partitions and mounted storage devices from `/proc/partitions` and `/proc/mounts` (`lsblk`).
206. **`lslocks`**: List active kernel advisory `flock` file locks from `/proc/locks` (`lslocks`).
207. **`uuidgen`**: Generate RFC 4122 version-4 random UUIDs using hardware TRNG entropy from `/dev/urandom` (`uuidgen`).
208. **`ss`**: Dump active TCP and UDP socket endpoints and states (`ss [-t] [-u] [-l] [-a] [-n]`).
209. **`gzip`**: RFC 1952 GZIP + RFC 1951 DEFLATE LZ77 compressor and decompressor (`gunzip`, `zcat` symlinks supported) (`gzip [-d] [-c] [-k] [-f] [FILE...]`).
210. **`awk`**: Pattern scanning and field processing language supporting `-F`, `-v`, `BEGIN`/`END`, regex/relational guards, `$0..$NF`/`NR`/`NF`, arithmetic accumulators, and `print` (`awk [-F SEP] [-v VAR=VAL] 'PROGRAM' [FILE...]`).

---

## 6. The Shells — Prompts, Redirection, Pipes & Sessions

### System Prompts
- Serial Console (`/bin/sh`): `esp32s3:~$` — `hostname:cwd$`, with `~` standing for `/`.
- SSH Session (`/bin/sh` over SSH): `root@esp32s3:~$` — `user@hostname:cwd$` once an account has authenticated.
- Panel (`seat0`, `/bin/sh`): the same prompt as the serial console, on the LCD with the BLE keyboard.
- Reticulum (`rnsh`, interactive): the same prompt over the link, on an attached pseudoterminal.
- The prompt is green and the typed text is not: `\x1b[32m` opens it and `\x1b[0m` closes it, which is nine bytes and zero screen cells.

### Redirection
Input, output, and error redirection uses `<` (stdin), `>` (truncate stdout), `>>` (append stdout), `2>` (stderr to file), and `2>&1` (merge stderr into stdout), modifying child file descriptor mappings on `spawn`.

Example:
```bash
echo "Server active" > /tmp/log.txt
cat /tmp/log.txt
```

### Pipes
Pipes connect standard output of one process to standard input of the next using `|`.

Example:
```bash
/bin/ps | /bin/cat
/bin/echo "Test string" | /bin/sha256
```

### Session Management
Each serial or SSH connection runs an isolated session (`SessionChannel`) with dedicated file descriptors and working directory. Disconnecting frees file descriptors and sweeps associated child processes.

### Userland programs (`/bin`)

See the full 210-binary list in §5. Selected usage:

```text
esp32s3:~$ /bin/echo hola mundo | /bin/cat
hola mundo
esp32s3:~$ /bin/ls /bin | /bin/cat
esp32s3:~$ sha256 hello           # 2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824
esp32s3:~$ wifi connect "My Home Net" "password"
esp32s3:~$ free
            total         used         free
heap      7471104       171312      7299792
slots          32            0           32
```

---

## 7. Repository Structure

```text
EspressoOS/
├── .cargo/
│   └── config.toml          # Xtensa target config and espflash runner setup
├── bootloader/              # Second-stage bootloader skeleton (future phase)
├── kernel/                  # EspressoOS Kernel crate
│   ├── build.rs             # Build script: compiles & compacts 210 userland ELFs + ESPF fixup tables
│   ├── src/
│   │   ├── arch/xtensa/     # Context switch, ISR vectors, and SYSTIMER driver
│   │   ├── drivers/         # Drivers: gpio, uart, i2c, spi, crypto, flash, power, ble, wifi, ssh
│   │   ├── fs/              # Filesystems: espfs, ramfs, procfs, sysfs, littlefs, elf.rs
│   │   ├── mm/              # Memory management: heap, psram_exec (slots), mpu (pms)
│   │   ├── ota/             # OTA A/B partition management
│   │   ├── scheduler/       # Multitasking scheduler, tasks, Round-Robin policy, processes
│   │   ├── shell/           # Kernel fallback shell module
│   │   ├── syscall/         # Syscall table (0..49), handlers, and trap dispatch
│   │   ├── vfs/             # Virtual File System: inodes, devfs, pipes, sockets, mounts
│   │   ├── coredump.rs      # Persistent 64-byte ECDP + CRC32 userland fault coredump recorder
│   │   ├── klog.rs          # 4 KB circular kernel diagnostic ring buffer
│   │   ├── main.rs          # Kernel entry point and boot sequencer
│   │   ├── prelude.rs       # Memory layout, system constants, and prelude imports
│   │   └── session.rs       # Session channels (UART / SSH)
│   └── Cargo.toml
├── tools/                   # Partition generation tools and test scripts (261 host unit tests)
├── userland/                # no_std userland workspace (executes from PSRAM)
│   ├── apps/src/bin/        # Source code for 210 userland binaries (/bin/*)
│   ├── libc/                # Userland base library: _start, syscall wrappers, allocator
│   └── Cargo.toml
├── Cargo.lock               # Cargo workspace lockfile
├── Cargo.toml               # Main Cargo workspace manifest
├── espflash.toml            # Flash size (16MB) and partition table configuration
├── LICENSE                  # GNU GPL v3 (see THIRD_PARTY.md for notices)
├── partitions.csv           # 16 MB flash partition layout table
└── rust-toolchain.toml      # Toolchain configuration (esp channel)
```

---

## 8. Memory Map & Partition Table

### 16 MB Flash Memory Layout
Flash layout defined in `kernel/src/prelude.rs` and `partitions.csv`:

```text
0x00000000 - 0x00007FFF : Second-stage Bootloader (32 KB)
0x00008000 - 0x00008FFF : Partition Table (4 KB)
0x00009000 - 0x0000EFFF : NVS Storage (24 KB - Wi-Fi creds @ 0x9000, SSH Host Key @ 0xA000)
0x0000F000 - 0x00010FFF : OTA Control Data otadata (8 KB)
0x00011000 - 0x0001FFFF : LittleFs Auxiliary NOR Storage /mnt/lfs (60 KB, ELFS + CRC32)
0x00020000 - 0x0041FFFF : Factory Partition / Slot A (Primary kernel, 4 MB)
0x00420000 - 0x0081FFFF : OTA_0 Partition / Slot B (Secondary kernel, 4 MB)
0x00820000 - 0x00FEFFFF : EspFs Filesystem (7.8 MB)
0x00FF0000 - 0x00FFFFFF : CoreDump Partition (64 KB, ECDP + CRC32 userland fault records)
```

### SRAM and PSRAM Memory Layout
- **Internal SRAM (512 KB)**: 128 KB allocated to internal kernel heap; remainder used for system stack and vendor Wi-Fi/Bluetooth buffers.
- **External Octal PSRAM (8 MB)**:
  - ~7 MB dedicated to dynamic kernel heap.
  - 2 MB reserved for userland execution pool (`psram_exec`):
    - Executable text mapping on instruction bus: `0x42800000` (1 MB).
    - Data mapping directly above the text half (1 MB).
    - 32 slots of 32 KB.

---

## 9. Known Issues & Technical Debt

1. **Light Sleep & Low-Power CPU WFI Idle — IMPLEMENTED**: While platform-level RTC light sleep (`rtc.sleep_light()`) remains restricted due to octal PSRAM clock domain suspension risks on this HAL generation, safe low-power CPU sleep is now fully implemented via hardware Wait-For-Interrupt (`waiti 0`). The scheduler's idle task puts the Xtensa LX7 CPU into clock-gated low-power mode while awaiting timer ticks or hardware interrupts instead of executing a hot spin loop. Additionally, `/dev/power` exposes `POWER_SLEEP` and `POWER_IDLE` ioctls, and the userland utility `/bin/power sleep [SECONDS]` cleanly sleeps the CPU for the requested duration without resetting the board or hanging the bus.
2. **EspFs Compaction Sparse Hole Preservation — FIXED**: Log-structured filesystem compaction previously materialized sparse holes as explicit zero-filled flash records and assigned distinct extent headers for every chunk, risking size expansion on heavily fragmented or sparse files. Compaction now actively inspects extent data buffers: all-zero chunk extents are omitted from flash writes, preserving sparse holes. If the file contains trailing zero regions or is completely sparse, a lightweight 8-byte `Truncate` log record is appended to preserve the logical file size upon reboot/replay without consuming data payload flash sectors.
3. **Plaintext Password Storage & Dedicated Key Derivation Function — FIXED**: `/etc/passwd` stores credentials derived with **PBKDF2-HMAC-SHA256 (RFC 8018)** (`user:$pbkdf2-sha256$i=1000$<salt-hex>$<hash-hex>`) utilizing 1,000 iterations and a 16-byte hardware TRNG salt, computed kernel-side via `/dev/passwd`. `ssh::auth::check_password` recomputes the PBKDF2 digest and compares in constant time (`ct_eq`), while retaining backward compatibility for legacy hashes.
4. **Shared SSH Host Key — FIXED**: The SSH daemon no longer relies on a shared hardcoded development seed. On initial boot, the kernel generates a cryptographically secure 32-byte Ed25519 seed from the hardware TRNG (`esp_hal::rng::Rng`) and stores it in dedicated NVS flash sector 1 (`0x0000_A000`, `ESHK` format + CRC). Subsequent boots read the stored seed, ensuring consistent host fingerprints without client host key rotation warnings.
5. **Passwordless Public-Key Authentication — IMPLEMENTED**: OpenSSH `ssh-ed25519` keys configured in `/etc/authorized_keys` are dynamically resolved via VFS, base64-decoded, and verified in constant time (`ct_eq`), enabling passwordless SSH access.
6. **Process Slot Leaks & Reparenting — FIXED**: Orphaned child processes are automatically reparented to `PID 1` (`init-sup`). `sys_wait` implements `WNOHANG` (exposed via `libc::waitpid`), and `/bin/sh` non-blockingly reaps background jobs (`&`), preventing PSRAM-Exec slot exhaustion.
7. **Non-Reentrant Kernel Mutex Deadlock Diagnostics — FIXED**: Kernel `Mutex` disables CPU interrupts while held to protect shared resources across task contexts and interrupt handlers. To eliminate silent deadlocks when a mutex was inadvertently acquired twice on the same CPU core, atomic owner tracking was implemented. Re-entering an already held mutex on the same core is detected immediately in `lock()` and aborts with a descriptive panic indicating the core ID before spinning, preventing un-diagnosable hardware watchdog hangs. In `try_lock()`, same-core re-entrancy returns `None` safely.
8. **Xtensa Windowed-ABI Frame-Pointer (`a7`) Syscall Clobber — FIXED**: With `-C force-frame-pointers`, LLVM Xtensa reserves `a7` as the frame pointer and passes any 7th C parameter (`arg5`) on the stack at `[a7 + 32]`; binding `in("a7") arg4` alongside `in("a8") arg5` in inline `asm!` caused LLVM to overwrite `a7` before loading `arg5`, triggering a `LoadProhibited` (`EXCVADDR=0x20`) fault when `arg5` was non-constant. `userland/libc` now routes all syscalls through a 6-register `#[unsafe(naked)] extern "C" fn sys5` trampoline (`entry a1, 32; syscall; retw.n`) and passes `MountReq*` for `Syscall::Mount (43)`, eliminating stack-passed syscall arguments altogether.
9. **UART0 128-Byte RX FIFO Burst-Paste Overflow — FIXED**: Redrawing the full prompt and line buffer on every keystroke (`O(N^2)` TX bytes) starved RX draining when pasting >100-byte command lines at 115200 baud, latching ESP32-S3 `UART0` `rxfifo_ovf`. `/bin/sh` now emits a single `O(1)` character write when appending at end-of-line (`pos == len`), `SessionChannel::write` drains pending `UART0` RX bytes into the 16 KB session ring during console output, and `drivers/uart.rs` resets and clock-syncs `rxfifo_rst` (`reg_update`) if `rxfifo_ovf` ever asserts.
10. **Non-`PT_LOAD` ELF Flash Bloat & Multi-User Authorization Gaps — FIXED**: Linking userland binaries with `ld --emit-relocs` previously left ~69% (`~1.95 MB`) of non-alloc `.symtab`, `.strtab`, `.rela.*`, and 4 KB padding inside every embedded binary. `kernel/build.rs::compact_elf()` now repacks each ELF after extracting `R_XTENSA_32` fixups while preserving `PT_LOAD` segments and `SHF_ALLOC` section headers, cutting the 210-binary firmware image from `3,802,816 B` (`90.67%`) down to `2,167,888 B` (`51.69%` of the 4 MB `factory` partition). Concurrently, multi-user boundaries were tightened across VFS parent-directory `w+x` (`0o3`) mutation checks, caller `umask` and `(uid, gid)` creation inheritance, UID ownership guards on `sys_kill`/`sys_setpgid`, and `uid == 0` enforcement on `/dev/passwd` (`SET_PASSWORD_CMD`), `/dev/power`, `/dev/watchdog`, `/dev/wlan0`, `sys_settimeofday`, and `sys_ota_state(op=1)`.
11. **Scheduler Lock Re-Entry on the Foreign-Stack Path — FIXED**: `preempt_switch` restored `PS.INTLEVEL` with `interrupts::restore(prev)` *before* returning from its foreign-stack branch, while the `SCHED` guard was still live. Inside a level-1 handler `prev` carries `INTLEVEL 1`, so that call re-enabled the level-2 and level-3 interrupts esp-wifi runs on with the scheduler locked; a console `sdbench` run then panicked at random after 5 to 170 passes with `Kernel Mutex deadlock detected`, because the abandoned frame never ran the guard's `Drop`. The branch now sets a flag and the restore and the return both happen after the guard is dropped. The kernel `Mutex` also gained `#[track_caller]` plus owner-site tracking, so the panic names the lock and both call sites instead of only the core.

---

## 10. Changelog & Implementation History


### [0.2.0-dev] - 2026-10-14

#### Added
- **Master Plan Specification Compliance**:
  - Authored 13 comprehensive architectural specifications covering subsystem maturity audit (Levels 1–5), modular architecture boundaries, layered contracts, memory layout, preemptive scheduling, 30-syscall frozen ABI, VFS interfaces, Wi-Fi/TCP networking, SSH-2.0 cryptosystem, A/B OTA partition scheme, automated testing methodology, hardware pinout mapping, and POSIX/Linux NOMMU compatibility matrix.
- **Phase 1: Process Control & Orphan Reaping (P0)**:
  - Automatic reparenting of orphaned child processes to PID 1 (`init-sup`) upon parent exit.
  - Non-blocking `WNOHANG` flag support in `wait` system call.
  - Standard `waitpid(pid, status, options)` library function in userland libc.
  - Non-blocking background job reaping (`&`) in shell before printing interactive prompts.
  - Periodic supervisor reaping loop draining adopted zombie processes, preventing PSRAM-Exec slot exhaustion.
- **Phase 2: Core POSIX Userland & Observability Expansion (P0/P1)**:
  - Expanded userland application suite to **63 dynamic ELF binaries**, all operating within 16 KB PSRAM execution slot budgets:
    - `cp`: File copy with chunked streaming buffer transfer.
    - `head`: Print first N lines from files or standard input (`-n N`).
    - `tail`: Print last N lines using a circular ring buffer (`-n N`).
    - `wc`: Multi-file line, word, and byte counter.
    - `grep`: Substring pattern filtering over files or standard input.
    - `df`: VFS disk usage, block sizes, and mount point statistics.
    - `dmesg`: Userland viewer for kernel circular diagnostic buffer.
    - `date`: Human-readable system uptime clock formatter.
    - `sync`: Explicit VFS buffer flush utility to persistent flash storage.
    - `nslookup`: RFC 1035 UDP DNS client resolving IPv4 A-records from nameservers.
    - `curl`: HTTP/1.1 client for streaming web endpoints over TCP sockets.
    - `mv`: File move and rename utility with chunked streaming and source unlinking.
    - `stat`: File and directory metadata inspector computing exact byte sizes.
    - `tee`: Stream splitter duplicating standard input to standard output and files.
    - `env`: Environment variable, working directory, and operating system release viewer.
    - `clear`: Terminal screen reset and cursor repositioning via ANSI escape sequence.
    - `pwd`: Current working directory query from process execution context.
    - `poweroff`: Clean hardware shutdown placing development board into deep sleep.
    - `mount`: Active VFS mount table and filesystem type inspector.
    - `umount`: Filesystem unmount and busy/system-managed status reporter.
    - `less`: Interactive screen-by-screen file and stream pager with navigation controls.
    - `find`: Non-recursive BFS directory hierarchy search with name pattern matching.
    - `du`: Recursive disk space measurement for directory trees and individual files.
    - `service`: System daemon and service manager coordinating system and userland unit lifecycles.
    - `pkg`: System package manager inspecting binary metadata, execution architectures, and repository integrity.
    - `which`: Locates executable binary paths in the system binary path.
    - `true`: Standard POSIX utility returning success exit code 0.
    - `false`: Standard POSIX utility returning failure exit code 1.
- **Phase 3: Security Hardening & SSH Engine (P1)**:
  - Hardware TRNG generation of Ed25519 host key on initial boot.
  - Persistence of host key seed in dedicated NVS flash storage (`ESHK` format with CRC checksum), guaranteeing stable host identity across reboots.
  - Standalone RFC 4648 Base64 encoding and decoding engine.
  - Passwordless public-key SSH login support for `ssh-ed25519` keys via authorized keys file with constant-time verification.
  - SSH connection timeouts: 60-second authentication deadline and 300-second session idle timeout.
  - Clean TCP socket teardown on remote FIN/RST (`CloseWait`), immediately releasing shell sessions and channels.
  - Implemented `/dev/random` and `/dev/urandom` character devices streaming cryptographically secure random entropy directly from the on-chip True Random Number Generator.
- **Phase 4 & 5: Bus Drivers, BLE & OTA Resilience (P2)**:
  - Verified I2C and full-duplex SPI master drivers with userland ioctl memory protection.
  - Non-blocking BLE advertising integrated directly into the network task service loop.
  - Fixed OTA state machine image validation logic (correctly transitioning candidate images to `VALID` state).
  - Enhanced firmware image header verification with minimum size and segment bounds checks.
  - Bootloader slot and candidate verification state detection and notice printed during startup.
- **Phase 6: VFS Hierarchy, Dynamic Mounts & Kernel Observability (P2/P3)**:
  - Dynamic active mount table tracking in VFS (`/proc/mounts`) mapping devices, mount points, and filesystem types.
  - Mounted secondary in-memory scratch volume on `/mnt` alongside root and temporary mounts.
  - Added CPU architecture and dual-core topology metrics export (`/proc/cpuinfo`).
  - Added diagnostic circular ring buffer with microsecond timestamps and system version identifiers in ProcFs.
  - Boot-time creation of full standard Unix directory tree (`/sbin`, `/var`, `/var/log`, `/var/lib`, `/home`, `/mnt`) alongside root and temporary mounts.
- **Phase 7: Advanced Capabilities, Feature Gates & Test Suite Expansion (P3)**:
  - Verified clean release compilation with dual-core symmetric multiprocessing (SMP) and memory protection unit (PMS) feature gates.
  - Extended automated test suite to 135 tests passing with 100% success rate across DNS, crypto, VFS logic, and file search algorithms.
- **Phase 8: Hardware Watchdog, GPIO Subsystem, LittleFS Engine & Core Unix Expansion (P1/P2)**:
  - Implemented hardware Watchdog Timer driver with automatic boot reset reason decoding from on-chip ROM, distinguishing cold power-on, software reboot, deep sleep wakeup, RTC watchdog, timer group watchdogs, and brownout detector events.
  - Added dedicated character device for the watchdog supporting single-byte ping writes, structured status inspection on read, and control ioctls for feeding, status checking, and timeout configuration.
  - Integrated periodic background watchdog feeding into the kernel heartbeat task to continuously monitor scheduler liveness and guard against system hangs.
  - Exposed live watchdog metrics and boot reset reason diagnostics in the virtual process filesystem.
  - Implemented dedicated GPIO character device providing userland control over pin direction configuration, digital level writes, pin reads, and output toggling for pins 0 through 48.
  - Implemented a resilient LittleFS hierarchical filesystem engine featuring inode abstractions, subdirectories, byte-level file reads and writes, directory traversal, file truncation, and unlinking.
  - Expanded userland application suite to **68 dynamic ELF binaries**, linking watchdog administration (`wdt`), direct GPIO manipulation (`gpio`), Unix network interface reporter (`ifconfig`), standard system information tool (`uname`), and host name manager (`hostname`).
  - Initialized system host name configuration and startup profile in the persistent configuration hierarchy.
  - Extended the automated test suite to 142 tests passing with 100% success rate across watchdog logic, GPIO pin bounds, filesystem geometry, and system utilities.
- **Phase 9: Real-time Performance Monitoring, Stream Processing & Extended POSIX Suite (P1/P2)**:
  - Expanded userland application suite to **74 dynamic ELF binaries**, all operating within their 16 KB PSRAM execution slot budgets.
  - Implemented real-time system performance and task observer (`top`) rendering CPU clock frequencies, memory allocations, and task execution stack metrics with ANSI screen refresh.
  - Implemented user identity inspector (`whoami`) reporting current session username.
  - Implemented stream field extractor (`cut`) supporting custom delimiters and field column selection across files and pipelines.
  - Implemented stream character translator and deleter (`tr`) for translating byte ranges and stripping unwanted carriage returns from terminal streams.
  - Implemented standard Base64 encoding and decoding utility (`base64`) compliant with RFC 4648 for stream and file processing.
  - Implemented canonical hexadecimal and ASCII byte dumper (`hexdump`) for binary inspection of filesystem data and hardware character devices.
  - Integrated system startup script execution with environment profile sourcing.
  - Expanded the automated test suite to 146 tests passing with 100% success rate.
- **Phase 10: Hardware PWM & SAR ADC Drivers, Kernel ProcFs Introspection & Core System Expansion (P1/P2/P3)**:
  - Implemented LEDC hardware Pulse Width Modulation (PWM) driver with 8 independent channels (0 through 7), configurable timer frequencies (1 Hz to 40 MHz) with fractional 10.8 fixed-point divider calculation, 10-bit duty cycle resolution, and dynamic GPIO matrix pin routing for pins 0 through 48.
  - Added dedicated PWM character device supporting tabular channel status dumps on read, text commands (`config`, `duty`, `disable`) on write, and binary ioctl interfaces for channel configuration and duty cycle modulation.
  - Implemented SAR Analog-to-Digital Converter (ADC) driver for 10 analog channels (channels 0 through 9 corresponding to physical pins 1 through 10) with 12-bit hardware resolution, calibrated millivolt conversion (0 to 3300 mV), sample averaging, and fallback entropy smoothing.
  - Added dedicated ADC character device supporting formatted multichannel voltage readouts with ASCII visual bar gauges, text reading commands on write, and binary ioctls for raw conversion and millivolt queries.
  - Expanded virtual process filesystem introspection with registered character and block device driver table (`/proc/devices`), CPU interrupt lines, vectors, and scheduler tick counters (`/proc/interrupts`), flash partition layout and sector counts (`/proc/partitions`), and hardware cryptography engine status (`/proc/crypto`).
  - Added system power configuration node in the system filesystem (`/sys/power`) exposing CPU clock speed, APB clock speed, crystal frequency, and sleep mode capabilities.
  - Expanded userland application suite to **80 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets:
    - `adc`: Real-time ADC reader reporting channel voltages, raw 12-bit values, and graphical level gauges.
    - `pwm`: Multi-channel PWM configuration and duty cycle modulation utility.
    - `cal`: Standard Unix calendar utility printing formatted month grids and calculating day-of-week alignment.
    - `basename`: Strips directory paths and optional file suffixes.
    - `dirname`: Extracts parent directory paths from file path strings.
    - `lsof`: Lists open files, active file descriptors, network sockets, and mounted filesystems across the system.
  - Expanded the automated test suite to **157 tests passing with 100% success rate** across PWM clock calculations, ADC millivolt conversions, process filesystem structures, and Unix utility algorithms.
- **Phase 11: Inter-Process Communication Named Pipes (FIFOs), Stream Manipulation & Full System Utilities (P1/P2/P3)**:
  - Implemented named pipe (FIFO) inter-process communication within the virtual filesystem, supporting bounded in-memory byte queues with blocking and non-blocking read/write semantics across process boundaries.
  - Integrated named pipe creation into the filesystem syscall interface, preserving binary ABI backward compatibility via special mode bit flag detection.
  - Added userland C library binding and system utility for creating named pipes in file hierarchies.
  - Implemented byte-by-byte file comparison utility (`cmp`) identifying divergence offsets and line numbers.
  - Implemented in-place stream sorting utility (`sort`) supporting alphabetic order, reverse sorting, and numerical comparison.
  - Implemented duplicate line filter and reporter (`uniq`) supporting count prefixing and duplicate-only extraction.
  - Implemented system log generator (`logger`) appending structured syslog entries with facility and severity levels to persistent logs.
  - Implemented command construction utility (`xargs`) converting standard input streams into argument vectors for command batching.
  - Expanded userland application suite to **86 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **165 tests passing with 100% success rate** covering FIFO ring buffers, syscall mode detection, stream sorting, duplicate filtering, byte-by-byte comparison, and command batching.
- **Phase 12: Scheduled Daemon Services, System Resource Introspection & POSIX Tooling (P1/P2/P3)**:
  - Implemented scheduled cron daemon service managing periodic system tasks and background maintenance routines.
  - Added system load average, supported filesystem registry, and active IPC subsystem nodes to the virtual process filesystem.
  - Upgraded system calendar and date calculation to convert Unix epoch timestamps into UTC Gregorian calendar dates via Howard Hinnant's algorithm.
  - Implemented periodic command execution observer (`watch`) with ANSI screen clear and configurable cycle intervals.
  - Implemented printable character sequence scanner (`strings`) for binary files and memory streams.
  - Implemented temporary file and directory creator (`mktemp`) with pseudo-random entropy generation.
  - Implemented Inter-Process Communication facility reporter (`ipcs`) inspecting active named pipes, queues, and network endpoints.
  - Implemented command execution timeout supervisor (`timeout`) enforcing time limits and process termination.
  - Expanded userland application suite to **92 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **171 tests passing with 100% success rate** covering Gregorian date math, crontab parsing, mktemp entropy suffixes, strings extraction, and timeout status codes.
- **Phase 13: Interactive Text Editor, Archival Tooling & POSIX User Administration (P1/P2/P3)**:
  - Implemented interactive Unix line editor (`ed`) supporting line-by-line file inspection, text buffer appending, deletion, and persistent storage saving.
  - Implemented user and group identity reporter (`id`) resolving real and effective numerical and symbolic user and group identifiers.
  - Implemented session user switching utility (`su`) allowing seamless invocation of interactive shells with specified user credentials.
  - Implemented standard USTAR tape archiver (`tar`) supporting multi-file archive creation, table of contents inspection, and byte-precise file extraction.
  - Implemented virtual memory and system activity observer (`vmstat`) reporting thread scheduling frequencies, memory allocations, and tick rates.
  - Implemented line-by-line file difference comparator (`diff`) detecting divergences with unified difference indicators.
  - Expanded userland application suite to **98 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **177 tests passing with 100% success rate** covering USTAR block layouts, diff comparisons, line editor buffers, and user identity mappings.
- **Phase 14: Virtual Framebuffer Graphics, POSIX Scripting Expressions & System Administration (P1/P2/P3)**:
  - Implemented virtual monochrome framebuffer display driver supporting screen geometry inspection, clearing, filling, inverting, and direct byte rendering via standard device ioctls.
  - Added network neighbor ARP cache introspection to the virtual process filesystem.
  - Implemented standard POSIX conditional evaluator supporting file existence tests, string length checks, and relational comparisons for shell scripting.
  - Implemented mathematical and string expression evaluator computing arithmetic operations, modular arithmetic, and comparisons.
  - Implemented unified diff patch utility reading unified diff files and applying hunk modifications directly to target files.
  - Implemented network neighbor cache inspection utility displaying IP-to-MAC associations and interface bindings.
  - Implemented system log rotation utility monitoring log file sizes and archiving logs upon exceeding predefined thresholds.
  - Implemented framebuffer graphics diagnostic utility validating screen dimensions, drawing test patterns, inverting pixels, and verifying display buffers.
  - Expanded userland application suite to **104 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **183 tests passing with 100% success rate** covering framebuffer geometry calculations, arithmetic expression evaluation, POSIX conditional operators, diff patching, log rotation thresholds, and ARP table parsing.
- **Phase 15: Network Socket Plumbing, Terminal Introspection & Core Data Processing Tools (P1/P2/P3)**:
  - Added network device traffic statistics and routing table entries to the virtual process filesystem.
  - Implemented arbitrary TCP network connection and listener tool (`nc`) supporting client socket connections, server port listening, and bidirectional data streaming.
  - Implemented environment variable introspection utility (`printenv`) querying active session variables or displaying specific values.
  - Implemented sorted file comparison utility (`comm`) outputting unique and shared lines across three text columns with line suppression options.
  - Implemented line numbering utility (`nl`) formatting input streams with right-aligned line numbers and customizable padding.
  - Implemented text folding utility (`fold`) wrapping long lines to fixed column widths with whitespace-aware word boundaries.
  - Implemented file splitting utility (`split`) dividing large files into byte-size or line-count segments with alphabetic suffixes.
  - Expanded userland application suite to **110 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **189 tests passing with 100% success rate** covering sorted file column generation, line numbering padding, text folding, chunk suffix calculation, environment lookups, and network device metrics.
- **Phase 16: Kernel Boot Argument Introspection & Classic Unix Processing Tools (P1/P2/P3)**:
  - Added kernel command-line and boot argument introspection (`/proc/cmdline`) to the virtual process filesystem.
  - Implemented continuous string generation utility (`yes`) supporting bounded repetitions and default affirmation streaming.
  - Implemented character-wise line reversal utility (`rev`) processing file inputs and standard streams.
  - Implemented multi-file line merging tool (`paste`) supporting custom column delimiters and parallel line interleaving.
  - Implemented tab-to-space expansion utility (`expand`) replacing horizontal tab characters with column-aligned spaces.
  - Implemented space-to-tab compression utility (`unexpand`) reducing consecutive column spaces into tab stops.
  - Implemented prime factorization utility (`factor`) decomposing large integer inputs into prime factors using trial division and 6k±1 optimization.
  - Expanded userland application suite to **116 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **194 tests passing with 100% success rate** covering prime factor decomposition, string reversal, multi-file line merging, tab expansion, and boot command-line introspection.
- **Phase 17: System Statistics Introspection, POSIX Integrity & Extended Command Toolchain (P1/P2/P3)**:
  - Added system-wide CPU tick counters, context switch tallies, process counters, and boot timestamps (`/proc/stat`) to the virtual process filesystem.
  - Implemented sequence generator utility (`seq`) supporting positive/negative increments, customizable separators, and equalized zero-padding.
  - Implemented hangup-immune process execution utility (`nohup`) with automatic output redirection to non-volatile terminal logs.
  - Implemented random permutation and shuffling tool (`shuf`) with Fisher-Yates entropy scrambling over input files, command arguments, and numeric ranges.
  - Implemented classic octal/hex/decimal dump utility (`od`) formatting byte sequences with octal offsets and character escape visualization.
  - Implemented absolute path canonicalization tool (`realpath`) resolving relative directory segments, parent traversal, and current working directory prefixes.
  - Implemented POSIX standard 32-bit CRC checksum and byte count utility (`cksum`) compliant with IEEE Std 1003.1.
  - Expanded userland application suite to **122 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Resolved EspFs compaction log size expansion by skipping all-zero chunks to preserve sparse holes and recording logical file sizes with lightweight truncation markers.
  - Resolved non-reentrant kernel mutex hangs by implementing core-aware owner tracking and immediate panic diagnostics on same-core re-entry.
  - Resolved CPU light sleep and idle power consumption by implementing hardware wait-for-interrupt low-power sleep in the scheduler idle task and power control ioctl, replacing hot spin loops without bus hangs.
  - Expanded automated test suite to **198 tests passing with 100% success rate** covering sequence generation, path canonicalization, POSIX checksum vectors, and CPU statistics introspection.
- **Phase 18: System Configuration Plumbing, Desk Calculator & Core POSIX Expansion (P1/P2/P3)**:
  - Initialized standard Unix configuration hierarchy on initial boot with persistent host lookup tables, domain name resolution records, operating system release metadata, issue banners, and user group definitions.
  - Implemented static hostname resolution in network diagnostic utilities, resolving local loopback and device hostnames directly from system host configuration without requiring external domain name queries.
  - Added dynamic nameserver extraction from system resolver configuration for domain name lookups.
  - Implemented execution duration profiler and timer tool (`time`) measuring real wall-clock elapsed execution time and tracking child process exit status codes.
  - Implemented symbolic target and path canonicalization utility (`readlink`) resolving parent directory traversal and suppressing trailing delimiters.
  - Implemented standard terminal identification tool (`tty`) detecting character device streams versus redirected regular file descriptors on standard input.
  - Implemented user group membership query tool (`groups`) resolving primary and supplementary group affiliations from the system group configuration.
  - Implemented numeric host identifier utility (`hostid`) computing a stable 32-bit hexadecimal identifier from system hostname parameters.
  - Implemented classic Unix Desk Calculator (`dc`) supporting reverse-Polish notation stack arithmetic, stack duplication, reversal, and stack dump inspection.
  - Expanded userland application suite to **128 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **204 tests passing with 100% success rate** covering static host resolution, resolver parsing, reverse-Polish stack evaluation, host identification hashing, group membership matching, and execution duration formatting.
- **Phase 19: Kernel Sysctl Introspection, Infix Arithmetic & Standard Process Execution (P1/P2/P3)**:
  - Implemented virtual system control introspection nodes in the virtual process filesystem exposing kernel hostnames, OS release identifiers, OS types, build versions, and memory statistics with dynamic write support for live hostname updates.
  - Implemented standard Unix system control administration utility (`sysctl`) supporting bulk variable enumeration, specific variable querying, and dynamic runtime parameter configuration.
  - Implemented available processor count reporting utility (`nproc`) distinguishing active symmetric multiprocessing cores from uniprocessor execution and supporting hardware processor query flags.
  - Implemented user login identity inspection utility (`logname`) querying authenticated session usernames from system configuration.
  - Implemented root directory jail execution utility (`chroot`) changing process execution roots and launching subshells or batch commands within specified directory environments.
  - Implemented standard pagination and print formatting utility (`pr`) formatting text streams with title banners, page counts, customizable page lengths, and trailer margins.
  - Implemented classic Unix infix arithmetic calculator (`bc`) supporting standard mathematical expressions with parentheses, operator precedence, modulo, and exponentiation using Dijkstra's Shunting-Yard evaluation algorithm.
  - Expanded userland application suite to **134 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **209 tests passing with 100% success rate** covering system parameter paths, infix arithmetic precedence, pagination page geometries, processor core parsing, and command path resolution.
- **Phase 20: System Logging Infrastructure, Topological Sorting, Stream Formatting & Text Processing (P1/P2/P3)**:
  - Initialized persistent system logging hierarchy with automatic creation of persistent system log journals and kernel ring buffer message persistence on boot.
  - Enhanced kernel ring buffer viewer (`dmesg`) supporting kernel memory ring introspection, persistent system log interrogation, custom log file reading, and command-line usage guidance.
  - Implemented classic Unix paragraph reflow and text formatting utility (`fmt`) supporting customizable line widths, word wrapping, paragraph preservation, and split-only formatting mode.
  - Implemented POSIX topological sorting utility (`tsort`) resolving directed acyclic graph partial orderings, dependency pipelines, and detecting dependency cycles.
  - Implemented context-based file splitting utility (`csplit`) dividing input streams by line number offsets or regular pattern context boundaries with configurable chunk prefix naming and byte-count telemetry.
  - Implemented process execution priority utility (`nice`) querying default scheduling niceness and executing child processes with priority adjustments.
  - Implemented DOS-to-Unix line termination conversion utility (`dos2unix`) stripping carriage return characters from CRLF streams and files with in-place atomic replacement.
  - Implemented Unix-to-DOS line termination conversion utility (`unix2dos`) converting LF stream delimiters to CRLF sequences with in-place atomic file modification.
  - Implemented shell environment variable export utility (`export`) for runtime environment configuration and cleanly integrated system initialization hooks.
- **Phase 21: Active Session Introspection, Base32 RFC Encoding, File Permissions & Host Resolution (P1/P2/P3)**:
  - Implemented kernel active session tracking and exposed `/proc/sessions` in the virtual process filesystem reporting active session IDs, usernames, terminal lines, and connection status.
  - Implemented standard Unix logged-in user inspection utility (`who`) displaying logged-on users, terminal assignments, and connection identifiers with optional table headers.
  - Implemented comprehensive system uptime and session observer utility (`w`) reporting real system uptime, system load averages, and active session processes.
  - Implemented RFC 4648 standard Base32 encoder and decoder utility (`base32`) supporting both stream encoding and decoding with standard 5-byte block padding.
  - Implemented POSIX file ownership administration utility (`chown`) parsing user and group specifiers and applying ownership attributes to files.
  - Implemented standard POSIX file permissions mode utility (`chmod`) parsing octal mode masks and updating file access bits.
  - Implemented host domain name resolution utility (`host`) performing static lookup from system host tables with fallback to recursive domain name resolution.
- **Phase 22: Dual-Zone Memory Introspection, Path Portability, Sizing & Table Columnation (P1/P2/P3)**:
  - Implemented dual-zone memory architecture reporting (`/proc/zoneinfo`) in the virtual process filesystem distinguishing fast internal SRAM from external Octal PSRAM heaps and slot pools.
  - Implemented standard POSIX single-file removal utility (`unlink`) invoking the file unlinking kernel syscall directly with path verification.
  - Implemented file sizing and truncation utility (`truncate`) adjusting file sizes, padding with sparse zeros or truncating content with suffix support.
  - Implemented sub-millisecond microsecond delay utility (`usleep`) facilitating fine-grained timing intervals for scripts and diagnostic tools.
  - Implemented POSIX pathname portability validation utility (`pathchk`) validating path lengths, filename component limits, and portable character sets.
  - Implemented terminal state and attribute reset utility (`reset`) sending standard ANSI initialization sequences and clearing display attributes.
  - Implemented tabular stream and file columnation utility (`column`) aligning variable-width fields into formatted tables with custom delimiter support.
  - Expanded userland application suite to **153 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **224 tests passing with 100% success rate** covering memory zone parsing, path portability rules, truncation sizing suffixes, microsecond time conversions, and table columnation.
- **Phase 23: Disk I/O Introspection, Block Duplication, ELF Sizing & User/Link Management (P1/P2/P3)**:
  - Implemented kernel storage I/O statistics introspection (`/proc/diskstats`) in the virtual process filesystem providing standard Linux-compliant sector counts, read/write I/O operations, and device metrics.
  - Implemented active user reporting utility (`users`) enumerating active login sessions and printing logged-in user names.
  - Implemented POSIX file group ownership administration utility (`chgrp`) supporting recursive directory traversals, numeric GIDs, and group names.
  - Implemented standard link creation utility (`ln`) creating symbolic and hard links with force overwriting and verbosity options.
  - Implemented classic 16-bit checksum and block count utility (`sum`) implementing both BSD right-rotation and System V accumulation checksum algorithms.
  - Implemented low-level data duplicator and block transfer utility (`dd`) supporting custom block sizes (`bs`, `ibs`, `obs`), block skips, seek offsets, block counts, and transfer telemetry reporting.
  - Implemented ELF binary inspector utility (`size`) parsing ELF headers, section headers, and program load segments to report text, data, and bss allocations in decimal and hexadecimal.
  - Expanded userland application suite to **159 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **228 tests passing with 100% success rate** covering diskstats parsing, block multiplier parsing, BSD/SysV checksum math, and ELF segment sizing.
- **Phase 24: Kernel Modules Introspection, Relational Joins, Database Lookups & Process Niceness (P1/P2/P3)**:
  - Implemented kernel module and subsystem introspection (`/proc/modules`) in the virtual process filesystem tracking active drivers, memory footprints, references, and operational states.
  - Implemented kernel module listing utility (`lsmod`) parsing active kernel subsystems and drivers into formatted tabular views.
  - Implemented kernel module metadata inspector (`modinfo`) providing structured queries for module descriptions, authorship, licensing, and versioning.
  - Implemented administrative database query utility (`getent`) resolving entries from user accounts, groups, host mappings, protocols, and network services.
  - Implemented POSIX relational stream join utility (`join`) performing streaming relational joins on sorted keys with custom field selectors and delimiter control.
  - Implemented fast prefix lookup utility (`look`) searching sorted files and administrative dictionaries with case-insensitive matching support.
  - Implemented running process priority alteration utility (`renice`) dynamically adjusting scheduling niceness within valid priority bounds with verification.
  - Expanded userland application suite to **165 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **232 tests passing with 100% success rate** covering modules parsing, streaming join algorithms, case folding prefix matching, and database record lookups.
- **Cryptographic Security & Architectural Consistency Alignment**:
  - Upgraded credential key derivation to formal PBKDF2-HMAC-SHA256 (RFC 8018) with 1,000 iterations and a 16-byte hardware TRNG salt, replacing basic salted SHA-256.
  - Implemented constant-time verification for PBKDF2-derived passwords, legacy salted hashes, and plaintext in the SSH daemon.
  - Aligned userland application metrics consistently across all documentation sections to reflect all 165 dynamic ELF binaries.
  - Clarified runtime architecture distinguishing default uniprocessor execution for real-time Wi-Fi responsiveness from opt-in dual-core multiprocessing, and baseline slot memory safety from opt-in hardware memory protection.
- **Phase 25 — Advanced Inspection, Process Signaling & Secure Destruction**:
  - Implemented file format inspector (`file`) recognizing Xtensa ELF executables, shebang scripts, TAR archives, JSON, markup, and ASCII text with CRLF detection.
  - Implemented ELF structural inspector (`readelf`) decoding 32-bit ELF headers, segment program tables, and section headers.
  - Implemented reverse stream concatenator (`tac`) streaming file lines in reverse order for tail-first log analysis.
  - Implemented process lookup utility (`pgrep`) scanning process commandlines with name filtering and exact matching.
  - Implemented process signaling utility (`pkill`) dispatching signals to active processes matched by executable name.
  - Implemented multi-pass secure file destruction utility (`shred`) overwriting files with cryptographic pseudo-random data, optional zero-pass wiping, and file truncation/removal.
  - Added synthetic swap and miscellaneous device nodes to the virtual process filesystem (`/proc/swaps` and `/proc/misc`).
  - Expanded userland application suite to **171 dynamic ELF binaries**, all linking within their 16 KB PSRAM execution slot budgets.
  - Expanded automated test suite to **238 tests passing with 100% success rate** covering file classification, readelf parsing, tac line reversal, pgrep/pkill matching, shred entropy overwrite, and procfs nodes.
- **Phase 26 — Linux From Scratch (LFS 13.1-systemd) & POSIX Subsystem Completion**:
  - Extended syscall ABI from 30 to **48 syscalls (`0..=47`)**, adding `Getpgid`, `Setpgid`, `Getpid`, `Getppid`, `Stat`, `Lstat`, `Symlink`, `Readlink`, `Rename`, `Chmod`, `Chown`, `Chroot`, `Flock`, `Mount`, `Umount`, `Tcsetpgrp`, `Getuid`, and `Setuid`.
  - Upgraded VFS, `RamFs`, `EspFs` (new log records `MkSymlink`, `SetAttr`, `Rename`), and `LittleFs` (genuine 60 KB NOR flash persistence at `0x0001_1000` with `ELFS` + IEEE CRC32 mounted at `/mnt/lfs`) with cross-mount symlinks, `chroot` confinement (`normalize_rooted`), sticky-bit (`0o1000`) unlink protection, `O_EXCL` atomic creation, and kernel advisory file locking (`flock`).
  - Added 4 KB circular kernel diagnostic ring buffer (`klog.rs`) wired to `/dev/log` and `/proc/dmesg`, live flash sector I/O counters in `/proc/diskstats`, dynamic `/proc/self` symlink, and `/proc/<pid>/{stat,cmdline,mounts,status}`.
  - Hardened multi-user authentication: `drivers/ssh/auth.rs` unconditionally rejects empty, `x`, `*`, and `!`-locked password fields; `/dev/passwd` performs non-destructive 7-field POSIX upserts in `/etc/passwd`.
  - Upgraded `/bin/sh` with `<`, `>`, `>>`, `2>`, `2>&1` redirections, `;`/`&&`/`||` conditional chains, `$VAR`/`${VAR}`/`$?`/`$$` expansion, `export`/`unset`/`.` (`source`)/`history` builtins, `/root/.sh_history`, and `setpgid` + `tcsetpgrp` foreground TTY job control.
  - Implemented Micro-Systemd (`init`, `systemctl`, `service`) parsing declarative `/etc/services.d/*.service` units with Kahn DAG topological ordering (`After=`, `Requires=`), `Restart=no|always|on-failure` backoff supervision, `/var/log/<unit>.log` capture, and `/run/init.ctl` runtime control.
  - Expanded userland application suite to **178 dynamic ELF binaries** (adding `sed`, `lscpu`, `useradd`, `flock`, `userdel`, `groupadd`, `systemctl`, and upgrading `stat`, `ls`, `ln`, `readlink`, `chmod`, `chown`, `chgrp`, `chroot`, `mv`, `mount`, `umount`, `df`, `pkg`, `id`, `whoami`, `su`, `httpd`, `netstat`, `tee`, `logger`), all linking within their 16 KB PSRAM execution slot budgets.
  - Hardened Xtensa Windowed-ABI syscall dispatch (`#[unsafe(naked)] extern "C" fn sys5` + `MountReq*`), added live `/proc/fsstat` filesystem capacity reporting for `/bin/df`, auto-mounted `/mnt/lfs` (`LittleFs`) at boot, and implemented full-duplex `UART0` RX draining + `rxfifo_ovf` recovery with `O(1)` shell echo.
  - Verified end-to-end on physical **ESP32-S3-WROOM-1-N16R8** hardware (`COM4`, 16 MB Flash, 8 MB Octal PSRAM) including NOR flash persistence across `reboot` (`RTC_SW_SYS_RST`) in both `EspFs` and `LittleFs`, alongside **255 host unit tests passing with 100% success rate** across 7 harnesses.
- **Phase 27 — ELF Compaction, Multi-User Security Hardening, Persistent CoreDumps & Full LFS 13.1-systemd Expansion**:
  - Added build-time `compact_elf()` repacker in `kernel/build.rs`, stripping non-loadable `.symtab`/`.strtab`/`.rela.*`/4 KB alignment padding after `extract_fixups` while preserving `PT_LOAD` segments and `SHF_ALLOC` section headers — expanding the userland suite from 178 to **210 dynamic ELF binaries** while reducing the firmware flash image from `3,802,816 B` (`90.67%`) to **`2,167,888 B` (`51.69%` of `factory`)**.
  - Extended syscall ABI from 48 to **50 syscalls (`0..=49`)**, adding `Priority (48)` (`nice` `-20..=19` ↔ scheduler priority `1..=40`, baseline `PRIO_DEFAULT = 20`) and `Umask (49)` (per-process creation mask, default `0o022`, inherited on `spawn`).
  - Hardened multi-user security across VFS and drivers: parent-directory `w+x` (`0o3`) write checks on `create`/`symlink`/`unlink`/`rename`, caller `(uid, gid)` & `umask` application on created files/directories, UID ownership enforcement in `sys_kill` and `sys_setpgid`, `uid == 0` privilege guards on `/dev/passwd` (`SET_PASSWORD_CMD`), `/dev/power`, `/dev/watchdog` configuration, `/dev/wlan0` connect/disconnect, `sys_settimeofday`, and `sys_ota_state(op=1)`, plus `VERIFY_PASSWORD_CMD` for constant-time `su`/`login` authentication.
  - Implemented persistent userland fault coredump capture (`kernel/src/coredump.rs` + `syscall/trap.rs`), recording 64-byte CRC32-protected `ECDP` frames into `0x00FF_0000` (`coredump` partition) and terminating only the faulting userland process (`128 + sig`) without panicking the kernel.
  - Expanded `ProcFs` with `/proc/<pid>/fd` (per-FD symlinks), `/proc/<pid>/maps` (live `ITEXT`, `UDATA`, and `[stack]` ranges), `/proc/<pid>/cwd`, `/proc/locks`, `/proc/coredump`, `/proc/bootstat`, and `Nice`/`Umask` fields in `/proc/<pid>/{status,stat}`.
  - Upgraded `/bin/sh` (`umask` builtin and single-line/multi-line `if/then/else/fi`, `while/do/done`, `for/in/do/done` control flow within `16,179 / 16,384 B` `ITEXT`), `nice`, `renice`, `lsof`, `init`, `rm` (`-rf`), `mkdir` (`-p -m`), `cp` (`-r -p -a`), `su`, and `test`/`[` (plus `/bin/{[,gunzip,zcat,lastb,egrep,fgrep}` symlinks).
  - Added 32 new LFS 13.1-systemd userland utilities (`journalctl`, `hostnamectl`, `timedatectl`, `localectl`, `systemd-tmpfiles`, `systemd-analyze`, `coredumpctl`, `printf`, `rmdir`, `install`, `stty`, `sha256sum`, `md5sum`, `login`, `usermod`, `groupdel`, `chpasswd`, `nologin`, `last`, `pstree`, `pidof`, `killall`, `pmap`, `pwdx`, `findmnt`, `mountpoint`, `lsblk`, `lslocks`, `uuidgen`, `ss`, RFC 1952/1951 DEFLATE `gzip`, and `awk`), verified via `cargo build --release`, `cargo check --release --features "smp pms"`, and **261 host unit tests passing with 100% success rate**.
- **Phase 29 — Scheduler Lock Re-Entry on the Foreign-Stack Path**:
  - `preempt_switch` no longer restores interrupt state inside its `SCHED` guard. The foreign-stack branch (a tick landing on an esp-wifi heap stack, API-002) used to `interrupts::restore(prev); return;` with the lock still held, which re-armed the level-2 and level-3 esp-wifi interrupts under the lock; the frame could then be abandoned with the owner set, and the next `SCHED.lock()` anywhere panicked with `Kernel Mutex deadlock detected`. Diagnosed from a gdb backtrace over the built-in USB-JTAG, to `preempt_switch` on the foreign-stack path.
  - Kernel `Mutex` now reports which lock and both call sites on a re-entry: `#[track_caller]` on `lock()` and an owner-site field cleared on release. Without it the panic named only the core, which is not actionable.
  - Added `tools/sd_console_soak.py`, the regression harness for this defect: repeated console `sdbench` runs, reported pass by pass, against a board that had panicked after 5 to 170 passes.
- **Phase 28 — A Real Hardware Watchdog**:
  - `kernel/src/drivers/watchdog.rs` now arms the RTC watchdog (`RWDT` stage 0, `ResetSystem`, 10 s) instead of only counting feeds, so a board frozen with interrupts masked is reset by hardware and recovers on its own; a reset from it is reported as `RTC Watchdog Reset` on the next boot.
  - The boot sequence feeds at each step whose duration is bounded (mounts, LittleFS, each userland rewrite, SD/FAT32), and the heartbeat task feeds every 500 ms as the steady-state authority.
  - Retiming applies to the hardware and feeds immediately; `/dev/watchdog` write and `WDT_IOC_FEED`/`WDT_IOC_SET_TIMEOUT`/`WDT_IOC_ENABLE` are now root-only, matching what this document already claimed.
  - Added `wdt timeout <N>`, `wdt off|on` and `wdt hang` (root-only self-test: mask interrupts and spin so the timer's recovery can be observed), plus a `hardware:` field in `/dev/watchdog` and `/proc/watchdog`.

### [0.1.0] - 2026-08-06

#### Added
- Initial release of EspressoOS monolithic `no_std` kernel in Rust for ESP32-S3.
- Preemptive multitasking driven by SYSTIMER at 100 Hz.
- 8 MB Octal PSRAM support with 1 MB reserved for PSRAM execution pool (32 slots of 16 KB).
- Dynamic ELF binary loader with literal fixup table relocations.
- Persistent EspFs log-structured filesystem on NOR flash.
- Wi-Fi Station (STA) driver with `smoltcp` IPv4 TCP/UDP stack and DHCP client.
- SSH-2.0 daemon supporting curve25519-sha256, ssh-ed25519, and chacha20-poly1305@openssh.com.
- Interactive `/bin/sh` shell with multi-stage pipelines and redirection.
- Initial suite of 35 userland binaries in `/bin/*`.

---

## License

Licensed under the **GNU General Public License, version 3 or later**. See
[LICENSE](LICENSE). Third-party notices, including the MIT licence of the
upstream EspressoOS project this tree is forked from, are in
[THIRD_PARTY.md](THIRD_PARTY.md).

## Contact

Author: **Jorge Gaspar Beltre Rivera**  
Project: **EspressoOS — A `no_std` Unix-like Operating System in Rust for ESP32-S3**


<p align="center">
  <a href="https://www.linkedin.com/in/jorge-gaspar-beltre-rivera/" target="_blank"><img src="https://user-images.githubusercontent.com/74038190/235294012-0a55e343-37ad-4b0f-924f-c8431d9d2483.gif" alt="LinkedIn" width="100"></a>
  <a href="https://github.com/JorgeGBeltre" target="_blank"><img src="https://user-images.githubusercontent.com/74038190/212257468-1e9a91f1-b626-4baa-b15d-5c385dfa7ed2.gif" alt="GitHub" width="100"></a>
  <a href="mailto:Jorgegaspar3021@gmail.com"><img src="https://user-images.githubusercontent.com/74038190/216122065-2f028bae-25d6-4a3c-bc9f-175394ed5011.png" alt="E-Mail" width="100"></a>

</p>

## Support

This project is developed independently. Even a small contribution helps me dedicate more time to development, testing, and releasing new features.


 <p align="center">
  <a href="https://www.paypal.com/donate/?hosted_button_id=2VLA8BWT967LU">
    <img src="https://www.paypalobjects.com/webstatic/icon/pp258.png"
         alt="Donate with PayPal"
         height="60">
  </a>
</p>
