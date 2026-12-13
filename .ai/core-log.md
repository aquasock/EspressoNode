## 1 COMMIT Unreleased 2026-12-09T21:02:26-07:00

#### Coming From:

Unreleased 30c4bc9

#### Purpose:

Create this project's own core memory and take ownership of the EspressoOS port that until now lived as uncommitted files in a clone of somebody else's repository.

#### Outcome:

EspressoNode now exists as its own repository at `aquasock/EspressoNode`, holding the EspressoOS fork ported to the Nano ESP32 carrier, and its `.ai` folder describes this project rather than the one it was copied from. The tree was moved from `espresso-work/EspressoOS` to `/run/media/vash/GIT/EspressoNode` on the same filesystem, flattened so the repository root is the project root, and committed as `30c4bc9` with 29 changed files and 612 insertions: the Nano ESP32 port (I2C remapped to GPIO 11/12, SPI2 to GPIO 48/38/47, console input read from the USB Serial/JTAG endpoint rather than only UART0), session identity so an SSH login applies the account's uid, gid and home instead of silently running as root, 16 userland slots of 32 KB, the microSD block device at `/dev/sd0`, read-only FAT32 mounted at `/mnt/sd` with long-filename support, the panel select and reset driven at boot, a `TC_RAW` ioctl that stops the session terminal rewriting `0x0a` as CRLF, and a scheduler guard that refuses to save a frame whose stack pointer is not inside the running task's own stack. `origin` points at `aquasock/EspressoNode` and `upstream` at the original project with its push URL disabled, so a push to somebody else's repository fails rather than succeeding by accident. The inherited control files are not deleted: `.ai/core-log.md` and `.ai/core-reference.md` arrived as a copy of TinyNode's, describing a Reticulum node with a LoRa link and an I2C sensor stack, and both were archived to `.ai/archived_logs/tinynode-inherited-ai-2026-12-09-210226.tar.gz` before being replaced here. Build PASS from the new path with no stale references to the old one, and the image saved from it is 2183840 bytes, sha256 `cf6c46bf9a96f9806cce2e37792734598cffc1527493f150a9061de3a5c69d7b`, which is byte-identical to the firmware already on the board, so relocating the tree changed nothing material. The hardware state carried into this project: the card mounts and reads byte-exactly, with `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2` for the 64 KiB test file, and the panel's pixel snow is gone, which the operator confirmed, after its floating select was driven high and its reset held low. One defect is open and is the first thing this project should settle: roughly one SSH session in three stalls partway through a bulk transfer and can leave the board needing a hard reset, it reproduces only over SSH and never in ten consecutive local reads, and the scan does not list the configured SSID at all while the board reports `state: Connected` at −72 dBm. Two mistakes made in the previous cycle are recorded in the reference so they are not repeated: `current` was never stale, because `sched_repaired` reads 0 against `sched_deferred` 114, and interrupt level is 3 on every switch, so a resumed task inheriting an elevated `PS.INTLEVEL` is not the mechanism. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, confirmed through `git diff` that `.ai/core.md` was not changed, wrote this as entry 1 in a fresh log rather than entry 82 in an inherited one, validated it as six sections in canonical order with single-paragraph prose and no lists or tables, checked the three Status values against the allowed set, kept `None.` in Files Modified because this cycle changed only project-control metadata, and confirmed the new reference's 24 records, its index of 24 lines and its 24 distinct record ids are aligned in the same order with no duplicates.

#### Next Steps:

Settle the SSH stall before anything else is built on transfer, and do it by measurement rather than theory: sample RSSI and association state once a second on the console while a bulk `sdbench` stream runs, and count association drops, because a link that holds steady points at the driver and a link that drops confirms the radio. FAT32 is read-only, so the board can download and cannot upload, and `/proc/mounts` reporting the volume as `rw` is cosmetic and should be corrected or implemented. The panel's select and reset are driven but the panel has no driver, so it is dark by design. `.ai/core.md` in this project still names `https://github.com/aquasock/Escapement.git` as the repository and still describes deploying to a T Watch Ultra in its standard workflow; both are inherited from another project, `.ai/core.md` is restricted and was not edited, and the operator should correct them.

#### Files Modified:

None.

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 2 COMMIT Unreleased 2026-12-09T22:01:50-07:00

#### Coming From:

Unreleased e241546

#### Purpose:

Attribute the intermittent SSH bulk-transfer stall by measurement, instrumenting the radio, the TCP socket, the SSH channel and the net task's liveness on the board and driving repeatable hashed transfers from the host.

#### Outcome:

The stall is a whole-board deadlock between this kernel's interrupt-masking `Mutex` and esp-wifi's own task switcher, not a radio, TCP-window or SSH-window fault, and the evidence is a JTAG halt of the frozen chip rather than inference. New instrumentation is `kernel/src/drivers/netdiag.rs`, published as `/proc/net/diag` and printed once a second by the new userland `netmon` from its own task: net-loop count, `sched_deferred` and `sched_repaired`, association, RSSI from `esp_wifi_sta_get_rssi`, station connect, disconnect and beacon-timeout events with reason, BSSID and channel, smoltcp socket state and queues, and SSH state, peer window, framed-but-unsent bytes, session-ring bytes, data sent, window adjusts and the reasons the pump stopped; the Wi-Fi scan diagnostic now also reports how many APs the driver heard against the 24 that fit, which has not yet been exercised. The host side is `tools/ssh_stall_test.py` with `tools/askpass.sh`, which runs repeated `sdbench /mnt/sd/blk64k.bin 4096 16 stream` sessions through OpenSSH, checks each 64 KiB copy against `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`, calls ten seconds of silence a stall, and records whether `netmon` and port 22 survive it; paramiko cannot be used because it lacks the `chacha20-poly1305@openssh.com` cipher this server requires. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, and the image `espflash save-image` produced from it, 2189424 bytes with sha256 `58dba9a776a4b405ffd35c9e107dcbf363f45d26ece88f17e7df0ddce70f2301`, was written at 0x20000 with a verified hash. On that image three test repeats gave six complete transfers, all byte-exact at 117 to 124 KiB/s, and three freezes in nine bulk sessions, each with zero link drops, zero disconnects, RSSI between −47 and −37 dBm, an SSH window near 2 MB that never reached zero, no pump errors, and the console sampler going silent with SSH down until a hard reset. Halting a frozen board with openocd-esp32 and gdb over the built-in USB-JTAG placed the CPU in `esp_wifi::compat::common::lock_mutex`, reached from the blob's `ieee80211_output_do` and `esp_wifi_internal_tx`, from smoltcp `Interface::poll` at `kernel/src/drivers/wifi.rs:685` in `net_task`, which holds `NET_SOCKETS` and therefore has interrupts masked, with `PS.INTLEVEL` reading 5; esp-wifi waits for a held lock by raising the level-3 Software1 interrupt, which cannot be taken, so the Wi-Fi task holding the transmit mutex never runs and the net task spins forever. Several other facts surfaced: `kernel/src/drivers/watchdog.rs` arms no hardware timer and only counts feeds, which is why a freeze never recovers; an SSH `exec` runs through the interactive shell, so the stream begins with the shell banner, a prompt and the echoed command, 102 bytes for this command, and the channel closes without an exit-status, so OpenSSH exits 255, which the harness first misread as corruption and now strips and tolerates; a TCP probe of port 22 occupies the server's single SSH socket and refuses the next client for a moment; opening the console port on Linux resets the chip even with DTR and RTS lowered first; foreign-stack deferrals occur during transfers that complete, reaching 42 in one repeat; and `sched_repaired` was seen at 1 once. The SSID-missing-from-scan question is not answered yet. `.ai/core-reference.md` was revised in BRD-004, API-002 and TOL-001 and gained API-003 for the deadlock and TOL-004 for the JTAG halt, for 26 records. The operator accepted the diagnostic result. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed entry 1 is untouched and the log holds two entries, and confirmed the reference's index and records list the same 26 ids in the same order with no duplicates.

#### Next Steps:

Fix the deadlock under the plan the operator approved: give `NET_SOCKETS` a task-level lock in `kernel/src/arch/xtensa/sync.rs` that yields instead of masking interrupts, move the link check's controller calls outside any guard, and keep the net task the only caller into the blob, because esp-wifi cannot tell EspressoOS tasks apart; then validate with three repeats of twelve runs of `tools/ssh_stall_test.py`, passing at 36 of 36 byte-exact transfers with no freeze, and compare throughput and `sched_deferred` with this entry. A real hardware watchdog follows in its own cycle so that it cannot mask whether the fix worked. Still open from earlier: FAT32 writes, the cosmetic `rw` in `/proc/mounts`, the panel driver, the exec preamble and missing exit-status, the plaintext credential committed in `tools/test_ssh.py`, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/build.rs
- kernel/src/drivers/mod.rs
- kernel/src/drivers/netdiag.rs
- kernel/src/drivers/ssh/channel.rs
- kernel/src/drivers/ssh/mod.rs
- kernel/src/drivers/wifi.rs
- kernel/src/fs/procfs.rs
- kernel/src/session.rs
- tools/askpass.sh
- tools/ssh_stall_test.py
- userland/apps/src/bin/netmon.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 3 COMMIT Unreleased 2026-12-09T22:39:22-07:00

#### Coming From:

Unreleased 5813fb1

#### Purpose:

Remove the SSH bulk-transfer freeze by keeping every call into the Wi-Fi blob out from under the interrupt-masking `NET_SOCKETS` guard.

#### Outcome:

The freeze recorded in entry 2 is fixed. The task-level lock approved first was abandoned before implementation because most `NET_SOCKETS` users run inside socket syscalls, where waiting by `yield_now` would nest a syscall, the hazard API-001 records, and because taking the socket set out of the lock during a poll would make those paths, which treat an absent set as a no-op or `IoError`, fail at random; the operator approved the replacement. `kernel/src/drivers/wifi_queue.rs` adds `QueuedDevice`, a smoltcp device of two in-memory frame queues sixteen deep, and `kernel/src/drivers/wifi.rs` now builds the interface on it and polls it under `NET_SOCKETS` while the net task alone moves frames to and from the real `WifiDevice` through `flush` and `ingest`, at the top of each iteration and again after the guard is released, with the link check's `controller` calls also moved outside the guard; receive had to move too, because esp-wifi's own source states that freeing a received buffer locks a blob mutex and fails in an interrupt-free context. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, and the image `espflash save-image` produced, 2191136 bytes with sha256 `61fe2ca7d0c759c5ba2feddc3404566b5c2081f2c2a640c5112da0e68b04ac93`, was written at 0x20000 with a verified hash and is on the board. Three repeats of twelve runs of `tools/ssh_stall_test.py` gave 36 of 36 byte-exact 1 MiB transfers with no freeze at 120 to 126 KiB/s, against 3 freezes in 9 sessions and 117 to 124 KiB/s in entry 2, with `sched_deferred` 39 to 41 per repeat, zero link drops and zero SSH window stalls. Rebuilding `5813fb1` reproduced entry 2's image byte for byte, and on it and on the fixed image alike `nslookup example.com` fails with failed to send query packet at its UDP `write`, `ping 1.1.1.1` loses every packet although the host reaches it, and `curl 93.184.215.14` fails to connect and then panics the kernel in smoltcp `socket_set.rs:116` with handle does not refer to a valid socket, so all three predate this cycle. A board `wifi scan` listed only `SETUP-5084` and `DEEZnuts` while associated to `yogurt` on channel 1 at −43 dBm, and the userland `wifi` command does not print the heard-against-listed count added in entry 2, so the missing SSID remains unexplained. `/dev/sd0` was confirmed to be the raw card, writable sector by sector beneath the read-only FAT32 mount at `/mnt/sd`, so writing to it can corrupt the volume. API-003 in `.ai/core-reference.md` now cites esp-wifi's receive-path comment and `wifi_queue.rs` and records the 36 of 36 result. The operator tested the board and reported PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 and 2 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds three entries, and confirmed the reference's index and records still list the same 26 ids in the same order with no duplicates.

#### Next Steps:

Arm a real hardware watchdog in its own cycle, because `kernel/src/drivers/watchdog.rs` only counts feeds and nothing recovers a frozen board. Then the kernel panic `curl` triggers in smoltcp's socket set should come first among the network defects, because it takes the board down from userland, followed by the UDP `write` failure behind `nslookup` and the lost ICMP replies behind `ping`. Still open: the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, the plaintext credential committed in `tools/test_ssh.py`, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/drivers/wifi.rs
- kernel/src/drivers/wifi_queue.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 4 COMMIT Unreleased 2026-12-09T23:29:26-07:00

#### Coming From:

Unreleased cae8cd0

#### Purpose:

Arm the hardware watchdog so a board that stops feeding is reset by the timer itself, in its own cycle so that it could not mask whether entry 3's fix worked.

#### Outcome:

`kernel/src/drivers/watchdog.rs` now drives the RTC watchdog instead of only counting its own feeds: stage 0 is set to reset the system after a 10 s default, fed by the heartbeat task every 500 ms and by the boot sequence at each step whose duration is bounded, which is after the mounts, after LittleFS, after each rewritten userland binary and around the SD and FAT32 bring-up, with one feed immediately before `scheduler::run`; only a rewrite feeds inside `install_userland`, so an up-to-date boot does not count a feed per binary. RWDT was chosen because it counts on the RTC slow clock in the low-power domain and therefore keeps counting while `PS.INTLEVEL` is 15 and the CPU spins, which is exactly the state entry 2 and entry 3 were about, and because the ROM reports its reset as 0x10, which `ResetReason` already decodes. Nothing upstream contests the arm: `esp_hal::init` disables SWD, RWDT and both TIMG watchdogs from `WatchdogConfig`'s disabled default, and `Rwdt::new()` is a zero-sized handle that takes no `LPWR`, so it does not contend with the `Rtc` that `drivers::power` keeps; `enable()` also sets `wdt_pause_in_slp`, so deep sleep is not reset on the way in. Retiming writes the hardware and feeds in the same call, because the hold register is compared against a counter that is already running and shortening it without a fresh feed can fire against time already spent, and `set_enabled` now disarms and re-arms the timer rather than only a flag. `write` on `/dev/watchdog` and `WDT_IOC_FEED`/`WDT_IOC_SET_TIMEOUT`/`WDT_IOC_ENABLE` are root-only, which is what this project's README already claimed and the driver did not do. The new `WDT_IOC_SELFTEST` (0x5705) disables interrupts and spins, and `/dev/watchdog` and `/proc/watchdog` gained a `hardware:` line so a status read can no longer say enabled while nothing is armed. Userland `wdt` gained `timeout <N>`, `off`, `on` and `hang`. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, `cargo check --release --features "smp pms"` clean, and 263 of 263 host tests. The image `espflash save-image` produced is 2194688 bytes with sha256 `e2305f7112be903425a4ef15e00638e89134e60be0b5bda95a25b43daf0ff874`, written at 0x20000 with a verified hash and on the board, and an independent rebuild reproduced that digest; rebuilding `cae8cd0` itself reproduced entry 3's `61fe2ca7d0c759c5ba2feddc3404566b5c2081f2c2a640c5112da0e68b04ac93` byte for byte. On that image the boot log prints the armed line, `wdt hang` at the default timeout made the USB node drop at 9.89 s and return at 10.28 s with the next boot reporting `RTC Watchdog Reset`, and after `wdt timeout 5` the same test dropped at 4.60 s and returned at 4.97 s with the same reason, so two different timeouts produced two matching intervals; a 120 s idle soak reached 218 s of uptime with 431 feeds and no reset, `wdt off` left the feed count frozen with `hardware: rwdt disarmed`, `wdt on` re-armed it, and `wdt timeout 2` then `10` applied and read back. The cycle's most useful by-product is that a panic is no longer fatal without a human: a console `sdbench /mnt/sd/blk64k.bin 4096 200 bench` panicked in `kernel/src/arch/xtensa/sync.rs:113` with a Mutex re-entered on core 0 after 5 to 106 passes at random, and the board rebooted itself on the timeout instead of parking. That panic is not this cycle's: on unmodified `cae8cd0` it reproduced at pass 5 and pass 23 and the board stayed dead until esptool reset it, entry 3's 36 of 36 band was measured over SSH and never touched this path, and the console was the missing reporter. Not verified: a non-root caller being refused, because this board has one account, `vash` at uid 0, and no second identity was invented to test it; the `tools/ssh_stall_test.py` regression, because the credential committed in `tools/test_ssh.py` is overridden by the `/etc/passwd` on the board and no password for the real account was available; a deep-sleep wakeup with the timer armed; and the rewrite feed on a freshly erased espfs. `.ai/core-reference.md` gained API-004 for the esp-hal watchdog facts and the measured reset, and BRD-004 was revised because the reset follows from asserting DTR rather than from the open call: a raw `os.open` with termios attributes that leaves DTR alone kept the board running at 72935 ms of uptime, which is what let the watchdog's own boot log be captured at all. The operator tested the board and reported PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1, 2 and 3 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds four entries, and confirmed the reference's index and records now list the same 27 ids in the same order with no duplicates.

#### Next Steps:

Diagnose the console `sdbench` panic in `kernel/src/arch/xtensa/sync.rs:113` first, where a task re-enters a Mutex on the same core, because it is reachable from userland without a network and it now reboots the board instead of hanging it; the kernel panic `curl` triggers in smoltcp's socket set follows, along with the UDP `write` failure behind `nslookup` and the lost ICMP replies behind `ping`. Also worth a cycle of its own is a non-root identity for privilege testing, since the uid-0 EPERM paths cannot be exercised on this board today. Still open: the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, the plaintext credential committed in `tools/test_ssh.py`, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/watchdog.rs
- kernel/src/fs/procfs.rs
- kernel/src/main.rs
- userland/apps/src/bin/wdt.rs
- README.md

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 5 COMMIT Unreleased 2026-12-10T00:05:25-07:00

#### Coming From:

Unreleased fe76cec

#### Purpose:

Diagnose the console `sdbench` panic that the watchdog cycle inherited, where the kernel reported a Mutex re-entered on core 0 after a random number of card reads.

#### Outcome:

The panic is `preempt_switch` restoring interrupt state while it still held the scheduler lock on its foreign-stack branch, and it is fixed. The path was found by making the report carry evidence rather than by guessing: `Mutex::lock` gained `#[track_caller]` and an owner-site field, which turned `core 0 re-entered Mutex` into the lock's address plus the site that took it and the site that took it again; a step marker narrowed the holder to `preempt_switch` on a tick that found the CPU on a stack no task owns, and a symbol lookup on the kernel ELF confirmed that address was `SCHED`. Halting a panicked board with openocd-esp32 and gdb over the built-in USB-JTAG then gave the whole chain, from `esp_backtrace::halt` through `panic_fmt`, `Mutex::lock`, `with_sched` and `current_task_is_user` to `user_region_end`, `validate_user`, `user_slice_mut`, `sys_read`, `dispatch` and `__exception`, which is a userland read tripping over a lock an interrupt had left held. The mechanism is API-005: `interrupts::disable` is `rsil 15` while `restore` writes a whole PS back, so restoring a state captured at `INTLEVEL` 1 from inside a guard re-enables exactly the level-2 and level-3 interrupts that ESP32-S3 runs esp-wifi on (API-003) and that the guard was holding off; the branch did `interrupts::restore(prev); return;` with the `SCHED` guard still in scope, the Wi-Fi switcher could run inside that window and abandon the frame before the guard's `Drop`, and the owner stayed set, so the first `SCHED.lock()` afterwards -- the next syscall's `validate_user` -- panicked. The branch now records its decision in `leave_cpu_alone` and the single restore and the return both happen after the block that owns the guard. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, `cargo check --release --features "smp pms"` clean, and 263 of 263 host tests. The image `espflash save-image` produced is 2205568 bytes with sha256 `f036b653ae51faa7e94c7ebe855406f958f6db9af87e2a26eb88f3c7550ae255`, written at 0x20000 with a verified hash and on the board, and an independent rebuild of the same tree reproduced that digest. Before the change every session of `sdbench /mnt/sd/blk64k.bin 4096 200 bench` from the console panicked somewhere between pass 5 and pass 170; after it, 1600 passes across four boots using a temporary boot-time trigger with the watchdog disarmed so a panic would park rather than hide, and 600 passes from the console on the shipped image, completed with no panic at 299 to 304 KiB/s, unchanged from before. The armed watchdog still works on this image: `wdt hang` dropped the USB node at 10.81 s and the board came back reporting `RTC Watchdog Reset`. The same panic reproduced on unmodified `cae8cd0`, which is what makes it inherited rather than a consequence of arming the timer. `tools/sd_console_soak.py` is the regression harness, and it opens the port with `os.open` and raw termios so the board is not reset before the soak starts, which is the BRD-004 refinement from entry 4 put to use. Not verified: the `tools/ssh_stall_test.py` regression, because the credential committed in `tools/test_ssh.py` is overridden by the board's `/etc/passwd` and no password for the real account was available; and the final link that esp-wifi's switcher is what abandons the frame, which is inferred from API-003 and the foreign-stack ticks rather than measured, while the lock being held across the restore and the panic disappearing when it is not are both measured. `.ai/core-reference.md` gained API-005 for the interrupt-restore rule, with a routing row and the measured evidence. The operator tested the board and reported PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 4 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds five entries, and confirmed the reference's index and records now list the same 28 ids in the same order with no duplicates.

#### Next Steps:

Take the kernel panic `curl` triggers in smoltcp's socket set next, since it still takes the board down from userland, followed by the UDP `write` failure behind `nslookup` and the lost ICMP replies behind `ping`; `ping` and `curl` also deserve a re-run now that a console-visible scheduler defect is gone, in case either was being blamed for a symptom of this one. `check_signals` is the one remaining caller that runs after interrupts are restored inside an interrupt handler by design, so it is worth a look if foreign-stack ticks keep appearing. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, the plaintext credential committed in `tools/test_ssh.py`, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/arch/xtensa/sync.rs
- kernel/src/scheduler/mod.rs
- README.md
- tools/sd_console_soak.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 6 COMMIT Unreleased 2026-12-10T00:16:53-07:00

#### Coming From:

Unreleased e7915cf

#### Purpose:

Bring the parts of this repository that upstream's contribution and security policies govern into line with them, without touching the slot geometry or the project's own control folder.

#### Outcome:

An audit against `CONTRIBUTING.md` and `SECURITY.md` found both files byte-identical to `upstream/main` and `upstream/develop`, and found the mechanically checkable rules already satisfied: no `std` or `getrandom`, pinned `esp-hal 0.23.1` with `esp-wifi 0.12.0`, `smoltcp 0.12.0` and `espflash 3.3.0` in use, the `0..=49` syscall ABI with `validate_user` on the boundary, no tracked build artefacts, and all four section-8 checks passing, with CI green on every commit since `30c4bc9`. Two classes of defect did not hold. The first was documentation that described the upstream board rather than this one: six prose claims in `README.md` said the PSRAM-Exec pool was 32 slots of 16 KB and a seventh place, the `free` sample output, printed `slots 32`, while `kernel/src/mm/psram_exec.rs` is `SLOT_SIZE = 32 KB` and `SLOT_COUNT = 16`, which the board itself confirms by printing `psram_exec_slots_total 16` in `/proc/zoneinfo` and `slots 16 4 12` from `free`; all seven now say 16 slots of 32 KB, and the historical changelog entry at the 0.1.0 release that says 32 slots of 16 KB, like the phase notes that mention 16 KB budgets, was left alone because it records what was true then. The second was credential hygiene, and it was a real leak rather than a formality: a plaintext board password was in `README.md`, `tools/test_ssh.py` and `tools/askpass.bat`, and `tools/` is merged even though `.ai` is not. `tools/test_ssh.py` now takes host, port, user and password from the environment and refuses to run without a password, `tools/askpass.bat` echoes `%ESPRESSO_SSH_PASSWORD%` the way `tools/askpass.sh` already echoed the shell variable, and the two PowerShell helpers that point `SSH_ASKPASS` at it now stop with a message when the variable is empty instead of failing at the prompt; the README section that quoted the compiled bootstrap account now points at `kernel/src/drivers/ssh/config.rs` and warns that it must be changed before the board reaches an untrusted network. `.gitignore` no longer ignores `docs/`, which `CONTRIBUTING.md` sections 2 and 12 tell contributors to write into, while `docs/superpowers/` and `.docs/` stay ignored as scratch space. Build PASS and the image rebuilt to sha256 `f036b653ae51faa7e94c7ebe855406f958f6db9af87e2a26eb88f3c7550ae255`, byte-identical to the image on the board, which is the evidence that only documentation and tooling changed; 263 of 263 host tests pass and the new `test_ssh.py` guard was exercised, and no hardware behaviour changed, which is why deployment and the operator's hardware test do not apply to this cycle. Deliberately not changed: `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs` still holds the compiled bootstrap credential, because replacing it changes first-boot login for a board with no `/etc/passwd` and that is the operator's decision rather than a conformance edit; and the real SSID recorded in entry 3 stays as written, because the operator directed that nothing in `.ai` be altered to conform, `.ai` is never merged, and rewriting a committed entry would contradict the immutability rule in `core-syntax.md`. Not verified: the two PowerShell helpers were not executed, since this bench has no PowerShell, and `tools/test_ssh.py` still cannot complete a handshake against this server because paramiko does not offer `chacha20-poly1305@openssh.com`, which predates this cycle. Also left open from the audit: we push directly to `main` rather than branching from `develop` and opening a pull request, because `.ai/core.md` requires work on `main`, and commit subjects do not use the `type(scope):` form, which the policy only encourages. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 5 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds six entries, and confirmed the reference is untouched at 28 ids in the same order with no duplicates.

#### Next Steps:

Ask the operator to decide the two open conformance items that were left alone on purpose: whether `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs` should be replaced, feature-gated, or kept, and whether tracking `kernel/src/wifi_credentials.rs` should end in favour of a build step that generates it from the `.example` file. Everything else in the audit that remains is behavioural rather than documentary, so the kernel panic `curl` triggers in smoltcp's socket set is still the next engineering cycle, followed by the UDP `write` failure behind `nslookup` and the lost ICMP replies behind `ping`. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .gitignore
- README.md
- tools/askpass.bat
- tools/run_ssh.ps1
- tools/run_ssh_diagnostic.ps1
- tools/test_ssh.py

#### Status:

- Build: PASS
- Deployment: N/A
- User Test: N/A

---

## 7 COMMIT Unreleased 2026-12-10T00:43:16-07:00

#### Coming From:

Unreleased 29450c1

#### Purpose:

Double the userland slot pool from 16 to 32 without shrinking a slot, after measuring that concurrency rather than binary size was the limit this node hit.

#### Outcome:

The userland execution region grew from 1 MB to 2 MB and `SLOT_COUNT` from 16 to 32, with `SLOT_SIZE` left at 32 KB, so a process gained no headroom and the node gained twice the concurrency out of a PSRAM heap that was 95 percent idle. Three values moved: `USER_REGION_SIZE` from `0x10_0000` to `0x20_0000` and `SLOT_COUNT` from 16 to 32 in `kernel/src/mm/psram_exec.rs`, and `user_psram_size` in `kernel/src/main.rs`, which now derives the reservation from `USER_REGION_SIZE` rather than repeating a literal and prints the reserve in kilobytes so the boot line cannot drift from the constant again. `kernel/build.rs` needed nothing, because `SLOT_SIZE` is unchanged, so every userland linker script stays byte-identical and the whole tree still links. The shape was measured rather than argued. The upstream documentation geometry of 32 slots of 16 KB was tried in a scratch build and the linker refused it with `region ITEXT overflowed by 55 bytes` for `sh`, the only one of 214 binaries that does not fit and only by 55 bytes once `.rodata` is counted against UDATA as this project's linker script places it, which also corrects an earlier estimate of 976 bytes that came from `xtensa-esp32s3-elf-size` folding `.rodata` into its text column. Splitting a binary across two slots was rejected because a slot is a text-and-data pair claimed by one bit in `SLOTS_USED`, so spanning would need a pair allocator, loader changes and per-binary linker scripts, and would halve concurrency to recover 55 bytes. The 1 MB region was the actual constraint: the idle baseline is 3 slots used, and ten background `sleep` jobs already produced `Error executing` under the old pool while 7 MB of PSRAM heap sat untouched. The instruction-bus MMU was never the limit, since its window is 32 MB of 64 KB pages and this maps 32 of 512 entries at `0x42800000`, and `SLOT_COUNT` is capped at 32 by `SLOTS_USED` being one `AtomicU32`, which SOC-002 now records as the thing to widen before any further growth. Build PASS, `cargo check --release --features "smp pms"` clean, and 263 of 263 host tests. The image is 2205616 bytes with sha256 `637b013961e142511c70dea5f4c2d021ec90daeccdd9c78ac0f575773058fd31`, written at 0x20000 with a verified hash and on the board, and a rebuild after a comment-only correction to `LINK_DATA` reproduced that digest exactly. On hardware the boot log reports `2048 KB reserved for Userland` with `6291456` bytes added to the heap and 32 instruction-bus pages mapped, `/proc/zoneinfo` reports `psram_exec_slots_total 32` with 3 in use at idle, and `/proc/self/maps` shows the `0x8000` stride with slot 2 text at `0x42810000` and its data at `0x3c340000`. Concurrency was exercised directly: 28 background `sleep 30` jobs plus init and the shell reached 31 of 32 slots with zero exec failures, against ten jobs failing under the previous pool; 30 jobs then exhausted the pool, failing exec even for the `grep` and `ps` used to observe it, and the free count returned to 29 once those jobs exited, so allocation and release both work and nothing leaked. The previous cycle's regressions hold on this image: two runs of 150 console `sdbench` passes each completed byte-exact with no panic, and `wdt hang` dropped the USB node at 9.96 s and the board returned at 10.32 s reporting `RTC Watchdog Reset`. The operator tested the board and reported PASS. README was updated to 2 MB, 32 slots of 32 KB and 1 MB halves, SOC-002 in `.ai/core-reference.md` was revised in place because it stated the old geometry and its twelve-sleeps measurement cannot hold against `SlotsTotal 16`, and `.gitignore` now excludes `backups/` outright because a full flash dump carries the NVS Wi-Fi credentials and the ESHK host key seed that `SECURITY.md` forbids publishing. A 16 MB dump of this board was taken to `backups/esp32s3-flash-2026-12-10.bin`, 16777216 bytes with sha256 `69bfd20d371efa53ea272ceb7fbe51955f71c0722af113b21e65a90fe582712c`, and validated as a real image rather than a silent read failure by its bootloader magic `e9` at 0, partition-table magic `aa50` at 0x8000, application magic `e9` at 0x20000, and 24453 non-zero bytes in NVS at 0x9000; it is deliberately untracked. Not verified: exactly 32 concurrent userland processes starting at once, since the shell cannot read its own slot count once the pool is full, so the ceiling is bracketed by 31 in use without failure and 33 attempted with failure; and the `tools/ssh_stall_test.py` regression, still blocked because the credential in `tools/test_ssh.py` is now environment-only and no password for the board's real account was available. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 6 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds seven entries, and confirmed the reference's index and records still list the same 28 ids in the same order with no duplicates.

#### Next Steps:

Widen `SLOTS_USED` from a single `AtomicU32` to an array before raising `SLOT_COUNT` past 32, because that is the only structural cap left now that the region and the MMU both have room. Then take the kernel panic `curl` triggers in smoltcp's socket set, since it still takes the board down from userland, and re-run `ping` and `curl` first in case either was failing for want of a slot rather than for its own reason. Two decisions are queued for the operator rather than an agent: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step that generates it from the `.example` file. An agent picking this up should know the board is on image `637b0139` with the watchdog armed at 10 s and 32 slots, that `tools/sd_console_soak.py` and `tools/ssh_stall_test.py` are the hardware regression harnesses with the second blocked on a password, and that `.ai` is never merged to upstream. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/mm/psram_exec.rs
- kernel/src/main.rs
- kernel/build.rs
- README.md
- .gitignore

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
## 8 COMMIT Unreleased 2026-12-10T06:47:11-07:00

#### Coming From:

Unreleased a2d3d01

#### Purpose:

Stop `curl` from parking the whole board, by removing the stale-socket reachability that made the net task panic on a handle whose fd had already been closed.

#### Outcome:

The panic is a stale socket handle in this kernel's deferred connect path, not a smoltcp defect, and it is fixed. `sys_connect` pushes a `NetCmd::Connect` onto a queue for the net task and returns `WouldBlock` without waiting, because `tcp::Socket::connect` needs the interface context that only the net task owns; `curl` treats that negative return as fatal, prints `failed to connect`, and closes the fd; `SocketInode::drop` then calls `sockets.remove(handle)`, and the net task's later `sockets.get_mut::<tcp::Socket>(handle)` panicked with `handle does not refer to a valid socket` at `smoltcp-0.12.0/src/iface/socket_set.rs:116`. A `SocketHandle` is an index rather than an identity, and `SocketSet::add` reuses the first free slot, so the same staleness could also have acted on a different socket that had claimed the recycled slot; that property is now recorded as `API-006` in the reference. `NetCmd::Connect` carries `Weak<dyn Inode>` in place of the handle, the net task upgrades it under `NET_SOCKETS` and skips the command when the fd is gone, and holding the upgraded `Arc` for the duration is what makes the following lookup provably safe, since the slot is released only by `SocketInode::drop`, which cannot run while a strong reference is alive. A second guaranteed panic on the same resource was removed in the same cycle: the two error arms of `sys_socket` called `sockets.remove(handle)` explicitly after the inode had already been moved into `OpenFile::new` and dropped there, so `Drop` had released the slot and the explicit remove would have panicked on an empty one. Build PASS with the esp toolchain, the `~/esp-rust/esp-os` rustc and the xtensa GCC on `PATH`, `cargo check --release --features "smp pms"` clean, and 263 of 263 host tests. The image is 2206352 bytes with sha256 `250230d0a58cfe221536295df1c022866c2c179ca0779db42d35b2762eeefa6f`, written at 0x20000 with esptool reporting `Hash of data verified`, and it is on the board: `curl 93.184.215.14` and `curl 10.10.0.42 8099`, the two commands that panicked before the change, both returned to the shell with no panic on the flashed boot and again after the operator rebooted the board, and ten sequential failed connects left `tcp=1` in /proc/net/diag unchanged with uptime monotonic, so the abandoned commands neither panicked nor leaked a slot. The previous cycle's console regression still holds on this image, 3 of 3 runs and 300 of 300 `sdbench` passes clean. Not fixed, and unchanged by this cycle: `curl` still prints `failed to connect` and `ping` still reports 100 percent loss, including against 127.0.0.1, because sockets in this kernel never block -- `vfs::read` makes a single `read_at` attempt and propagates `WouldBlock`, and `SO_RCVTIMEO` is stored by the socket ioctl but consulted only against an elapsed time that is always zero -- so a four-probe `ping` finishes in 0.32 s and those two prior "network defects" were measuring this instead; that belongs to its own cycle rather than this one. Also outstanding and unresolved: the board is associated, holds 10.10.0.37 by DHCP and loops its net task, but the host has no MAC for it, `ip neigh` reports FAILED, and no SYN from the board reached a listener on 10.10.0.42:8099, while the same host reaches the gateway in 1 ms and another wifi client; that is a separate defect to diagnose, since a neighbour entry with no MAC means no frame arrived from the board at all. Two diagnostics were found to be fabricated while chasing this and are left untouched: `ifconfig` prints hardcoded `RX 128`/`TX 96`, and `/proc/net/arp` is a literal `192.168.1.x` string in `procfs.rs`, so neither reflects the kernel's state. User Test is NOT RUN rather than PASS because the operator directed the commit before reporting a hardware result; every check above was agent-run on hardware, and the one harness not exercised is `tools/ssh_stall_test.py`, which needs a board password and a working host-to-board path. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 7 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds eight entries, and confirmed the reference gained exactly one record, `API-006`, with its fast-lookup line, one routing row, `last_reviewed` advanced to 2026-12-10, and no retired id reused.

#### Next Steps:

Make sockets block, because it is what actually blocks `ping`, `curl` and `nslookup` from working: `vfs::read` must honour `SO_RCVTIMEO` and `FIONBIO` instead of making one attempt, which needs a wait primitive that does not nest a syscall, the hazard `API-001` records, and it should be planned as its own cycle with the scheduler boundary in view. Then the host-to-board path, where the board is associated with an address but the host holds no MAC for it and no SYN leaves the radio, which is worth checking against the AP's client isolation before any code is suspected. The UDP `write` failure behind `nslookup` should be re-measured only after sockets block, since it may have been the same non-blocking symptom. Two decisions remain queued for the operator rather than an agent: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step that generates it from the `.example` file. Still open: the fabricated `ifconfig` counters and `/proc/net/arp`, a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/wifi.rs
- kernel/src/syscall/handler.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 9 COMMIT Unreleased 2026-12-10T07:08:40-07:00

#### Coming From:

Unreleased 191891e

#### Purpose:

Replace the fabricated `/proc/net/arp`, `/proc/net/route` and `/proc/net/dev` output and the invented `ifconfig` counters with values this kernel actually observes, because they had been reporting a network the board is not on and actively distorted the diagnosis of the link.

#### Outcome:

Four files that answered with literal strings now report live state, and the fact that made this necessary is recorded as `API-007`: smoltcp publishes `ip_addrs()`, `routes()` and `routes_mut()` with a public `Route` carrying `cidr` and `via_router`, but its `neighbor_cache` is private with no accessor at any visibility, so an ARP table cannot be mirrored from the stack and is instead learned from the wire. The new `kernel/src/drivers/netinfo.rs` parses ARP frames inside `QueuedDevice::ingest` and holds a bounded table of 16 entries, with senders collected into a local array and committed only after the esp-wifi receive token is consumed, so no kernel `Mutex` is ever taken while a blob token is alive and the `API-003` deadlock cannot be reintroduced through diagnostics. Frame counters are incremented on that same path, which is the only one every frame takes in either direction, and `clear` counts the frames it drops. The net task publishes the address, prefix and route list from the live interface once a second in the existing diag sample, outside `NET_SOCKETS`, so a procfs reader never waits on the socket guard and a DHCP change is reflected without a reboot. `/proc/net/arp` and `/proc/net/route` now carry real values instead of a literal `192.168.1.x`, `/proc/net/dev` reports the observed counters in place of a fabricated megabyte, and `/dev/wlan0` gained `mac`, `prefix` and the four counter fields plus `dropped_frames` for userland to read; `ifconfig` prints the radio's own MAC and a netmask and broadcast derived from the prefix the stack holds, so a column cannot disagree with the address beside it, and an absent value prints as `-` rather than a plausible number. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the kernel after the IPv4-only arms were given explicit `#[allow(unreachable_patterns)]` so they still compile if IPv6 is enabled, `cargo check --release --features "smp pms"` clean, and 263 of 263 host tests. The image is 2215184 bytes with sha256 `6f316c0ea6e7083006f4c52bd9facba6e979a13fc073f21424d5b92bb4626edc`, written at 0x20000 with esptool reporting `Hash of data verified`. On the board `/proc/net/route` printed `10.10.0.0/24` connected and a default via `10.10.0.1`, `/proc/net/arp` held `10.10.0.1` at `e8:9f:80:1c:58:f1` which is the same gateway MAC the host reports, and after the host pinged the board it learned `10.10.0.42` at `10:98:19:2b:2b:79`, the host interface's own MAC derived from its `fe80::1298:19ff:fe2b:2b79` link-local address, which are two independent cross-checks rather than the board agreeing with itself. `ifconfig` reported `inet 10.10.0.37` with netmask `255.255.255.0`, broadcast `10.10.0.255` and `ether 20:6e:f1:31:67:5c`, the real efuse MAC that the earlier hardcoded `a0:76:4e:82:3a:10` had been hiding; `/proc/net/dev` agreed with it because both read one source. `wifi status` and `ip addr` still parse the extended snapshot correctly, `curl` still returns without the panic fixed in entry 8, and the earlier console regression holds at 3 of 3 runs and 300 of 300 `sdbench` passes. Not verified by this cycle: the counters and the neighbour table are exercised only by ordinary traffic and by a host ping, so their behaviour at the 16-entry bound and across a link drop that calls `clear` is reasoned from the code and not yet measured, and the `192.168.1.x` strings were never the cause of the host being unable to reach the board, only an obstruction to seeing that cause. Still open and unchanged: sockets never block, so `ping` and `curl` fail by construction even now that the link is up, and the intermittent loss of reachability that a replug clears is still unattributed. The operator tested the board and reported PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 8 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds nine entries, and confirmed the reference gained exactly one record, `API-007`, with its fast-lookup line, one routing row, no retired id reused, and its index still listing the same ids in the same order.

#### Next Steps:

Make sockets block, which is now the only thing standing between the board and working network tools: `vfs::read` must honour `SO_RCVTIMEO` and `FIONBIO` instead of making a single `read_at` attempt, which needs a wait primitive that does not nest a syscall, the hazard `API-001` records, and it deserves its own plan. With `/proc/net/arp`, `/proc/net/route` and `/proc/net/dev` now truthful, the intermittent loss of reachability is measurable rather than guessed: when it drops, record the uptime, whether a `curl` from the board populates the host's neighbour entry, and whether the board's own table still holds the gateway, because those three separate a silent radio from a silent stack. Two decisions remain queued for the operator rather than an agent: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step that generates it from the `.example` file. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the SSH `exec` banner, prompt and echo and the missing exit-status, the single SSH socket that a port probe occupies, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, the three records in the reference fast-lookup index that section 4 omits, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/drivers/netinfo.rs
- kernel/src/drivers/wifi.rs
- kernel/src/drivers/wifi_queue.rs
- kernel/src/fs/procfs.rs
- userland/apps/src/bin/ifconfig.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
## 10 COMMIT Unreleased 2026-12-10T07:31:20-07:00

#### Coming From:

Unreleased 5d8fd2f

#### Purpose:

Make socket reads and connects actually wait for data, so that ping, curl and nslookup work instead of failing by construction on a single non-blocking attempt, as the first cycle toward an SFTP server for a FileZilla-class client.

#### Outcome:

Sockets in this kernel never blocked, and the reason they could not be given a wait inside the kernel is now recorded as `API-008`: `sys_yield` only sets `need_resched` and the switch happens in `__exception` after the handler returns, so a retry loop inside `read_at` would spin without ever yielding, and calling `yield_now` from inside a handler would re-enter dispatch, the hazard `API-001` records. The wait is therefore built in `userland/libc`, where each attempt is its own syscall that returns normally between yields, and the kernel's part is only to make that wait finite. `read` and `connect` retry while the error is `WouldBlock` and stop on a socket whose `SO_RCVTIMEO` deadline has passed or which was marked non-blocking, using a small fd-keyed table so that console and file reads take the previous single-attempt path unchanged; `connect` uses a bounded ten-second default when no timeout was set, so it cannot hang. In the kernel, `SO_RCVTIMEO` now means something: `SocketInode` gained `recv_deadline_ms`, set on the first attempt that finds no data and cleared on data or expiry, because the previous code compared the timeout against an elapsed time measured inside a single call and therefore always read zero, which is why the option could never fire. `sys_connect` reports progress and queues the connect only on the first attempt, so retries no longer enqueue duplicates for a socket already in SYN-SENT, and a socket that is `Closed` with a tuple installed is reported as a failure rather than as progress. A second defect surfaced during validation and is fixed here: `nslookup` failed because a UDP socket was never bound to a local port, and smoltcp's `send` returns `SendError::Unaddressable` while the socket's own endpoint port is zero, before it considers buffer space, so `write_at` fell through to `WouldBlock`; this is `API-009`, and `sys_socket` now binds an ephemeral port in the same range the net task uses for TCP, while a caller that binds its own port still gets the one it chose. An earlier guess that `can_send` was the gate was wrong and was corrected in the code comment before commit. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, `cargo check --release --features "smp pms"` clean, and 263 of 263 host tests. The image is 2219488 bytes with sha256 `ae9cee2d7ac6d7415c2daec8f7687cbc6d85944c6450b046aec42f93fe9ec0cb`, written at 0x20000 with a verified hash; an image built before a comment-only correction differed in digest, so the board was reflashed with the build from the committed source and every check below was repeated on it. On the board `ping 10.10.0.1` and `ping 1.1.1.1` each returned 4 of 4 replies with zero loss, against 100 percent loss for the life of the project before this cycle and a four-probe `ping` to 127.0.0.1 that finished in 0.32 s; `nslookup example.com` resolved to 172.66.147.243 and 104.20.23.154 through 8.8.8.8, where it had reported a failed send; and `curl 10.10.0.42 8099` completed an HTTP round trip, with the host listener receiving the correct GET carrying `User-Agent: EspressoOS/0.2` and curl printing the body. SSH still works and `/mnt/sd/blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`, and the earlier console regression holds at 3 of 3 runs and 300 of 300 `sdbench` passes. The operator tested the board and reported PASS. Deliberately not done in this cycle, because they are what remains of the SFTP goal: the server still offers only `chacha20-poly1305@openssh.com`, which no FileZilla-class client has, and there is still no SFTP subsystem, so a `subsystem request failed on channel 0` reply is expected. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 9 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds ten entries, and confirmed the reference gained exactly two records, `API-008` and `API-009`, each with its fast-lookup line and routing row, with no retired id reused and no existing record altered.

#### Next Steps:

Next is the cipher: the server advertises a single name, `chacha20-poly1305@openssh.com`, and `negotiate()` fails unless the client offers that exact string, so adding `aes128-gcm@openssh.com` and `aes256-gcm@openssh.com` is what makes a FileZilla-class client able to log in at all; AES-GCM fits the existing AEAD framing, which already declares an empty MAC list and an implicit tag, far more cleanly than `aes256-ctr` would, since that needs a separate HMAC path this code does not have. After that comes a read-only SFTP v3 subsystem, without which FileZilla still cannot browse, and then FAT32 writes, without which uploads remain impossible; the card is currently mounted read-only by design and `write_at` returns `NotSupported`. Two smaller defects remain worth a cycle each: the exec channel prepends 102 bytes of banner, prompt and echoed command to stdout, which offsets any raw stream, and a session closed and immediately reopened is refused until the socket frees, which would break a client that opens several connections. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, FAT32 writes and the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/syscall/handler.rs
- kernel/src/vfs/socket.rs
- userland/libc/src/lib.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
## 11 COMMIT Unreleased 2026-12-10T07:40:05-07:00

#### Coming From:

Unreleased 51b644c

#### Purpose:

Offer AES-GCM alongside chacha20-poly1305 so that a desktop SFTP client such as FileZilla can negotiate with this server at all, since it does not implement the single cipher the server previously advertised.

#### Outcome:

The server now offers three ciphers and negotiates the first that both sides support, per direction: `chacha20-poly1305@openssh.com`, `aes128-gcm@openssh.com` and `aes256-gcm@openssh.com`, with the construction recorded as `SSH-003` in the reference. Before this, KEXINIT advertised one name and `negotiate()` accepted nothing else, so a client whose list was AES-only failed with no matching client-to-server encryption algorithm, which is exactly the error FileZilla reported. AES-GCM needed four things the chacha path never did: a 16-octet block size so packets pad to it, a 12-octet IV from the key exchange, which this server had never derived because chacha takes its nonce from the sequence number and so only letters C and D of RFC 4253 were being computed, a 16 or 32-octet key rather than 64, and a nonce whose invocation counter advances once per encrypted packet. That last distinction is the one that cost an iteration on hardware: the SSH sequence number continues across NEWKEYS and is consumed by the plaintext version and key-exchange packets, whereas the GCM counter starts at NEWKEYS and counts only encrypted packets, so the transport now carries `cipher_in_count` and `cipher_out_count` and `crypt::uses_seq_nonce` decides which value feeds the nonce. The first build introduced AES but fed it the sequence number; both AES variants completed key exchange and then had the connection closed by the first encrypted packet, which is the signature of a nonce mismatch rather than of a wrong key. `kernel/src/drivers/ssh/crypt.rs` gained a `Cipher` enum wrapping the existing `Aead` and an AES-GCM variant that derives its counter from the packet index, so the transport keeps the same three operations and stays `Clone` with no interior mutability; the AES key is zeroized on drop, closing the gap where the chacha key material was already wiped. `kernel/src/drivers/ssh/mod.rs` selects the cipher, records both names, derives IVs A and B alongside keys C and D at the length each cipher asks for, pads to the cipher's block size, and resets the invocation counters at NEWKEYS. `tools/tests/ssh_proto_tests.py` gained nine tests over the parts that are pure logic rather than cryptography, which the suite deliberately delegates to audited crates and hardware: the negotiation preference order, the absence of an intersection, and the counter rule including carry inside the 8-octet field. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, and 272 of 272 host tests. The image is 2238224 bytes with sha256 `be519388b409fde28aa13460bc207ad6ce1dc9ddb24487b906b1525e1cbd19c6`, written at 0x20000 with a verified hash, and a rebuild after the test-only change reproduced that digest exactly, so the board is running the committed source. On hardware, against OpenSSH 10.2p1 as the client, `ssh -c chacha20-poly1305@openssh.com`, `ssh -c aes128-gcm@openssh.com` and `ssh -c aes256-gcm@openssh.com` each executed a command and returned its output, so an AES-only client offer now negotiates instead of failing; a 1 MiB transfer from the card over each AES variant hashed to `cc2cffa7208256c3d2e7fc44bc928e2b18c4390920e90bf087c97fcc4bec1f23`, the recorded 16-copy digest, which exercises many encrypted packets in both directions rather than one; `ping 1.1.1.1` still reports 4 of 4, and the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes. Not verified: The operator had not reported a hardware result when this entry was written, so User Test is NOT RUN; every check above is agent-run against OpenSSH as the client and recorded on the board's image. FileZilla itself was not run, because it needs a graphical session and, more decisively, an SFTP subsystem this server does not have, so the cipher error is cleared but the client would still be refused at the subsystem request; the AES paths are also only exercised against OpenSSH's client, not against another vendor's GCM implementation. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 10 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds eleven entries, and confirmed the reference gained exactly one record, `SSH-003`, with its fast-lookup line and routing row, no retired id reused, and no existing record altered.

#### Next Steps:

Next is the read-only SFTP version 3 subsystem, which is the remaining reason a FileZilla-class client cannot browse this board even now that it can negotiate a cipher: the server handles only pty-req, shell and exec, and answers a subsystem request by failing the channel. The minimum that makes a client useful is INIT/VERSION, REALPATH, OPENDIR, READDIR, LSTAT and STAT, OPEN, READ, CLOSE and STATUS, over the existing channel layer, and it should be planned before it is written because the channel window accounting is where a bug will be hardest to see. FAT32 writes follow as their own cycle, since the card is read-only by design and uploads need allocation, directory-entry creation and long-name generation on a journal-less filesystem holding the operator's data. Two smaller defects remain worth a cycle each: the exec channel prepends 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes is refused until the socket frees, which a client opening several connections will hit. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, the three records the reference fast-lookup index omits, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- Cargo.lock
- kernel/Cargo.toml
- kernel/src/drivers/ssh/crypt.rs
- kernel/src/drivers/ssh/mod.rs
- tools/tests/ssh_proto_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 12 COMMIT Unreleased 2026-12-10T07:44:52-07:00

#### Coming From:

Unreleased 0cb06a1

#### Purpose:

Record the operator's hardware test result for the AES-GCM cycle, whose entry could only report the agent-run evidence because the commit was made before the board was tried.

#### Outcome:

The operator tested the board against FileZilla and reported PASS, superseding the `NOT RUN` user-test value recorded in entry 11. The substantive new information is that FileZilla advanced past the cipher negotiation: the cycle's own validation used OpenSSH 10.2p1 as the client, so this is the first confirmation from a non-OpenSSH implementation that the advertised `aes128-gcm@openssh.com` and `aes256-gcm@openssh.com` are reached and negotiated rather than rejected, which is what the reported `No matching client-to-server encryption algorithm` had been. The outcome is consistent with the next known gap rather than a new fault: the server still has no SFTP subsystem, so the expected next refusal is a failed subsystem request on the channel, and closing that gap is the next cycle. No code changed in this cycle, so no build or deployment applies to it. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 11 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, and confirmed the log holds twelve entries and the reference is unchanged with 33 records.

#### Next Steps:

Plan and then implement a read-only SFTP version 3 subsystem, which is now the only thing between FileZilla and a browsable filesystem: INIT and VERSION, REALPATH, OPENDIR and READDIR, LSTAT and STAT, OPEN and READ, CLOSE and STATUS, served over the existing channel layer. The plan comes first because the channel window accounting is where a mistake would be hardest to see, and because the server must reject a write request with a STATUS the client understands rather than closing the channel. FAT32 writes follow as their own cycle so that uploads work. Two smaller defects remain worth a cycle each: the exec channel prepends 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes is refused until the socket frees, which a client that opens several connections will hit. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, the three records the reference fast-lookup index omits, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---
## 13 COMMIT Unreleased 2026-12-10T08:02:47-07:00

#### Coming From:

Unreleased 982de9c

#### Purpose:

Serve a read-only SFTP version 3 subsystem so that a desktop client such as FileZilla can browse and download from the board rather than being refused at the subsystem request, verifying the channel window that SFTP depends on before building on it.

#### Outcome:

The board now speaks SFTP version 3 on a session channel, so a client can list directories and download files. The channel window was verified first, as planned, and `SSH-001` moved from SOURCED to VERIFIED on that evidence: the initial window is 64 KiB, so a 4 MiB transfer exhausts it 64 times and cannot complete unless every CHANNEL_WINDOW_ADJUST is honoured, and one such transfer finished byte-exact with `/proc/net/diag` reporting adj=60, adj_bytes=6132021 and win_stall=0, that last counter being exactly the one that would increment if the pump stopped at a zero window. The subsystem itself is `kernel/src/drivers/ssh/sftp.rs`, served from the net task rather than by a spawned process, because the shell path needs a terminal and a userland slot while SFTP needs random-access reads; `Channel` gained a second mode that shares nothing with `SessionShell`, and version 3 of the protocol was chosen because it is the lowest common denominator every client implements. Read-only is deliberate: OPEN carrying WRITE, CREAT, TRUNC or APPEND is answered with SSH_FX_PERMISSION_DENIED and the mutating operations with an explicit status, because the card is mounted read-only by design and a client that believed uploads worked would fail later and less clearly. Two defects were found by measurement rather than by reading, and both are now recorded as `SSH-004`. The first: ATTR_PERMISSIONS was built from this kernel's `StatMeta.mode`, which holds permission bits only while the file type lives in a separate `kind` field, so clients saw every directory as a regular file and `ls -l /mnt/sd` printed the path itself instead of its four entries; `posix_mode` now composes a real `st_mode` from kind and mode. The second: the transport ignored `SSH_MSG_CHANNEL_EOF`, so an SFTP client reached `quit` and then hung until its timeout killed it, because RFC 4254 has the client wait for the server to close; the channel now closes once the client's EOF has been answered and the queued replies have drained, mirroring how a shell's exit ends its channel. A third, smaller correction: a malformed request used to be swallowed silently, which presents to a client as a stall, so it is now answered with SSH_FX_BAD_MESSAGE. Directory entries are stat-ed individually so the listing reports real sizes instead of zero, since a plausible-but-false size is the same class of defect as the fabricated `/proc` files removed in entry 9. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the new code, and 272 of 272 host tests. The image is 2248064 bytes with sha256 `ffff75322e8da59164a6580e4a24c44898bb994f768b3e14b769a3c6b1aa5f5f`, written at 0x20000 with a verified hash, and a rebuild reproduced that digest exactly, so the board runs the committed source. On hardware, in the committed state, `sftp` over `aes128-gcm@openssh.com` connects, `ls -l /mnt/sd` lists TNPROBE.TXT at 28 bytes, blk64k.bin at 65536, and the logs and telemetry directories marked `d`, `ls /` lists the twelve root directories, a download of blk64k.bin hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2` at exactly 65536 bytes, a download of TNPROBE.TXT returns its 28 bytes of text, an upload is refused with Permission denied and creates nothing on the card, and `quit` exits with status 0. Regressions hold: an SSH shell session still runs commands, `ping 1.1.1.1` returns 4 of 4, `curl` completes an HTTP round trip against a host listener, and the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes. Not verified: FileZilla itself was not run from this bench, so its acceptance of this server is unconfirmed and the operator has not yet tested it; and the SFTP paths were exercised with OpenSSH's own client only, at one file size in each direction of read, so a client that pipelines requests differently or opens several handles at once is untested. Also unchanged and still open: the exec channel prepends 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes is refused until the socket frees, which a client opening several connections will hit. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 12 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirteen entries, and confirmed the reference gained one record, `SSH-004`, revised `SSH-001` in place to VERIFIED with a dated revision note, corrected the section 7 sentence that still listed SSH-001 among the SOURCED records, and left the pre-existing absence of FS-001, FS-002 and FS-003 from the fast-lookup index untouched except to keep the SOURCED set it names accurate.

#### Next Steps:

Ask the operator to open the board in FileZilla and try browsing and downloading, since that is the acceptance test this cycle cannot run from here. Then FAT32 writes, which is the last thing between this server and uploads: allocation, directory-entry creation and long-name generation on a journal-less card holding the operator's data, and worth its own cycle and plan given what a half-written FAT table costs. Before or alongside that, the two smaller defects deserve a cycle each because a graphical client will hit both: the exec channel prepending 102 bytes to stdout, and a session reopened immediately after one closes being refused until the socket frees. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, the three records the reference fast-lookup index omits, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/ssh/channel.rs
- kernel/src/drivers/ssh/mod.rs
- kernel/src/drivers/ssh/sftp.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 14 COMMIT Unreleased 2026-12-10T08:34:19-07:00

#### Coming From:

Unreleased 47518c0

#### Purpose:

Fix the two protocol errors that stopped FileZilla from completing a connection while OpenSSH and paramiko connected normally, and make a failed session leave a readable trail instead of a bare closed socket.

#### Outcome:

FileZilla now connects to the board, browses the card and downloads from it, which the operator confirmed after the fixes below; the upload it offers is refused with Permission denied, as intended while the card is read-only. Two of the defects were in algorithm negotiation and are recorded as `SSH-005`. First, the server advertised an EMPTY MAC name-list. Every cipher offered is AEAD and carries an implicit tag, so the field is genuinely unused, but it is not permitted to be empty and paramiko refused the connection outright with `Incompatible ssh server (no acceptable macs)` before any key exchange; the server now advertises a standard list that no negotiated cipher consults. Second and decisive, `negotiate()` picked the cipher by scanning the SERVER's list and asking whether the client had each name, whereas RFC 4253 section 7.1 selects the first algorithm on the CLIENT's list that the server also supports. A client whose first choice was `aes256-gcm@openssh.com` was answered with `aes128-gcm@openssh.com`, contradicting its stated preference, and the PuTTY-derived SSH inside FileZilla treats that as a protocol violation and closes the connection; selection now iterates the client's list outermost. Neither defect was visible against OpenSSH or paramiko, because both happen to agree with the old ordering and OpenSSH tolerates an empty MAC list, which is why every earlier test passed while FileZilla failed at the same point every time. The third change is diagnostic rather than behavioural: an error in the SSH packet loop used to propagate with `?` and end the session without sending a DISCONNECT, so the peer saw only a closed socket, exactly the `Could not read from socket` FileZilla reported. `/proc/net/diag` now records the innermost failure and, because the server builds a fresh Connection as soon as one closes, the record is cleared on the first inbound byte of a new session rather than at construction, so the previous session's evidence survives long enough to read; it also reports `cipher_in`, `cipher_out` and a `stages` trail that names the client's identification string and every message type it sent. That trail is what identified the failure as `read:state=3_err=InvalidArgument`, a first encrypted packet that would not decrypt. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 274 of 274 host tests, including new cases that pin the selection order against a FileZilla-style and a paramiko-style client list. The image is 2251408 bytes with sha256 `c6b533d6bb6f92a221fe0859997dc703cbf1277555c2913d0bc91196a5078d74`, written at 0x20000 with a verified hash. On hardware, paramiko constrained to a FileZilla-style cipher order negotiated `aes128-gcm@openssh.com` before the ordering fix and `aes256-gcm@openssh.com`, its own first choice, after it, completing authentication, an SFTP listing and a 65536-byte read hashing to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`; OpenSSH `sftp` with its default preferences still connects, lists, downloads and quits with status 0; the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes; and the operator connected FileZilla, browsed the card and copied a file to the PC, reporting PASS. Not verified: FileZilla itself cannot be driven from this bench, because it is installed as a flatpak whose `fzsftp` helper is linked into the `filezilla` binary rather than shipped as a separate executable, so every FileZilla claim here rests on the operator's report and on paramiko reproducing its cipher preference; and only one file was transferred through FileZilla, so its behaviour with several concurrent connections, which the single-socket limitation makes fragile, is untested. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 13 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds fourteen entries, and confirmed the reference gained one record, `SSH-005`, with its fast-lookup line and two routing rows, no retired id reused, and no existing record altered.

#### Next Steps:

FAT32 writes are the last thing between this server and uploads, and they are a substantial cycle of their own: allocation against the FAT, directory-entry creation, long-name generation, and a decision about what to do when a write is interrupted on a journal-less filesystem holding the operator's data. Then the two smaller defects a graphical client will keep hitting: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, the second of which matters more now that a client opens several connections at once. The diagnostic trail added here is worth keeping rather than reverting, since it is what turned an unhelpful closed socket into a named packet; a future cycle could surface it through `dmesg` or a small userland tool instead of only `/proc/net/diag`. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, the three records the reference fast-lookup index omits, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/netdiag.rs
- kernel/src/drivers/ssh/crypt.rs
- kernel/src/drivers/ssh/mod.rs
- tools/tests/ssh_proto_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
## 15 COMMIT Unreleased 2026-12-10T08:52:31-07:00

#### Coming From:

Unreleased 83d8be4

#### Purpose:

Let an SFTP client create and write a new file on the card, which is what an upload needs, with the allocation order chosen so that an interruption costs space rather than data.

#### Outcome:

Uploading a new file over SFTP now works and is byte-exact, and nothing that already existed on the card was modified. The pure logic is `kernel/src/fs/fat_names.rs`: 8.3 short-name generation with truncation, `~N` collision suffixes, reserved device names quoted and the NT case flags set so a PC shows `readme.txt` rather than `README.TXT`, the long-name checksum, long-name entry layout in descending order with the `0x40` bit on the fragment that carries the end of the name, and FAT date/time conversion. It is covered by `tools/tests/fat32_write_tests.py`, 35 tests that mirror the kernel the way the other suites here do, and they earned their place immediately: writing them found that my date conversion fed days-since-1980 into an algorithm defined against 1970, so every timestamp would have been about ten years early and still looked plausible, and that the first version emitted a redundant long name for a name the 8.3 entry already reproduced. `kernel/src/fs/fat32.rs` gained allocation and writing: `set_fat_entry` updates every FAT copy highest index first so the authoritative copy is never the one interrupted, `alloc_cluster` scans from a hint cursor and marks the new cluster end-of-chain before linking it so an interruption leaves an orphan rather than a chain pointing into free space, `write_cluster` does read-modify-write because an SD write replaces the whole sector, and directory entries are found or the chain extended by whole zeroed clusters. `FatInode` gained live first-cluster and size behind a mutex plus the position of its own directory entry, and `write_at` extends the chain, writes the data, then republishes size and first cluster into that entry with the filesystem lock held; `create` gathers the existing names before taking any lock because the filesystem Mutex is not reentrant, writes the long-name fragments first and the short entry last so a reader arriving mid-way sees nothing rather than a half-named file, and refuses anything but a plain file. `kernel/src/drivers/ssh/sftp.rs` allows `OPEN` with write flags only through an exclusive create, so an existing file can never be truncated by a client that sent CREAT or TRUNC, implements `WRITE` by positioning and writing through the VFS, and still refuses append, remove, mkdir, rmdir, rename and the attribute operations with an explicit status. A second defect surfaced during validation and is fixed here: `MAX_RX_BUFFER_SIZE` in `kernel/src/drivers/ssh/mod.rs` was 8192, which silently capped the server at 8 KiB inbound packets, because `read_all` stops once the buffer is full while `next_packet` consumes nothing until a whole packet arrives, so a 32 KiB SFTP WRITE deadlocked the connection with the TCP receive buffer full and left the listener socket occupied; it is now sized from `MAX_PACKET` plus its length field and tag with headroom, and the reasoning is recorded at the constant. That bug was latent from the beginning and untestable until a client sent a packet larger than 8 KiB, which no earlier feature did. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 309 of 309 host tests. The image is 2261408 bytes with sha256 `727f20547eec28fc98774e764f78b92f771bf80390597743fead742e9491e643`, written at 0x20000 with a verified hash. On hardware, over paramiko as a second SFTP implementation: a 1500-byte file and a 4096-byte file were written and read back matching, a 32768-byte file reported that size on the card, and a 200000-byte file reported its size and hashed on the board to `ec0ebf98b6f2954bf0f7b839402b1ba245996c39d18e155414e91a2b4353c157`, exactly the hash of the bytes sent, which exercises a multi-cluster chain and many encrypted packets in both directions; the pre-existing `blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`; `ls -l` over SFTP shows every file including the uploads with real sizes; the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes; and the two zero-byte files left by the pre-fix attempts remain on the card as evidence of the RX bug. Not verified: FileZilla itself was not exercised on this build, so the operator has not confirmed an upload from it; a file was never written by the kernel and then removed, since REMOVE is not implemented, so the test files stay on the card; the allocation order has not been tested against a power interruption, and the claim that it leaves orphans rather than corruption is a design argument and not a measurement; and the card was not mounted on a PC after these writes, which is the one check that a foreign FAT implementation accepts the result. The `entries` I created all have the same timestamp reported as `Jan 1 00:00` because the kernel clock is unset and the date fields are deliberately zero rather than a fabricated 1980. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 14 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds fifteen entries, and confirmed each added reference record has its fast-lookup line and routing row. The audit also corrected a claim carried in earlier entries: the reference fast-lookup index was reported as omitting FS-001, FS-002 and FS-003, but that was a fault in the checking script, whose pattern accepted only three-letter topic prefixes and so could never match `FS-`, and the index does in fact list all 37 records in order with no gaps.

#### Next Steps:

Ask the operator to mount the card on a PC and confirm a foreign FAT implementation accepts the volume and the uploaded files, because that is the check this cycle cannot make and the design argument for the allocation order rests on it. Then the operations this cycle deliberately left out, each of which can destroy data that already exists and so deserves its own cycle: DELETE, which frees a chain and marks the entry `0xE5`; TRUNCATE and overwrite, which free a chain and rebuild it; MKDIR and RMDIR; and RENAME. A power-interruption test is worth designing at the same time, since it is the only way to convert the orphan-versus-corruption argument into evidence. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which the intermittent reachability of the last two hours may share a cause with. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, the three records the reference fast-lookup index omits, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/ssh/mod.rs
- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/fat32.rs
- kernel/src/fs/fat_names.rs
- kernel/src/fs/mod.rs
- tools/tests/fat32_write_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 16 COMMIT Unreleased 2026-12-10T10:58:14-07:00

#### Coming From:

Unreleased d159f67

#### Purpose:

Take the one verification entry 15 explicitly could not make, by mounting the written card on a PC and checking that a foreign FAT implementation accepts the volume and the files, and record what that check does and does not establish.

#### Outcome:

The card is valid to an independent FAT implementation, which was the gap entry 15 left open, and fsck also corrected an error in my own reporting. The operator mounted the card at `/run/media/vash/TINYNODE` and ran `fsck.fat -n -v` on it: fsck reported 12 files and 17 clusters in use with no cross-links, no invalid chains and no unused clusters, which is a clean result after a dozen writes from this kernel. Linux mounted the volume as vfat and read every entry, including the long name `upload_test.txt`, which is eleven characters in the base and so could only resolve if the long-name writer produced correct fragments in the right order; hashing the files from the PC side gave `ec0ebf98b6f2954bf0f7b839402b1ba245996c39d18e155414e91a2b4353c157` for the 200000-byte upload, matching the bytes sent exactly, and `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2` for the pre-existing `blk64k.bin`, unchanged; `upload_test.txt` compared equal to the 1500 bytes written and `telemetry/sample.csv` still holds its original 120 bytes with its December 9 timestamp. The correction: in the previous turn I reported one cluster allocated but unaccounted for, and that was my arithmetic and not the filesystem, because I listed only the root directory and omitted the file inside `telemetry`. A full walk accounting every file and every directory chain gives 14 clusters for the nine files and 3 for the root, `telemetry` and `logs` directories, 17 in total, exactly what fsck counted, so there is no orphan. Two fsck remarks are recorded rather than dismissed. The boot sector and its backup differ at offset 65, which the kernel cannot have caused because it never writes sector 0, and fsck calls it mostly harmless. The dirty bit needed more care than I first gave it: fsck reported the volume as not properly unmounted, and I should not have implied a cause, because the card was mounted read-write at the time and Linux's vfat driver clears the clean-shutdown flag on an rw mount and restores it on unmount, so the observation is explained without any kernel fault. That said, reading the code established a real gap: `set_fat_entry` preserves the top four bits of each entry, so the flag is never corrupted, but nothing in this kernel marks the volume dirty before a write or clean afterwards, so a card written by the board and then removed still declares itself clean and a PC would skip the check that catches an interrupted write, which is the exposure the write ordering in FS-004 exists to prevent. That is recorded as `FS-005`, with the ambiguity about this particular observation stated in its verification rather than smoothed over. `FS-004` was revised in place to add the fsck evidence as a necessary condition while remaining SOURCED, because a consistent volume after ordinary writes is not the interruption test that record is waiting for. No code changed in this cycle, so no build or deployment applies. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 15 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds sixteen entries, and confirmed the reference now holds 38 records with 38 fast-lookup lines in the same order, one new record `FS-005` with its routing row, no retired id reused, and exactly `FS-001`, `FS-003` and `FS-004` still marked SOURCED as section 7 states.

#### Next Steps:

Close the gap `FS-005` records: mark the volume dirty before the first structural change of a write and clean once the kernel has nothing outstanding, so a PC checks a card the board wrote, and order those two so a dirty mark can never land after the data it is meant to protect. Then the two things this cycle still did not establish: an upload from FileZilla rather than from a scripted client, and a deliberate power-cut test, which is the only way to turn the FS-004 ordering argument into evidence and would follow naturally from having the dirty bit maintained. After that come the operations entry 15 left out, each of which frees a chain that existing data depends on: DELETE, TRUNCATE and overwrite, MKDIR and RMDIR, and RENAME. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which the intermittent reachability seen on 2026-12-10 may share a cause with. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---
## 17 COMMIT Unreleased 2026-12-10T11:15:42-07:00

#### Coming From:

Unreleased 4592c8f

#### Purpose:

Close the gap `FS-005` records, so that a card this board wrote declares itself dirty while a write is in flight and a PC checks it instead of trusting it, and prove both directions on hardware.

#### Outcome:

The volume-state flag is now maintained and both transitions were measured on the board. `kernel/src/fs/fat32.rs` gained `read_volume_flags`, `write_volume_flags`, `is_clean`, `mark_dirty` and `mark_clean`, working on bit 31 of the FAT entry belonging to cluster 1 and leaving the hard-error bit untouched; the write is separate from `set_fat_entry` because that function deliberately preserves the top four bits of every entry, which is right for a cluster entry and useless for the two flags living in them, and it writes the FAT copies highest index first like the rest. The first attempt at this marked the volume clean at the end of each `write_at`, and testing showed why that is wrong: an SFTP upload is many writes, so an interruption between two of them left a 192 KB truncated file on a volume that declared itself clean, which is precisely the silent loss the flag exists to prevent. The bracket therefore moved to the file, not the chunk: `mark_dirty` runs before the first structural change and the flag stays cleared across every chunk, and `mark_clean` runs only when the file is finally closed. That needed a close hook, so `Inode` gained `on_close` with a default no-op and `vfs::close` calls it when no surviving fd refers to the same inode by Arc identity -- checked outside the fd-table lock because the call can reach a driver and block. The boot sequence also prints the state found at mount, so a card that arrives dirty says so instead of being silently trusted. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 309 of 309 host tests. The image is 2262800 bytes with sha256 `fcfbd0366d8aa8b110c0ba9618f23af5330ebd46a7ec42e8bc1f8f34e086d5c9`, written at 0x20000 with a verified hash, and a rebuild reproduced that digest exactly. On hardware, the first mount of this build found the card DIRTY, which is consistent with the earlier `fsck.fat -n` having been read-only and so never actually clearing the bit on disk; a completed 800-byte upload then left the volume clean at the next boot; and an upload of 6.4 MB cut off by a board reset partway through left the volume DIRTY at the next boot, with the partial file at its truncated length. Both directions therefore work: the mark precedes the write and only a successful close clears it. `blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`, and the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes. Not verified: the interrupted case was simulated with a board reset rather than a real power cut, so the SPI write in flight is not necessarily torn the way a power loss would tear it, and fsck was not run on a card left dirty by an interruption, which is the check that would confirm a PC actually verifies it; `Fat32::sync` remains a no-op, so an application that writes and never closes gives the flag nothing to act on; and two concurrent writers to one inode could clear the flag early, since `on_close` fires when the last fd closes regardless of whether another writer is mid-sequence. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 16 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds seventeen entries, and confirmed `FS-005` was revised in place with a dated revision note while the record count and fast-lookup index stayed at 38 and in the same order.

#### Next Steps:

Run fsck against a card left dirty by an interrupted write, which is the one check that proves a PC acts on the flag rather than merely recording it: write a large file, reset the board mid-transfer, pull the card and run `fsck.fat -n` to see it complain, then a repairing pass to confirm the volume is recoverable. A real power cut would be better than a reset for the same reason. Then make `Fat32::sync` mark the volume clean so an application that writes without closing also settles, and consider whether two concurrent writers need the flag to be reference-counted rather than a single bit. After that come the operations entry 15 left out, each of which frees a chain that existing data depends on: DELETE, TRUNCATE and overwrite, MKDIR and RMDIR, and RENAME. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which the intermittent reachability seen repeatedly on 2026-12-10 may share a cause with. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/fs/fat32.rs
- kernel/src/vfs/inode.rs
- kernel/src/vfs/mod.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 18 COMMIT Unreleased 2026-12-10T12:01:16-07:00

#### Coming From:

Unreleased ff55064

#### Purpose:

Fix the two defects fsck found in the write path, a duplicate 8.3 directory entry from collision detection that could never fire, and a free-cluster summary the kernel never maintained.

#### Outcome:

Both defects are fixed and both were verified on hardware, and the first is a genuine corruption bug rather than a cosmetic one. `FS-006`: uniqueness in a FAT directory is a property of the 11-byte 8.3 name, and `FatInode::create` was testing its candidate short name against the LONG names returned by `readdir`, which never match when a long name exists, so collision detection was dead for any file needing a numbered suffix. `interrupted.bin` and `interrupted2.bin` therefore both became `INTERR~1.BIN`, and fsck reported `/interrupted.bin` as a duplicate directory entry with two sizes before renaming one to `FSCK0000.000`. The fix reads the 8.3 names straight out of the directory entries through a new `FatInode::short_names`, and the read-then-write now happens under a single lock so two concurrent creations cannot both see a name free. `FS-007`: the FSInfo free-cluster summary at offset 488 was never touched, so it drifted and every checker reported it; `Fat32Inner::fsinfo_account` now decrements it once per allocated cluster, validates both structure signatures first so a volume without a real FSInfo is left alone, and leaves an unknown count at `0xFFFFFFFF` rather than inventing one, accepting failure silently because a card that will not take the hint is still a correct filesystem. Verification was built around the fact that a stale summary from before the fix cannot be repaired by the fix, so the measurement is the size of the discrepancy rather than its presence: two files totalling four clusters were written after the fix and the gap stayed at exactly one, where a missing decrement would have widened it to five, and fsck independently reported 86 clusters in use which is exactly the figure arrived at by summing file and directory chains. For the collision fix, three files in the same family were created in sequence and took `INTERR~2.BIN`, `INTERR~3.BIN` and `INTERR~4.BIN`, and fsck on the resulting card reported no duplicate for any of them, flagging only the original pair written by the defective build. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 311 of 311 host tests, including new cases that fail against the old logic: two names differing only past the eighth character must take different suffixes, and a run of similar long names must stay unique. Two host tests were added and the short-name suite now also covers the exact `interrupted` pair that hardware found, so the bug cannot return unnoticed. Not verified: the card was mounted read-write on the PC when fsck ran, which clears the clean-shutdown flag, so that run's "dirty bit is set" report is explained by the mount and says nothing about this kernel -- and I said the card had been unmounted before that run when in fact it had not, which is a false statement I am correcting here rather than leaving in the record. The dirty-bit behaviour itself remains covered by the boot-log tests recorded in entry 17. Also unverified: fsck was not run against a card left dirty by a genuine power cut, and the two clusters worth of duplicate entry damage on the card is real and unrepaired, since this kernel still has no DELETE. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 17 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds eighteen entries, and confirmed the reference gained exactly two records, `FS-006` and `FS-007`, each with its fast-lookup line and routing row, both marked VERIFIED, taking the reference to 40 records with all 40 indexed in order.

#### Next Steps:

Run `sudo fsck.fat -a` on the card with it unmounted, so the duplicate entry and the one-cluster summary error are actually repaired rather than merely reported, and so the volume stops carrying damage this kernel caused; after that a fresh fsck should report nothing. Then the operations entry 15 left out, each of which frees a chain that existing data depends on: DELETE, which is now also the only way to remove the test debris on the card, followed by TRUNCATE and overwrite, MKDIR and RMDIR, and RENAME. A genuine power-cut test remains the outstanding check on the write ordering in `FS-004`, which is still SOURCED for want of it, and would now be worth doing together with `Fat32::sync` marking the volume clean so an application that writes without closing also settles. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which the intermittent reachability seen repeatedly on 2026-12-10 may share a cause with. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, the boot-sector and backup difference at offset 65 that predates this work, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/fs/fat32.rs
- tools/tests/fat32_write_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
## 19 COMMIT Unreleased 2026-12-10T12:36:05-07:00

#### Coming From:

Unreleased 2c9c0b0

#### Purpose:

Add SFTP REMOVE so the card can be cleaned without pulling it, and fix the FSInfo offset bug that this cycle's own verification exposed, which had made every free-cluster update a silent no-op.

#### Outcome:

REMOVE works and the card is clean, and the cycle is as much about two defects found by testing as about the feature. The feature is `FatInode::unlink` in `kernel/src/fs/fat32.rs`, which unpublishes the directory entry first and frees the chain second, the mirror of `create`, because the reverse order would leave an entry naming clusters the FAT calls free and a later allocation would cross-link them onto another file. The long-name run is marked free in the same step as the short entry, since those fragments sit immediately before it and a reader that found them orphaned would attach them to whatever file followed, silently renaming it; the matching walk accumulates LFN fragments so a client deleting by long name succeeds at all. `free_chain` reads each FAT entry before clearing it, because clearing destroys the link onward, and bounds the walk by the cluster count so a corrupt chain terminates; `fsinfo_freed` credits the count back, guarding the unknown sentinel in the direction the allocator does not. `vfs::unlink` refuses to remove a file any descriptor still refers to, which is a deliberate divergence from POSIX: keeping data alive until the last close needs deferred state this filesystem does not have, and refusing is honest where returning garbage to an in-flight reader is not. SFTP gained `SSH_FXP_REMOVE`, reporting a directory and an open file as themselves rather than as a generic failure. Three defects were found by measurement. First, the open-file guard silently did nothing, because it compared inodes with `Arc::ptr_eq` and FAT builds a fresh inode on every lookup, so an open file never matched; this was caught by a test that removed an open file and printed that it had succeeded. `Inode` gained `open_identity`, defaulting to pointer identity and overridden by FAT to pack the directory cluster and the entry byte offset, the offset rather than the cluster because an empty file owns no cluster and keying on one would make every empty file look like the same object. That same flaw was already in `vfs::close`'s check for whether the last descriptor had closed, which decides when the volume is marked clean, so the clean-mark may have fired while a file was still open, and `FS-005` says so now. Second and worse, `fsinfo_account` and `fsinfo_freed` computed the FSInfo sector as the FAT LBA plus the BPB field, but that field counts from the start of the volume, so they read a sector inside FAT1, failed the signature check and returned early: every FSInfo update in this project has been a no-op. Third, and the reason that went unnoticed, the previous cycle verified the fix with `statvfs` on a mounted card, which reports the host kernel's own accounting rather than the on-disk word, so a completely dead feature looked like it worked. `FS-008` records the offset rule and the new verification rule in the operating rules records the measuring mistake. Verification is now from the disk: the kernel prints the FSInfo count it reads at mount, that count read 16 clusters in use, creating a 98304-byte file of exactly three clusters moved it to 19, deleting it returned it to 16, and fsck then reported 16 clusters in use with no free-cluster-summary line at all, having reported one on every previous run. Nine files were removed over SFTP including one long-named file and the two that fsck had earlier flagged as duplicate entries; fsck reported nine files, sixteen clusters, no unused clusters and no duplicate entries, and `blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`. A directory is refused as a directory, a missing file as not found, and an open file as open, with the removal succeeding once the descriptor closes. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 321 of 321 host tests, including new deletion cases that pin the ordering invariant as data: at the moment the chain would be freed no entry may still name it, and removing one file must not reach into the next file's long-name run. Not verified: the fsck runs after the correction were made with the card mounted on the PC, so each reported a dirty bit that the mount itself explains, and the check that a card left dirty by an interruption is repaired by a PC remains outstanding; the 71-cluster discrepancy the broken FSInfo left behind was never repaired, since fsck only reported and `-n` changes nothing, so the volume's free count is correct now but `fsck.fat -a` would still tidy the historical drift; and REMOVE was not exercised through FileZilla, only through scripted SFTP. Two further divergences from POSIX are deliberate and recorded: deleting an open file is refused rather than deferred, and the boot-sector to backup difference at offset 65 still predates all of this work. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 18 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds nineteen entries, and confirmed the reference gained two records, `FS-008` and `FS-009`, plus a revised `FS-007` and a new operating rule, taking it to 42 records with all 42 indexed in order and `FS-001`, `FS-003` and `FS-004` the only ones still SOURCED.

#### Next Steps:

Run `sudo fsck.fat -a` on the unmounted card once, to clear the 71-cluster historical drift the broken FSInfo left and to retire the boot-sector backup difference, after which a fresh `-n` check should print nothing at all; that would be the first fully silent result and worth having before more changes land. Then MKDIR, the next of the four operations, which is `create` plus two synthetic entries for dot and dot-dot and carries its own risk in getting those two right, followed by RMDIR, which needs an emptiness test before it frees, and RENAME last because FAT has no rename primitive: it is copy-then-delete with a window where both names exist or neither does, and it needs a decision about whether cross-directory renames are refused to keep that window small. A genuine power-cut test remains the outstanding check on the ordering arguments in `FS-004` and `FS-009`, both of which now rest on design and on clean-volume evidence rather than on an interrupted write. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which the intermittent reachability seen repeatedly on 2026-12-10 may share a cause with. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: `Fat32::sync` is a no-op so an application that writes without closing gives the clean-mark nothing to act on, a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/fat32.rs
- kernel/src/vfs/inode.rs
- kernel/src/vfs/mod.rs
- tools/tests/fat32_write_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
## 20 COMMIT Unreleased 2026-12-10T12:44:10-07:00

#### Coming From:

Unreleased 8dd5342

#### Purpose:

Record the host-mount repair trap that the previous cycle ran into, and re-verify `FS-005`, whose clean-mark depends on the same descriptor-identity helper that had just been found defective.

#### Outcome:

Two records corrected and one confirmed, with no code change: the tree is identical to `8dd5342` and the image rebuilt to the same `d1a11ded89627982d981717d6902bb2f236379c446d74f21d663381ba93b0651`, which is itself the evidence that removing the temporary diagnostics restored exactly the committed source. First, the operating rules in the reference gained a second measurement trap alongside the `statvfs` one: a host mount does not merely cache on-disk state, it REPAIRS it, because Linux's vfat driver rewrites the FSInfo free count and restores the clean-shutdown flag on unmount. The 71-cluster drift left by the broken FSInfo arithmetic vanished between an fsck that reported it and a mount-time read that did not, and the only event in between was mounting the card on a PC, so that correction belongs to Linux and not to this kernel; `FS-007` now says so explicitly rather than leaving the deltas to imply the code had fixed it. The 16 to 19 to 16 cluster deltas measured earlier remain genuine because they were taken on the board with the host's hands off, but the historical repair is attributed correctly. Second, `FS-005` was re-verified, because the clean-mark fires from `vfs::close` only when no other descriptor refers to the inode, and that test used `Arc::ptr_eq` until the previous cycle replaced it with `Inode::open_identity`; a guard that could not see a second descriptor would have marked the volume clean with a file still open, which is exactly the silent-truncation exposure the flag exists to prevent. The first attempt at this test was invalid and is recorded as such: it opened two read handles and closed one, but reads never call `mark_dirty`, so the volume was already clean and the test could not discriminate. The corrected test opens a write handle, which dirties the volume, then a second read handle on the same file, then closes the write handle and resets the board: the boot log reports DIRTY, and with both handles closed it reports clean, so the mark waits for the last descriptor rather than the first close. Instrumenting `inode_open_elsewhere` showed why the mechanism works, with the wanted identity appearing among the candidates on the first close and absent on the second; that instrumentation was removed and the rebuild confirmed byte-identical to the committed image. Verified in the process: a directory is still refused by REMOVE, the six throwaway `hold*.bin` files created for these tests were deleted over SFTP, and the card is back to the seven files it held after the previous cycle. Not verified: no code changed, so no new build or deployment applies beyond confirming reproducibility; the operator did not test this cycle on hardware, so `User Test` is NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 19 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds twenty entries, and confirmed the reference still holds 42 records with all 42 indexed in order and only `FS-001`, `FS-003` and `FS-004` marked SOURCED.

#### Next Steps:

MKDIR, the next of the four operations and the first that creates a directory: allocate a cluster, zero it so its first slot reads as an end marker, write the two synthetic entries for dot and dot-dot before publishing the parent's entry, and keep the same publish-last ordering that makes an interruption cost orphans rather than a dangling name. Its risk sits in those two entries, since a wrong dot-dot chain makes a directory unreachable from its parent and fsck will report it as a cross-link rather than as a naming error. Then RMDIR, which needs an emptiness test before it frees, and RENAME last because FAT has no rename primitive. Two things remain outstanding that this cycle deliberately did not close: a genuine power-cut test, which is the only thing that would convert the ordering arguments in `FS-004` and `FS-009` from design into evidence, and the boot-sector to backup difference at offset 65 that fsck has reported since before this work and will not auto-fix. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which the intermittent reachability seen repeatedly on 2026-12-10 may share a cause with. Two decisions remain queued for the operator: whether to replace or feature-gate `DEV_PASSWORD` in `kernel/src/drivers/ssh/config.rs`, and whether to stop tracking `kernel/src/wifi_credentials.rs` in favour of a build step. Still open: `Fat32::sync` is a no-op so an application that writes without closing gives the clean-mark nothing to act on, a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

None.

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 21 COMMIT Unreleased 2026-12-10T13:02:55-07:00

#### Coming From:

Unreleased aaa3308

#### Purpose:

Settle the two credential decisions that had been queued since entry 6, by removing the compiled SSH bootstrap account entirely and stopping the Wi-Fi credential file from being tracked.

#### Outcome:

Both decided by the operator and both done, with one limitation that matters more than the change itself. `kernel/src/drivers/ssh/config.rs` no longer carries `DEV_USER` or `DEV_PASSWORD`: the compiled account was a working credential that shipped in the repository and on every board built from it, and it existed only so a board with no `/etc/passwd` was reachable straight after flashing. `check_password` now answers solely from `/etc/passwd` and returns failure when that file is absent or empty, which means a fresh image rejects every password login until an account is provisioned; the console is unaffected because it never consults `check_password`, so physical access is always enough, and `useradd`, `passwd` and `chpasswd` are all present on the board for that. A dead `HOST_KEY_SEED` constant went with them: it was declared and never referenced, and a fixed seed in source is a committed secret even when unused, since the host key is generated per board and persisted in NVS. The change is behaviourally safe on this board because `/etc/passwd` already holds the real `vash` account with a PBKDF2 hash, and it was verified on hardware that the real account still authenticates and that the old `youareme` credential is now refused. Second, `kernel/src/wifi_credentials.rs` stops being tracked: it held only placeholder values, but the `.example` claimed the copy was git-ignored when `.gitignore` had no such entry, so the first person to put a real SSID in it would have committed the password with `git add .`. It is now ignored, and `kernel/build.rs` generates it from the committed `.example` when absent, so a fresh clone still compiles; the generation path was exercised by moving the file away and rebuilding, which produced it with placeholder values and a cargo warning naming them as such. The README sentence that advertised compiled bootstrap credentials now describes the actual rule, and the boot-time message that used to advise `rm /etc/passwd` to fall back to them was rewritten, because that advice would now be a lockout rather than a fallback. The limitation, and it is the point of the decision rather than a footnote: removing the literal from the tree does NOT remove it from history. `git log -S` finds it at commit `a5d0161`, which was pushed, so `youareme` with that password must be treated as disclosed and must not be reused anywhere. Nothing this cycle can undo that without rewriting history, which is destructive, changes every commit hash after it and needs a deliberate decision rather than an agent's initiative. What the change does achieve is stopping the disclosure from recurring and closing both paths by which a secret reached the repository in the first place. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 321 of 321 host tests. The image is 2267328 bytes with sha256 `68bde2ec3b0ef1c8ab26f4b047c97d2a967d4179d9cce7e23d77de0ce7151a51`, written at 0x20000 with a verified hash. On hardware, `ifconfig wlan0` still associates to the configured network as `yogurt` with an address from DHCP, because boot credentials come from NVS and the compiled fallback was never the live path; the real account logs in and runs a command; the old compiled credential is refused with permission denied; and the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes. Not verified: no attempt was made to provision a passwordless board over the console, so the recovery path described above is read from the code and the presence of the tools rather than exercised. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 20 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds twenty-one entries, and confirmed the reference is unchanged at 42 records with all 42 indexed.

#### Next Steps:

The disclosed credential needs an operator decision that only the operator can make: whether to rewrite history to purge that credential from `a5d0161`, which is destructive, or to treat the pair as burned and ensure it is used nowhere, which is the cheaper answer if it was never reused. Either way it should not be left implicit. Beyond that the open work is unchanged and starts with the power-cut test, which is the only remaining way to convert the ordering arguments in `FS-004` and `FS-009` from design into evidence, and it can carry the `FS-001` and `FS-003` verifications with it since `FS-003` is waiting for a deliberately fragmented file and write support now makes one possible. Then MKDIR, RMDIR and RENAME in that order, with RENAME last because FAT has no rename primitive. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which was seen again during this cycle's verification and may share a cause with the intermittent reachability. Still open: `Fat32::sync` returns success with a comment claiming this filesystem never writes and has no caller at all, there being no sync or fsync syscall; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; the boot-sector to backup difference at offset 65; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .gitignore
- README.md
- kernel/build.rs
- kernel/src/drivers/ssh/auth.rs
- kernel/src/drivers/ssh/config.rs
- kernel/src/main.rs
- kernel/src/wifi_credentials.rs.example

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 22 COMMIT Unreleased 2026-12-10T13:26:38-07:00

#### Coming From:

Unreleased 5a83e7f

#### Purpose:

Take the power-cut test that `FS-004` and `FS-009` had been waiting on since entry 15, and use the same session to close the remaining unverified records with a deliberately fragmented file and an independent arithmetic cross-check.

#### Outcome:

The write ordering survived an actual power cut, and four records moved from SOURCED to VERIFIED on evidence rather than argument. A 40 MiB SFTP upload was cut off by unplugging USB power from the board mid-transfer, the card was taken to a PC and left unmounted for `fsck.fat -n`, and the result is exactly the shape the design predicts: the file's directory entry claimed 3047424 bytes, which is 93 clusters, while its chain held 94, so fsck truncated it to match; it reported no cross-link, no invalid chain, no duplicate entry and no unused clusters; and all 3047424 bytes read back byte-for-byte as the pattern that was sent. The 94th cluster was allocated and written but never named by the size field, which is the failure this ordering chooses deliberately, since the alternative leaves an entry pointing at clusters the FAT calls free and a later allocation would cross-link them onto another file. `FS-009` deliberately stays SOURCED: the cut exercised the write path, and no deletion was interrupted, so its freeing half remains an argument. The FSInfo count turned out to be a second confirmation rather than a defect: fsck reported the summary as wrong by one, but the on-disk value of 3905142 free was correct for 94 decrements from the 3905236 free this card had before the test, and fsck's proposed repair was to free the 94th cluster, making its own figure of 3905143. `FS-007` now records that reading. Second, `FS-003` was closed by manufacturing the fragmentation it asked for: twenty single-cluster files were created, every other one deleted to leave ten isolated free clusters, and a ten-cluster file written into those holes; reading it back on the board returned a digest identical to the bytes written, `732a5a5299eaf01699ec6bd2f8653cde9b0a41d26e1b22ee8bd6fc9e028b978a`, which cannot happen unless the walk followed the chain across every discontinuity. Third, `FS-001` was closed by comparing the kernel's arithmetic against an independent implementation rather than against a free-cluster map: fsck reports the data area beginning at byte 31293440, which is LBA 61120, and the kernel computes 64 reserved sectors plus two FATs of 30528 sectors as 61120; fsck reports 3905252 data clusters and the kernel computes the same figure from the total less reserved and the FATs divided by the cluster size. Two numbers derived by different code from one BPB agreeing exactly is what that record was asking for. Two observations about the test itself. The dirty bit was not confirmed here and cannot be: the operator's desktop auto-mounted the card before fsck ran, and a read-write mount clears the clean-shutdown flag and the unmount restores it, which is the trap recorded in the operating rules; `FS-005` rests on the boot-log tests in entries 17 and 20 instead, and the earlier measurement of 109 clusters in use was consistent with an unmounted card because the run left no mount behind. The boot-sector to backup difference at offset 65 that had appeared in every fsck since before this work did not appear this time, so it is no longer an open item. Verified after the tests: `blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`, the twenty fragmentation files were deleted over SFTP, the card holds eight entries with `powercut.bin` left in place as the evidence, and the console soak passed 2 of 2 runs at 200 of 200 `sdbench` passes. No code changed in this cycle, so the tree is identical to `5a83e7f` and no new image was built. Not verified: no deletion was interrupted by power loss, which is the one thing `FS-009` still needs; the operator did not report a hardware result, so `User Test` is NOT RUN; and the fragmentation test proves the walk on this volume but not against a deliberately corrupted FAT, which the host suite covers by bounding the walk instead. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 21 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds twenty-two entries, and confirmed the reference still holds 42 records with all 42 indexed, four of them revised in place with dated notes, and `FS-009` the only one left SOURCED, which section 7 now states.

#### Next Steps:

`FS-009` needs the mirror of what this cycle did: interrupt a deletion with a power cut and confirm fsck reports orphaned clusters rather than a cross-link. That is a cheap test now that the machinery exists, and it is the last unverified claim in the reference. Then MKDIR, RMDIR and RENAME in that order, with RENAME last because FAT has no rename primitive and copying a directory entry leaves a window where both names or neither exist. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which was seen twice during this cycle and may share a cause with the intermittent reachability that also appeared. `Fat32::sync` still returns success with a comment claiming this filesystem never writes and has no caller at all. The compiled SSH credential is gone from the tree but present in history at `a5d0161`, so that pair must be treated as disclosed until the operator decides whether to rewrite history. Also open: a non-root identity for the privilege paths, the configured SSID missing from scans, surfacing the scan count in the userland `wifi` command, the missing exit-status, the cosmetic `rw` in `/proc/mounts`, the panel driver, and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: NOT RUN

---
## 23 COMMIT Unreleased 2026-12-10T13:49:07-07:00

#### Coming From:

Unreleased 543eba9

#### Purpose:

Add MKDIR and RMDIR, the first operations that create and destroy a directory, and correct `Fat32::sync`, whose comment had claimed since the read-only era that this filesystem never writes.

#### Outcome:

Directories can now be created and removed, and the cycle's most useful finding came from testing rather than from reading. `FatInode::create` gained a directory branch: it allocates a cluster, zeroes it, writes the dot and dot-dot entries into it, and only then publishes the parent's entry naming that cluster, which keeps the same publish-last order as a file. `FatInode::rmdir` checks emptiness before touching anything, since a directory removed while it still holds children strands them with no name to reach them by, and then unpublishes before freeing exactly as `unlink` does. `Inode::rmdir` is a separate trait method rather than an overload of `unlink` because emptiness is a fact only the filesystem can see, and `vfs::rmdir` applies the same dot and dot-dot guard that `vfs::unlink` uses, for the same reason. `KError::NotEmpty` was added rather than reusing Busy, because the caller's remedy differs: empty the directory rather than close something. SFTP gained `SSH_FXP_MKDIR` and `SSH_FXP_RMDIR`, ignoring the attributes a client sends for a new directory since FAT has no per-directory permission to honour, and naming "directory not empty" as itself so a client can show it. Two defects were found by running it. The first is the one worth recording: the published directory entry was written with its first-cluster field left at zero, because the attribute was set but the cluster was not, so at the root mkdir appeared to succeed while the new directory resolved as a file and any nested mkdir inside it failed with InvalidArgument. That is a defect a shallow test passes, and it was caught only because nesting was tested as well as creation. The second was mine in the reference rather than the code and is noted below. `Fat32::sync` now states the real reason it has nothing to flush, which is that there is no write-back cache, every sector going to the card inside the call that changed it, and that it deliberately does not mark the volume clean because the clean mark belongs to closing the last descriptor and syncing mid-file would declare a truncated file sound. fsck on the resulting volume reported the two leaked clusters that the cluster-0 build had left behind, and its free-cluster figure needed care to read correctly: the summary the kernel wrote was right and fsck's "really" figure was post-repair, which was checked by reconstructing the pre-repair count, 113 live clusters plus two reclaimed and one truncated from the power-cut file's chain making 116, exactly what the summary claimed. So there is no accounting defect; the two orphans are damage from the bug already fixed in this same cycle, since a directory whose entry names cluster 0 cannot have that cluster freed by a later rmdir. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 327 of 327 host tests, including new cases that pin the dot-dot rule as data: a child of the root stores zero, a child of a subdirectory stores the parent's cluster, dot and dot-dot are distinguishable by their second byte so a dotfile cannot be mistaken for one, and a directory is only empty when nothing but those two entries is present. The image is 2270352 bytes with sha256 `561fa639205be88b1fcaba7d684d286266cee3ee80413e171717938bfa63d3c4`, written at 0x20000 with a verified hash. On hardware, three levels of directory were created and each listed correctly from its parent, a file written inside the innermost directory read back intact, rmdir refused a directory holding a child and refused one holding a file, rmdir succeeded on the empty one, and `blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`. The console soak passed 2 of 2 runs at 200 of 200 sdbench passes. Not verified: the operator did not report a hardware result, so User Test is NOT RUN; RENAME is not implemented; and the two orphaned clusters are still on the card until `fsck.fat -a` reclaims them, along with the extra chain cluster the power-cut file carries. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 22 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds twenty-three entries, and confirmed the reference gained one record, `FS-010`, taking it to 43 with all 43 indexed, and `FS-009` the only one still SOURCED.

#### Next Steps:

Run `sudo fsck.fat -a` on the unmounted card to reclaim the two orphaned clusters and truncate the power-cut file's chain, which should leave a volume that reports nothing at all. Then RENAME, the last of the four operations and the hardest, because FAT has no rename primitive: it is copy the directory entry then delete the old one, with a window in which both names exist or neither does, and a name that no longer fits its 8.3 alias needs its long-name run rewritten as well. The decision to make before writing it is whether cross-directory renames are refused, which shrinks that window to the single directory that holds both names. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which appeared twice in this cycle again. `FS-009` is the only unverified record left and needs an interrupted deletion, which is cheap now that the machinery exists. Also open: the compiled SSH credential is gone from the tree but present in history at `a5d0161`, so that pair must be treated as disclosed until the operator decides whether to rewrite history; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/fat32.rs
- kernel/src/prelude.rs
- kernel/src/shell/commands/mod.rs
- kernel/src/vfs/inode.rs
- kernel/src/vfs/mod.rs
- tools/tests/fat32_write_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 24 COMMIT Unreleased 2026-12-10T13:58:24-07:00

#### Coming From:

Unreleased e12d891

#### Purpose:

Add SFTP RENAME, the last of the four operations and the only one FAT cannot perform atomically, by publishing the new name before unpublishing the old so an interruption cannot lose the file.

#### Outcome:

RENAME works for the same-directory case and the failure mode was chosen deliberately rather than inherited. FAT has no rename primitive: a rename is a new directory entry describing the same clusters followed by the deletion of the old one, and no ordering reaches the new state from the old without a moment in between. The two interruptions are not equally bad, so the new entry is published first. A crash between the two steps leaves two names sharing one cluster chain, which a checker reports as a cross-link and repairs, with the data still readable under both names; deleting first would instead orphan the chain and lose the file. The implementation went into `FatInode::rename_child` rather than `FileSystem::rename`, because the caller has already resolved the parent and a same-directory rename is the only form FAT can do without inventing that risk, so it mirrors how `unlink` and `rmdir` are dispatched. `vfs::rename` was rewired to require both paths to share a normalised parent and then call the parent inode, and it refuses a cross-directory move with an unsupported-operation status rather than performing it silently, since a client asking to move a file must not be told it succeeded. Everything describing the data is copied from the old entry, so the name moves and nothing else. Two details inside the rename matter. The entry being renamed is removed from its own collision set, because otherwise renaming a long-named file would find its own current name taken and give the new one a spurious numeric suffix. And the old long-name run is freed in the same step as the old short entry through a shared helper, because orphaned fragments are adopted by whatever entry follows them and would silently rename the next file. That risk was tested directly rather than assumed: after renaming a file from a short name to a long one, a new file was created immediately afterwards and took its own name correctly, which is what would fail if a fragment had been left behind. The cycle also removed three copies of the same directory-entry walk by adding `find_entry` and `free_dirent_run`, though `unlink` and `rmdir` still carry their own copies and are noted below rather than refactored mid-cycle. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, no warnings in the changed code, and 333 of 333 host tests, including cases that state the ordering as data: the intermediate state must still expose the data, the delete-first alternative loses the file, and a cross-directory pair must be refused rather than emulated. The image is 2272688 bytes with sha256 `4e1d865dca0f8056a8c7e8e194d38753cb242c636e4eb3ab30c9a00fb05e256e`, written at 0x20000 with a verified hash. On hardware, a 600-byte file with a long name was renamed to a different long name and its content hash was unchanged; renaming onto an existing name was refused with the target untouched; a cross-directory move was refused and the file stayed where it was; a rename inside a subdirectory worked; and a rename from a short name to a long one left the next file's name intact. `blk64k.bin` still hashes to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`, the test tree and the two `FSCKnnnn.REC` files left by the previous repair were removed over SFTP, and the console soak passed 2 of 2 runs at 200 of 200 sdbench passes. Not verified: the operator reported no hardware result, so User Test is NOT RUN; fsck has not yet been run on the volume this cycle produced, so the claim that rename leaves no cross-link rests on the absence of symptoms rather than on a checker, and it should be run before the cycle is called sound; and a rename interrupted between its two steps was not staged, so the cross-link window is reasoned from the ordering rather than observed. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 23 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds twenty-four entries, and confirmed the reference gained one record, `FS-011`, taking it to 44 with all 44 indexed and `FS-009` still its only SOURCED entry.

#### Next Steps:

Run `sudo fsck.fat -n -v` on the card this cycle produced, which is the check that would show a cross-link or an orphaned long-name run if rename left either, and it has not been run yet. Then fold the duplicated directory-entry walk out of `unlink` and `rmdir` into `find_entry` and `free_dirent_run`, which already exist and are exercised by rename, so one implementation of that loop serves all three instead of three that can drift apart. `FS-009` remains the single unverified record and needs an interrupted deletion, which is the mirror of the power-cut test already done. Two smaller defects remain worth a cycle each: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes being refused until the socket frees, which has now appeared in several cycles. Also open: the compiled SSH credential is gone from the tree but present in history at `a5d0161`, so that pair must be treated as disclosed until the operator decides whether to rewrite history; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/fat32.rs
- kernel/src/vfs/inode.rs
- kernel/src/vfs/mod.rs
- tools/tests/fat32_write_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 25 COMMIT Unreleased 2026-12-10T14:03:11-07:00

#### Coming From:

Unreleased 8cee7a1

#### Purpose:

Record the filesystem check of the volume the RENAME cycle produced, which was the one verification that cycle could not make on its own.

#### Outcome:

The check came back completely silent, which is the first time in this sequence. `fsck.fat -n -v` on the card reports ten files and 109 clusters in use and says nothing else: no unused clusters, no duplicate directory entry, no cross-link, no free-cluster-summary error, and this time not even the boot-sector to backup difference at offset 65 that had appeared in almost every earlier run. The cluster count reconciles exactly against the size accounting, 106 clusters for the seven files including the 93 of `powercut.bin`, plus three for the root, `logs` and `telemetry` directories, and the file count of ten is those seven plus the three directories. That closes the last open question about rename, since a copy-then-delete that had left an orphaned chain or an orphaned long-name run would have shown up as either an unused cluster or a duplicate entry, and neither appears. `FS-011` was revised in place to record it. No code changed in this cycle, so the tree is identical to `8cee7a1` and nothing was built or deployed. What this does not establish: it is evidence about the volume as it now stands after ordinary use, not about an interrupted rename, so the cross-link window described in `FS-011` remains reasoned from the ordering rather than observed, and staging that interruption is still the way to close it. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 24 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds twenty-five entries, and confirmed the reference still holds 44 records with all 44 indexed and `FS-009` its only SOURCED one.

#### Next Steps:

`FS-009` is the last unverified record in the reference and needs an interrupted deletion, which is now the mirror of the power-cut test already done: begin removing a file with a long chain, cut power partway, and confirm fsck reports orphaned clusters rather than a cross-link, which would show the unpublish-then-free order holding in the direction it has not yet been tested. Then fold the directory-entry walk out of `unlink` and `rmdir` into the `find_entry` and `free_dirent_run` helpers that rename already uses, so one implementation serves all three instead of three that can drift apart; that refactor is small and the tests around deletion already exist to catch it going wrong. Two smaller defects have now been open for many cycles and are worth attention: the exec channel prepending 102 bytes of banner, prompt and echoed command to stdout, which offsets any raw stream a client reads, and a session reopened immediately after one closes being refused until the socket frees, which interrupts scripted verification repeatedly. Also open: the compiled SSH credential is gone from the tree but present in history at `a5d0161`, so that pair must be treated as disclosed until the operator decides whether to rewrite history; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: NOT RUN

---
## 26 COMMIT Unreleased 2026-12-10T14:36:02-07:00

#### Coming From:

Unreleased a406d2c

#### Purpose:

Replace the four copies of the directory-entry walk in `fat32.rs` with the single implementation `rename` introduced, and fix a dirty-bit defect the refactor exposed in `unlink`.

#### Outcome:

The refactor removed 194 lines and added 51, taking the file from 1925 to 1782, with `find_entry` now serving five call sites and `free_dirent_run` serving three. Before it, naming logic existed in four places that had to agree: `rmdir` and `unlink` each carried a private copy of the walk, `lookup` carried a third, and `rename_child` used the shared one; the unpublish loop was duplicated twice more. Twenty lines of name matching repeated four times is not merely verbose -- each copy is a place where the rule can be corrected in one path and not another, which is exactly the shape of the `unlink` defect below. Two things changed beyond a move. First, `find_entry` now returns the display name alongside the offsets. `lookup` needs the long name to report, and only the walk has the fragments assembled; without this, unifying the lookup would have silently degraded it to reporting `TELEME~1` instead of `telemetry`, a regression no test in this repo would have caught. Second, `unlink` no longer clears the clean-shutdown bit before resolving the name. It had called `mark_dirty()` first and then returned NotFound without ever reaching `mark_clean()`, so asking to delete a file that does not exist left the volume dirty for the remainder of the session; `rmdir` had always looked first. Both now look up and validate before marking, so a refusal changes nothing, and the rule is recorded as `FS-012`. That defect is the argument for the refactor rather than a side benefit: two copies of one walk had already diverged in this way, and the divergence was invisible because each looked correct on its own. Verification was weak in one respect and strong in another. The 333 host tests all pass, but they are Python assertions over documented invariants rather than compiled Rust, so they cannot detect a regression in this change; they passed before and after and that means little here. The real gate was hardware, and it passed: a long-named file was created, stat-ed and deleted by its long name; a second was deleted through its 8.3 alias `ANOTHE~1.TXT`, which exercises the alias branch of the shared matcher; deleting a non-existent name was refused; a file created immediately after those deletions took its own name, which is the orphaned-fragment check; `rmdir` refused a non-empty directory and refused a regular file; rename worked from a short name to a long one; a nested lookup read `telemetry/sample.csv` at 120 bytes; `blk64k.bin` still hashed to `4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2`; and the console soak passed 2 of 2 runs at 200 of 200 sdbench passes. The dirty-bit fix was verified directly rather than inferred: two failed deletions were issued as the last write-path operations, the board was reset with no unmount, and the next mount printed `[fat32] volume state: clean`, which the previous ordering would have printed as DIRTY. The image is 2269168 bytes with sha256 `1042373b9c5eb8635497a2911d0058ec6759e12ff4712cfbed80cfca826ceea9`, re-derived from the tree after flashing to confirm the board runs the committed source. Filesystem checking on the card afterwards reported ten files and 109 clusters in use, no unused clusters, and reconciled exactly against the size arithmetic, so no chain leaked from the deletions. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 25 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds twenty-six entries, and confirmed the reference gained one record, `FS-012`, taking it to 45 with all 45 indexed and `FS-009` still its only SOURCED entry.

#### Next Steps:

`FS-009` remains the last unverified record and needs an interrupted deletion: begin removing a file with a long chain, cut power partway, and confirm fsck reports orphaned clusters rather than anything worse, which would show the unpublish-then-free order holding in the one direction not yet tested. Two status mappings are worth a small cycle because they mislead a client without lying: `rmdir` on a regular file and `unlink` on a directory both surface as generic `failure` over SFTP when the distinct codes exist, and these were visible in this cycle's own output as `failure`. The two long-standing SSH defects still cost time every session: the exec channel prepends 102 bytes of banner, prompt and echoed command to stdout, and a session reopened immediately after one closes is refused until the socket frees. Also open: the compiled SSH credential is gone from the tree but present in history at `a5d0161`, so that pair must be treated as disclosed until the operator decides whether to rewrite history; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/fs/fat32.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 27 COMMIT Unreleased 2026-12-10T15:38:10-07:00

#### Coming From:

Unreleased e4c1beb

#### Purpose:

Fix the SSH `exec` preamble, bound a stall that stopped the SSH socket listening after each session, and record the interrupted deletion that `FS-009` had been waiting for.

#### Outcome:

`exec` was starting a full interactive shell, so every command's stdout carried a session transcript: `echo HELLO` returned 130 bytes of banner, echoed command, prompt and exit notice instead of the six bytes asked for. It now runs `sh -c`, which the shell already implemented and which is exactly the non-interactive mode the request described, and the command is carried to the task through the session rather than typed into a terminal that then had to be told to exit. Measured after the change: `echo HELLO` returns `HELLO\r\n`, `echo a && echo b` returns both lines and nothing else, `cat /proc/net/arp` returns only the table, `uname -a` returns one line, and a missing command returns a single error line. The interactive `shell` request is unchanged and still shows banner, prompt and echo. The second defect was addressed only in part, and the part matters less than expected. After each session the SSH socket sat in LastAck for 841 ms waiting for an ACK from a peer that had already gone; `is_open()` is true in that state, so the re-listen never fired and port 22 genuinely was not accepting. A 30 ms deadline now releases it, confirmed by instrumenting the socket and watching the 841 ms disappear. But the client-visible symptom barely moved: first successful reconnect measured 0.80/0.82/0.82/0.79 s before and 0.78/0.68/0.78/0.77 s after, and a fixed-delay probe showed no connection at 50, 150 or 250 ms and full success by 500 ms. Instrumentation proved the socket is in Listen with `listening=true` throughout that window, that ping succeeds throughout, and that only one of twelve SYNs ever reached the socket, so the floor is set by something outside this socket and is still unidentified. Three hypotheses were tested and disproved rather than assumed: client TIME_WAIT, client source-port reuse, and ICMP-versus-RST refusal. One regression was introduced and caught: aborting without sending FIN left dozens of client sockets stranded in FIN-WAIT-2, visible in `ss`; the bounded close keeps the FIN and the leak is gone. The fix is kept because a socket that cannot listen for 841 ms is wrong regardless, and the comment in the code states plainly that it is not the whole defect rather than implying the symptom is closed. Testing then produced something unplanned and more valuable than the plan: deleting a 256 MiB file over SFTP reset the node partway through the free. That is the interruption `FS-009` needed, so the record moved from SOURCED to VERIFIED on measurement rather than argument. On the card afterwards the entry was gone, so the unpublish had completed; fsck.fat -n -v reported `Reclaimed 6714 unused clusters (220004352 bytes)` with no cross-link, no duplicate entry and no chain naming free space. So 1478 of the 8192 clusters had been freed before the reset and the other 6714 were left allocated but unreferenced, which is the recoverable direction. Every figure closes rather than approximately fits: 6714 x 32768 is 220004352 exactly, the volume ended at 8301 clusters in use which is the 109 baseline plus powdel-b.bin's 8192, and the FSInfo summary read 3890237 against fsck's 3896951 with the difference being exactly the 6714 that `fsinfo_freed` never reached, which locates the reset inside `free_chain` ahead of the count being credited. The volume also came back marked DIRTY, which is `FS-012` holding in the crash direction. The same event exposed a new and serious defect, recorded below and not fixed: a large delete kills the node. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 26 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds twenty-seven entries, and confirmed the reference still holds 45 records with all 45 indexed and now none of them SOURCED.

#### Next Steps:

The large-delete reset is the first item, because it turns deleting a big file from the SD card into a power-cycle: `unlink` walks the whole chain in `free_chain`, three block operations per cluster, so 256 MiB is roughly 24576 block operations inside the net task while the FAT lock is held, and the client saw its connection drop before the node reset. The architectural reading is that SFTP is served synchronously in the net task, which is also the esp-wifi task, so a long SD operation starves the radio; that is a reading from the code paths and from the fact that ping continued while the socket was alive, not a diagnosis of the panic, whose message was lost because the console capture was not running when it happened. The way to confirm it is to repeat the delete with capture active and read the panic, then choose between freeing the chain in bounded batches across iterations and moving SD work off the net task. Until that is fixed FS-009's guarantee holds but is expensive: the interruption is survivable, yet the operation that produces it is not. The reconnect floor is second and is now well instrumented: the socket is listening, the stack answers ping, and SYNs do not arrive at the socket, so the next step is to look outside it. Two possibilities not yet ruled out are that smoltcp's own listening path drops SYNs during the abort-to-listen transition, and that a second listener socket on port 22 would make the handover instant, which is bounded and testable. `FS-009` having moved to VERIFIED leaves no unverified record in the reference for the first time. Also open: the compiled SSH credential is gone from the tree but present in history at `a5d0161`, so that pair must be treated as disclosed until the operator decides whether to rewrite history; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/drivers/ssh/channel.rs
- kernel/src/drivers/wifi.rs
- kernel/src/session.rs
- kernel/src/shell/mod.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 28 COMMIT Unreleased 2026-12-10T17:24:40-07:00

#### Coming From:

Unreleased c8512b2

#### Purpose:

Remove the quadratic cost from the FAT write path, which made a large SFTP upload slow enough that a client gave up and left the transfer half-written.

#### Outcome:

`write_at` walked the chain twice on every call: once to find the tail it was extending from, and once to reach the cluster the write landed in. Each walk is O(clusters) because a FAT chain is a linked list with no index, so a sequential transfer cost O(clusters squared). The inode now keeps a `WriteState` caching the chain's final cluster and its length, established by one walk on the first write and then consulted directly, so appends reach the tail with no walk. The cache is validated with a single table read against the recorded tail and discarded if another inode has extended the chain, so a stale tail cannot link into a chain that already belongs to something else. The measurement is the clearest this project has produced: before, a 16 MiB upload showed every megabyte slower than the last, with per-megabyte intervals growing from 17.6 s to 39.7 s and 9 MiB taking 256.2 s; after, 18 MiB held a flat pace with intervals between 14.2 and 15.4 s and no growth at all, and a single 32 KiB write measured 0.43 to 0.60 s regardless of how much preceded it. Content was verified rather than assumed, with a 19628032-byte file read back in full and its SHA-256 matching the all-zero payload written. Deletion, which walks a chain once and caches nothing, measured 4.8 MB/s and linear, which is the control proving the quadratic behaviour was in the write path alone. The earlier claim that a large delete resets the node was wrong, and the correction matters: the board survived both a 63.7 s delete of a 256 MiB file and the 18 MiB upload, staying reachable throughout, and only the client's connection dropped. What the fsck afterwards showed closes the accounting on every axis. It reclaimed 13475 orphaned clusters and ended at 109 clusters in use, exactly the live files, so nothing leaked; and my earlier prediction of 14906 orphans was wrong by precisely 1431 clusters. Two independent routes give that 1431: the reclaim breakdown splits it as 6714 of the first interrupted file plus 6761 of the second, so the second freed 1431 before its interruption, and the FSInfo summary the kernel had reported was 15015 against the 13584 the table actually held, a drift of the same 1431 that `fsinfo_freed` never got to credit. One new observation was also recorded in `FS-009`: fsck reported `FATs differ but appear to be intact. Using first FAT.`, which is the two allocation-table copies having diverged because each entry is written to them separately, and the write order leaves the copy a checker reads stale rather than ahead, which is the direction that produces a reclaimable orphan instead of a cluster called free while an entry still names it. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 27 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds twenty-eight entries, and confirmed the reference gained one record, `FS-013`, taking it to 46 with all 46 indexed and none SOURCED.

#### Next Steps:

The remaining constant cost is the SD bus, measured at about 0.48 s per 32 KiB write and about 43 ms per directory entry, which is roughly 7 ms per 512-byte block at the deliberately conservative 4 MHz that `sd.rs` documents as the rate that measured clean on this unit; raising the clock is a hardware-characterisation exercise with a corruption risk, not a code change, and was left alone. The next code fix is `readdir`, which is quadratic for the same reason the write path was: it re-walks the directory from the start for each index, which the code itself notes as the price of holding no cursor. A 15-entry directory already costs 651 ms to list, and a client such as FileZilla lists directories repeatedly, so this is felt more than the bus limit. A cursor owned by the open directory handle, validated the way the write cache is, fixes it without changing the readdir contract. After that, a large delete should be able to answer the client before freeing the chain rather than after, since the whole 256 MiB operation currently completes inside one request and is therefore lost if the client gives up; unpublish-then-free already makes that safe, so the change is about when the status is sent, not the order of the operations. Also open: the reconnect floor after a session closes, where the socket is provably listening, ping answers, and SYNs do not arrive at it, so the cause is outside that socket; the compiled SSH credential is present in history at `a5d0161` and must be treated as disclosed until the operator decides whether to rewrite history; a non-root identity for the privilege paths; the configured SSID missing from scans; surfacing the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/fs/fat32.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 29 COMMIT Unreleased 2026-12-10T17:31:20-07:00

#### Coming From:

Unreleased d780536

#### Purpose:

Record what `fsck.fat -a` actually does to an orphaned chain, after a repair that appeared not to take, and the closing state of the card.

#### Outcome:

The repair worked and the reading of it was wrong twice over, which is what makes it worth a record. `fsck.fat -n` reported 13475 orphaned clusters and closed at 12 files and 13584 clusters in use; `fsck.fat -a` reported the same 13475 "reclaimed" and closed at the same 12 files and 13584 clusters, which reads as a repair that changed nothing. It did change something, and the word `reclaimed` is the whole confusion: an orphaned chain holds data the checker cannot know is unwanted, so it is not freed but reparented under a newly created FSCKnnnn.REC file in the root, and the cluster count therefore cannot fall. The count went from ten files to twelve because two chains became two files. Mounting confirmed it directly -- FSCK0000.REC at 220004352 bytes and FSCK0001.REC at 221544448 bytes, which are 6714 and 6761 clusters and sum to exactly the 13475 reported -- and both were shown to be expendable rather than assumed so: the first megabyte of each was all zeros, and the whole of the larger file was scanned for any non-NUL byte and contained none, so they were the zero-filled payload of the interrupted uploads. Deleting them returned the card to `10 files, 109/3905252 clusters` with no FAT divergence and no free-cluster-summary error, unchanged from before the large-file testing began. A second trap surfaced in the same sequence and is recorded with the first: fsck's closing summary counts differently between modes, since the earlier `-n` runs closed at 8301 and 109 clusters, excluding the orphans, while the `-a` run closed at 13584, including them, and comparing those two figures as though they measured one thing invites the conclusion that the repair regressed. No code changed in this cycle, so the tree is identical to `d780536` and nothing was built or deployed. What this does not establish: whether `-a` would ever free a chain instead of salvaging it, which was not tested; the record states only what was observed, twice, with matching arithmetic. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 28 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds twenty-nine entries, and confirmed the reference gained one record, `FS-014`, taking it to 47 with all 47 indexed and none SOURCED.

#### Next Steps:

`readdir` is the next fix and is quadratic for the same reason the write path was: it re-walks the directory from the start for each index, which the code itself notes as the price of holding no cursor, so a 15-entry directory already costs 651 ms to list and a client that lists repeatedly feels it more than the 4 MHz bus limit. A cursor owned by the open directory handle, validated the way the write-path cache now is, fixes it without changing the contract. After that, a large delete should answer the client before freeing the chain rather than after, since the whole 256 MiB operation currently completes inside a single request and is lost if the client gives up; the unpublish-before-free order already makes that safe, so the change is about when the status is sent, not the order of the operations. The remaining constant cost is hardware rather than code: about 0.48 s per 32 KiB write and 43 ms per directory entry, which is roughly 7 ms per 512-byte block at the conservative 4 MHz that `sd.rs` documents as the rate measured clean on this unit, and raising it is a characterisation exercise with a corruption risk. Also open: the reconnect floor after a session closes, where the socket is provably listening, ping answers and SYNs never arrive at it; the compiled SSH credential in history at `a5d0161`, to be treated as disclosed until the operator decides on a rewrite; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: NOT RUN

---
## 30 COMMIT Unreleased 2026-12-10T17:45:30-07:00

#### Coming From:

Unreleased 3c41138

#### Purpose:

Make directory listing linear in the number of entries instead of quadratic, by letting a directory inode remember where its last scan stopped.

#### Outcome:

`readdir` was asked for one index at a time and walked the directory from its first entry on every call, so listing n entries cost n(n+1)/2 entry reads; the code noted the re-walk as the price of holding no cursor. The inode now keeps a resumption point, the index last returned and the byte offset just past it, and the next sequential index continues from there. That is sound for long names as well as short ones because the stored offset is the position where the next entry's own fragment run begins, so the buffer starts empty exactly as a full walk would have it. It is also safe across callers for a reason worth recording: `vfs::readdir` resolves the directory once and then asks for successive indices on that one inode, so two processes listing the same directory use different inodes and cannot see each other's position, and a missed cache costs only a walk, which is what every call used to do. The gain was measured by A/B rather than asserted: a sixty-entry listing on the console took 2.813 s before the change and 0.125 s after, about 22 times faster, with the old build flashed from a clean checkout of the previous commit and the fixed build restored afterwards. Correctness was checked separately from speed, because a cursor that resumes at the wrong offset would be fast and quietly wrong: all sixty names returned and matched the sixty that had been created. Instrumentation confirmed the cache was actually hit, reporting a hit on the end-of-listing probe, rather than the timing being read as evidence of a mechanism that might not be engaged. The same measurement then found the next quadratic, which is worth separating clearly from the one just fixed: listing those sixty entries over SFTP took 4.1 s while the console took 0.125 s, and the difference is the SFTP READDIR handler calling `vfs::stat` for each entry so that sizes are real rather than zero, with each stat resolving the name by scanning the directory from its start. So the filesystem walk is now linear and the protocol layer above it is still quadratic, which is recorded in `FS-013` rather than left to be rediscovered. Two process notes: an attempt to build the old revision first failed because `$HOME/.cargo/bin` was placed first on PATH and selected a different cargo, which surfaced as a manifest error about the rust toolchain sources, and the flash that followed silently reused the stale artifact; the timing was repeated with the environment that works before being believed. Also, one earlier instrumented line printed at the wrong exit and produced no output at all, which is why the hit was re-confirmed at the path that actually runs. Build PASS with 333 of 333 host tests, the console soak passed 2 of 2 runs at 200 of 200 sdbench passes, the test directory was removed and the card left at eight entries, and the image is 2270400 bytes with sha256 `4780f0ad970080c6944d1d670efc90ff67666b3761740334ab28f39e8f5c8d1c`, which the final build reproduced exactly after the instrumentation was removed. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 29 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty entries, and confirmed the reference still holds 47 records with all 47 indexed and none SOURCED.

#### Next Steps:

The SFTP READDIR per-entry `vfs::stat` is now the largest algorithmic cost a user feels, and it is the next fix: a listing costs the square of its own entry count above a filesystem walk that is already linear. The smallest honest repair is to carry the size and kind already known from the directory entry out through `readdir` so the handler need not re-resolve each name, which means extending `DirEntry` and updating the five filesystems that construct it; the alternative is to leave the stat but make it cheap, and nothing in the current interface allows that because `lookup` is by name and the directory has no index. It should be verified the same way this one was, with an A/B on a fixed directory and a check that sizes and modes in the listing are still real. After that, a large delete should answer the client before freeing the chain rather than after, since the whole 256 MiB operation currently completes inside one request and is lost if the client gives up; the unpublish-before-free order already makes that safe. The remaining constant cost is hardware rather than code, about 0.48 s per 32 KiB write and 43 ms per directory entry at the conservative 4 MHz that `sd.rs` documents as the rate measured clean on this unit. Also open: the reconnect floor after a session closes, where the socket is provably listening, ping answers and SYNs never reach it; the compiled SSH credential in history at `a5d0161`; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/fs/fat32.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 31 COMMIT Unreleased 2026-12-10T17:52:10-07:00

#### Coming From:

Unreleased f6556d3

#### Purpose:

Remove the per-entry lookup from SFTP directory listings, which was the quadratic that remained above an already-linear directory walk.

#### Outcome:

The READDIR handler called `vfs::stat` for every entry so that sizes were real rather than zero, and each stat resolved the name by scanning the directory from its first entry, so a sixty-entry listing cost sixty scans of sixty entries in the protocol layer even though the walk beneath it had just been made linear. `DirEntry` now carries an optional `StatMeta`, which a filesystem fills in when it already holds those values at the moment it reads the directory; FAT does, since the entry in hand supplies the first cluster, the size field and the attributes. A caller that finds it absent falls back to the lookup it always did, so six filesystems are untouched in behaviour and FAT is exact. The design decision worth naming is that the field is optional rather than defaulted: substituting zero when a filesystem supplied nothing would make a listing report every file as empty, which is plausible, false, and the exact class of output this handler's own comment says the project has already had to remove once. The gain was measured: sixty entries over SFTP took 4.13 s before and 0.37 s after, about eleven times faster, and the sizes were checked to be real rather than zero, with the sixty files created at 100 to 159 bytes all listing at their true sizes. Fidelity of the fallback was verified rather than assumed, because most filesystems still pass nothing and a silent difference there would be invisible to a timing test: every entry of seven directories was compared between the listing and a direct `vfs::stat` of the same path, 323 entries in all, and not one disagreed. Two things went wrong in the mechanics and are worth recording. The first attempt to add the field patched the constructors by finding the next closing brace after each literal, which corrupted the single-line constructors in `procfs.rs`, dropping the closing brace and the separating comma; it was caught at the build, and the fix was to match braces properly and to revert the three files rather than patch the damage. The second was discoverable only by measuring something a test would not: `/proc` and `/` listed every size as zero, which looked like a regression until a direct `stat` of the same paths also returned zero, showing the fallback was exact and the zeros were pre-existing. Build PASS with 333 of 333 host tests, the console soak passed 2 of 2 runs at 200 of 200 sdbench passes, the test directory was removed and the card left at eight entries, and the image is 224 bytes larger than the previous one at 2270624 bytes with sha256 `2cd19aaf744bf52bafcee917dee5b70942d99697f7a136bedf3ff4edc0fb410a`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 30 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty-one entries, and confirmed the reference still holds 47 records with all 47 indexed and none SOURCED.

#### Next Steps:

The algorithmic work on this path is done: the write path, the directory walk and the listing above it are each linear now, and what remains is constant cost that is hardware, not code, at about 0.48 s per 32 KiB write and roughly 43 ms per directory entry at the conservative 4 MHz that `sd.rs` documents as the rate measured clean on this unit. Raising that clock is a characterisation exercise with a corruption risk and should not be done casually. The next behavioural fix is the large delete: it answers the client only after freeing the whole chain, so a 256 MiB removal runs about 64 s inside one request and is lost if the client gives up, even though the unpublish-before-free order already makes answering early safe. After that, the reconnect floor after a session closes remains open and is now well characterised -- the socket is provably listening, ping answers, and SYNs do not reach it -- so the next step there is to look outside it, and a second listener socket on port 22 is the bounded test. Also open: the compiled SSH credential in history at `a5d0161`, to be treated as disclosed until the operator decides on a rewrite; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/espfs/mod.rs
- kernel/src/fs/fat32.rs
- kernel/src/fs/littlefs/mod.rs
- kernel/src/fs/procfs.rs
- kernel/src/fs/ramfs.rs
- kernel/src/fs/sysfs.rs
- kernel/src/vfs/devfs.rs
- kernel/src/vfs/inode.rs
- kernel/src/vfs/mod.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 32 COMMIT Unreleased 2026-12-10T18:31:40-07:00

#### Coming From:

Unreleased 2f1486e

#### Purpose:

Allow re-uploading over an existing name, which every write-open previously refused, and correct the module header that still described the server as read-only.

#### Outcome:

The refusal was one line of policy, not a missing capability: every write-open was forced to `CREATE|EXCL`, so a client that sent `CREAT|TRUNC` was answered with "overwriting an existing file is not supported" and FileZilla's ordinary overwrite gesture failed. The handler now translates the client's own flags, so CREAT creates, TRUNC empties first, and EXCL is passed through for a client that asked to fail on an existing name. What TRUNC needed underneath was `FatInode::truncate`, which did not exist; the trait hook, the default, and the call from `OpenFile::new` all did, so the only work was the filesystem side. That side is the first operation here that destroys data which already exists, and it follows the deletion rule in the direction that costs less: the directory entry is written to zero length and zero first cluster first, which makes the file a complete and valid empty file, and only then is the old chain freed. An interruption between the two leaves an empty file and an unreferenced chain that a checker reclaims, rather than an entry naming clusters the table calls free. One detail is load-bearing rather than tidy: the write-path cache of the chain's tail and length is invalidated in the same step, because a surviving cache would let the next append link into a chain that is by then on the free list, arriving at the cross-link by a different route. Verified in both directions on hardware: a 4000-byte file was overwritten with 200 bytes, then 900000, then back to 4000, with size and full content read back and matching each time. That the old chains were released was checked separately, since a truncate that leaked would look identical in any content test: the volume reported 109 clusters in use, the exact baseline, after all four truncations including the one that freed a 900000-byte chain, and fsck then reported ten files and 109 clusters with no unused clusters, no FAT divergence and no free-cluster-summary error. EXCL was verified with raw SFTP packets because paramiko's `x` mode sets CREATE and EXCL but omits WRITE, so it never reaches this path -- that initially looked like a server bug and is not one: a create without write is a request to open a read-only handle on a file that does not exist, and the server answered it correctly with ENOENT rather than guessing. The header correction was overdue and worth its own line: it still opened with "A read-only SFTP version 3 server" and listed REMOVE, MKDIR, RMDIR and RENAME as unsupported, all four of which have worked for many cycles. A stale comment at the top of a file is not cosmetic when it is the first thing anyone reads; it cost time in this very session. Build PASS with 333 of 333 host tests, the console soak passed 2 of 2 runs at 200 of 200 sdbench passes, the test files were removed and the card left at eight entries. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 31 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty-two entries, and confirmed the reference gained one record, `FS-015`, taking it to 48 with all 48 indexed and none SOURCED. A finalisation check caught a real slip and produced a finding worth keeping. The flash command used after the header edit contained `cargo build` nowhere, so it packaged the artifact left by the previous build and the board was running source that differed from the tree by one doc comment. It was caught by comparing image hashes and then isolating the cause, not by inspection: rebuilding from the tree gave a different hash, rebuilding twice from the same tree gave identical hashes, so the build is deterministic, and reverting only the header reproduced the flashed image byte for byte with zero differing bytes. The finding is that a doc-comment edit does change the binary -- 39 bytes here -- because line numbers travel with the code, which is why the difference was concentrated in one metadata region and why a comment-only change is not byte-neutral. The board was then flashed from the tree build, 2270976 bytes with sha256 `946d98b9c7427c6953f3a7d2934fd1769aa395a3aaeea082e602137a72f74139`, so what runs now is what the tree says. The overwrite suite was then repeated against that exact artifact once the card was returned to the board: 4000 bytes overwritten to 200, then to 900000, then back to 4000, size and full content matching each time, the volume again reporting 109 clusters in use with a clean state, and the console soak passing 2 of 2 runs at 200 of 200 sdbench passes. One operational note that cost two resets and is worth recording: the SD driver initialises only at boot, so a card inserted while the board is running is not detected and `ls /mnt/sd` reports unreadable, and after a card had been removed and reinserted even a chip reset did not restore detection -- `[sd] no card (NotFound)` persisted until the board was power-cycled at the USB, which is the same recovery this bench has needed before.

#### Next Steps:

Two things are now known-safe but unproven by interruption, and both need the same rig: an overwrite of a large file cut partway, which would show whether the entry-then-free order leaves the recoverable state, and the large delete, which answers the client only after freeing the whole chain so a 256 MiB removal runs about 64 s inside one request and is lost if the client gives up. The delete is the better next fix because it is a real defect in use rather than a proof gap: unpublish-before-free already makes answering the client early safe, so the change is about when the status is sent, not the order of the operations. The remaining constant cost on this path is hardware, about 0.48 s per 32 KiB write and 43 ms per directory entry at the conservative 4 MHz that `sd.rs` documents as the rate measured clean on this unit, and raising it is a characterisation exercise with a corruption risk rather than a code change. Also open: APPEND, which needs the current length and a seek the protocol does not express the same way; free-space reporting, where `FsStat` returns `used_bytes: 0` hardcoded and no statvfs is advertised; cross-directory rename; SETSTAT and FSETSTAT, which have no meaning on FAT; the reconnect floor after a session closes, where the socket is provably listening, ping answers and SYNs never reach it; the compiled SSH credential in history at `a5d0161`, to be treated as disclosed until the operator decides on a rewrite; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/fat32.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 33 COMMIT Unreleased 2026-12-10T19:54:05-07:00

#### Coming From:

Unreleased 1839be7

#### Purpose:

Stop a deletion or truncate from making the client wait for the whole chain to be released, which cost about 64 seconds on a 256 MiB file and exceeded any client's patience.

#### Outcome:

A deletion does two things of very different cost: it removes the name, which is one directory write, and it releases the clusters, which is four block operations each. Only the first is what the client asked for, and because unpublishing the name already makes the data unreachable, the release can happen after the answer instead of before it. The filesystem now frees a small inline budget and queues the rest, drained in bounded slices from the net loop and from the heartbeat task. The result is the point of the change: deleting an 8 MiB file, 256 clusters and thirty-two times the inline budget, returned in 0.13 s against roughly two seconds of freeing it used to wait for, and the 256 MiB case that took 63.7 s now answers in about a tenth of a second. Small files are untouched in behaviour, taking the inline path with no queue at all, which a one-cluster delete confirmed at 0.098 s. That the deferred half really completes was checked by the volume's own accounting rather than by the absence of errors: after every test the mount reported 109 clusters in use, the exact baseline, and fsck on the resulting card reported ten files and 109 clusters with no unused clusters. Two design details carry the safety. The inline budget exists so that nothing about a small file changed; the heartbeat drain exists because the net loop only runs once the radio is up, so a `rm` typed at the serial console with no WiFi would otherwise sit in the queue forever. And the volume is left marked dirty while anything is queued, becoming clean only when the queue empties, because clusters that are unreferenced but still marked used are not a tidy volume and claiming otherwise would make a checker's report look wrong. A defect was introduced and caught on hardware rather than by reading the code: the first drain had two early exits that returned before marking clean, so the cluster count was right while the volume still declared itself DIRTY -- exactly the kind of false alarm that teaches a reader to ignore the flag. It now has one exit. The change also removed `free_chain`, which the budgeted version had made redundant: leaving an unbounded duplicate beside a bounded one is the same drift the naming refactor was about, and no explicit step bound is needed because the chain is functional, so any endless walk revisits a zeroed cluster that `next_cluster` reports as corrupt. The stale header on `fat32.rs` was corrected too, having still opened with "a read-only FAT32 filesystem" and "no allocation, deletion or timestamp updates", which had been false for many cycles and listed neither the write path nor any of the five ordering rules now recorded. Build PASS with 333 of 333 host tests, the console soak passed 2 of 2 runs at 200 of 200 sdbench passes, the test files were removed and the card left at eight entries, and the image is 2272432 bytes with sha256 `7c0c92961c4108d2ed74b04fd355cf830c9e5b3d38b086e5e080e08b86c3722a`, re-derived from the tree after the final edit. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 32 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty-three entries, and confirmed the reference gained one record, `FS-016`, taking it to 49 with all 49 indexed and none SOURCED.

#### Next Steps:

Two proofs are outstanding and both need the power-cut rig: the queue lost mid-drain, which is designed to leave orphaned clusters and has never been observed, and the overwrite window recorded as unobserved in `FS-015`. Staging the first is the more valuable because it is the one case where this change deliberately accepts damage. Beyond that the SD path has no known defect left that a user would feel, only refusals that are deliberate: APPEND, which needs the current length and a seek the protocol does not express the same way; cross-directory rename; SETSTAT and FSETSTAT, which have no meaning on FAT. Free-space reporting is a real gap rather than a refusal -- `FsStat` returns `used_bytes: 0` hardcoded and no statvfs is advertised, so a client shows nothing and `/proc` understates nothing but says nothing useful -- and it is a contained piece of work now that the stored free count is read correctly at mount. The remaining constant cost is hardware: about 0.48 s per 32 KiB write and 43 ms per directory entry at the conservative 4 MHz that `sd.rs` documents as the rate measured clean on this unit, and raising it is a characterisation exercise with a corruption risk rather than a code change. Also open: the reconnect floor after a session closes, where the socket is provably listening, ping answers and SYNs never reach it, so the next step is to look outside it and a second listener on port 22 is the bounded test; the compiled SSH credential in history at `a5d0161`, to be treated as disclosed until the operator decides on a rewrite; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/drivers/wifi.rs
- kernel/src/fs/fat32.rs
- kernel/src/main.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 34 COMMIT Unreleased 2026-12-10T20:07:40-07:00

#### Coming From:

Unreleased 63c619b

#### Purpose:

Report free space so a client can show it, which required both a missing protocol request and a filesystem field that was hardcoded to zero.

#### Outcome:

Two separate gaps produced one symptom. The filesystem's `stat` returned `used_bytes: 0` unconditionally, so every consumer reported a volume with nothing on it, and the SFTP handler had no `EXTENDED` arm at all, so the `statvfs@openssh.com` request a client uses to draw free space was answered as unsupported by the catch-all and the client showed a volume of unknown size regardless of what the filesystem could compute. Both are fixed: `Fat32::stat` now reads the FSInfo sector and reports used bytes as total minus free, and the handler answers the extended request with the eleven fields the extension defines. The FSInfo figure is read on each query rather than cached, so the answer reflects what is on the card and cannot drift from the field the write path credits while a peer checker reads that same field. The numbers agree with the checker exactly rather than approximately: the card reported `f_bsize` 32768, `f_blocks` 3905252 and `f_bfree` 3905143, which are the cluster size, total clusters and free clusters that fsck.fat prints for the same volume, and a query on a subdirectory returned the same volume, which shows the longest-prefix resolution picks the filesystem that actually holds the path. That the figure tracks reality rather than repeating a cached value was checked by changing reality: writing 2 MiB moved the free count down by exactly 64 clusters, 2 MiB over the 32 KiB cluster, and deleting the file returned it to its starting value. Three answers are deliberately uninformative rather than invented. The inode counts are zero because FAT has no inode table, and a fabricated number would be the plausible-but-false output this project has had to remove once already. The volume identifier is zero because no stable one is exposed. And an unreadable or unknown summary reports the volume as fully used rather than fully free, because under-reporting makes a client refuse a write it could have completed while over-reporting makes it begin an upload that fails partway and leaves a fragment. The fix reached two consumers without touching either: `df` reads the same `used_bytes` through the mount table, so it now reports the card as 124968064 one-kilobyte blocks with 3488 in use, which against 109 live clusters is the same information in different units. Two mistakes in my own testing are worth recording, both of the kind that would have produced a confident wrong conclusion: the first client script sent the extended request's arguments in the wrong order and reported "unsupported extended request", which looked like a server bug and was the test's; and the second read `f_frsize` where it meant `f_bfree`, so a free count that never moved appeared to show a frozen value, when re-reading the correct field showed it changing by exactly 64. Build PASS with 333 of 333 host tests, the console soak passed 2 of 2 runs at 200 of 200 sdbench passes, the test files were removed and the card left at eight entries, and the image is 2273680 bytes with sha256 `cce69671320e3a50f800a6cd6e5e68396499ef32dcd802cfaf003e8accfe6053`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 33 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty-four entries, and confirmed the reference gained one record, `FS-017`, taking it to 50 with all 50 indexed and none SOURCED.

#### Next Steps:

The SD path has no known defect left that a user would feel. What remains is deliberate refusal rather than breakage: APPEND, which needs the current length and a seek the protocol does not express the same way; cross-directory rename, which would add a second interruption window to an operation that already has one; and SETSTAT and FSETSTAT, which have no meaning on FAT. The constant cost is hardware rather than code, about 0.48 s per 32 KiB write and 43 ms per directory entry at the conservative 4 MHz that `sd.rs` documents as the rate measured clean on this unit, and raising it is a characterisation exercise with a corruption risk that needs a tested backup path first. Two proofs are outstanding and both need the power-cut rig: the deferred free queue lost mid-drain, which is designed to leave orphaned clusters and has never been observed, and the overwrite window recorded as unobserved in `FS-015`. Beyond the card, the reconnect floor after a session closes is the oldest open defect and the best characterised -- the socket is provably listening, ping answers, and SYNs do not reach it -- so the next step is outside it, and a second listener on port 22 is the bounded test. Also open: the compiled SSH credential in history at `a5d0161`, to be treated as disclosed until the operator decides on a rewrite; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md
- kernel/src/drivers/ssh/sftp.rs
- kernel/src/fs/fat32.rs
- kernel/src/vfs/mod.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---
## 35 COMMIT Unreleased 2026-12-10T20:17:03-07:00

#### Coming From:

Unreleased 4337315

#### Purpose:

Take a full 16 MiB flash backup of the board and record that it was taken, without putting the bytes into version control.

#### Outcome:

The dump is complete and verified, and the decision that matters is that it stays local. A full read of 0x0 to 0x1000000 returned 16777216 bytes in 387.5 seconds at 346.4 kbit/s, written to `backups/esp32s3-flash-2026-12-10T2009.bin` with sha256 `7a9a3bbcaaa0eb901fa38f16ec4543abd15a0c8f09ad2892f7aade02c593199c`. It was checked two ways before being kept, because a dump that reads the wrong region is worse than no dump: the app region at 0x20000 compares byte for byte against the image flashed in the previous cycle, sha256 `cce69671320e3a50f800a6cd6e5e68396499ef32dcd802cfaf003e8accfe6053`, so the file contains the firmware that is actually running, and the partition table at 0x8000 parses with the expected `aa50` entry magic into the six partitions this project defines -- nvs 24 KiB, otadata 8 KiB, factory app 4096 KiB, ota_0 at 0x420000, fs 8000 KiB and coredump 64 KiB. The reason the bytes are not committed is the first partition in that list: `backups/` is excluded by .gitignore with a comment saying why, that a full dump carries the NVS partition with the Wi-Fi credentials and the persisted host key seed, which SECURITY.md forbids publishing. So the backup was made, checked and left in place, and what is committed is the record of it rather than the image; `git check-ignore` confirmed the exclusion and `git status` showed no untracked entry for it. An earlier dump from 00:42 the same day, sha256 `69bfd20d371efa53ea272ceb7fbe51955f71c0722af113b21e65a90fe582712c`, was left rather than overwritten, since a date alone does not identify a firmware state on a day with more than one, which is why the new name carries the time. That reasoning, and the two checks, are recorded as `TOL-005` because until now the only statement of the constraint was a code comment in an ignore file, which is a thin place for a security rule to live. No code changed in this cycle, so nothing was built or deployed and the image on the board is unchanged from `cce69671`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 34 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty-five entries, and confirmed the reference gained one record, `TOL-005`, taking it to 51 with all 51 indexed and none SOURCED.

#### Next Steps:

The outstanding work is unchanged and is now only proof and polish rather than defect. Two proofs need the power-cut rig: the deferred free queue lost mid-drain, which is designed to leave orphaned clusters and has never been observed, and the overwrite window recorded as unobserved in `FS-015`. The oldest open behaviour defect outside the card is the reconnect floor after a session closes, which is well characterised -- the socket is provably listening, ping answers and SYNs never reach it -- so the next step is to look outside it, and a second listener on port 22 is the bounded test. Two smaller things a user would feel are the 4 MHz bus rate, which is a hardware characterisation exercise with a corruption risk and now has a backup to fall back on, and the deliberate refusals on the SFTP path: APPEND, cross-directory rename, and SETSTAT or FSETSTAT. Also open: the compiled SSH credential in history at `a5d0161`, to be treated as disclosed until the operator decides on a rewrite; a non-root identity for the privilege paths; the configured SSID missing from scans; the scan count in the userland `wifi` command; the missing exit-status; the cosmetic `rw` in `/proc/mounts`; the panel driver; and the workflow steps in `.ai/core.md` that still name the T Watch Ultra and number two steps 7, which only the operator may change.

#### Files Modified:

- .ai/core-reference.md

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: NOT RUN

---

## 36 COMMIT Unreleased 2026-12-11T00:37:09-07:00

#### Coming From:

Unreleased 5ed14c4

#### Purpose:

Give EspressoOS a driver for the fitted SSD1351 panel so the display lights under this kernel rather than only under TinyDesk.

#### Outcome:

A new driver at `kernel/src/drivers/panel.rs` owns the panel: a reset sequence, the full init register sequence ported byte for byte from TinyNode's `ports/nanoesp32/main/ssd1351.c`, a windowed fill, and an eight-band test pattern, registered in `drivers/mod.rs` and brought up in `main.rs` before the SD card so the shared clock and data lines are clean on first use. The sequence was checked opcode by opcode against the reference that drives this glass, including `SETCOL` 0x15 and `SETROW` 0x75 taking two bytes each, `WRITERAM` 0x5C, `COMMANDLOCK` 0xFD with 0x12 then 0xB1, `REMAP` 0x74, `SETVSL` A0 B5 55, `PRECHARGE2` 0x01, and `DISPLAYON` last after remap and startline. Build PASS, image 2276432 bytes with sha256 `8f417b19aa729eccf20bc379801983a0dee86e2c5e603b1786e0ea6de839f92f`, flashed at 0x20000 onto the running system rather than as a full image. Deployment PASS: the board boots to the shell, the microSD still mounts at 122070 MiB with a clean FAT32 state, and the shared bus is not disturbed. User Test FAIL: the operator reports the glass black. Three measurements now bound the fault, all from the flashed image. First, the three control pads are genuinely driven: the driver's `diag` reads GPIO 18, 17 and 10 back as MCU_SEL=0, OUT_SEL=128, EN=1 with their output latches following the driver, which rules out the entire class of "the write never reached the pad". Second, bytes are really clocked: a full white fill at 8 MHz measured 37690 us against 32768 us of pure wire time for 32768 bytes, and the same fill at 500 kHz measured 532714 us, so the transfer time tracks the byte count and the rate rather than returning early. Third, the SD card shares SCLK GPIO48 and MOSI GPIO38 and still reads after panel traffic, so clock and data reach the panel side of the harness. Two hypotheses were rejected and must not be revived. The first was that IO_MUX MCU_SEL left these pads off the GPIO peripheral, since esp-hal declares `GPIO_FUNCTION = AlternateFunction::_1` for this part; that is false here, because GPIO7 drives the card correctly at MCU_SEL=0, and forcing MCU_SEL=1 changed nothing on the glass, so `gpio::configure` was reverted unchanged and the fact is recorded as `API-011`. The second was the bit-bang transport written to bypass the SPI peripheral: it proved nothing twice, first because `1u32 << 38` wraps on pins at or above 32 so MOSI and SCLK never moved, and then because reading a pad back needs FUN_IE and the first attempt sampled pins that had not been configured at all. Earlier work in this session is also void for the same reason in reverse: the clock-rate sweep, the CS variants and the pixel-snow test were all run while the pad configuration was still being misdiagnosed, so their conclusions are not evidence. What remains unexcluded is the module itself or its power, which software cannot test because the SSD1351 exposes no readable state (`DEV-001`). The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 35 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible paths only and allowed Status values, confirmed the log holds thirty-six entries and is within the one-hundred limit, and confirmed the reference gained one record, `API-011`, taking it to 52 with all 52 indexed and none SOURCED.

#### Next Steps:

The next cycle should settle hardware against software before any more driver work, because the pin, timing and byte-sequence evidence above already excludes the software layer that can be inspected. The bounded test is to flash the verified TinyDesk backup from `/home/vash/tinynode-backups/tinynode-good-20261208-2118.bin` at 0x0, have the operator confirm the glass lights with the harness as it stands, and then restore `backups/esp32s3-flash-2026-12-10T2009.bin` at 0x0, noting that an app image alone will boot-loop because the TinyDesk write replaces the bootloader and partition table. If the glass lights under TinyDesk and not here, the one structural difference left between this driver and the reference is that ESP-IDF lets the SPI peripheral drive CS on GPIO 18 while this driver toggles it as a GPIO, so the next software experiment is esp-hal's `with_cs` on the shared bus, at 8 MHz, with the panel's CS held by the peripheral and the card's select left on GPIO 7. If the glass stays dark under TinyDesk, the fault is the module or its 3V3 and GND path and no kernel change will help. Also worth carrying forward: the driver currently prints three diagnostic lines per boot and holds the panel bring-up ahead of the card, and both should be reduced once the glass is confirmed working.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/main.rs
- kernel/src/drivers/panel.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: FAIL

---

## 37 COMMIT Unreleased 2026-12-11T08:08:11-07:00

#### Coming From:

Unreleased 1022829

#### Purpose:

Bring Reticulum to EspressoNode, relicensing the project to GPL-3.0-or-later to do it, and build the wire-format half of a node that a foreign daemon can recognise.

#### Outcome:

The project is now GPL-3.0-or-later and carries the first half of a Reticulum node, built on `reticulum-rs-core` 0.17.0 after the other Rust implementations were ruled out by building them rather than by reading their descriptions. `LICENSE` was replaced with GPL-3, `THIRD_PARTY.md` preserves the upstream EspressoOS MIT notice verbatim as that licence requires and records the election of the crate's `GPL-2.0-or-later` arm over its EPL-2.0 one, and the `license` field was set in the workspace and every member crate that has one; `reticulum` 0.1.0 and `reticulum-sdk` 2.3.13 were rejected because both are std-only with tokio, tonic or getrandom, and `reticulum-rs-transport`, which holds the transport and link layers, depends on rusqlite and tokio, so the new `kernel/src/drivers/rns/` implements the protocol above the crate rather than importing it. The driver loads or generates a 64-byte identity, keeps it in NVS sector 0xB000 because 0x9000 belongs to `wifi_store` and 0xA000 to `host_key_store`, persists it with a magic and checksum record so a half-written key is discarded rather than used, builds and round-trips an announce, publishes `/proc/net/rns`, and exposes `echo announce > /proc/net/rns`; `ident` and `dest` are separate labelled fields because the T-Watch port printed one as the other and burned a cycle on an announce that had been on the wire all along. The clock is load-bearing: `ratchets::set_time_override` is reinstalled on every announce, and the boot announce is deferred below 2020-01-01 rather than emitting a formally valid packet with a 1970 timestamp, which is reported in `/proc/net/rns` instead of hidden. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 351 of 351 host tests including 18 new ones in `tools/tests/rns_tests.py`, and the image is 2329280 bytes with sha256 `0cea91ae221c9421bd42f234d21aa6a7ab1aeae70e857b3ff87867145f331716`, written at 0x20000 with esptool reporting `Hash of data verified`. On hardware the board generated and saved an identity, reported `dest 9b8c333faf166559285571508c3a1161 ident 08eb8e85dfa718aa5aaaa45d0be6577d`, deferred its announce at 9 s since boot, and after a reboot and a reflash reported the same pair with `persisted: yes`, so the record survives both; after `sntp 216.239.35.0` the `rns announce` command rebuilt a 167-byte packet with `last_announce_secs` matching the time just set. The wire format was not taken on trust: with one fixed key, `reticulum-rs-core` and the Python reference RNS 1.5.7 were compared and agreed on the identity hash, the name hash and the destination hash, the announce came to 167 bytes which is the length the T-Watch log recorded on the wire, and its Ed25519 signature verified over destination, public key, name hash and random blob with a plain implementation and failed when the destination was altered by one bit; the board's own pair was then checked against the same derivation and matched. One defect was introduced and caught by hardware testing rather than by reading: `rns announce` compared the write's return against the literal 5 instead of the length of `announce`, so it reported a refusal for a request that had succeeded, and it was fixed, rebuilt and reflashed. Nothing is transmitted yet by design, so the crate's compatibility claim remains unproven by a foreign daemon; the operator tested the console commands and accepted the cycle. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 36 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds thirty-seven entries against the hundred allowed, and checked the four new reference records, that the index and the record list agree at 56 lines each in the same order with no record id repeated, that section 7 no longer claims FS-009 is unverified when entry 27 had already settled it, and that the index lines for FS-006 and FS-007 were moved to follow FS-017, which is where section 5 places those two records and where the index had not.

#### Next Steps:

Implement the transport half: the announce table for deduplication, the path table mapping a destination hash to an interface, hops and age, path requests for unknown hashes, and a UDP interface on 255.255.255.255:4242, all pumped from the net task loop rather than a new task because only the net task may reach the Wi-Fi blob. The acceptance test is a real `rnsd` on the host listing the board in its path table at one hop, with an explicit `UDPInterface` on 4242 carrying `forward_ip` and `forward_port`, since without those two the daemon raises and silently transmits nothing; the destination hash to look for is reported by `rns` and must not be confused with the identity hash. Two interface questions should be settled before the transport is written rather than after: whether `QueuedDevice` carries a broadcast ethernet frame at all, and whether a smoltcp UDP socket bound to a specific endpoint receives `255.255.255.255` or has to bind 0.0.0.0. Beyond Reticulum, the queue is unchanged: the panel is still dark after entry 36 and its next step is the TinyDesk A/B that distinguishes hardware from software, the SSH reconnect floor after a session closes is still characterised but unexplained, the compiled credential in history at `a5d0161` still awaits the operator's decision, and the workflow text in `.ai/core.md` still names a T Watch Ultra and numbers two steps 7.

#### Files Modified:

- Cargo.lock
- Cargo.toml
- LICENSE
- README.md
- THIRD_PARTY.md
- bootloader/Cargo.toml
- kernel/Cargo.toml
- kernel/build.rs
- kernel/src/drivers/mod.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/ssh/crypto_rng.rs
- kernel/src/fs/procfs.rs
- kernel/src/main.rs
- tools/tests/rns_tests.py
- userland/apps/Cargo.toml
- userland/apps/src/bin/rns.rs
- userland/libc/Cargo.toml

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 38 COMMIT Unreleased 2026-12-11T08:34:22-07:00

#### Coming From:

Unreleased ad1ed92

#### Purpose:

Make the node a participant on a real Reticulum network rather than a builder of packets, so a foreign daemon takes a path to it and it takes paths to others.

#### Outcome:

Cycle 2 of the four toward Sideband is complete and the node exchanges announces with a real Reticulum implementation in both directions. The new `kernel/src/drivers/rns/transport.rs` holds a path table, an announce deduplication table and a path-request responder, and the net task now owns a UDP socket bound to port 4242 with a wildcard address; `QueuedDevice` already carries broadcast frames unchanged, and smoltcp's UDP socket accepts broadcast even when bound to a specific address, so the wildcard bind is a statement rather than a workaround. The work is split for `API-001` reasons that are not theoretical: `service_socket` runs inside the `NET_SOCKETS` guard and does nothing but move bytes between smoltcp and two bounded in-memory queues, while `pump` runs with no lock held and does the parsing, the Ed25519 verification, the path-table updates and the packet construction, because signing an announce under an interrupt-masking guard would stop the world for milliseconds. An announce is accepted only if it parses, if its name hash and public key reproduce the address the packet was sent to, and if its signature verifies over destination, public key, name hash and random blob; `/proc/net/rns` gained the counters and the path table. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 361 of 361 host tests including ten new transport tests, and the image is 2338336 bytes with sha256 `07278b56b8e9dc82b86f09a89889b6e17a09bcf7f8a63ae617dee475e9dfca76`, written at 0x20000 with a verified hash. Deployed and tested on hardware: a standalone RNS 1.5.7 instance on the host took a path to the board's destination `9b8c333faf166559285571508c3a1161` at one hop, and the board learned a path to a host destination at zero hops, with `rx_datagrams` 28 and `announces_rx` 14 showing that the duplicate suppression drops the second copy arriving by subnet broadcast. Three defects were found by running it rather than by reading it, and all three are recorded. The first was in the announce validator: it sliced the signature at offsets 74 to 138 where the field occupies 84 to 148, so every announce from a real peer was rejected; the offsets are now named constants and a host test asserts where each field sits, because the earlier test checked only the name hash and could not see the mistake. The second was that the clock guard lived only in `init`, so the transport's periodic announce bypassed it and shipped a packet with a timestamp of 11 seconds, found on hardware as `last_announce_secs: 11`; the guard now sits in `announce_packet` where every caller is subject to it, and the pre-sync attempt is visible as `announce build: TimeSourceUnavailable`. The third was the most misleading: four statements of the form `STATE.lock().field = STATE.lock().field + 1` double-locked a non-reentrant mutex, and with the watchdog armed the resulting panic rebooted the board on every packet received, which read as a receive path that never received anything because the counters that would have proven arrivals were destroyed by the reboot the arrivals caused; the serial device re-enumerating from `/dev/ttyACM0` to `/dev/ttyACM1` was the clue. The operator has not tested this cycle directly and the acceptance evidence is the foreign-daemon interop above, so User Test is recorded as NOT RUN rather than claimed. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 37 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds thirty-eight entries against the hundred allowed, and checked the two new reference records, that the index and the record list agree at 58 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

Cycle 3 is the Link layer, without which Sideband cannot deliver a message at all: it defaults to DIRECT delivery, which travels over an RNS link, and OPPORTUNISTIC is the fallback for short content rather than the default. The minimum is the X25519 handshake and HKDF key derivation, the LRPROOF response, encrypted packet framing under the link keys, keepalive and teardown; `RNS/Link.py` is 1505 lines and is the reference to read. Two behaviours already established here should shape it: the listener socket must keep the receive path out of any interrupt-masking guard for the same reason the announce path does, and the link table is another place where a doubled lock would present as silence rather than as a crash. The acceptance test is a Python `RNS.Link` establishing against the board, the same standard this cycle met. Two limitations of the transport as it stands are worth carrying forward rather than discovering later: the node only announces after the wall clock is set, so it is silent on a fresh boot until `sntp` runs, and nothing yet forwards announces for third parties, so this is a client rather than a transport node. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, the compiled credential in history at `a5d0161` still awaits the operator's decision, and the workflow text in `.ai/core.md` still names a T Watch Ultra and numbers two steps 7.

#### Files Modified:

- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/transport.rs
- kernel/src/drivers/wifi.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 39 COMMIT Unreleased 2026-12-11T08:44:09-07:00

#### Coming From:

Unreleased 3a1c65e

#### Purpose:

Establish Reticulum links, which is the layer Sideband delivers a message over, since LXMF defaults to DIRECT delivery and DIRECT travels over a link rather than in a single packet.

#### Outcome:

Cycle 3 of the four toward Sideband is complete and a real RNS 1.5.7 initiator establishes a link to the board and holds it. The new `kernel/src/drivers/rns/link.rs` answers a `LINKREQUEST` with a fresh X25519 ephemeral, derives the 64-octet link key with HKDF-SHA256 salted by the link id, and returns a `PROOF`/`LRPROOF` packet addressed to the link id carrying an Ed25519 signature over the link id, its ephemeral public key, the destination identity's signing public key and the signalling octets; after that it decrypts link traffic with Reticulum's Token, which is AES-256-CBC and PKCS7 under an HMAC-SHA256 tag over the IV and ciphertext, a different cipher family from the AEAD ciphers the SSH layer above it negotiates. The transport routes anything addressed to a live link id into the link layer before the packet-type dispatch, because a link carries `DATA` and `PROOF` with the link id where a destination hash would normally be. Links are bounded at four and expire after four keepalive intervals without traffic, and the board sends its own keepalive on the same schedule so a client's inactivity timer stays fed. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 375 of 375 host tests including fourteen new ones covering the signalling encoding, the link-id derivation and the Token construction, and the image is 2353696 bytes with sha256 `7ee570f3e5770b2315fd24f6b0e884ed450d95aab6832de8a84c1dd9b219346f`, written at 0x20000 with a verified hash. On hardware the host's RNS 1.5.7 reported `LINK ESTABLISHED rtt=0.28 mtu=500` and status ACTIVE, held that link for more than forty-five seconds without it dropping, and closed it cleanly with the board's `links_live` returning to 0; the board's own counters are the independent half of the evidence, reading `link_requests_rx: 3`, `link_requests_bad: 0`, `link_proofs_tx: 3`, `link_decrypt_fail: 0`, and a live row of `link b060e98b4afe0a4889016d69a9d53a6d mtu 500 age 12s rx 1 tx 1` sampled while the link was open. The nine-octet inbound payload that the board decrypted on each link is the initiator's msgpack-encoded RTT report, which is why `link_bytes_in` reads 27 across three links, and it is the proof that the HMAC verified and the CBC padding unpadded rather than an assertion that they would. Two things were resolved on the bench rather than in code and are recorded because they cost time: the host has two interfaces on the same /24 and a limited broadcast to 255.255.255.255 leaves by the wired one and never reaches the board, so the link test forwards unicast to the board's address, and ICMP succeeding across that pair is not evidence a broadcast arrived; and the console tool now lowers DTR before reading, because asserting it resets the chip and loses the wall clock that the announce path depends on. What this cycle does not establish is the encrypt direction on hardware: the board has not yet sent an encrypted packet, because its only outbound packets on a link so far are the proof and the keepalive, both of which travel unencrypted; the Token encrypt path is checked against Python's own primitives in the host suite and will be exercised for real when LXMF replies. The operator has not tested this cycle directly and the acceptance evidence is the interop above, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 38 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds thirty-nine entries against the hundred allowed, and checked the two new reference records, that the index and the record list agree at 60 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

Cycle 4 is LXMF itself, which is the last step before a message reaches Sideband from a person: the msgpack codec written by hand because every msgpack crate in the ecosystem either pulls std through `serde_json` and `rmp-serde` or depends on `num-traits` with a default `std` feature that Cargo feature unification will not let a dependent disable, then the message envelope of destination hash, source hash, signature and a packed payload of timestamp, title, content and fields, then an `lxmf.delivery` destination announced after its display name is set, and finally an OPPORTUNISTIC reply, which is the delivery method to prefer for answers because a short reply fits one packet and needs no link back to a client that may have announced once and gone quiet. The acceptance test is Sideband itself showing the node by name and a text message answered. Two behaviours to carry into it: a chat client's text arrives in the content with no command field present, so a node that answers only commands ignores everything typed at it, and a delivery proof must go out when the message is accepted rather than when an application acts on it, or the client shows it as undelivered. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, the compiled credential in history at `a5d0161` still awaits the operator's decision, and the workflow text in `.ai/core.md` still names a T Watch Ultra and numbers two steps 7.

#### Files Modified:

- kernel/Cargo.toml
- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/transport.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 40 COMMIT Unreleased 2026-12-11T09:30:19-07:00

#### Coming From:

Unreleased 411ffb2

#### Purpose:

Speak LXMF, so that a message from a person reaches the node and is answered, which is the last step of the four toward Sideband.

#### Outcome:

Cycle 4 of the four is complete and an LXMF client exchanges a message with the board end to end. `kernel/src/drivers/rns/lxmf.rs` registers an `lxmf.delivery` destination under the node's identity, announces it, parses and verifies inbound messages, and answers the sender with a single opportunistic packet; `kernel/src/drivers/rns/msgpack.rs` is a hand-written MessagePack codec because no crate in the ecosystem links here, `rmp` depending on `num-traits` with a default `std` feature that Cargo feature unification will not let a dependent disable, which fails the target build inside num-traits on a literal `extern crate std`. Inbound messages arrive two ways and both are handled: DIRECT over a link, where the decrypted payload is the whole message because LXMF packs it that way, and OPPORTUNISTIC as one DATA packet to the delivery address whose plaintext starts one field later and needs the destination hash prepended. A delivery proof goes out on the received packet before any application work, since that is what a client shows as Delivered, and replies carry no command field because a chat client's text arrives in the content and a node that answered only commands would ignore everything typed at it. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 390 of 390 host tests including fifteen new ones over the msgpack codec, the LXMF envelope and the announce shapes, and the image is 2377536 bytes with sha256 `d6c0819906201d08a74fea8ac295344f3f5e2308fa655f27c9c0b88f2ab9eadc`, written at 0x20000 with a verified hash. On hardware an LXMF 1.2.1 client over RNS 1.5.7 sent `hello from the bench` DIRECT to the board's delivery destination and received back `espressonode received: hello from the bench (re: test)` in its delivery callback, with the board reporting `lxmf_messages_rx: 1`, `lxmf_duplicates: 3`, `lxmf_replies_tx: 1`, `announces_rx: 9` and `announces_bad: 0`. Four defects were found by running it and all four are recorded. The first was that a link request is addressed to whichever destination a client is talking to, so the node had to answer one addressed to `lxmf.delivery` and not only to its node address; without that the client never established a link at all, which showed as `link_requests_rx: 0` while datagrams were plainly arriving. The second and third were both in announce validation and both presented as `announce signature invalid`: an announce may carry a 32-octet ratchet before the signature, which an LXMF router sends because it enables ratchets by default, and then the application data after the signature is signed too, because an LXMF router puts its display name there; the offsets are now derived from the payload length and both optional parts are included in the signed material, after a captured 208-octet announce established the layout three ways before any code changed. The fourth was duplicate replies: the client retransmits until it sees a delivery proof, so one message produced four identical answers, and messages are now deduplicated on their LXMF message hash with the duplicate count published. Two behaviours are inherent and recorded rather than fixed: a reply needs the sender's public key and an announce is the only place a peer publishes one, so a peer that messages without announcing is readable and unanswerable, and the node answers only the opportunistic form of delivery in its own right, which is also the form it replies with. The operator has not tested this cycle from Sideband itself and the acceptance evidence is the LXMF library exchange, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 39 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty entries against the hundred allowed, and checked the three new reference records, that the index and the record list agree at 63 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

The remaining step toward Sideband is to run it rather than the library: the exchange proven here is LXMF 1.2.1 driven by a script, and Sideband is the same stack under a graphical front end, so the test is to open Sideband, find the node by display name and send a message from the UI. Two things worth doing alongside it. The node announces `lxmf.delivery` only when asked, so it should announce on a timer once the clock is set, the way the node destination already does, or a client that starts later will not see it. And a display name is worth setting, since the announce app data carries it and a client with no name shows only a hex address; the wording should travel in the announce rather than being left out. Beyond that, the LXMF fields registry is where a richer exchange would go: `FIELD_COMMANDS` with Sideband's command ids for ping, echo and telemetry requests, and `FIELD_TELEMETRY` with its sensor ids, both already documented in the TinyNode reference and both needing the same fingerprinting that the announce shapes needed here. What this cycle does not cover and should not be assumed: LXMF RESOURCE transfer for messages above the single-packet limit, stamps, tickets, propagation nodes and ratchets on this side, and the delivery proof has not been confirmed as the thing that stops the client retransmitting, only that duplicates are now suppressed once they arrive. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, the compiled credential in history at `a5d0161` still awaits the operator's decision, and the workflow text in `.ai/core.md` still names a T Watch Ultra and numbers two steps 7.

#### Files Modified:

- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/msgpack.rs
- kernel/src/drivers/rns/transport.rs
- kernel/src/fs/procfs.rs
- tools/tests/rns_tests.py
- userland/apps/src/bin/rns.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 41 COMMIT Unreleased 2026-12-11T09:41:50-07:00

#### Coming From:

Unreleased 1b317af

#### Purpose:

Make the node findable in a graphical LXMF client, which the operator reported it was not, by announcing its delivery destination on a timer with a display name instead of only on request and without one.

#### Outcome:

The node now announces `lxmf.delivery` every ninety seconds once the wall clock is set, carrying the display name `EspressoNode` in the announce app data, and a client sees it without anyone typing a command. The previous behaviour was the whole cause of the operator's report: `rns lxmf-announce` announced once and only when asked, so a client started afterwards heard nothing, and the announce carried no app data at all, so even a client that did hear it had no name to show. The app data is the three-element msgpack array `[display_name, stamp_cost, [supported_functionality]]` that LXMF defines, with the name as a bin, the stamp cost nil because no cost is required and advertising one this node cannot enforce would make peers compute stamps for nothing, and `SF_COMPRESSION` as the only functionality flag; it is inside the signed announce, so the name binds to the identity key. The timer lives in `lxmf::pump`, drained from the transport pump with no kernel lock held, and it is inert until the clock is set because the guard inside `announce()` refuses below 2020. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 396 of 396 host tests including six new ones over the app-data encoding, and the image is 2379520 bytes with sha256 `0ccf14a78e870c9b025362939c73ec0a0621fe75c8c5d5027acacf48b3dea499`, written at 0x20000 with a verified hash. On hardware, with no command typed after boot beyond setting the clock, the periodic announce went out and a test client running LXMF's own `LXMFDeliveryAnnounceHandler` -- the class Sideband registers, filtered on `lxmf.delivery` -- received it and reported app data `93c40c457370726573736f6e6465c09100`, which RNS's umsgpack decodes to `[b'EspressoNode', None, [0]]` and `LXMF.stamp_cost_from_app_data` answers None for. Separately, an RNS instance started against Sideband's own configuration directory took a one-hop path to the board's delivery destination, and that destination is now recalled from Sideband's RNS storage with the expected identity hash, so the record is in the same store the graphical client reads. What this does not establish is the GUI itself: Sideband is a Qt application and this agent cannot click it, so the operator's own test is the only acceptance, and User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 40 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-one entries against the hundred allowed, and checked the new reference record, that the index and the record list agree at 64 lines each in the same order, and that no record is SOURCED.

#### Next Steps:

The operator should restart Sideband so it loads the current RNS configuration and hears the next announce, then look under its announces or network view for `EspressoNode` at `cf9410107ffdb40cfd2531f168025440` and open a conversation with it; the node answers any text with `espressonode received: ...` and answers `ping` with `pong`. If it still does not appear, the two things to measure are whether the host's port 4242 is held by something else, since only one process may bind it, and whether the announce is arriving at all, which a raw UDP listener on 4242 answers in seconds without involving Sideband. Beyond that the queue from entry 40 stands: the fields registry is where a richer exchange goes, `FIELD_COMMANDS` with Sideband's command ids for ping, echo and telemetry and `FIELD_TELEMETRY` with its sensor ids, and neither is implemented here beyond a text reply. Two gaps remain worth naming: the delivery proof has still not been shown to be what stops the client retransmitting, only that duplicates are suppressed when they arrive, and LXMF RESOURCE transfer, stamps, tickets and propagation nodes are all untouched, so a message above the single-packet limit will not be delivered. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, the compiled credential in history at `a5d0161` still awaits the operator's decision, and the workflow text in `.ai/core.md` still names a T Watch Ultra and numbers two steps 7.

#### Files Modified:

- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/transport.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 42 COMMIT Unreleased 2026-12-11T12:21:52-07:00

#### Coming From:

Unreleased 6d19f8b

#### Purpose:

Make the node findable and conversable from Sideband itself, after the operator reported that it did not appear and then that a message stalled at fifty percent.

#### Outcome:

Sideband now finds EspressoNode, sends it a message and the message completes, which the operator confirmed after two faults were fixed that the scripted client could not have surfaced on its own. The first was the clock: the board has no RTC, so after the operator rebooted machine and board together the node's wall clock read 1970 and it refused to announce at all, showing `announces_built: 0` and `last_error: clock unset` while every network layer was healthy. A new `kernel/src/drivers/ntp.rs` sets the clock itself over SNTP on the net task's own UDP socket once DHCP completes, retrying twelve times at ten-second intervals, and reports `clock_sntp`, `clock_sntp_attempts` and `clock_sntp_last` in `/proc/net/rns`; on hardware it applied the first attempt unattended, logging `[ntp] clock set to 1797016130 (unix)` and then announcing. That socket's first version bound to port 0 and transmitted nothing, because smoltcp refuses to send from a zero-port UDP socket, which is `API-009` repeating and which read as eight attempts with `last: none` until the counter existed to show it. The second fault was the fifty percent: a client stuck at that point is sent-but-not-delivered, and the board's counters proved the message arrived and a reply went out, so the delivery proof was the fault. RNS attaches an inbound proof to a link only inside a branch guarded by `if packet.destination_type == RNS.Destination.LINK`, and this node was stamping that field SINGLE; RNS's own `get_packed_flags` writes LINK for every link-addressed packet, so the proof was well formed, correctly signed and discarded on arrival. Link-addressed packets now use the LINK destination type, the proof is queued before the reply rather than behind it, and inbound proofs are no longer fed to the payload decryptor where they counted as decryption failures. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 396 of 396 host tests, and the image is 2381664 bytes with sha256 `75835867435396e6e10e5fa413c709b2b0a20e9f595b5bb29eb0e1fcc10da179`, written at 0x20000 with a verified hash. What this cycle does not establish is the reply: the board received two messages with `lxmf_last_content` reading `test send` and sent none, because `lxmf_replies_tx` stayed at 0 with `lxmf_last_error: no public key for sender; reply skipped`. A peer that opens a link and sends without announcing never publishes the identity key a reply must be encrypted to; the link it opened is the return path that needs no such key, and that is the next change rather than a defect in what is delivered here. One unhandled context also appears honestly in the counters, `0xfb` LINKIDENTIFY at 128 bytes, which is the client naming itself on the link and which is ignored rather than misparsed. The operator reported `pass` against Sideband after the delivery fix. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 41 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-two entries against the hundred allowed, and checked the three new reference records plus the revision to API-009, that the index and the record list agree at 67 lines each in the same order, and that no record is SOURCED.

#### Next Steps:

Answer over the link the peer opened, which is what makes a reply work for a client that connects and sends without announcing: the link already carries a derived key, so a reply can travel back on it with no identity lookup, and that closes the `no public key for sender` gap recorded as `RNS-012`. Sideband's LINKIDENTIFY context `0xfb` is worth handling at the same time, since it names the peer on the link and may carry what the reply needs. Then the richer exchange the operator's own reference already documents: `FIELD_COMMANDS` with Sideband's command ids for ping, echo and telemetry, `FIELD_TELEMETRY` with its sensor ids including the environment trio this board actually has on I2C at 0x47 and 0x1c, and `FIELD_ICON_APPEARANCE` kept off the compact reply because it costs about 26 bytes and is honoured from untrusted peers. Two deployment facts belong with this work rather than being rediscovered: the node's address must stay stable for Sideband's `forward_ip`, so the operator should pin a DHCP reservation, and only one process may bind port 4242, so Sideband and any scripted client cannot run together. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/drivers/ntp.rs
- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/transport.rs
- kernel/src/drivers/wifi.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 43 COMMIT Unreleased 2026-12-11T13:44:33-07:00

#### Coming From:

Unreleased a1774fc

#### Purpose:

Give the node the LXMF behaviour TinyNode has, and repair a boot-looping format path that this cycle's own work exposed.

#### Outcome:

The node now answers commands and reports sensors, and the board recovered from a boot loop that this cycle caused and then diagnosed. `kernel/src/drivers/sensors.rs` is new and drives the two fitted I2C parts: the LIS3MDL at 0x1c, which comes out of reset converting, and the BMP581 at 0x47, which needs a configuration written and verified before it reports anything. `kernel/src/drivers/rns/lxmf.rs` gained the LXMF command surface -- `FIELD_COMMANDS` with Sideband's TELEMETRY_REQUEST, PING and ECHO ids, answered through `FIELD_TELEMETRY` as a bin-wrapped msgpack map of Sideband sensor ids, and free text still answered as before because a chat client sends content with no command field -- and an explicit return path, so a message that arrived over a link is answered on that link rather than needing the sender's announced key, which is what closes `RNS-012`. On the live board the node reports 27.03 degrees, 969.57 hPa and a magnetic field of about 0.52 gauss, announces every ninety seconds as a 185-byte `lxmf.delivery` packet, and keeps its identity `08eb8e85` and Sideband address `cf9410107ffdb40cfd2531f168025440` from before. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 405 of 405 host tests including nine new ones over the telemetry encoding and the BMP581 scaling, and the image is 2401952 bytes with sha256 `126a40bf3953f474bd41de80b798264221c44af2f6a57ab07666c527ec5be71b`, written at 0x20000 with a verified hash. The repair is the part worth reading carefully. While testing the console the board stopped responding, and after several wrong turns the cause was found: with the espfs partition blank, `EspFs::mount` calls `format`, which erases about a thousand sectors and runs ahead of the first watchdog feed, so the ten-second RTC watchdog reset the board mid-format and the next boot started again -- a boot loop that printed nothing past the flash-size line. A JTAG halt caught it inside `esp_rom_spiflash_erase_sector` with the same sector number on two samples a minute apart, and `API-013` and its single feed now record both the defect and the rule. Three mistakes in this cycle are recorded rather than tidied away. The espfs partition was erased on a diagnosis that had not been established: the original freeze was the USB-Serial/JTAG endpoint wedging, which one power cycle cleared, and erasing 8 MiB was a destructive answer to an open question; the board did not recover until the operator power-cycled USB, because a reset is not a power cycle and `sudo` is blocked here so the port could not be cycled from software. Every esptool call resets the board, so repeated reflashing restarted the very format that needed time to finish, which delayed the finding. And `pkill -f` was used twice and killed the invoking shell both times, which is the trap `TOL-004` already records and which `pgrep -x` plus `kill` avoids. A fourth error was in this cycle's own test rather than in the code: a pressure assertion expected 971 hPa where the octets decode to 970.25, so the test was corrected to the arithmetic and to a plausibility band rather than to a figure recalled from memory. NVS was never touched, so Wi-Fi credentials, the SSH host key and the Reticulum identity all survived. The operator has not yet tested commands or telemetry from Sideband, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 42 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-three entries against the hundred allowed, and checked the four new reference records, that the index and the record list agree at 71 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

The operator should ask the node for telemetry from Sideband's own panel and send it `ping`, which is the acceptance test this cycle could not run: the wire format matches TinyNode's and the map is built from readings the board verifies, but a graphical client's telemetry panel has not been seen to render it. If the panel stays empty, the first thing to check is `FIELD_TELEMETRY` arriving as a bin rather than a bare map, which is the failure `RNS-014` describes and which a scripted client can show in one message. Two things are deliberately absent and should be named rather than assumed: the compact reply carries TIME, INFORMATION, RAM and whichever sensors answered, which fits one packet, while a larger map would cross the single-packet threshold and need a link-based resource transfer that is not implemented here, and `FIELD_ICON_APPEARANCE` is left off for the same reason TinyNode leaves it off, since it costs about 26 bytes and is honoured from untrusted peers. Beyond that the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision. One operational note belongs with the node now that it announces on a timer: keep the DHCP reservation on 10.10.0.37, because Sideband's `forward_ip` is a fixed address and discovery fails silently if the lease moves.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/msgpack.rs
- kernel/src/drivers/sensors.rs
- kernel/src/fs/espfs/mod.rs
- kernel/src/main.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 44 COMMIT Unreleased 2026-12-11T14:55:24-07:00

#### Coming From:

Unreleased 0eb98e7

#### Purpose:

Make the node's answers actually reach a client, after the operator reported that a message was delivered while `ping` and telemetry both produced no reply.

#### Outcome:

Replies now arrive, and the cause was a race that no amount of reading the sender could have found. A client that sends a DIRECT message does not wire its reply callback when it opens the link: it does so in a backchannel step that runs only after the delivery proof has been accepted, and the first thing that step does is `identify()` on the link, which travels as a LINKIDENTIFY packet with context `0xFB`. This node was answering the instant the message arrived, so the reply overtook that setup. Instrumenting the client showed the reply arriving and decrypting correctly -- `decrypt ok=True`, plaintext beginning `30 46 20 c9`, a four-element array header and a float64 timestamp -- with `has_cb=False`, and the callback being registered a moment later. The reply was therefore built, encrypted, transmitted, decrypted and dropped, with `lxmf_replies_tx` counting it and nothing logged anywhere. Held replies now wait for the link to see an incoming `0xFB` and fall back to a timer so a peer that answers a proof without identifying is still served. Confirmed with the probe: a DIRECT `ping` returns `pong (re: probe)`, and a telemetry request returns a map carrying TIME, INFORMATION `EspressoNode, ESP32-S3, up 0h04m33s, lxmf cf9410107ffdb40cfd2531f168025440`, RAM `[271052, 6151476]`, PRESSURE 968.64, TEMPERATURE 24.58 and MAGNETIC_FIELD `[0.025, -0.320, -0.283]`. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 409 of 409 host tests, and the image is 2404096 bytes with sha256 `9fd53a9cbf491befb66344be8f21401251e3bf9d886ba391f49cb6e7c2ad0f72`. Two corrections belong with this cycle rather than after it. The previous entry's reply-layout fix, adding the destination hash to a link-carried message, was necessary but not sufficient, and the earlier record that the link path carried replies only at the transport level has been revised to what is now observed. And three things this cycle got wrong before the measurement: a delay of six hundred milliseconds was tried first on the theory that the client simply needed time, which moved the reply later without helping because the gate is a specific packet rather than an interval; a probe that bound port 4242 alongside RNS failed twice on that collision before the client's own interface was instrumented instead; and a slice edit duplicated seventy-five lines of the LXMF module, which the build caught immediately. What this does not establish is Sideband itself, which the operator has not retested since this fix. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 43 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-four entries against the hundred allowed, and checked the new reference record and the revision to `RNS-015`, that the index and the record list agree at 72 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

The operator should retry `ping` and the telemetry panel in Sideband, which is the acceptance test this cycle could not run because the probe is not the client. If `ping` answers there, the command path is closed; if telemetry renders, the last open question from entry 43 is closed with it. Two things are worth doing next rather than leaving implicit. The reply gate depends on a peer sending `0xFB`, and the fallback timer covers a peer that does not, so the observable to watch is whether a reply ever takes the fallback path after eight seconds -- if it does, the peer's setup differs from the reference and the record needs revising. And the fields registry is now the natural place to grow: `FIELD_RESULTS` for the remaining command ids and `FIELD_TELEMETRY_STREAM` for a series rather than one sample, both already documented in TinyNode's reference and neither implemented here. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/lxmf.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 45 COMMIT Unreleased 2026-12-11T15:14:33-07:00

#### Coming From:

Unreleased b9b3c9d

#### Purpose:

Send replies from the address a client can attribute, after the operator reported that a reply arrived from a different address than the one it was sent to.

#### Outcome:

Replies now come from `cf9410107ffdb40cfd2531f168025440`, the node's `lxmf.delivery` address, and the operator confirmed the exchange in Sideband. The defect was one field: `pack_message` filled the message source with the node's **identity hash** rather than its delivery address. Both are 16 octets, both derive from the same key pair, and they differ in value, so the reply was delivered, decrypted, parsed and signed correctly -- and could not be attributed to a sender the client knew, because nothing had ever announced under that hash. Encryption is still salted with the identity hash, since it targets the identity rather than the address; only the addressing field changed. Confirmed twice rather than once: the operator saw it work in Sideband, and a scripted probe against a closed client reports `content='pong (re: probe)'`, `source_hash=cf9410107ffdb40cfd2531f168025440` against the expected value, and `signature_validated=True`, where before the fix the same probe read `08eb8e85` in that field. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 412 of 412 host tests including three new ones pinning that the delivery address differs from the identity hash and that this board's pair derives one from the other, and the image is 2404016 bytes with sha256 `e97cfafdc468651098e4b23adccaea16ec4151da9cf423e88ad6db17be15a1cc`, written at 0x20000 with a verified hash. Two process notes belong with the cycle. This change was flashed before it could be probed, because Sideband had re-taken port 4242, so its first verification was the operator's and the wire check came after; that ordering is the right way round for a fix the operator is waiting on but worth stating rather than leaving implicit. And the operator's own reading of the client found the fault, which no amount of side inspection had: three earlier cycles fixed real defects in the reply path without noticing that the sender it named was not the sender it was. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 44 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-five entries against the hundred allowed, and checked the new reference record, that the index and the record list agree at 73 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

The node now answers `ping`, `echo` and a telemetry request from a graphical client with the right identity on both ends, which closes the four cycles begun in entry 37 and the three repairs after them. What is worth doing next is breadth rather than repair: `FIELD_RESULTS` for the remaining Sideband command ids, `FIELD_TELEMETRY_STREAM` for a series rather than a single sample, and `FIELD_ICON_APPEARANCE` for the icon, all three documented in TinyNode's reference and none implemented here, with the caveat that the appearance field costs about 26 bytes and should stay off any reply whose purpose is fitting one packet. Two operational facts should be recorded where an operator will find them rather than only in a log: the DHCP reservation on 10.10.0.37, because Sideband's `forward_ip` is fixed and discovery fails silently when the lease moves, and that only one process may bind port 4242, so Sideband and any scripted probe cannot run at once. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/rns/lxmf.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 46 COMMIT Unreleased 2026-12-11T15:22:30-07:00

#### Coming From:

Unreleased 1eb56b0

#### Purpose:

Identify every device on the I2C bus, after a question about what is fitted exposed that four parts answer while only two were named.

#### Outcome:

All four devices on the bus are now identified, and the answer includes the negative that matters: there is no real-time clock. `BRD-005` previously named only the two parts that had drivers, which left 0x10 and 0x44 as bare addresses and made an RTC on this bus plausible enough to be worth checking -- and the whole SNTP clock path in `kernel/src/drivers/ntp.rs` rests on the opposite. The bus carries a BMP581 at 0x47 and an LIS3MDL at 0x1c, both driven by `kernel/src/drivers/sensors.rs`, an SHT4x temperature and humidity sensor at 0x44, and a GNSS receiver at 0x10. The SHT4x was confirmed by its behaviour rather than by an address guess: a bare read is refused with EIO, which is a command-driven part and not a register file, and a soft reset `0x94` followed by a high-precision measurement `0xFD` returned `66 c6 6f 54 77 8a`, whose two CRC-8 checks both verify under the 0x31 polynomial and which decodes to 25.26 degrees C and 35.24 percent relative humidity. That figure sits within half a degree of the BMP581's simultaneous 25.74, which is two independent parts agreeing rather than one agreeing with itself. The receiver at 0x10 streams NMEA, read as `$GLGSA,A,1,,,,,,,,,,,,,*1E` and `$GPGSV,1,1,00*7...`, where a GSA fix type of 1 means no fix and GSV reports zero satellites in view, which is what an antenna indoors should say. Build N/A for the firmware because no kernel code changed, 421 of 421 host tests including nine new ones over the SHT4x CRC and conversions and the two NMEA sentence shapes, and the image on the board is unchanged from entry 45 at sha256 `e97cfafdc468651098e4b23adccaea16ec4151da9cf423e88ad6db17be15a1cc`. Two things belong with this cycle. The test written for the GSV sentence failed on its first run because the capture was a 32-octet read and the checksum runs into the last field, so the assertion was corrected to strip it -- the sentence was right and the test was not. And the `BRD-005` record had been accurate but incomplete since 2026-12-09, claiming as it did that no sensor driver existed; it now states what is driven, what is not, and that the SHT4x would add humidity, which the BMP581 cannot measure and which Sideband has a sensor id for. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 45 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-six entries against the hundred allowed, and checked the revised `BRD-005` record, that the index and the record list agree at 73 lines each in the same order, and that no record is SOURCED.

#### Next Steps:

Adding the SHT4x to telemetry is the smallest useful step this identification unlocks: `SID_HUMIDITY` is 0x08 in Sideband's registry and the BMP581 cannot supply it, so the map currently has a gap that a fitted part could fill, and the driver pattern is already established in `kernel/src/drivers/sensors.rs` down to the CRC verification. After that the GNSS receiver is the larger piece and has two distinct payoffs: position in `FIELD_TELEMETRY` under `SID_LOCATION`, and a hardware time source, though a receiver with no fix tells no time, which is why the SNTP path stays regardless. Neither should be started before checking whether the antenna is connected, since the observed zero satellites in view is consistent with a receiver that is working correctly indoors and says nothing yet about whether it can ever get a fix. Two operational facts from entry 45 stand unchanged and are worth acting on rather than re-reading: a DHCP reservation on 10.10.0.37, because Sideband's `forward_ip` is fixed and discovery fails silently when the lease moves, and that only one process may bind port 4242. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- tools/tests/rns_tests.py

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 47 COMMIT Unreleased 2026-12-11T15:38:03-07:00

#### Coming From:

Unreleased d2bcb22

#### Purpose:

Replace the single-shot SNTP offset with one ranked clock ladder that also takes the receiver's battery-backed clock, after inspecting the bus showed the node had a time source it was not using.

#### Outcome:

Time now enters through one module that ranks its sources and publishes where it came from. `kernel/src/drivers/clock.rs` owns the whole model: wall time is `uptime + anchor + slew(now)`, and sources rank `GpsFix` 3, `Ntp` 2, `GpsRtc` 1, `Unset` 0, with a lower rank refused so an SNTP reply cannot displace a position fix. Corrections never move backwards; anything over five seconds steps forward and anything smaller slews over sixty seconds per second, a rate of 1/60 real time with a compile-time assert that a faster slew could not stall the clock. `kernel/src/drivers/gps.rs` parses NMEA RMC from the receiver at 0x10 and offers its time at the rank its status deserves, and SNTP now submits into the ladder instead of writing the offset directly and resyncs every thirty minutes rather than once ever. The four readers -- `gettimeofday`, `settimeofday`, FAT timestamps and Reticulum announce timestamps -- were recomputing `uptime + offset` separately, which is why a slew term could not have been added without moving them all onto one function. The finding that motivated this is worth stating plainly: the receiver emits `$GNRMC,221802.822,V,,,,,0.00,0.00,111226,,,N*57` with status V and zero satellites in view, so its battery-backed clock holds UTC and the date across power cycles. On hardware the boot log reads `[clock] stepped ... forward from gps_rtc`, so the node had a correct clock with no network at all, and then `clock_source: ntp` once SNTP took ownership at rank 2. Three behaviours were observed rather than assumed: a roughly six-second disagreement from SNTP stepped, a 1.11-second one slewed over sixty seconds as `slewing 1111330 us over 60000 ms from ntp`, and after the resend fix `clock_age` advanced to 45 s with `clock_corrections` steady at 4 where it had been climbing. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 436 of 436 host tests including fifteen new ones over NMEA checksums and conversion, the ranking, the step threshold and the slew rate, and the image is 2410368 bytes with sha256 `b935109696fa601c6fb6149c5a0766bf4f17412833752e88cd047969d44ec145`, written at 0x20000 with a verified hash. Three defects were found by running it, all mine. The resync age was computed by subtracting a timestamp that sat in the future, so the wrapping difference was enormous and a settled clock was declared stale on every pass -- it re-requested every ten seconds, which showed as four corrections in half a minute. Even with that fixed the send gate did not check whether the clock was settled, so it still re-sent on the ten-second attempt schedule forever, because a synced clock never fails and so never exhausts its attempts. And `gps::render` performed I2C reads from the proc handler, which both put bus traffic on a read path and raced the pump, showing `gnss_fix: unknown` while the clock had just been set from it; it reports a cached reading now. One claim is withdrawn rather than left standing: an early sample put the receiver's clock 8m54s behind the host, and I recorded that as drift, but a later sample tracked the synced clock to within two seconds, so the first reading was most likely stale buffered octets from before a power cycle. The record now says that instead of a drift figure it cannot support. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 46 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-seven entries against the hundred allowed, and checked the new `TOL-007` record and the revision to `RNS-013`, that the index and the record list agree at 74 lines each in the same order with no duplicate id, and that no record is SOURCED.

#### Next Steps:

The clock ladder has one unexercised branch and it is the one that matters most: a position fix. Every reading so far has status V, so `GpsFix` has never been offered and its rank-3 precedence over SNTP is reasoned from the code rather than observed. That needs the antenna connected and sky view, and until then the claim stays untested. Two smaller things follow from the same work. The SHT4x at 0x44 is now identified with a verified CRC and would fill the humidity gap in `FIELD_TELEMETRY` under `SID_HUMIDITY`, and the receiver's position is the other half of what a GNSS driver would deliver under `SID_LOCATION`; neither should start before the antenna question is settled, because a receiver that can never fix changes what the driver is for. The clock itself is now good enough to stop worrying about: it survives a power cut, needs no network, and reports which source it trusts and how old that reading is. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/clock.rs
- kernel/src/drivers/gps.rs
- kernel/src/drivers/mod.rs
- kernel/src/drivers/ntp.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/transport.rs
- kernel/src/fs/fat32.rs
- kernel/src/syscall/handler.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 48 COMMIT Unreleased 2026-12-11T15:49:27-07:00

#### Coming From:

Unreleased c4078cb

#### Purpose:

Make the receiver's fix actually drive the clock, after the operator reported the antenna connected and asked whether the node was synced to satellites.

#### Outcome:

The node is now synced to satellites: `/proc/net/rns` reads `clock_source: gps_fix`, `clock_rank: 3`, `gnss_fix: yes`, with `clock_now` equal to `gnss_time` and the board one second from the host clock. Getting there exposed two defects in the GPS poll, both found by measurement rather than reading. The first: `poll_time` read a fixed 128 octets per call, less than the receiver produces in a second, so the output queue grew and every reading was staler than the last -- the measured error oscillated 4.8 s, 1.8 s, 4.8 s, six corrections in six seconds, which is a sawtooth and not a source disagreeing. It now drains until the receiver is empty and keeps the newest sentence rather than the best-ranked one, because an earlier sentence in a batch is older. The second: a reading was offered on every net-loop iteration, so the slew was restarted against a moving target before the previous one was absorbed; a second is now offered once. A per-source deadband was added at the same time, 1.5 s for a GPS reading against 50 ms for SNTP, because a whole-second NMEA timestamp cannot resolve an error smaller than its own granularity and the clock was chasing noise as signal. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 441 of 441 host tests including five new ones over the deadband, and the image is 2410912 bytes with sha256 `b813e09d957f5a84be8df413adc38d4eec2c1a0892496ba77885dcd258414cfc`, written at 0x20000 with a verified hash. Two corrections to the record are part of this cycle rather than left standing. `RNS-013` still asserted in its body that the board carries no battery-backed clock while its index line said otherwise, and its title still read "no RTC"; the record now states that there is no discrete chip but the receiver has one, and records that the fix outranks SNTP. And `API-004` had been VERIFIED since 2026-12-09 with no verification section at all, which is a conformance gap rather than a factual error, so one was written from the evidence that already existed in the watchdog cycle. One process failure is worth recording plainly: rebuilding `RNS-013` by slicing between two record ids deleted the four records that sat between them, `RNS-014` through `RNS-017`, which the structural check caught because the record count fell from 74 to 70; they were restored verbatim from git and the count and order verified afterwards. The operator has confirmed the antenna is connected but has not tested the clock himself, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 47 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-eight entries against the hundred allowed, and checked the revised `RNS-013`, `TOL-007` and `API-004` records, that the index and the record list agree at 74 lines each in the same order with no duplicate id, that every record carries all six required keys, and that no record is SOURCED.

#### Next Steps:

The clock is now settled: it takes the receiver's time at boot with no network, prefers a fix over SNTP, resyncs SNTP every thirty minutes, and reports which source it trusts and how old that reading is. The two deadbands are the parts most likely to need revisiting, since both are tuned to what a source can claim rather than measured against a reference: if the clock visibly lags the host over a long run, 1.5 s for a fix is too wide and should come down toward one second. Position is the other half of what the receiver offers and is untouched: an RMC sentence carries latitude and longitude and `SID_LOCATION` is 0x02 in Sideband's registry, so the parser already in `kernel/src/drivers/gps.rs` needs only the two fields it currently skips. The SHT4x at 0x44 remains identified but undriven and would fill `SID_HUMIDITY` 0x08, which the BMP581 cannot supply. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/clock.rs
- kernel/src/drivers/gps.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 49 COMMIT Unreleased 2026-12-11T16:01:03-07:00

#### Coming From:

Unreleased 2c5b5b6

#### Purpose:

Decide and implement who may talk to this node, after the operator asked whether Reticulum-forwarded commands need the same authorisation TinyNode built, and an audit showed telemetry answering any reachable peer.

#### Outcome:

The node now authorises before it answers, and it fails closed. `kernel/src/drivers/rns/allow.rs` holds one decision in three states -- closed when nothing is stored, open only when an operator asks, and a list of identity hashes each carrying a uid -- and `lxmf::finish_message` consults it before reading anything out of a message, so a refused peer gets no reply, no stored content and no confirmation the node is present. The gap it closes was real rather than theoretical: before this, any peer who could reach the node and encrypt to it received temperature, pressure, magnetic field, RAM and uptime for the asking, and a fix is about to add location to that list. The distinction that makes it necessary is that a Reticulum signature proves an identity and never a permission, since anyone can mint a keypair and announce; that is exactly what the T-Watch's own note says, and its list was read rather than reinvented. Two differences from that precedent are deliberate. It fails closed where the T-Watch fails open, because there the absent list had to mean "everyone" for compatibility with builds that predated it, and this project has no such history, so a fresh flash is quiet and the serial console is the way in. And entries carry a uid, so authorisation reuses the privilege separation the kernel already enforces instead of inventing a second model, though nothing the node answers today is privileged enough for the uid to be load-bearing yet. Control is by `rns allow <hash> [uid]`, `rns disallow <hash>`, `rns allow-open` and `rns allow-clear`, or the same words written to `/proc/net/rns`, persisted in NVS sector 4 at 0xC000 behind a magic, a version and a checksum. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 452 of 452 host tests including eleven new ones over the three states, the fail-closed default, the checksum and the hex parser, and the image is 2417360 bytes with sha256 `d5c8245521ad14c7f106baaae69c719b2710a48a1d5c200d365adf5dc62a3d8e`, written at 0x20000 with a verified hash. On hardware a fresh board read `allow_mode: closed` with no entries, `rns allow` moved it to `allow_mode: list` with the entry and uid 1000 shown, a reset brought it back with the entry intact, and `rns disallow` returned it to closed. The shell itself is deliberately not built: every interface this node has is UDP over the same Wi-Fi that already serves SSH with accounts, PBKDF2 and uid guards, so a second shell over Reticulum would add a weaker door onto the same room and no reachability at all, and the case for one arrives only with a transport that is not IP. The operator has not exercised the gate from Sideband, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 48 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds forty-nine entries against the hundred allowed, and checked the new reference record, that the index and the record list agree at 75 lines each in the same order with no duplicate id, that every record carries all six required keys, and that no record is SOURCED.

#### Next Steps:

The operator should send the node a message from Sideband and expect silence, then read `allow_last_refused` from `/proc/net/rns` -- the refusal records the hash so a locked-out operator can see what to allow rather than being told nothing -- and add it with `rns allow <hash>`, after which replies resume. That round trip is the acceptance test this cycle could not run, because the probe could not bind port 4242 while Sideband held it. Two consequences of failing closed deserve attention. Every peer that worked before this change now needs an entry, so the first flash of it looks like a regression until the list is populated, and that is the honest cost of the default. And the uid in each entry is currently reported but not enforced, so the day a request can do something privileged the enforcement has to be written at that call site rather than assumed from the table. The shell remains a decision rather than a task: if a non-IP transport arrives, rnsh's shape applies -- a second destination under the app name `rnsh`, execution deferred out of the receive callback so the net task never blocks -- and it should reuse this list rather than adding a second one, which is the mistake the T-Watch note explicitly warns against. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/rns/allow.rs
- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/fs/procfs.rs
- tools/tests/rns_tests.py
- userland/apps/src/bin/rns.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 50 COMMIT Unreleased 2026-12-11T16:13:41-07:00

#### Coming From:

Unreleased e7d721e

#### Purpose:

Confirm the authorisation gate end to end now that the client could be closed, and fill the two telemetry fields that the fitted, identified sensors could already supply.

#### Outcome:

The gate is proven in both directions and telemetry now carries humidity and a position. With the allowlist closed, a probe sent a message and got no reply while `/proc/net/rns` recorded `allow_refusals: 1` and `allow_last_refused: aca31af0441d81dbec71e82da0b4b5f5`, so a locked-out operator is told what to allow rather than being left to guess; `rns allow` on that hash moved the mode to `list`, and the same probe then received `pong (re: auth)`. That round trip is what entry 49 could not run, because the client held port 4242. Telemetry gained `SID_HUMIDITY` 0x08 from the SHT4x and `SID_LOCATION` 0x02 from the receiver, and both are real: humidity reads 33.36 percent against 26.25 C from the BMP581, and the position is 33.293780,-111.881018, which is in Arizona and consistent with this project's America/Phoenix timezone, moving slightly between samples as a fix refines. Two defects were found by running it. The SHT4x reported absent at first because the read followed the measure command with no settling time, and the part NACKs a read that arrives before its 8.3 ms conversion finishes -- the command was accepted, the read refused, and the field simply showed `-`, which looks like a missing sensor rather than a timing fault; a 9 ms delay fixed it and both CRC words verify. And the clock's sawtooth returned, which was the receiver-drain budget being too small: at 32 reads of 32 octets the poll could not keep up with what the part produced, so the newest sentence in each window was seconds old and the clock slewed against stale time in a 3-to-5 second oscillation. The budget is now 256 reads, which costs nothing when the queue is already empty because the loop stops on padding, and a reading more than three seconds behind the running clock is discarded as stale with `gnss_stale` counting it. After that the board logged no clock corrections at all over twenty seconds. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 463 of 463 host tests including eleven new ones over the NMEA degrees conversion and the telemetry field rules, and the image is 2437984 bytes with sha256 `c3a5105eb927c8e94956477392f875b77fa16a00dd55ea104c029a0cb932975d`, written at 0x20000 with a verified hash. What this does not establish is Sideband rendering either new field: the probe is not the client, and a graphical panel is the only thing that shows whether a location and a humidity row appear as a person expects. The operator has not tested this cycle, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 49 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds fifty entries against the hundred allowed, and checked the new reference record, that the index and the record list agree at 76 lines each in the same order with no duplicate id, that every record carries all six required keys, and that no record is SOURCED.

#### Next Steps:

Sideband is the acceptance test for both new fields, and the specific thing to look for is whether a location row appears with the coordinates rather than as a blank or an error, since a client validates `SID_LOCATION` as a two-element array and this node writes it only when a fix is valid. The allowlist now needs the operator's own identity added before his client can talk to the node at all, and `allow_last_refused` is what tells him the hash; that is the first thing to do rather than the last. After that the remaining sensor work is small: the receiver's satellite count and fix quality come in the GGA and GSV sentences already arriving, and `SID_SNR` and `SID_PHYSICAL_LINK` would round out what a client can show. The two deadbands and the three-second staleness guard are the parts most likely to need revisiting, since all three are tuned to what a source can claim rather than measured against a reference, and a long run that visibly lags the host would mean the GPS deadband is too wide. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/gps.rs
- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/sensors.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 51 COMMIT Unreleased 2026-12-11T16:20:58-07:00

#### Coming From:

Unreleased e866bfb

#### Purpose:

Find why the operator's message was delivered with no reply, and remove the silence that let three separate faults present identically.

#### Outcome:

The cause was the authorisation gate doing its job, and the fix is that a refusal now says so where a person can see it. `/proc/net/rns` read `allow_refusals: 2` with `allow_last_refused: bf47faf8b2b9421f95781c49eda57600`, which is the operator's Sideband identity: the message arrived, was refused because nothing on the list matched, and was answered with silence exactly as designed. Adding that hash with `rns allow` brought `allow_entries` to 2 and left the client permitted. The deeper problem is that this was the third cycle in which a message vanished for a completely different reason -- an unset clock at entry 42, an unheard announce at entry 46 and now an unlisted identity -- and every one was found only because the operator noticed nothing came back. A refusal is therefore now reported on the local console with the peer hash and the command that fixes it, as `[lxmf] refused <hash> (N total; allow with rns allow <hash>)`, rate limited to the first three and then every twentieth so a peer that keeps trying cannot fill the console and hide everything else. The asymmetry is deliberate and is not an oversight: the peer still receives nothing, because answering an unvetted sender at all confirms the node is present, while the operator gets what they need to act. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, 468 of 468 host tests including five new ones over the rate limit and the message content, and the image is 2438208 bytes with sha256 `01766c738354a5047fac1eb627acc44aa4648070d57e38c82fab7d5e1c73bc8d`, written at 0x20000 with a verified hash. Two things were confirmed about persistence that matter for an operator: the allowlist at NVS 0xC000 is outside the app partition at 0x20000, so an app-only reflash preserves it and both entries survived this cycle's flash, which was verified rather than assumed. The refusal logging was then proven on hardware with a disallowed probe identity, which produced the console line naming `fae321c442e3c9bdcd7a3e79d850e03c` and the command to allow it. The operator has not confirmed the reply since the entry was added, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 50 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, confirmed the log holds fifty-one entries against the hundred allowed, and checked the revision to `RNS-018`, that the index and the record list agree at 76 lines each in the same order with no duplicate id, that every record carries all six required keys, and that no record is SOURCED.

#### Next Steps:

The operator should send `hello` again and expect `espressonode received: hello`, and if it is refused instead the console will now name the hash rather than leaving it to be guessed. The allowlist currently holds one entry, the operator's Sideband identity `bf47faf8b2b9421f95781c49eda57600` at uid 1000, and that is the intended steady state: a node that answers one client and refuses the rest. Worth doing next is closing the same diagnostic gap elsewhere, since the pattern that cost three cycles was not specific to authorisation: a message can also be dropped for an unverified signature, a failed decrypt or a duplicate, and all three increment counters that nobody watches. A single `lxmf_last_error` line already exists and could be printed alongside the refusal so the four causes are distinguishable at a glance rather than by inference from four counters. Beyond that the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/rns/lxmf.rs
- tools/tests/rns_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 52 COMMIT Unreleased 2026-12-11T16:23:59-07:00

#### Coming From:

Unreleased f39aaa1

#### Purpose:

Record the operator's hardware result for the authorisation and telemetry cycle, whose entry could only report the agent-run evidence because the commit was made before the client had been pointed at the board.

#### Outcome:

The operator reported PASS against Sideband for both paths: `hello` is answered with `espressonode received: hello`, and telemetry arrives and renders. The board's own counters agree and are the independent half of it, reading `lxmf_messages_rx: 2`, `lxmf_replies_tx: 2` and `lxmf_telemetry_tx: 2`, with `allow_mode: list` holding one entry, `bf47faf8b2b9421f95781c49eda57600`, which is the client's own identity and nobody else's. That single-entry state is worth recording because it is the intended result of the cycle rather than an incidental one: a node that answers one client and refuses the rest, with the client able to see that everything it asked for came back. Two further readings from the same capture confirm the earlier cycles are still holding under ordinary use: `clock_source: gps_fix` with a position of 33.293848,-111.880940, and `sensors_humidity: 33.36`, so the clock, the fix, the SHT4x and the authorisation gate are all working at once rather than one at a time. No code changed in this cycle, so nothing was built or deployed and the image on the board is unchanged from `01766c738354a5047fac1eb627acc44aa4648070d57e38c82fab7d5e1c73bc8d`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 51 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds fifty-two entries against the hundred allowed, and checked the revision to `RNS-018`, that the index and the record list agree at 76 lines each in the same order with no duplicate id, that every record carries all six required keys, and that no record is SOURCED.

#### Next Steps:

The node now does what the operator asked for at the start of this arc: it is found by Sideband, answers a message, reports the sensors it has, keeps correct time without a network, and refuses strangers. The remaining diagnostic gap is the one named in entry 51 and still open -- a message can also vanish for an unverified signature, a failed decrypt or a duplicate, and those three still increment counters nobody watches while only a refusal is now announced. The two natural extensions are `FIELD_RESULTS` for the remaining Sideband command ids and the GGA and GSV sentences for satellite count and fix quality, neither of which is implemented. Two operational facts should be acted on rather than carried forward again: a DHCP reservation on 10.10.0.37, since Sideband's `forward_ip` is fixed, and that only one process may bind 4242, so a scripted probe and the client cannot run together. Beyond Reticulum the queue is unchanged: the panel is still dark after entry 36, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---

## 53 COMMIT Unreleased 2026-12-11T17:28:37-07:00

#### Coming From:

Unreleased 8acf0eb

#### Purpose:

Take a full flash backup of the board in its verified working state, before an intended hardware change makes the current configuration harder to restore.

#### Outcome:

The dump is complete and verified three ways, and it stays local. A full read of 0x0 to 0x1000000 returned 16777216 bytes in 385.9 seconds at 347.8 kbit/s, written to `backups/esp32s3-flash-2026-12-11T1719.bin`, sha256 `aaa13b4a0e41689dcc4a9f7d5a14340385aa1276b06632930a20ac8c0497ebd6`. First, the partition table at 0x8000 parses with the expected `aa50` entry magic into the six partitions this project defines: nvs 24 KiB at 0x9000, otadata 8 KiB at 0xf000, factory 4096 KiB at 0x20000, ota_0 4096 KiB at 0x420000, fs 8000 KiB at 0x820000 and coredump 64 KiB at 0xff0000. Second, the app region at 0x20000 hashes to `01766c738354a5047fac1eb627acc44aa4648070d57e38c82fab7d5e1c73bc8d`, which is byte-identical to the image entry 52 recorded as running and confirmed working from Sideband, so the file contains the firmware that is actually on the board rather than a neighbouring state. Third, the NVS partition carries all three secrets the kernel stores there, found by their magics: `ESHK` at 0xa000 for the SSH host key seed, `ERNS` at 0xb000 for the Reticulum identity, and `ERAL` at 0xc000 for the authorisation allowlist, so a restore returns a board that is reachable by SSH, recognised by Sideband under `cf9410107ffdb40cfd2531f168025440`, and still answering its one permitted peer. `git check-ignore` confirms `.gitignore` excludes `backups/`, so nothing was committed but this record, which is `TOL-005` applied rather than restated. No code changed, so nothing was built or deployed. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 52 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, confirmed the log holds fifty-three entries against the hundred allowed, and checked that the reference is unchanged with 76 records, all indexed in the same order, every one carrying all six required keys, and none SOURCED.

#### Next Steps:

The operator intends to move EspressoNode from the Arduino Nano ESP32 in its ASX00061 carrier to a Waveshare ESP32-S3-LCD-1.47B, which is the same SoC class -- ESP32-S3R8 with 16 MB flash and 8 MB PSRAM -- so the flash layout and PSRAM reservation should carry over, and this dump is the state to return to if the port does not work out. Three questions have to be settled from hardware rather than from documentation before any code is written, and the Waveshare documentation answers none of them: whether the carrier's nine required Nano header positions physically align with the Waveshare's headers, since the document gives peripheral GPIO assignments but no header pinout and no extractable mechanical drawing; whether the S3R8's PSRAM is octal like the Nano's, because a quad part would not boot a kernel built for octal PSRAM; and what to do about three pins the Waveshare already uses, GPIO 38 for its RGB LED where the carrier needs SPI MOSI, GPIO 18 for TF D1 where the carrier needs panel CS, and GPIO 17 for TF D2 where the carrier needs panel DC. The gain is real if it works: an onboard ST7789 LCD in place of the SSD1351 that has been dark since entry 36, an onboard TF slot, a QMI8658 IMU and battery charging, though the ST7789 is a TFT whose backlight on GPIO 46 must be driven where the SSD1351 was self-illuminating. Beyond that the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 54 COMMIT Unreleased 2026-12-11T18:21:55-07:00

#### Coming From:

Unreleased 03c0ba0

#### Purpose:

Move EspressoNode onto the Waveshare ESP32-S3-LCD-1.47B by repointing the SPI bus and card select at that board's onboard TF slot, and record a verified 16 MiB backup of the result.

#### Outcome:

The card is visible on the new board and the earlier pin analysis is superseded by measurement. SPI2 moved from SCK/MOSI/MISO at GPIO 48/38/47 to GPIO 14/15/16, and the card select from GPIO 7 to GPIO 21, because the Waveshare's header breaks out only GPIO 0 and 2 through 11, so none of the carrier's three SPI pins exist on this board and the driver had been clocking pads with no copper attached. The SSD1351 is also gone: its select and reset were GPIO 18 and 17, which on this board are the TF slot's D1 and D2, so both the panel bring-up call and the earlier block that drove GPIO 18 high were removed rather than left holding a data line at a fixed level, and the boot log now says the driver is skipped for this board instead of claiming the part is up. `sdprobe` was repointed the same way, its three candidate pins collapsing to GPIO 21 repeated, since one internal socket is not a choice between jumpers. The build compiled clean and the image was flashed at 0x20000 with its hash verified, and `sdprobe` then reported CMD8 echo 000001aa for a v2 card, OCR c0ff8000 for SDHC/SDXC with sector addressing, block 0 signature aa55, partition 1 type 0c at LBA 2048, and volume label TINYNODE, ending in PASS; `df` showed the volume mounted at /mnt/sd as fat32 with 124968064 KiB total, and `ls /mnt/sd` listed the card's existing files. A full read of 0x0 to 0x1000000 returned 16777216 bytes in 387.7 seconds to `backups/esp32s3-flash-2026-12-11T1821-waveshare.bin`, sha256 `1dcd6c99a97c880c2e31b93fa2721c6c438e8e5a395cebe39a8c5c70c4b1ace6`, verified by the e9 bootloader magic at 0x0, the aa50 table magic at 0x8000 with all six partitions at their expected offsets, and an app region at 0x20000 hashing to f6ee3ceffa30889a5b7465fe2a23e3d2b72cca1fa8a577f307c36be749c9b97f, byte-identical to the flashed image, so the dump matches the firmware that is actually running; this supersedes the backup taken at 18:04, which was captured before the panel-pin correction and therefore described a build that was never intended to ship. That supersession was avoidable and the cost is recorded rather than hidden: the stale panel block was found while drafting this entry, after the first dump had already completed, so correcting it forced a rebuild, a reflash, a second boot test and a second 16 MiB dump, for a change that did not alter what the probe reported. The NVS in this dump carries `ERNS` at 0xb000 for the Reticulum identity but not `ESHK` or `ERAL`, which is expected on a fresh board whose EspFs was reformatted: no SSH host key has been generated yet and no peer has been authorised, so a restore yields a node that is reachable but refuses every connection until both exist. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 53 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, allowed Status values and `---` closing the entry, and confirmed the log holds fifty-four entries against the hundred allowed.

#### Next Steps:

Three things stand between this board and being the node the Nano was, and none of them is code. The carrier's I2C is still unconnected, so the four sensors and the GNSS are absent, and that absence removes the only offline clock source this project had: the Nano read UTC at boot from the GNSS receiver's battery-backed clock under RNS-013, whereas this board depends on SNTP over Wi-Fi and will read 1970 and refuse to announce until the network sets it. Wi-Fi credentials are the next requirement, since NVS is blank and the compiled default is the placeholder `your-2.4GHz-ssid`, after which the allowlist needs the operator's Sideband identity and an operator SSH key needs generating. Separately the display is dark by design rather than by fault: the Waveshare's panel is an ST7789 on GPIO 45/40/42/41/39 with a backlight on GPIO 46 that must be driven, which is a new driver rather than a port of the SSD1351 one. Two facts about this hardware are worth carrying forward because rediscovering them costs an afternoon: the board will not boot this kernel under its factory IDF 5.5.1 bootloader, whose chip-revision check rejects the image, so the espflash second-stage loader from the Nano backup is now at 0x0 and any future write of a different bootloader reintroduces that failure; and the header exposes only GPIO 0 and 2 through 11, so the carrier harness as a whole will not fit and any future peripheral must be chosen against that constraint. Beyond the hardware move the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/main.rs
- kernel/src/drivers/sd.rs
- userland/apps/src/bin/sdprobe.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: N/A

---

## 55 COMMIT Unreleased 2026-12-11T18:36:13-07:00

#### Coming From:

Unreleased 5be1d5e

#### Purpose:

Bring the carrier's I2C stack back on the Waveshare by moving the bus to two pins that board actually exposes, and confirm every fitted device answers.

#### Outcome:

The bus moved from GPIO 11/12 to GPIO 4/5 and all four devices answer on the new pair. GPIO 12 is not broken out on this board at all, so SCL had to move regardless of anything else, and GPIO 4 and 5 were chosen because they sit on the J2 header beside the 3.3 V and GND pins and are neither strapping pins, JTAG pins, nor claimed by the display, the TF slot, the RGB LED or USB; GPIO 10 and 11 were avoided deliberately because the board carries a QMI8658 IMU on I2C and Waveshare documents no pin for it, so wiring there would have been a guess at its SDA and SCL orientation. Identification is by register rather than by the scanner's acknowledgement: `i2c scan` reported exactly four addresses, 0x10, 0x1c, 0x44 and 0x47, matching the set the Nano carried; writing register 0x01 on 0x47 and reading it back returned 0x50, the BMP581 chip id; writing register 0x0f on 0x1c and reading it back returned 0x3d, the LIS3MDL WHO_AM_I; and a bare read of 0x10 returned MediaTek parser chatter as `$PMTK011,MTKGPS` and `$PMTK010,001`, which no other part on this bus would emit. A register read of 0x1D through 0x22 on the BMP581, XLSB first, decoded to 26.64 C and 968.84 hPa, and the boot log then reported `[sensors] BMP581 configured for continuous conversion`, confirming the driver's own configuration path ran rather than only a probe. The GNSS proved better than expected: `$GNRMC,013155.000,A,3317.6339,N,11152.857,W` carries status A for a valid fix, decoding to 33.2939 N and 111.8810 W, the same position this project recorded on the Nano, with a UTC time of 01:31:55 against the host's 01:35 UTC, so the receiver has both fix and correct time. That last fact produced the cycle's one defect, which is recorded here because it is the next thing to fix rather than something this change caused: `date` still reported 1970 with the clock unsynchronised, and the cause was traced to coupling rather than to the GNSS, since `gps::submit_time()` has exactly one caller, `transport::pump()`, and that pump is called only from wifi.rs behind `if associated && have_ip`. So the receiver's clock is consumed only while Wi-Fi is associated with an address, and on a board with no credentials it is never read at all, which defeats RNS-013's premise that time is available at boot with no network. The coupling was invisible on the Nano because Wi-Fi there was always configured. The practical effect is that the node announces only after a network sets its clock, and stays silent when there is none. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 54 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, allowed Status values and `---` closing the entry, and confirmed the log holds fifty-five entries against the hundred allowed.

#### Next Steps:

The clock coupling is the next cycle and should not be bundled with this one, because it touches the source ladder in kernel/src/drivers/clock.rs where a GNSS fix and SNTP compete, and it needs its own evidence that a GPS-derived time set at boot offline does not fight SNTP when a network does appear; the shape of the fix is to call `gps::submit_time()` from somewhere that runs regardless of association, either the idle or console path or a scheduler tick, rather than only from the Reticulum pump. The rest of the queue is unchanged and none of it is blocked on this: Wi-Fi credentials, since NVS is blank and the compiled default is the placeholder `your-2.4GHz-ssid`, after which the allowlist needs the operator's Sideband identity and an operator SSH key needs generating, neither of which exists in the current backup, whose NVS carries `ERNS` alone. The display stays dark until an ST7789 driver exists for GPIO 45/40/42/41/39 with its backlight on GPIO 46, which is a new driver rather than a port. Beyond the hardware move the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/main.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: N/A

---

## 56 COMMIT Unreleased 2026-12-11T18:44:45-07:00

#### Coming From:

Unreleased 4c7ef41

#### Purpose:

Make the GNSS receiver set the kernel clock whether or not the radio is associated, so RNS-013 holds on a board with no network credentials.

#### Outcome:

The clock now sets from the receiver with no network at all, and the first attempt at this change was in the wrong place. `gps::submit_time()` had exactly one caller, `transport::pump()`, reached only from the net task behind `if associated && have_ip`. Reading that path was not enough to place the fix, because the net task does not merely guard the call: it spins in a loop that breaks only on successful association, so on a board with no credentials it never reaches its main loop and no code inside that loop can run at all. A first attempt put the offer inside the main loop anyway, was built and flashed, and measurement showed `clock_source: unset`, `gnss_fix: unknown`, `clock_corrections: 0` at 105 seconds of uptime, which is what exposed the mistake. The offer was then moved to `heartbeat_task`, which already exists for this exact reason and already carries the comment that it always runs, being where deferred FAT chain freeing goes for the same argument; it runs every 500 ms regardless of radio state. Verified on hardware with NVS still blank and the compiled placeholder SSID failing: `date` reported `Sat Dec 12 01:42:41 UTC 2026` against a host at 01:42:54 UTC, and `/proc/net/rns` reported `clock_source: gps_fix`, `gnss_fix: yes`, `clock_steps: 1`, `clock_corrections: 1`, `clock_slew: none`. Accuracy was then measured properly rather than by comparing timestamps taken at different moments: reading `clock_now` and bracketing it with the host clock either side of the read put the board's epoch inside the host's window on three consecutive samples, agreeing to under a second. An earlier reading of "5 seconds behind" was an artefact of sampling the host clock after the console read window had completed, not a clock error, and is recorded here so the number is not carried forward as a defect. Step count stayed at one across roughly ninety seconds of observation, so the correction is not re-stepping and the same-second guard in `submit_time` holds. Because the offer is now unconditional, the call was removed from `transport::pump` rather than left in both places: two callers would have restored per-iteration I2C reads on the associated path, undoing the pacing. The clock ladder needed no change and was not touched, since `Source::GpsFix` already outranks `Source::Ntp` and a lower rank never overwrites a higher one. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 55 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, allowed Status values and `---` closing the entry, and confirmed the log holds fifty-six entries against the hundred allowed.

#### Next Steps:

The board now keeps correct time with no network, which is the last of the three facts this hardware move needed. What it does not do is announce, because an announce is a UDP packet and the radio must be up regardless of the clock, so the credential gap is the next requirement rather than a clock problem: NVS is blank, the compiled default is the placeholder `your-2.4GHz-ssid`, and after Wi-Fi comes the allowlist, which needs the operator's Sideband identity, plus an operator SSH key, neither of which exists in the current backup whose NVS carries `ERNS` alone. Two verified behaviours are worth exercising once a network is present: that an SNTP reply does not displace `gps_fix` in `/proc/net/rns`, which the rank rule predicts but nothing has observed on this board, and that the node then announces, which it has never done since the move because it could not get past the clock. The display stays dark until an ST7789 driver exists for GPIO 45/40/42/41/39 with its backlight on GPIO 46. Beyond the hardware move the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/main.rs
- kernel/src/drivers/rns/transport.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: N/A

---

## 57 COMMIT Unreleased 2026-12-11T19:01:04-07:00

#### Coming From:

Unreleased 958a828

#### Purpose:

Put the Waveshare on the network and authorise the operator's client, which is what every earlier hardware cycle was a prerequisite for.

#### Outcome:

The board is on Wi-Fi, authorised, announcing and keeping correct time from the GNSS, so the three gaps left by the port are now closed together. Credentials went in over the serial console with `wifi connect`, never into the tree: the operator supplied the SSID and the password from a local file, the console command wrote them to NVS, and the git-ignored `kernel/src/wifi_credentials.rs` remains the untouched template, so no secret entered the repository or the image. `ifconfig` then reported `wlan0` up with `inet 10.10.0.32` on SSID `yogurt`, and the MAC is `7c:0c:5f:4a:2b:94`, which is the address recorded when the board was identified. The SSH host key generated itself on that first association, logged as `[ssh] generating persistent Ed25519 host key via TRNG` and `persisted to NVS (0x0000_A000)` with fingerprint `SHA256:xrBljhGRSvfEvVHraSHYfIzTyhnmhI1xZ++mIuYnpl0`, so the `ESHK` block that was absent from the 18:21 backup now exists; a host-side connection returned the banner `SSH-2.0-EspressoOS_0.1`, which proves the TCP path and the server are both live. `rns allow bf47faf8b2b9421f95781c49eda57600 1000` was accepted, moving `allow_mode` to `list` with one entry, and the node then reported `announced: true` with `announces_tx: 1` and `last_announce_size: 167` against destination `4f21e878c4528c17430c6d113e6fe78a` and LXMF delivery `dbc7b28a041f47e76c182d8c0b451cee`, which is the announce that was deferred in every log since the port because the clock read 1970. That the clock is what unblocked it is confirmed in the same capture, which reads `clock_source: gps_fix` while `clock_sntp: retrying` and `clock_sntp_last: refused by clock (better source)` across four attempts: SNTP reached a server and was turned away because `Source::GpsFix` outranks `Source::Ntp`, which is the rank rule in `kernel/src/drivers/clock.rs` observed on hardware for the first time rather than only predicted. One host-side consequence was acted on: Sideband's UDP interface had `forward_ip = 10.10.0.37`, the address the Nano held, and the board's MAC changed with the hardware, so it came up at `10.10.0.32` instead. That line was changed to the new address in `~/.reticulum/config` after backing the file up, with `diff` confirming the edit is exactly one line and nothing else, and the stale-address failure mode is recorded because it is silent: a forward to an address nothing answers reads as an absent node rather than a misconfiguration. ICMP does not answer from the host while TCP does, so `ping` reports 100 percent loss against a board whose port 22 is open, which is `smoltcp` not replying to echo rather than a connectivity fault and should not be read as one. No code changed and nothing was built or deployed, so the image on the board is unchanged from sha256 `f65102b0491f382047f104dc5823719f8ca8c2b59d261a3adfb0f3d7c848f741`. The operator has not yet confirmed a round trip from Sideband, which could not be attempted because no Reticulum daemon was running when the network came up, so User Test is recorded as NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 56 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, and confirmed the log holds fifty-seven entries against the hundred allowed.

#### Next Steps:

The operator should start Sideband, which will now forward to 10.10.0.32, and confirm the node appears and answers; entering the SSID and password at the serial console rather than in the image means a reflash from this point does not carry them, and re-flashing the app partition alone does not disturb NVS, so the proof that survives is that the board rejoins `yogurt` unaided after a reset. A fresh backup should be taken once that is confirmed, because the 18:21 dump predates all three NVS writes this cycle made -- the Wi-Fi record, `ESHK` and `ERAL` -- and a restore from it would return a node that is on no network, holds no host key and authorises nobody. Credentials and state having arrived, the Reticulum shell deferred at entry 49 is now the next real decision rather than blocked work, and the shape settled in conversation before this cycle is the one to build: per-message execution with output returned as reply, no session state, prefixed content rather than `FIELD_COMMANDS` so it works from the client's ordinary message box, gated by this same allowlist and therefore by the single identity just added. Two facts are worth settling before that code is written: whether Sideband offers arbitrary command ids to an ordinary peer, which decides whether the protocol-native field is usable at all, and that `parse_commands` matches keys with `as_u64` so a plugin-style string command name is currently skipped. Beyond that the queue is unchanged: the display stays dark until an ST7789 driver exists for GPIO 45/40/42/41/39 with its backlight on GPIO 46, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 58 COMMIT Unreleased 2026-12-11T19:09:46-07:00

#### Coming From:

Unreleased 7a5b7b9

#### Purpose:

Record the operator's confirmation that the node works from Sideband, and the client-side fault that made it look broken first.

#### Outcome:

The operator reported the node working perfectly from Sideband, which closes the user test entry 57 could not run and supersedes that entry's `User Test: N/A`. The board's own counters agree and are the independent half: `lxmf_messages_rx: 3` with `lxmf_replies_tx: 3` and `lxmf_messages_rx_bad: 0`, so three messages arrived, verified and were answered with nothing rejected; `announces_tx: 7`, `link_proofs_tx: 3` and `rx_datagrams: 40` show the link layer doing real work rather than sitting idle; and `clock_source: gps_fix` held throughout, with `allow_mode: list` and one entry, so the gate is open for exactly one peer. Before that confirmation there was a fault, and it was not the node. Sideband stalled at "establishing link", which was diagnosed by opening links from the host with RNS 1.5.7: the new node's delivery destination `dbc7b28a041f47e76c182d8c0b451cee` went ACTIVE in 0.4 seconds, its own destination `4f21e878c4528c17430c6d113e6fe78a` went ACTIVE in 0.3 seconds, and the retired Nano destination `cf9410107ffdb40cfd2531f168025440` reached status 4, CLOSED, and never went active at all. So the failure was a stored path to a board that no longer exists, not a defect in this kernel, and it is recorded because a dead destination that still resolves looks exactly like a live node that will not answer. Two cleanups followed on the operator's instruction. Sideband's `announce` table held forty-nine rows and was emptied, taking `sideband.db` from 315392 to 65536 bytes, with a backup taken first and `conv`, `lxm` and `telemetry` verified unchanged at zero rows, so no message history was touched because none existed. Reticulum's own storage still carries a path to `cf9410107ffdb40cfd2531f168025440` in `destination_table` and `known_destinations`, and that was deliberately not pruned: it is global state shared with the Escapement watch rather than project state, and deleting the wrong entry would cost that node's path too, so it is named here as a known residue instead. No code changed and nothing was built or deployed, so the image on the board remains sha256 `f65102b0491f382047f104dc5823719f8ca8c2b59d261a3adfb0f3d7c848f741`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 57 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, `None.` for Files Modified and allowed Status values, and confirmed the log holds fifty-eight entries against the hundred allowed.

#### Next Steps:

A fresh 16 MiB backup should be taken before any further work, because the dump at 18:21 predates every NVS write this arc made -- the Wi-Fi record, `ESHK` for the SSH host key and `ERAL` for the allowlist -- and a restore from it would return a node on no network holding no host key and authorising nobody, which is the opposite of the state now proven working. With credentials, authorisation and a confirmed round trip in place, the Reticulum shell is unblocked and is the next real work rather than a hypothesis; the shape settled in conversation is per-message execution with output returned as reply content, no session state so `cd` and persistent programs do not work, and a prefix on message content rather than `FIELD_COMMANDS` because the client's ordinary message box can send that today. Two facts should be established before that code is written: whether Sideband will send an arbitrary command id to an ordinary peer, which decides whether the protocol-native field is usable at all, and that `parse_commands` matches keys with `as_u64`, so a plugin-style string command name is currently skipped and would need the parser widened. Beyond that the queue is unchanged: the display stays dark until an ST7789 driver exists for GPIO 45/40/42/41/39 with its backlight on GPIO 46, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---

## 59 COMMIT Unreleased 2026-12-11T19:41:17-07:00

#### Coming From:

Unreleased c4d6121

#### Purpose:

Expose the Waveshare's onboard BOOT button as an input device through the project's existing devfs and ioctl convention, and prove it counts presses.

#### Outcome:

`/dev/btn0` exists and counts presses, and the operator confirmed three presses were counted as three. The button is GPIO 0, the ESP32-S3 boot-mode strapping pin: the ROM samples it at reset and nothing reads it again, so after reset it is an ordinary input held high by its pull-up and pulled to ground when pressed, which is what makes it usable at all. Measured before writing any driver: it idles high, and a 60-second capture polling through the shell at 22.3 Hz recorded six presses with six raw edges, so no debounce was needed to separate them and the shortest press was 90 ms. That 90 ms figure is why the driver does not rely on the heartbeat's own 500 ms period: `poll` is called from the yield loop inside `sleep_ms`, which runs whenever the heartbeat is idle, and it is one register read plus arithmetic, so effective sampling is whatever the scheduler yields at rather than the sleep interval. Edges are counted rather than a level reported, because a caller that reads only when it feels like it cannot be relied on to have observed a level that has already passed, and the debounce is 20 ms against a level that must hold, which rejects contact bounce while sitting far below the shortest real press measured. The interface follows the convention the other device nodes already use rather than inventing one: ioctl codes keyed to the module initial, `BTN_IOC_READ` 0x4201, `BTN_IOC_PRESSES` 0x4202, `BTN_IOC_STATUS` 0x4203 and `BTN_IOC_CLEAR` 0x4204, taking 0x42 as the one free slot between ADC at 0x41 and GPIO at 0x47, with `status` packing the debounced level in bit 0 and the count above bit 8 so a level and a count cannot be read from two different instants; a `Device` implementation with a text read for a human summary and a `clear` verb; registration as `btn0` in `vfs::devfs::init`; and a `button` userland tool with `status`, `read`, `count` and `clear`. The risk that cannot be engineered away is recorded where the pin is named: holding this button while power is applied or the chip is reset keeps it in ROM download mode and the system does not start, so nothing destructive should be bound to it. Two failures of my own belong in this entry because both cost time and both were mine. First, the board entered a watchdog reset loop immediately after the first flash of this build, and diagnosing it took several wrong turns: I suspected the watchdog firing during userland deployment, then measured `/proc/bootstat` at `userland_deploy_ms 368` against a 10-second timeout, which disproved that. The board had in fact reached the scheduler in 1985 ms and the hang was later; the captured boot showed it stopping after `flash: 16 MB usable` with no progress, so the kernel was hanging in the espfs mount and the watchdog was resetting it every cycle. The recovery was to erase only the fs partition, `0x820000` for `0x7D0000`, leaving NVS intact so Wi-Fi credentials, the SSH host key and the allowlist all survived, after which two firmwares booted cleanly. What corrupted espfs is not established and is recorded as unconfirmed rather than given a mechanism, though the partition had been rewritten many times during this session. Second, the first button flash silently did not take: my flash command reported nothing, the board booted the previous image, and reading `0x20000` back and comparing proved the flashed app was still `ws-gpio.bin`. Separately, the `button` binary was never built at all, because `kernel/build.rs` compiles userland from an explicit `APPS` list and adding a source file alone does nothing, which surfaced only when the shell answered `Error executing: /bin/button`; adding it to the list brought the embedded app count to 214. The `gpio` tool also gained a `read` verb, since `read` appeared in its usage text but no arm implemented it, which is what allowed the pin to be measured at all. A 16 MiB backup was taken from the recovered state before this cycle's flashing, `backups/esp32s3-flash-2026-12-11T1934-waveshare-net.bin`, sha256 `ad102899fcb213c02be8bfcb1e179cb9a2de631de93aec2d5f8016180f4e07f3`, which is the first dump to include the Wi-Fi record, `ESHK` and `ERAL` and therefore the first that restores a reachable, authorised node. Build PASS, image 2452 KB with sha256 `31cd42fb2e921dd8fc549f8326076614489ec122744bd75bb28b6c7a1a1636bf`, written at 0x20000 with a verified hash. The operator's three presses were counted as three with three releases and a last-press timestamp, which is the acceptance test for this cycle. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 58 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds fifty-nine entries against the hundred allowed.

#### Next Steps:

The button is a device, not yet a policy: nothing consumes `/dev/btn0` on its own, so the first use is a decision rather than a task. What the device already provides is enough to build on without new kernel work, since a task can read the packed status from one ioctl and act on a count it did not have to be watching for. The Reticulum shell remains the larger open item and is unblocked rather than blocked, with the shape agreed in conversation: per-message execution with output returned as reply content, no session state so `cd` and persistent programs do not work, prefixed content rather than `FIELD_COMMANDS` so it works from the client's ordinary message box, gated by the existing allowlist. Two facts should be settled before that code is written: whether Sideband offers arbitrary command ids to an ordinary peer, and that `parse_commands` matches keys with `as_u64` so a plugin-style string command name is currently skipped. Beyond Reticulum the queue is unchanged: the display stays dark until an ST7789 driver exists for GPIO 45/40/42/41/39 with its backlight on GPIO 46, the SSH reconnect floor after a session closes is still characterised but unexplained, and the compiled credential in history at `a5d0161` still awaits the operator's decision. The espfs corruption is worth watching for recurrence, since the same symptom would present again as a boot loop that a reflash of the app partition does not fix.

#### Files Modified:

- kernel/src/drivers/button.rs
- kernel/src/drivers/mod.rs
- kernel/src/main.rs
- kernel/src/vfs/devfs.rs
- kernel/build.rs
- userland/apps/src/bin/button.rs
- userland/apps/src/bin/gpio.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 60 COMMIT Unreleased 2026-12-11T20:40:53-07:00

#### Coming From:

Unreleased 528a1a8

#### Purpose:

Bring up the Waveshare's onboard ST7789 panel, which in the process exposed a defect in the kernel's own GPIO output path.

#### Outcome:

The panel displays, and the operator confirmed both tests by eye: five colour bands drawn, then a solid red fill. The driver is new rather than a port of `panel.rs`, because the SSD1351 that file served lived on the carrier and is gone, while this glass is a different controller on different pins whose backlight must be driven; `kernel/src/drivers/st7789.rs` owns SPI3 on SCLK 40 and MOSI 45 with CS 42, DC 41, RST 39 and backlight 46, and is registered as `/dev/lcd0` with `LCD_IOC_*` at 0x4C01 to 0x4C04 beside the other modules' initials, plus a `lcd` userland tool. A separate bus was chosen deliberately over widening `spi.rs`: SPI2 now carries the TF slot and that path is proven, so a display transfer must not be able to interleave a card write. The init sequence ends with the backlight, so that a black screen after `bring_up` means the sequence failed rather than that the glass is merely unlit. Two defects in this cycle were mine, and the second is the one worth recording because it masked the first. The first attempt drove the panel entirely through the kernel's `gpio` driver and produced a black screen with the backlight off; `gpio::write(46, true)` returned success while the pad did nothing. The reason the write could not be diagnosed from inside that driver is that `read()` was blind: the pad's input enable, `FUN_IE` in IO_MUX, was never set for an output pin, so a read returned 0 regardless of what the pad was driving. Adding `FUN_IE` made the read meaningful and showed the write was not landing. The GPIO function select was then set, and getting that value right took two build cycles because it was inferred rather than looked up: MCU_SEL 1 was tried first and rejected, and the authoritative figure is `PIN_FUNC_GPIO = 2` from esp-hal's own `soc/esp32s3/psram.rs`, which writes it through `mcu_sel().bits()`. After that change RST read back 1 where it had read 0, which is the first clean evidence in this cycle that the pad followed the write. Even then the display stayed black, and rather than continue inferring from pad read-back -- which reflects external circuitry and cannot distinguish "the pad is driven" from "a pull-up holds it" -- every panel pin including CS, DC and RST was moved onto esp-hal's `Output`, the one output path already proven on this board by the backlight. The display then worked. That is a workaround and is recorded as one: it isolates the display from an unresolved defect rather than fixing the defect, and it was reached by a diagnostic rather than by design, since driving the same pin through esp-hal lit the backlight immediately where the kernel driver had left it dark. The consequence that matters beyond the display is that every GPIO output in this kernel has been unreliable, which would include the heartbeat LED on GPIO 2 and, almost certainly, the SSD1351 whose bring-up failed from entry 36 -- that panel may never have been at fault. The button is unaffected and still counts presses, because input pins read correctly when `FUN_IE` happens to be set at reset. What is not established is whether the raw driver is now correct after the MCU_SEL and FUN_IE changes, since nothing has exercised it against a known-good reference; settling that needs an IO_MUX and GPIO_OUT register dump taken from a pin driven by esp-hal and compared against the same pin driven by the kernel, which is a separate cycle. Verified after the display work: the clock still reads the correct UTC from GNSS, the button still reports released with zero presses, and the node still reports `announced: true`. Build PASS, image written at 0x20000 with a verified hash. The operator's confirmation of bands and then solid red is the acceptance test. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 59 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty entries against the hundred allowed.

#### Next Steps:

The GPIO output defect should be settled before anything else depends on it, because it is a kernel-wide fault rather than a display fault: the fix is to dump IO_MUX and GPIO_OUT for one pin driven by esp-hal and the same pin driven by the kernel, compare, and correct `gpio::configure` against that rather than against inference, after which the panel, the heartbeat LED and any future output can move back to the kernel driver and the esp-hal workaround here can be retired. The display itself is proven only at the level of solid fills; drawing text needs a framebuffer and a font, and `/dev/fb0` already exists as a 128x64 one-bit buffer that does not match this panel's 172x320 geometry, so that is a decision rather than a port. Two useful things now become possible and are worth having: showing the Reticulum and sensor state on the glass, which is what this hardware move was for, and using the BOOT button alongside a visible menu, which needs the button to reach a policy rather than only a counter. The Reticulum shell remains the larger open item and is unblocked, with the shape agreed in conversation and two facts still to settle: whether Sideband offers arbitrary command ids to an ordinary peer, and that `parse_commands` matches keys with `as_u64` so a plugin-style string command name is currently skipped. Beyond that the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, the espfs corruption seen in entry 59 is unexplained and would present again as a boot loop a reflash of the app partition does not fix, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/st7789.rs
- kernel/src/drivers/gpio.rs
- kernel/src/drivers/mod.rs
- kernel/src/main.rs
- kernel/src/vfs/devfs.rs
- kernel/build.rs
- userland/apps/src/bin/lcd.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 61 COMMIT Unreleased 2026-12-11T20:48:47-07:00

#### Coming From:

Unreleased 349a7cb

#### Purpose:

Fix the kernel's GPIO output driver, which entry 60 isolated as a workaround rather than repaired, and put the panel's control pins back on it.

#### Outcome:

The kernel GPIO driver drives pads correctly, settled by register comparison rather than by reasoning, and the display works with its CS, DC and RST back on that driver instead of on esp-hal. The method is what made the difference. Entry 60 had stalled on inference: pad read-back reflects external circuitry, so it cannot distinguish a pin being driven from a pull-up holding it, and two constants had already been guessed wrong. Rather than guess a third time, a `dump` verb was added to the GPIO device that prints IO_MUX, `GPIO_FUNCn_OUT_SEL_CFG`, the output latch and the enable bit for one pin, and the same pin was then dumped twice -- once driven by esp-hal's `Output`, which is known to work on this board because the backlight lights, and once driven by the kernel. The comparison gave the answer without ambiguity. Two constants were wrong. `SIG_GPIO_OUT_IDX` was 128 and the GPIO matrix signal is 256: the field is nine bits wide, so 128 is a legal value that selects a different peripheral's output, which is precisely why every write appeared to succeed while nothing reached the pad. And `MCU_SEL` was 0 where the IO_MUX GPIO function is 1; a second guess of 2, taken from `PIN_FUNC_GPIO` in esp-hal's PSRAM code, was also wrong and cost a cycle, because that is a different constant in a different context. After both corrections the register dump for a kernel-driven pin is field-for-field identical to an esp-hal-driven one at `mcu_sel=1 fun_ie=1 fun_wpu=0 fun_wpd=0 fun_drv=2 slp_sel=0 out_sel=256 oe=1`, and `fun_drv` and `slp_sel` are now written explicitly to match esp-hal's `init_output` rather than left to reset defaults. The proof that matters is behavioural, not a register match: the panel's control pins were moved back from esp-hal to `gpio::configure` and `gpio::write`, and the operator confirmed the display still draws bands and fills, ending on solid green. One near-miss belongs in this entry because it is the same species of error the cycle was correcting: `GPIO_ENABLE1_W1TS` was suspected to be at the wrong offset, which looked plausible given two constants were already wrong, and the PAC was checked before changing anything -- the offsets were already correct and no edit was made. The scope of the original defect is worth stating because it explains longer-standing symptoms: every GPIO output in this kernel was unreliable, so the heartbeat LED on GPIO 2 has never blinked, and the SSD1351 that has been dark since entry 36 had its CS, DC and RST driven through this same path and was most likely never at fault. What this does not establish is whether the old panel would now work, since it was removed with the carrier and that question is moot; nor whether any other driver assumed the broken behaviour. Verified afterwards: the clock still reads correct UTC from GNSS, the button still reports released, the node still reports `announced: true`, and `/mnt/sd` still lists the card. Build PASS, image written at 0x20000 with a verified hash. The operator's confirmation of solid green with the pins on the kernel driver is the acceptance test. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 60 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-one entries against the hundred allowed.

#### Next Steps:

The GPIO driver being sound unblocks things that were quietly broken rather than merely absent. The heartbeat LED on GPIO 2 should now actually blink and is worth a glance to confirm, since it is the cheapest independent check that a pin outside the panel works; if it does, that is one more output proven and the diagnostic verb can stop being load-bearing. The display is proven only at the level of solid fills, and drawing text is a decision rather than a port because `/dev/fb0` is a 128x64 one-bit buffer that does not match this panel's 172x320 sixteen-bit geometry -- either the framebuffer device grows a mode for this panel, or the panel gets its own character path, and the first of those keeps the existing ioctl contract. With a working screen and a working button the pair becomes useful together: showing Reticulum and sensor state is what this hardware move was for, and the BOOT button beside a visible menu needs the button to reach a policy rather than only a counter. The Reticulum shell remains the larger open item and is unblocked, with the shape agreed in conversation and two facts still to settle: whether Sideband offers arbitrary command ids to an ordinary peer, and that `parse_commands` matches keys with `as_u64` so a plugin-style string command name is currently skipped. Beyond that the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, the espfs corruption seen in entry 59 is unexplained and would present again as a boot loop a reflash of the app partition does not fix, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/gpio.rs
- kernel/src/drivers/st7789.rs
- kernel/src/main.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 62 COMMIT Unreleased 2026-12-11T21:03:42-07:00

#### Coming From:

Unreleased 06e5bc8

#### Purpose:

Give the panel a character path using the Lumen face from TinyNode, so text can be drawn without a framebuffer, and record the rows the bezel clips.

#### Outcome:

Text renders and the operator accepted it, with one hardware finding that shapes every future layout. The driver composes one panel scanline at a time into a 344-byte stack buffer and pushes it, so the largest allocation on a kernel whose SRAM heap is 128 KB is a stack array rather than the 107 KB a full-screen RGB565 framebuffer would need; `/dev/fb0` is untouched and still its 128x64 one-bit buffer, so nothing depended on it changing. The face is Lumen, chosen because TinyNode used it and the operator approved it there, and the metrics are what make 1:1 rasterisation possible: 1000-unit em, 100-unit dot pitch, 700-unit advance, so em size 10 puts exactly one font dot on one panel pixel and the advance becomes a 7-pixel cell. That gives a 24-column by 32-row grid in a 7x10 cell, 168 of the panel's 172 columns used with 2 on each side, which is a wider grid than TinyNode's 18 columns though at half its physical text height because this glass is 247 ppi against its 121. The Weight axis had to be pinned: at the font's default 400 the dots are thin enough to antialias away entirely and every glyph rasterises blank at em size 10, so the table is generated at 900. Roundness makes no visible difference at one pixel per dot and is pinned to 0 so the choice is recorded rather than inherited. The results are in the same style as earlier cycles, with the method worth stating. The operator's acceptance was by eye on a full screen of printable ASCII, which is the only test available since the glass has no MISO and no readable GRAM, and their verdict was that it looks good; that is a judgement and not a measurement, and it says nothing about legibility at a distance or in poor light. The finding is that the first and last grid rows are partly behind the bezel and cannot be read, which was only discoverable by filling all 32 rows and looking -- no document states it. Those two rows are now encoded as `RESERVED_TOP_ROW` and `RESERVED_BOTTOM_ROW` with `TEXT_FIRST_ROW`, `TEXT_LAST_ROW` and `TEXT_ROWS` derived from them, so a later layout cannot silently put text where it will be clipped, and the character test now fills only the 30 clear rows and blanks the reserved pair. They are reserved rather than abandoned: the operator intends them for status information, which tolerates clipping in a way a shell does not. Provenance required work that had not been done before the table could be committed honestly. Lumen is SIL OFL 1.1 with no Reserved Font Name, so rasterising it to a table is a permitted Modified Version and the name may be kept, but OFL condition 2 requires the copyright notice and licence to travel with it; `THIRD_PARTY.md` now carries the copyright line, the source URL, the file version, the source sha256 `91b8bc13...` and the full OFL 1.1 text, and states that the OFL and this project's GPL-3.0-or-later coexist rather than replace one another. The digest matches the build TinyNode recorded, so the table derives from the same font version that face was approved from. The font binary itself is not vendored, only the derived table, and the notice says so. `tools/mkfont.py` is the committed producer, as the project's rule on generated artifacts requires: it rasterises the face with Pillow and fontTools, writes the table with the source digest in the header, supports `--check` to fail on a stale or hand-edited table, and `--ascii` to print glyphs as dots without writing. Regenerating from the same source produced a file whose glyph data is byte-identical to the table already on the board, differing only in header prose, and `--check` now passes against the committed copy. What was not established: whether the table is correct for every glyph rather than merely present for all 95, since the operator judged the grid as a whole and no per-character comparison against the source font was made; and whether 1x is comfortable for prolonged shell use, which the operator accepted for a test screen but has not typed into. Verified after flashing: the clock still reads correct UTC from GNSS and the node still reports `announced: true`. Build PASS, image sha256 `557c0dd58e1a5a1439eef7cb889e47fa56a5e0d23d630f2286616931f3956b31`, written at 0x20000 with a verified hash. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 61 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-two entries against the hundred allowed.

#### Next Steps:

The character path is a renderer, not yet a terminal: there is `draw_text_row` and `draw_text_line` but no scroll, no cursor, no line editor and nothing reading a keystroke, so a shell needs those before it can exist. The grid is 24 columns by 30 usable rows, which is the budget every screen design has to fit, and the two reserved rows are held for status that tolerates clipping. The Bluetooth keyboard the operator ultimately wants is the longest pole and is not close: `kernel/src/drivers/ble.rs` is 162 lines that only advertise, with no GATT client, no HID host and no central role, and whether esp-wifi 0.23.1 supports the central role at all has not been checked -- that should be established before any promise is made about a wireless keyboard. A nearer-term target that needs no new hardware is composition: a status frame drawing hostname, address, identity, sensor readings and uptime into the grid, which is what the previous panel did and what this hardware move was for. Two facts about the panel remain unmeasured and would inform both: the maximum SPI clock it accepts cleanly, since 8 MHz was chosen conservatively for bring-up and a higher rate would make full-screen redraws viable, and whether the 30 clear rows are all equally clear or the bezel clips some at the sides too, which a fill of the full width would show. The Reticulum shell remains the larger open item and is unblocked, with the shape agreed in conversation and two facts still to settle: whether Sideband offers arbitrary command ids to an ordinary peer, and that `parse_commands` matches keys with `as_u64` so a plugin-style string command name is currently skipped. Beyond that the queue is unchanged: the SSH reconnect floor after a session closes is still characterised but unexplained, the espfs corruption seen in entry 59 is unexplained and would present again as a boot loop a reflash of the app partition does not fix, and the compiled credential in history at `a5d0161` still awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/font_lumen.rs
- kernel/src/drivers/st7789.rs
- kernel/src/drivers/mod.rs
- userland/apps/src/bin/lcd.rs
- tools/mkfont.py
- THIRD_PARTY.md

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 63 COMMIT Unreleased 2026-12-11T21:29:40-07:00

#### Coming From:

Unreleased 9f01630

#### Purpose:

Add BLE central-role scanning so a wireless keyboard can eventually drive the shell, which required first establishing what BLE support this kernel actually had.

#### Outcome:

The board scans and receives advertising reports, 463 of them across one run, which is the first central-role BLE traffic this project has ever produced. Establishing the starting point mattered as much as the code, because the assumption behind the request was wrong in a specific way: the kernel has no BLE host stack at all. `drivers/ble.rs` advertises by writing raw HCI command bytes by hand -- LE Set Advertising Parameters, LE Set Advertising Data, LE Set Advertising Enable -- and that is the whole of BLE support, all peripheral role. There is no framework waiting to be used, and the README is accurate when it says "BLE advertiser" in one line and says nothing about a host. The survey of what exists elsewhere found `trouble-host` as the only mature Rust host, but the version speaking the bt-hci 0.2 that esp-wifi 0.12 requires is 0.1.0 from March 2025, async throughout with embassy-time underneath, against a kernel that is a preemptive scheduler with no executor; `bleps` describes itself as peripheral-only; the esp-idf bindings need a different toolchain entirely. So the host logic here is this project's own, driving the controller directly. The property that makes that work without an executor is that `esp_wifi::ble::have_hci_read_data()` is public and `ControllerToHostPacket::read_hci` is a synchronous parser, so a poll is "is a packet queued, and if so parse it", with no future and no waker. Three defects were mine and each cost a cycle. First, commands were written without the HCI packet-kind indicator: `Cmd::write_hci` emits only opcode and parameters, while the wire format begins with a 0x01 byte, so every scan command went out malformed and the controller dropped it silently -- no reply, no error, and a state machine waiting for an acknowledgement that could not arrive. Advertising had never hit this because its byte arrays type the leading 0x01 by hand. Second, the first design ran each command synchronously, writing it and spinning for its Command Complete; that starved the net task, and since replies are only delivered while that task runs, the wait blocked the very thing it was waiting for. It was replaced with a state machine that issues one command, returns, and observes the reply on a later poll. Third, the first status encoding packed the scanning flag into bit 31 of the usize an ioctl returns, which is the sign bit on this 32-bit target, so a device that was scanning successfully reported a negative value and the tool printed a failure; the count and the state are now separate ioctls. The diagnostic that unblocked all of this is worth keeping: `ble pending` and `ble drain` proved the read path itself worked by showing that advertising leaves exactly three Command Completes queued and that draining consumed exactly three, which separated "the controller is silent" from "this driver cannot see it" and stopped a third wrong hypothesis. Verified on hardware: after the indicator fix the state machine reached its scanning state, reports accumulated at roughly twenty per second to 463, and `ble scanstop` returned the machine to idle. What is not established is anything above scanning: no connection has been attempted, no ATT traffic exists, and the keyboard path still needs LE Create Connection, MTU exchange, service discovery, the HID service at 0x1812 with its Report characteristic, and report parsing. Two smaller gaps are recorded rather than papered over: the BLE counters are rendered by `ble_hci::render()` but that function is not wired into `/proc/net/rns`, so the counters are visible only through the `ble` tool; and the added `bt-hci` dependency was checked to resolve to a single shared instance rather than a second copy, because two `bt_hci::Transport` traits in one build would not unify. Build PASS, image written at 0x20000 with a verified hash. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 62 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-three entries against the hundred allowed.

#### Next Steps:

Connection is the next HCI step and it is a different shape from scanning: `LE Create Connection` names a peer address taken from a report this driver already parses, so the pieces exist, but a connection then produces asynchronous events the state machine must follow rather than acknowledge, which is a wider surface than the three commands proven here. After that the ATT layer is the substance of a keyboard and none of it exists: MTU exchange, primary service discovery, characteristic discovery, writing the CCCD to subscribe, and parsing HID input reports into keycodes. Each of those is a request/response pair and each needs the same state-machine discipline that scanning needed, so the pattern is established even though the code is not. Before any of it, the practical question is whether a specific keyboard is available to test against, because a report can be identified by address and the HID report descriptor read, but whether a real keypress produces a notification cannot be established without one; the operator should say which device is intended. Two things are worth doing alongside: wiring `ble_hci::render()` into `/proc/net/rns` so the counters join the other diagnostics rather than living only in the `ble` tool, and confirming that a scan coexists with Wi-Fi and SSH under load, since the net task now has BLE work in its loop and the existing comments warn that a blocking operation there would take down wifi and SSH together. The character path from entry 62 is ready to receive a keystroke once one can be produced, and the two reserved bezel rows are still held for status. The Reticulum shell remains unblocked and unchanged, with the shape agreed and the two open facts still open: whether Sideband offers arbitrary command ids to an ordinary peer, and that `parse_commands` matches keys with `as_u64` so a string command name is skipped. Beyond that the queue is unchanged: the SSH reconnect floor is characterised but unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/ble_hci.rs
- kernel/src/drivers/ble.rs
- kernel/src/drivers/mod.rs
- kernel/src/drivers/wifi.rs
- kernel/Cargo.toml
- userland/apps/src/bin/ble.rs
- Cargo.lock

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: N/A

---

## 64 COMMIT Unreleased 2026-12-11T22:00:01-07:00

#### Coming From:

Unreleased 9863dab

#### Purpose:

Connect to the Rii K06 keyboard over BLE, taking the central role from scan to an established link.

#### Outcome:

The board connects to the K06 and holds the link, at `link: handle 0x0001` stable across thirty seconds of polling, which is the first time this kernel has held a BLE connection rather than only advertised. Getting there took five defects, every one of them mine, and the documentation the operator pointed at removed most of the guesswork about what the far end expects. That documentation lives in two sibling projects rather than this one: `Escapement/docs/bluetooth-bond.md` records the K06 pairing on hardware with its peer address and a 170-byte bond blob, and `TinyTang/docs/bt-profiles/k06-ble-keyboard-3aff.json` holds BlueZ's view of the same device, including the decoded HID report descriptor. The descriptor is what makes the rest of this tractable: report `0x01` is eight bytes with modifiers in byte 0, a constant byte 1 and six keycodes in bytes 2 to 7, which is the standard boot keyboard layout, so no runtime descriptor parsing is needed. The profile also names the consumer report `0x02` and the touchpad report `0x03`, so nothing about the device has to be discovered before it can be driven. Addresses are the one thing that cannot be taken from the documentation: Escapement recorded `DB:88:A7:81:DA:44` and TinyTang `D1:0E:38:F6:3A:FF`, and this board saw `D1:13:38:F6:3A:FF`, so the address regenerates across pairings and only the last two octets have been stable. Scanning and identifying by advertised name is therefore the only workable route, and the new `ble seen` list exists for that: it keeps up to eight advertisers with the name from their advertising data, which is what turned a stream of 911 anonymous reports into one line reading `D1:13:38:F6:3A:FF -61 dBm K06 BLE Keyboard`. The five defects are worth listing because four of them shared a shape -- a value that looked right and was silently not what was intended. First, `connect` was called directly from the ioctl, on a userland process's stack, and the board reset about a second later; `ble.rs` already carries the lesson that HCI writes belong in the net task, and this ignored it, so the request is now deferred the same way advertising and scanning are. Second, the connect was issued while a scan was still running, putting two commands in flight so their acknowledgements could not be told apart; a `ConnectPending` state now stops the scan and issues the connection on its acknowledgement. Third, that state was then never advanced, because `stop_scan` deliberately left the state alone and `poll` had no arm for it, so the disable acknowledgement arrived and was discarded -- the machine sat at step 5 with nothing happening. Fourth, and worst, the peer address was packed into the single `usize` an ioctl carries, which is four bytes on this 32-bit target, so a request for `D1:13:38:F6:3A:FF` became a connection attempt to `FF:FB:F6:38:FF:FB`, an address belonging to nothing; the fix is to pass an index into the seen list and let the kernel hold the bytes. That failure was diagnosed from the console line alone, which is why the connect path logs the address it actually used rather than only that it tried. Fifth, `poll` took the connector out of its mutex and then called a helper that took it again, so the second take returned None and the connection was never written while the state fell quietly back to idle. What is not established is anything above the link: no ATT traffic has been exchanged, so no MTU has been agreed and no service discovered, and the keyboard's notifications are not yet subscribed to. `ble pending` and `ble drain` both read zero while connected, which is consistent with a link that is up and idle rather than one being polled badly, but it is also what a broken inbound path would look like and the two have not been distinguished. A 16 MiB backup was taken before this commit, `backups/esp32s3-flash-2026-12-11T2159-waveshare-ble.bin`, sha256 `be5c281a50a243e80fc81c571410272c5665a32f62f528b5b813c0c22b92f8e0`, verified by the partition table parsing, the app region at 0x20000 hashing byte-identical to the flashed image, and all three NVS secrets present at `ESHK` 0xa000, `ERNS` 0xb000 and `ERAL` 0xc000. Build PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 63 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-four entries against the hundred allowed.

#### Next Steps:

ATT is the next layer and nothing of it exists: L2CAP framing on the ACL channel, an MTU exchange, primary service discovery for `0x1812`, characteristic discovery for the Report characteristic `0x2A4D`, a CCCD write to subscribe, and then parsing report `0x01` into keycodes using the layout TinyTang's profile already documents. That is several hundred lines and a state machine with more states than this one, but the discipline that made the connection work applies unchanged: one request in flight, advance only on its reply, and log the values actually used rather than the values intended. Two things should be settled before it is written. The link is up only while the keyboard is out of pairing mode and the board has not been reflashed, so either ATT is developed against a live link in one sitting or the reconnect path is made first, and entry 63's bonded-reconnect question is now concrete: the K06 keeps its address stable until it is re-paired, so a reconnect after a reboot should work without pairing mode, and that is worth proving before it is relied on. And the operator should confirm whether the keyboard's LED shows a solid connected state, since that is the only independent evidence that the link is real rather than a handle this driver believes in. Wiring `ble_hci::render()` into `/proc/net/rns` is still outstanding from entry 63 and now has more to report. The character path from entry 62 is ready to receive a keystroke as soon as one can be produced. Beyond BLE the queue is unchanged: the Reticulum shell is unblocked with its two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/ble_hci.rs
- kernel/src/drivers/ble.rs
- userland/apps/src/bin/ble.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: N/A

---

## 65 COMMIT Unreleased 2026-12-11T22:28:20-07:00

#### Coming From:

Unreleased 006bcca

#### Purpose:

Make the keyboard connection automatic, so a reflash or a reboot needs no manual reconnection.

#### Outcome:

The keyboard reconnects by itself, both after a reboot and after a deliberate hang-up, and the whole cycle was watched on hardware rather than assumed. Verified end to end: from `connected` at handle 0x0001, `ble disconnect` was issued, the board reported `link: none (scanning)` within two seconds, and by six seconds it was `link: handle 0x0001 (connected)` again with no command typed. The same was observed twice across a reflash, which is the case that matters in practice: ATT work will involve many flashes, and needing to press Fn+Shift between each one would have made it painful. The mechanism is a watch on the advertised name, not the address, and the address is why. That had already been established as rotating -- entry 64 recorded `D1:13:38:F6:3A:FF` from this board and `D1:0E:38:F6:3A:FF` from TinyTang, and a reboot between those entries produced `D1:12:38:F6:3A:FF` here, five of six octets unchanged. A watch keyed on the address would therefore fail every time the keyboard re-advertised, which is precisely when it is needed; matching a substring of the name, case-insensitively, survives it. The K06 also reconnects without pairing after a reboot, which entry 64 listed as unproven and is now settled: no bond is required for this to work, so the bonding question is a convenience rather than a prerequisite. The watch reuses the manual state machine rather than duplicating it, which matters because the automatic path therefore exercises the code the manual path exercises; two transitions were added, `WatchWait` between attempts and a `ConnectPending` stop-scan when a match appears, plus a `DisconnectionComplete` handler that hands the link back to the watch instead of going Idle. Two defects were mine again, and both were the same species as the ones in entry 64 -- a value read at the wrong time. First, stopping the scan to connect repeated the connector double-take that entry 64 records: the code called `stop_scan` while already holding the connector, so the second take returned None and the disable was never written; the disable is now sent on the connector held. Second, and the one that actually stalled this cycle, `poll` captured the state into a local before calling the watch's attempt function, which advances the state, and then matched on the stale copy -- so the scan-parameters acknowledgement arrived, no arm of the match corresponded to the state it had actually moved to, and the machine sat at "wait scan-params ack" forever while the keyboard advertised normally at -55 dBm. That is the second time a stale read of this one variable silently dropped a transition, and the code now says so where it re-reads it. What is not established is the case where the keyboard is absent: the retry is paced at two seconds between attempts with a ten-second scan each, but nothing has exercised it with the keyboard switched off, so whether it settles quietly or churns the radio is unverified, and the counters that would show it (`WATCH_SCANS`, `WATCH_CONNECTS`) are recorded but not exposed anywhere yet. Health checked after the work: the clock still reads correct UTC from GNSS, the node still reports `announced: true`, and the panel still reports its bus initialised. Build PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 64 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-five entries against the hundred allowed.

#### Next Steps:

ATT is still the next layer and still entirely absent: no L2CAP framing, no MTU exchange, no service discovery for `0x1812`, no characteristic discovery for the Report characteristic `0x2A4D`, no CCCD write, and no report parsing. The reconnect work was worth doing first precisely because it makes that tractable -- each iteration can now end in a flash and be back on the keyboard without a human. The report layout is already known from TinyTang's profile: report `0x01`, eight bytes, modifiers in byte 0, constant byte 1, six keycodes in bytes 2 to 7. Two things should be done alongside ATT rather than after it. The watch counters should be exposed, because the untested absent-keyboard path is the one that would quietly spin the radio and the counters are what would show it. And a keystroke path needs somewhere to go: the character path from entry 62 draws text but has no input side, so an ATT notification needs a queue and the shell needs to read it, which is a design decision about whether the on-screen shell and the serial console share one input stream or two. Beyond BLE the queue is unchanged: the Reticulum shell is unblocked with two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, `ble_hci::render()` is still not wired into `/proc/net/rns`, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/ble_hci.rs
- kernel/src/drivers/ble.rs
- kernel/src/drivers/wifi.rs
- userland/apps/src/bin/ble.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: N/A

---

## 66 COMMIT Unreleased 2026-12-11T22:44:28-07:00

#### Coming From:

Unreleased e313626

#### Purpose:

Bring up ATT over the BLE link and decode keyboard reports, so typed characters reach the kernel.

#### Outcome:

Typing on the K06 produces decoded ASCII in the kernel, confirmed twice on hardware: the operator typed `this is a test` and the board returned exactly that, then `still testing` in a second run after a reflash. The layer is new and complete for this purpose: `kernel/src/drivers/att.rs` implements ATT over L2CAP on channel 0x0004, wrapped in ACL packets, and drives discovery as a state machine on the same principle as the HCI layer above it -- one request in flight, advance only on the matching response -- because ATT has no transaction id and a response is identified only by its opcode and position. Discovery reached step 6 with 12 attributes and zero errors and settled on HID service `0x0011..0x0034`, which matches what TinyTang's `bt-profiles` capture of this keyboard records, so the far end behaves as documented. Four defects were mine and three of them were the same mistake in different clothes: a gate or a field that was subtly wrong and produced silence rather than an error. First, `poll` returned early when the HCI step was Idle, before draining ACL packets; with a link up but the scan state Idle, every ATT packet was discarded while the link looked healthy, and the gate now keys on the presence of a connection handle instead. Second, the first version subscribed to a single CCCD, chosen as whichever Report characteristic discovery reached first, and this keyboard has four of them -- keyboard `0x01`, consumer `0x02`, touchpad `0x03` and system `0x06` -- so the subscription landed on the wrong one and produced 27 notifications on a handle that was not the keyboard's. Rather than identify the right characteristic, every CCCD in the HID service is now subscribed to and the keyboard's report is recognised by shape: eight bytes is the boot layout, and nine beginning `0x01` is the same layout behind a report id. Third, the notification handler gated decoding on the value handle matching the one Report characteristic it had recorded, which reinforced the second defect by discarding exactly the reports that would have revealed it. Fourth, several compile-level mistakes -- a constant name colliding with an opcode, a missing trait import, a shifted type -- which cost cycles but taught nothing. Two facts about the report were settled by measurement rather than assumption: the notification arrives as eight bytes with no report-id prefix, observed as `hid_last_ntf: 00 00 00 00 00 00 00 00`, and the negotiated MTU is 23, the BLE minimum, which is sufficient because a keyboard report is eight bytes. What is not established is anything beyond typing: no key release has been acted on, since only presses are queued and the previous report is diffed to detect them, and modifier handling is limited to shift for ASCII case; there is no backspace semantics, no line editing, and nothing consumes `att::read_char()` except the `ble keys` command. Health checked after the work: the clock still reads correct UTC from GNSS, the node still reports `announced: true`, and the link is still `handle 0x0001`. Build PASS. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 65 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-six entries against the hundred allowed.

#### Next Steps:

The keyboard reaches the kernel but nothing reads it in a form a person can use, so the next piece is a line editor: something that pulls from `att::read_char()`, echoes to the panel through the character path from entry 62, handles backspace and newline, and hands a completed line to the shell. That is where the two halves of this work meet -- characters out on the glass and characters in from the air -- and it is the first point at which the panel and the keyboard are useful together rather than separately. Two design questions belong to that work rather than to ATT. The serial console and the on-screen line editor need a decision about whether they share one input stream or remain separate, since merging them means one editor serving two transports and keeping them apart means two. And the queue in `att.rs` is a 32-byte ring that drops on overflow, which is right for input but silently loses characters if a burst outruns the reader; that is worth a counter so a dropped keystroke is visible rather than mysterious. Worth doing alongside: expose the watch counters from entry 65, which are still unexposed, and the ATT counters are now grouped under `ble att` but still not in `/proc/net/rns`. Beyond that the queue is unchanged: the Reticulum shell is unblocked with two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/att.rs
- kernel/src/drivers/ble_hci.rs
- kernel/src/drivers/ble.rs
- kernel/src/drivers/mod.rs
- userland/apps/src/bin/ble.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 67 COMMIT Unreleased 2026-12-11T22:49:28-07:00

#### Coming From:

Unreleased 7b9e437

#### Purpose:

Replace the character-path test with a labelled ruler so every cell on the panel can be identified by row and column, and confirm the usable grid is where it is believed to be.

#### Outcome:

The ruler displays and the operator reported it looks perfect, which settles the grid geometry that every later screen depends on. The previous test filled the grid with cycling glyphs, which proved the font rendered but said nothing about position: every failure this display has is positional -- a row behind the bezel, a column clipped at the edge, a glyph one cell out of place -- and there was no way to name one. The screen now carries its own coordinates. Columns are ruled across the top in two lines, tens over units, because across 24 columns a single line would only change its leading digit twice and be ambiguous to read back. Rows carry a two-digit label and a space in the first three cells, and the body then advances through printable ASCII from 0x20 to 0x7E continuously, so the whole 95-glyph set appears without repeating within a line. The ruler is drawn in yellow and the body in white, which separates the furniture from the content at a glance. The two reserved rows are left blank and explicitly cleared, so nothing from a previous frame can be mistaken for content in a place text will never legitimately go -- that was already the behaviour from entry 62 and is unchanged. What the operator confirmed is the whole usable area rather than a sample: rows 1 and 2 as the ruler, 28 content rows from 3 to 30, and all 24 columns, with no clipping at the top, bottom or right edge. That is the check that had been outstanding since entry 62, where the bezel rows were found and reserved but the remaining grid had only been judged by filling it and looking, with nothing to locate a fault against. Two facts follow that are worth stating because later work depends on them: the vertical budget for content is exactly 28 rows on this glass, and the horizontal budget is 24 columns, with `TEXT_FIRST_ROW` at 1 and `TEXT_LAST_ROW` at 30 being correct as written. No code changed beyond the test itself, so nothing about the driver's behaviour is different; this is a measuring instrument, not a feature. Build PASS, image written at 0x20000 with a verified hash, and the operator's confirmation is the acceptance. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 66 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-seven entries against the hundred allowed.

#### Next Steps:

The grid is now measured rather than assumed, which unblocks the line editor: 24 columns by 28 rows is the budget every screen design has to fit, and the two reserved rows are still held for status. The line editor is the next piece of work and it is where the two halves of this project meet -- characters out on the glass through the path entry 62 built, and characters in from the air through the ATT layer entry 66 built. It needs to pull from `att::read_char()`, echo to the panel, handle backspace by erasing a cell, treat newline as the end of a line, and hand a completed line to the shell. Two design questions belong to it. The serial console and the on-screen editor need a decision about whether they share one input stream or remain separate, since sharing means one editor serving two transports and separating means two. And the input ring in `att.rs` is 32 bytes and drops silently on overflow, so a burst that outruns the reader loses keystrokes invisibly; that deserves a counter before it is debugged the hard way. Two smaller items are still outstanding from earlier entries and are cheap: the watch counters from entry 65 and the ATT counters from entry 66 are exposed through the `ble` tool but not through `/proc/net/rns`, so they are missing from the place all the other diagnostics live. Beyond that the queue is unchanged: the Reticulum shell is unblocked with two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/st7789.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 68 COMMIT Unreleased 2026-12-11T23:19:44-07:00

#### Coming From:

Unreleased 6b6e717

#### Purpose:

Give the panel and the Bluetooth keyboard their own terminal as seat0, separate from the serial console and from SSH, and put a shell prompt on the glass.

#### Outcome:

The prompt appears on the panel, which the operator confirmed, but typing on the keyboard does not change the screen, so the cycle is recorded as a partial result rather than a working terminal. The seat model came first and it came from the operator's own machine rather than from a guess: `loginctl list-seats` reports a single `seat0`, `/run/systemd/seats/seat0` carries `IS_SEAT0=1` with `CAN_TTY=1` and `CAN_GRAPHICAL=1`, and the graphical session is assigned to it while session 1 has an empty Seat property and `udevadm info` on the serial port shows `TAGS=:systemd:` with no seat tag. So the keyboard and the display are one seat because they are colocated, and the serial console and SSH are not seats at all, which is the arrangement this commit implements: `ChannelKind::Panel` joins `Uart` and `Ssh` in `session.rs`, `PANEL_SESSION` is a fixed identifier of 1 because plugging in a keyboard is not a login, and `panelterm.rs` runs one task that drains the session's output ring into a 64-row scroll ring and moves decoded keys from `att::read_char()` into the session's input queue. Three defects were found and fixed on the way, and each one looked like something else. The first was reading the wrong ring: `read()` pops `to_session`, which is the input the shell is waiting to receive, while bytes a process writes land in `from_session` and are drained by `take_output()`, so the panel was consuming its own keyboard input and drawing nothing while the session reported healthy -- the counters made the distinction visible, with `panel_bytes_fed: 0` proving nothing had ever reached the display side. The second was that the shell had no session at all: `run_program` inherits the caller's fd table, and a task spawned without a registered process inherits pid 0's table, which is the serial console, so the shell's prompt went to the UART; the fix mirrors `ssh/channel.rs` with `spawn_blocked`, `register_process`, `seed_fd_table` and `unblock_task` in that order. The third was a self-deadlock that the kernel's own detector caught and named at both sites, `feed()` holding the `CUR` lock while `commit()` took it again, which presents as a silent hang with no output whatsoever and is worth recording because the panic message was the only thing that made it findable in one cycle. After those three, `panel_bytes_fed: 51` and `panel_head: 2` show the prompt's bytes arriving and two lines committed, and the operator saw it. Input is where it stops: `att_notifications: 0` with `att_step: 6` meaning `Step::Ready`, `att_mtu: 23`, `hid_svc: 0x0011..0x0034` and `hid_cccd_first: 0x0016` show the link up at handle `0x0001`, service discovery complete and the CCCD write acknowledged, so the kernel believes it is subscribed and nothing ever arrives. `panel_keys_taken: 0` and `panel_keys_dropped: 0` agree that no decoded key was ever produced, which places the fault upstream of the seat rather than in it. Inspection found no LE security layer anywhere in `ble_hci.rs`: no encryption handling, no SMP, no bond store, so the link is unencrypted while the keyboard carries bonds from earlier pairings with other hosts and from earlier firmware on this board. That is stated as a hypothesis and not as a finding, because it has not been tested. Build PASS and deployment PASS with the image written at 0x20000. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 67 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-eight entries against the hundred allowed.

#### Next Steps:

Two candidates for the silent keyboard and the first is cheap: have the operator clear the bond on the keyboard itself and pair from scratch, which costs one cycle and either produces notifications immediately or eliminates the stale-bond hypothesis without any code. If it does eliminate it, the real work is an LE security layer -- pairing, key exchange and an encrypted link before subscribing -- which is a substantial addition and should be scoped as its own cycle rather than folded into this one. Before either, expose the ACL counters: `ACL_TO_ATT` and `ACL_OTHER` are incremented in `ble_hci.rs` but printed nowhere, and they would tell whether inbound ACL traffic reaches `att::handle_acl` at all, which is the difference between a transport fault and a security fault and is currently unmeasured. Beyond that the line editor is still the next piece of user-visible work and now has a proven display path to write into, the input ring in `att.rs` is still 32 bytes and drops silently on overflow, the watch and ATT counters are still missing from `/proc/net/rns`, and the queue behind that is unchanged: the Reticulum shell is unblocked with two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/drivers/panelterm.rs
- kernel/src/drivers/ble.rs
- kernel/src/session.rs
- kernel/src/main.rs
- userland/apps/src/bin/ble.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: FAIL

---

## 69 COMMIT Unreleased 2026-12-11T23:25:46-07:00

#### Coming From:

Unreleased b7c93e2

#### Purpose:

Expose the HCI and ATT counters that entry 68 left unmeasured, so the silent keyboard could be attributed to a transport fault or a security fault instead of guessed at.

#### Outcome:

The counters answered the question they were built for and then the keyboard began working, so this cycle closed the input path rather than diagnosing a fault. The added surface is `ble hci`, printing `ble_acl_to_att`, `ble_acl_other`, `ble_disconnects`, `ble_last_disc_reason`, `ble_enc_changes` and `ble_last_enc_status`, plus an `att_unhandled` count in `att.rs` for ATT PDUs matching no handler, which previously vanished in silence and made an unhandled request indistinguishable from no request at all. The stale-bond hypothesis entry 68 named as untested was killed by evidence rather than by experiment: `ble_disconnects: 0`, `ble_last_disc_reason: 0x00` and `ble_enc_changes: 0` together mean the link never dropped and the peer never asked for encryption, whereas a keyboard holding a bond this host does not share disconnects with `0x05` or `0x06`; the operator was therefore never asked to clear the bond, because the counters made that work unnecessary. A transport fault was eliminated the same way, with `ble_acl_to_att: 9` proving inbound ATT traffic reaches the layer, and `att_unhandled: 0` proving the keyboard was not quietly making requests of this host. Then the behaviour changed on its own: `att_notifications` moved from 3 to 48, `panel_keys_taken` reached 24 with `panel_keys_dropped: 0`, `panel_redraws` reached 24, `panel_bytes_fed` reached 75 and `panel_head` advanced to 3, and `att_last_ntf` held eight zero bytes, which is the key-release report of the boot layout and consistent with keys being pressed and let go. The operator reported observing characters appear on the LCD, which is the behaviour entry 68 recorded as failing and is the first time the keyboard and the display have worked together as one seat. What must be recorded honestly is that nothing in the notification path was changed: `att.rs` still holds only commit `7b9e437`, and between the two boots the only functional additions were counters, yet the identical path produced zero notifications on one boot and forty-eight on the next. Discovery depth also differs from entry 66, where `att_attributes` was 12 and the operator typed a full sentence, against 6 now with `hid_cccd_count: 1`, which is fewer CCCDs than a keyboard with four report characteristics should expose. Neither difference reproduces reliably and neither cause is recorded, so both are carried forward as open rather than attributed to a change that was not made. Build PASS after the counters, deployment PASS with the image written at 0x20000, and the operator's report of characters on the glass is the acceptance. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 68 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds sixty-nine entries against the hundred allowed.

#### Next Steps:

The interaction loop is closed and the next agent should treat the terminal as live rather than as a fault to diagnose, but four items should be read before writing code into it. First, nothing in the keyboard path was changed while it started working and discovery is shallower now than at entry 66, so a recurrence of silence is a real possibility and the first move then is to compare `att_attributes` and `hid_cccd_count` against the numbers recorded here rather than to add another layer. Second, the line editor does not exist: backspace is not handled by any consumer, newline does not submit to the shell, and escape sequences are dropped rather than executed, so programs that address the cursor will not draw correctly and the seat should be described as a scroll of lines rather than a terminal. Third, `att.rs` holds a 32-byte key ring that drops silently on overflow and is only now visible through `panel_keys_dropped`, so a burst that outruns the reader loses keystrokes and the counter is the only witness. Fourth, the new counters are reachable through the `ble` tool and not through `/proc/net/rns`, which is the same accounting gap entries 65 and 66 left open and is now larger by six fields. Beyond those, the queue is unchanged: the Reticulum shell is unblocked with two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/att.rs
- kernel/src/drivers/ble.rs
- kernel/src/drivers/ble_hci.rs
- userland/apps/src/bin/ble.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 70 COMMIT Unreleased 2026-12-11T23:58:41-07:00

#### Coming From:

Unreleased 41e4019

#### Purpose:

Teach `espflash.toml` about the USB identity this board actually enumerates as, so `cargo espflash` finds the port without an explicit `--port`.

#### Outcome:

The board presents as `303a:1001`, the ESP32-S3's native USB-Serial-JTAG peripheral, while `espflash.toml` named only `1a86:55d3`, the CH343 bridge. Reading espflash 3.3.0's own source settled why that mattered: `usb_device` is a `Vec<UsbDevice>` matched by exact `vid == vid && pid == pid` equality and chained with a built-in `KNOWN_DEVICES` list that carries only CP210x and CH340, so neither identity was known and the single configured entry covered only one of the board's two ports. The fix names both rather than replacing one with the other, because the CH343 entry is what makes the UART port work and swapping it would trade one blind port for another. Verification was measured instead of inferred: `espflash board-info` with no `--port` reported `Serial port: '/dev/ttyACM0'`, `esp32s3 (revision v0.2)`, `16MB`, `MAC 7c:0c:5f:4a:2b:94`, and an A/B run of the unchanged config copied into a scratch directory failed with `espflash::dialoguer_error: IO error: not a terminal`, which is espflash falling through to an interactive port prompt because it recognised nothing. So the added entry is what moved the tool from "no idea which port" to "this port". One behaviour is worth recording because it cost time and will cost it again: `espflash board-info` leaves the board in a state where the console is silent, and neither clearing nor asserting DTR brought it back, while the chip itself answered normally to espflash and to esptool; a hard reset restored a clean boot with the shell prompt, the SSH host key loaded from NVS at `0x0000_A000`, and a DHCP address of `10.10.0.32`, after which `uptime` and `ble conn` both responded and the keyboard reconnected by itself at handle `0x0001`. One earlier capture during that recovery showed a register dump, but the following boot was clean and the fault did not recur, so it is noted and not explained. Two limits on the claim being made: there is no `lsusb` capture from before the cable was changed, so this records what the board enumerates as now rather than asserting the cable caused the change, and the README still describes the console as UART0 over the CH343 with the `uart` feature when `kernel/Cargo.toml` sets `esp-println` to `jtag-serial`, which is a separate documentation inaccuracy left alone here. No source was compiled, nothing was flashed, and the operator has not yet run the tool, so all three status stages are not applicable to this cycle. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 69 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds seventy entries against the hundred allowed.

#### Next Steps:

`cargo espflash flash` should now locate the board on either port without `--port`, and the operator should confirm that directly since the tool has not been run by them and its success is the only test that closes this cycle. Two follow-ons belong to whoever picks this up. The README's console paragraph is wrong for this fork and should be corrected in its own documentation cycle, since `jtag-serial` is the transport actually compiled and a reader following the README would look for a CH343 that is not carrying the console. And the silent-console state after a flash-stub reset is a real operational nuisance distinct from any firmware fault: the chip answers espflash and esptool while the running app says nothing, so the recovery is a hard reset rather than a reflash, and that is worth writing down where the next agent will see it before concluding the image is bad. Beyond that the queue is unchanged from entry 69: the unreproducible notification difference with shallower discovery than entry 66, no line editor, the 32-byte key ring that drops silently, counters reachable through `ble hci` but not `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential at `a5d0161`.

#### Files Modified:

- espflash.toml

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 71 COMMIT Unreleased 2026-12-12T00:21:24-07:00

#### Coming From:

Unreleased c6b2708

#### Purpose:

Give the prompt a green colour and derive its hostname from `/etc/hostname` with bash's `\h` rule instead of a hardcoded string, on both the UART console and the panel.

#### Outcome:

The operator reported the result perfect after confirming both the colour and the shortened name on the glass. The prompt had been lying about the machine: `/etc/hostname` held `esp32s3` while both shells printed a hardcoded `EspressoOS`, and they disagreed with each other as well, with the kernel shell writing `user@EspressoOS:` and the userland shell writing `EspressoOS:`. Both now read `/etc/hostname` and apply the rule bash actually uses, which is that `\h` is the hostname up to the first dot rather than an arbitrary truncation -- the mechanism that makes `web01.prod.example.com` appear as `web01`. The two implementations are separate because the shells are separate: `sh.rs` opens and reads the file with the `libc` syscalls it already uses for `/etc/profile`, and `kernel/src/shell/mod.rs` uses the kernel `vfs`, each falling back to `esp32s3` when the file is missing or empty rather than printing nothing. The hostname itself stays `esp32s3` on the operator's instruction after a brief experiment with `espnode`: the board's identity is the chip family, and inventing a second name for the same thing is what the prompt was already doing wrong, so the creation default in `main.rs` was returned to `esp32s3` and the board's `/etc/hostname` written to match. Colour on the panel was real work rather than a constant, because the byte stream a shell emits for a prompt is `ESC[32m` and the panel previously dropped every control character, which would have lost the escape and drawn the literal text `[32m` on the glass. `panelterm.rs` therefore gained a per-cell colour plane beside the scroll ring, one byte per cell indexing a small palette, because a prompt is green and the text typed after it is not and those share a row. It also gained an escape parser with SGR colour, `ESC[K` erase-to-end and `ESC[D` and `ESC[C` cursor movement, with the parser state held in statics across `feed()` calls because the session ring hands over bytes in chunks and a sequence can be split anywhere. That parser fixed a defect nobody had reported: the userland shell redraws its input line on every keystroke with a carriage return, the prompt, the text and `ESC[K`, and the old renderer dropped the ESC while drawing `[K` as two glyphs, so the panel was showing literal `[K` after every character typed; carriage return is now a genuine column reset, which is what makes the redraw overwrite a line instead of appending to it. `st7789.rs` grew `draw_text_row_coloured`, which takes an optional per-cell foreground and leaves `draw_text_row` as a wrapper, so the one-colour callers across the driver are untouched. Verified on hardware after a reflash: the raw UART bytes on a bare newline are `\x1b[32mesp32s3:~$ \x1b[0m`, `/etc/hostname` reads `esp32s3`, and `ble panel` reports the panel task running with the keyboard connected, the operator having typed into it during the check. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 70 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds seventy-one entries against the hundred allowed.

#### Next Steps:

The prompt is now derived from the machine's own name, which means the remaining cosmetic work on it is layout rather than truth: at 24 columns a prompt of `esp32s3:~$ ` leaves ten characters for the path before wrapping, so a deep directory will wrap on the panel where it would not on a serial terminal, and a path abbreviation rule is the next thing worth deciding if that proves annoying. The escape parser is deliberately a subset -- SGR colour, erase-to-end, and single-step cursor moves -- and it silently ignores everything else, so a program that clears the screen, saves and restores the cursor, or addresses absolute positions will not draw correctly and this should be treated as a scroll of lines rather than a terminal until one of those is needed and scoped. Two known-wrong renderings follow from that limit and are worth naming before they are mistaken for new bugs: a long line wraps rather than scrolling within its row, and `\t` is dropped rather than expanded to stops. Beyond the prompt the queue is unchanged from entry 69: the unreproducible notification difference with shallower discovery than entry 66, no line editor, the 32-byte key ring in `att.rs` that drops silently, the HCI and ATT counters reachable through `ble hci` but not `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential at `a5d0161`. The boot-log replay the operator raised and then deferred remains deferred and is not in progress.

#### Files Modified:

- kernel/src/drivers/panelterm.rs
- kernel/src/drivers/st7789.rs
- kernel/src/main.rs
- kernel/src/shell/mod.rs
- userland/apps/src/bin/sh.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 72 COMMIT Unreleased 2026-12-12T00:31:11-07:00

#### Coming From:

Unreleased de44419

#### Purpose:

Make every glyph the panel can draw inspectable, both the subset committed to the table and the whole Lumen face as it would rasterise, so a welcome message can be designed against what the hardware can actually render.

#### Outcome:

`tools/font_sheet.py` renders two sheets, both generated rather than drawn by hand because a reference sheet that disagrees with the driver is worse than none. The first reads `kernel/src/drivers/font_lumen.rs` and parses it, taking the cell height, the cell width and each codepoint from the file itself -- from `FONT_CELL_H`, `FONT_CELL_W` and the `/* 0xNN */` comment on each glyph's line -- rather than restating them, so the sheet cannot drift from the table. It shows all 95 committed glyphs labelled by codepoint and name, plus a strip at one dot per pixel in 24 columns, which is the panel's real column count; that strip is the legibility check, and it is the reason the sheet answers "can a person read this?" as well as "what shape is it?". The second sheet takes the typeface at `/tmp/lumen.ttf`, checks it against the digest recorded in `font_lumen.rs` -- `91b8bc1327b7b0b060a520c0c6debcc14dd47227a2a160a28301f1829947dd4c`, a match -- and rasterises all 169 codepoints at em 10, wght 900, ROND 0, the settings `mkfont.py` uses, so what it shows is what would appear if a codepoint were added rather than an idealised rendering. The face carries 95 ASCII plus a degree sign, 51 Latin-1 letters, 7 Central European letters, 7 combining marks, and 8 symbols being a bullet, an ellipsis, four arrows, a star and a heart. Three findings came out of the second sheet and the operator ruled on all of them: five accented capitals -- A-diaeresis, E-diaeresis, I-diaeresis, O-diaeresis and U-diaeresis -- rasterise identically to their base letter because the diaeresis sits above cap height and the cell is ten rows with the baseline at eight, which is the dangerous class of failure since the glyph renders, looks correct alone, and silently says the wrong letter; the symbols reduce to unrecognisable blobs at five by seven, with the star and the heart indistinguishable from each other; and the combining marks render empty in isolation because they are zero-width and the driver has no composition mechanism. The finding is detected rather than eyeballed: `fidelity_losses` compares every precomposed glyph against its decomposition base and reports those that rasterise identically, which is what produced the count of five, and the sheet outlines them in red. A licence question was settled from the font's own metadata rather than from the comment in our source: the name table records the SIL Open Font License 1.1 with copyright held by The Lumen Project Authors, `fsType` is 0 meaning installable embedding with no restriction, and no Reserved Font Name is declared, so modification and redistribution of a changed version are permitted with the notice travelling alongside; `THIRD_PARTY.md` already carries the full licence text and the source digest, and OFL imposes nothing on the host software, so the kernel's GPLv3 is unaffected. The operator accepted the 95 committed glyphs as correct as they stand and ruled the remaining codepoints acceptable, to be revisited if they come up in use, so no glyph was changed and `mkfont.py` was not re-run. Both PNGs are written under `ci-artifacts/`, which is gitignored, and only the generator is committed, which is the arrangement core.md asks for with generated artifacts produced by deterministic scripts under `tools`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 71 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds seventy-two entries against the hundred allowed.

#### Next Steps:

The glyph inventory is settled and the welcome message is the next piece of work, and the sheets narrow what it can be rather than just describing it. Uppercase and digits are the strong glyphs; lowercase is cramped at this size, with `r`, `s`, `t`, `f` and `k` the weakest; there are no box-drawing characters and no block elements, so frames must be built from hyphen, pipe and plus, with slash and backslash available as true diagonals. The operator raised adding glyphs for drawing, and the shipped table is already a Modified Version of the face in the OFL's sense, so drawing glyphs of our own invention sit on established ground: they are new artwork rather than a modification of Lumen, they need no permission from anyone, and they belong in a separate table with their own provenance record rather than in the generated one, because `font_lumen.rs` is regenerated wholesale by `mkfont.py` and anything hand-added to it is destroyed on the next run and flagged by `--check` in the meantime. That boundary is the decision this cycle leaves open: whether drawing glyphs live in a hand-authored table addressed above 0x7E, which keeps the generated table reproducible, or whether the generator learns to emit them, which keeps one table but means the artwork is described in the tool rather than drawn. Beyond the welcome message the queue is unchanged from entry 71: the unreproducible notification difference with shallower discovery than entry 66, no line editor, the 32-byte key ring in `att.rs` that drops silently, the counters reachable through `ble hci` but not `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential at `a5d0161`.

#### Files Modified:

- tools/font_sheet.py

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 73 COMMIT Unreleased 2026-12-12T00:44:43-07:00

#### Coming From:

Unreleased 576103c

#### Purpose:

Integrate the U+2500 box-drawing glyphs into the panel as real Unicode codepoints and use them to draw a welcome banner on seat0.

#### Outcome:

The banner draws on the glass and the operator confirmed it looks good, and the frame joins continuously across all 24 columns, which is the whole reason the second table exists. The glyphs became a generated table, `kernel/src/drivers/font_box.rs`, emitted by `tools/box_glyphs.py --emit-rust` from the same artwork the operator approved, carrying a header that records why it is separate from Lumen: the face's text glyphs keep their ink inside columns 1 to 5 and leave columns 0 and 6 as side bearing, so a rule built from them is dashed five dots on and two off, while every box glyph is full bleed and reaches both cell edges. Alongside it sits `--banner`, which parses `WELCOME` out of `panelterm.rs` and renders it with the real tables, following the same rule `font_sheet.py` uses for the glyph sheet: a preview that disagreed with what ships would be a picture of something that does not exist. The display path had to widen, and that was the substantial part. A cell now holds a codepoint rather than a byte, so `Line` became `[u16; GRID_COLS]` and `feed()` decodes UTF-8 with state held in statics, because a three-byte sequence can arrive split across the session ring's chunks just as an escape sequence can. The decoder rejects rather than guesses -- a continuation byte with no lead, a lead where a continuation belonged, or a codepoint outside the BMP all yield `?` and reset -- on the same argument the escape parser makes, that a wrong character is worse than an obviously wrong one. `st7789` grew `glyph_cp` and `draw_text_row_cp` as the codepoint-based core, with the existing byte entry point converting into it, so the ruler and the status rows kept calling exactly what they called before and the widening cost them nothing; `glyph_cp` scans the box table linearly, which is right for 41 entries and only reachable by codepoints a text line rarely carries. The banner itself goes through `feed()` rather than onto the grid directly, so it becomes ordinary scrollback with the shell's prompt beneath it; painting it straight onto the grid would have been overwritten by the first line the shell printed. One diagnostic was added that this cycle had earned: `ble panel` now appends the visible ring as text, and reading it is what proved the banner correct. Until then the panel was write-only from outside, its state reported only as counters, so every question about what had actually been drawn had to be answered by a person looking at the glass -- a poor loop for debugging a display and the reason the dump exists. Verified by reading that dump after a flash: the frame, the `├───┤` divider and the four text rows all appear, `panel_head` is 11 being ten banner lines plus the prompt, and the box characters are present as characters. One cosmetic consequence is recorded but not fixed: the userland shell prints its own `--- EspressoOS Shell (Userland) ---` line on start, which now duplicates the banner and wraps at 24 columns, so its tail is pushed onto a second row. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 72 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds seventy-three entries against the hundred allowed.

#### Next Steps:

The panel can now draw frames and text together, which was the blocker for anything laid out rather than scrolled, so the welcome screen can be designed for real instead of sketched. Three things are worth deciding before the next layer. The shell's own startup line duplicates the banner and wraps, so either it is suppressed when the session is the panel or the banner shrinks; suppressing it is the cleaner fix because a seat's greeting should come from the seat. The heavy and double sets ship untested visually -- the operator approved the reference sheet, which covered them, but only the light rules are on the glass, and heavy does not share a centre line with light, so mixing the two in one frame will look wrong in a way that has not been seen yet. And the banner currently says `ready` unconditionally, which is true at the moment it is drawn and may not stay true; a banner that reports `wifi` before DHCP has answered is a small lie of the kind this project has been careful to avoid elsewhere. Beyond the display the queue is unchanged from entry 72: the unreproducible notification difference with shallower discovery than entry 66, no line editor, the 32-byte key ring in `att.rs` that drops silently, the counters reachable through `ble hci` and `ble panel` but not `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential at `a5d0161`.

#### Files Modified:

- kernel/src/drivers/font_box.rs
- kernel/src/drivers/mod.rs
- kernel/src/drivers/panelterm.rs
- kernel/src/drivers/st7789.rs
- tools/box_glyphs.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 74 COMMIT Unreleased 2026-12-12T01:24:12-07:00

#### Coming From:

Unreleased 319b678

#### Purpose:

Bring up the panel backlight on PWM as a way to exercise the previously untested LEDC driver, on the way to driving the board's addressable RGB bead.

#### Outcome:

The cycle failed: PWM is not working, and the cycle is recorded as a failure rather than carried forward as progress. Six genuine defects were found and fixed in `kernel/src/drivers/pwm.rs`, every one verified against the esp32s3 PAC and esp-hal rather than from memory, and the driver still does not drive a pin. The defects, in the order they surfaced because each hid the next: the duty register was written at `0x04`, which is HPOINT, where duty actually lives at `0x08`; `para_up` (bit 25) was never set, so the clock divisor and the duty resolution never latched and duty_res stayed at its reset value of zero, a range of two against a duty written for a range of 1024; the LEDC peripheral clock was never enabled at all, so `SYSTEM_PERIP_CLK_EN0` bit 11 being clear meant every LEDC register write was silently discarded and the block read back its reset values while `pwm status` reported the channel ENABLED; `LEDC_LS_SIG_OUT0_IDX` was 45, which belongs to a different SoC, where the ESP32-S3's own table gives `LEDC_LS_SIG0 = 73`, confirmed by reading the `OutputSignal` enum in esp-hal's `soc/esp32s3/gpio.rs`; `tick_sel` (bit 24) was set, which selects REF_TICK at 1 MHz over the APB source the global config had just selected, turning a requested 5 kHz into roughly 0.24 Hz; and the pad's IO_MUX was never parked on the GPIO function, which `gpio.rs` has always done and this driver did not. After all six, the register readback is entirely correct -- duty `0x00003ff0` at 100%, conf0 `0x00000004` with sig_out_en set, conf1 `0xc0100400` latched, timer0 `0x0000fa09` showing APB with divisor 15.625 and duty_res 9 for 5 kHz, out_sel `0x0049` being 73 -- and the pad reads low. The fault is therefore isolated to the handoff between the LEDC peripheral and the GPIO matrix, and its cause is not known. What is known is the boundary: the same pad driven through the GPIO driver works, with `gpio write 46 0` followed by `gpio read 46` reporting 0 and the same pair reporting 1, so the pad, the IO_MUX and output enable are all sound and only the LEDC signal fails to arrive. That also means the operator's actual request is already satisfied without code: the backlight can be turned fully on and off with `gpio write 46 0` and `gpio write 46 1`, demonstrated on hardware during this cycle. Two further faults were observed and are not fixed. `pwm disable` panics: the kernel printed a register dump and the USB port dropped, twice, requiring a physical power cycle to recover, and the cause was never diagnosed. And the backlight now has two owners, `st7789::set_backlight` through esp-hal and `pwm` through LEDC, so whichever wrote last wins and a reboot hands the pin back to the GPIO path. The diagnostic that made the later faults visible at all was adding register readback to `pwm status`, including a pad-level read through the input path; without it the first two fixes were invisible and the later three undiagnosable, and adding it before the first flash rather than after the second would have saved several cycles. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 73 are untouched, validated this entry as six sections in canonical order with single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified and allowed Status values, and confirmed the log holds seventy-four entries against the hundred allowed.

#### Next Steps:

The RGB bead is the actual goal and it has not been started; the backlight was only ever a way to exercise the LEDC driver, so the next agent should go to the bead rather than continuing this archaeology. The bead is addressable WS2812-class and needs a bit-timed single-wire protocol of roughly 0.4 us and 0.8 us pulses with a long low reset, which PWM cannot express at any duty cycle; it is driven from GPIO38 per the Waveshare wiki, and that pin is unused everywhere in the kernel today, so it is free. RMT is the peripheral for it and the operator chose it explicitly; `esp-hal` 0.23 has RMT and the `unstable` feature is already enabled in `kernel/Cargo.toml`, but nothing in the tree has ever touched that peripheral, so it is new driver work and should be treated as such. On the backlight, do not resume the LEDC route without a specific hypothesis to test: six fixes are in and the signal still does not reach the pad, so a seventh attempt at register values is a guess. If dimming becomes a requirement the cheaper path is esp-hal's own LEDC driver, which would also settle whether the fault is this register code or something about the peripheral on this part, at the cost of restructuring for peripheral ownership. Three items must not be lost in the handoff. `pwm disable` panics and drops the USB port, so any test sequence that includes it will cost a physical power cycle; until it is fixed, use a reboot to release a channel. The backlight has two owners, so a change to one that appears to do nothing may simply have been overwritten by the other. And `pwm status` now prints register readback including pad level, which is the only reason any of this cycle was diagnosable and should be kept. The queue behind that is unchanged from entry 73: the shell's startup line duplicating the welcome banner, the heavy and double box sets never seen on glass, the banner asserting `ready` unconditionally, the unreproducible notification difference with shallower discovery than entry 66, no line editor, the 32-byte key ring in `att.rs`, counters absent from `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential at `a5d0161`.

#### Files Modified:

- kernel/src/drivers/pwm.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: FAIL

---

## 75 COMMIT Unreleased 2026-12-12T01:34:19-07:00

#### Coming From:

Unreleased 85b1db1

#### Purpose:

Bring the reference's board records into line with the Waveshare ESP32-S3-LCD-1.47B the project has run on since entry 54, and record the RGB bead's wiring and timing from primary sources before any driver is written for it.

#### Outcome:

`.ai/core-reference.md` described the Arduino Nano ESP32 and its carrier in every board record twenty-one entries after the board was replaced, and it named GPIO 38 as the shared SPI MOSI on the same day entry 74 planned to drive the RGB bead from it, so the record behind the next cycle's only hardware fact said the wrong thing. The sources are Waveshare's schematic for the board, its wiki page, its demo package, Worldsemi's WS2812B datasheet V5 and Xinglight's datasheet for the XL-0807RGBC-WS2812B, each recorded in the records with its URL and sha256, plus the ESP32-S3 datasheet v1.6 for the strapping pins. BRD-001 now holds the board's GPIO allocation and header, and records that GPIO 0, 45 and 46 are strapping pins carrying the BOOT button, the LCD's MOSI and the backlight. BRD-002 now holds the ST7789 pins and the backlight circuit, an SI2302 low-side switch gated by GPIO 46 with a 10 kOhm pull-down, so the backlight is active-high and dark from reset. It also records that Waveshare's own ESP-IDF example drives that pad from LEDC at 4 kHz, which places entry 74's failure in this project's LEDC register code rather than in the board. BRD-003 now describes the TF slot as wired for 4-bit SD with pull-ups and run here in SPI mode. BRD-004 now records the direct USB wiring with no bridge fitted, and narrows its claim that espflash cannot connect, because entry 70 measured `espflash board-info` connecting. BRD-005 moves the bus to GPIO 4 and 5 and records the onboard QMI8658 on GPIO 47 and 48, which shows that entry 55's caution about GPIO 10 and 11 was unnecessary. DEV-001 now covers the ST7789 module, which has no read line. The new BRD-006, left SOURCED because nothing has driven GPIO 38, records the bead as one pixel on 3V3 with a 10 kOhm pull-up on DIN, GRB order with the most significant bit first, the V5 code windows and a latch after more than 280 us low. Three facts in it shape the RMT driver. The bead runs at 3.3 V, below the minimum supply both datasheets give, which is Waveshare's design rather than a project limit. The pull-up means the RMT must idle low and hold low past the reset time before the first frame. And the demo's 300 ns low time for a 1 code lies outside the V5 window, so the demo is a wiring reference and not a timing reference. API-011 was also revised although it was outside the approved list, because it stated that MCU_SEL 0 with OUT_SEL 128 drives a pad, which entry 61 disproved and `kernel/src/drivers/gpio.rs` already contradicts, and the RMT output will be routed through that same matrix. The topic catalog, routing table, fast index and maintenance note were updated to match, and the index and the 77 records agree in order. Each new or revised record parses as YAML on its own. Seven older records, SSH-005, RNS-015 to RNS-019 and TOL-007, do not parse because of stray quote lines and unescaped quotes left by earlier cycles; they were left untouched and are not a defect of this cycle. Three findings were left alone because they lie outside this cycle: TOL-001 still says espflash cannot drive the native port, against entry 70's measurement; `kernel/src/drivers/panel.rs`, the SSD1351 driver, is still declared and has no caller; and `.ai/core.md` still names the Arduino Nano ESP32 and the T Watch Ultra, which is reported to the operator and not edited, because that file is restricted. No source was changed, built or flashed. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 74 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, Files Modified of None, allowed Status values, and seventy-five entries against the hundred allowed.

#### Next Steps:

The RMT driver for the bead on GPIO 38 is the approved next cycle and BRD-006 is its reference. Start by reading the RMT transmit API in the esp-hal 0.23 source in the local cargo registry, then place every pulse inside the V5 windows, idle the line low and lead with more than 280 us of low. Add a status readout of the channel's configuration before the first flash, as entry 74 learned. Expose the bead through the devfs and ioctl convention with an `led` userland tool listed in `kernel/build.rs`, and move BRD-006 to VERIFIED when the operator confirms a colour by eye. The LEDC backlight stays parked until there is a hypothesis to test, and BRD-002 now supplies a reference to compare against: Waveshare's ESP-IDF configuration of a low-speed channel at 4 kHz with 13-bit duty on the same pad. TOL-001's espflash claim, the dead `panel.rs`, and the seven unparseable reference records are candidates for a cleanup cycle. Behind them the queue is unchanged from entry 74: `pwm disable` panics, the backlight has two owners, the shell's startup line duplicates the banner, the heavy and double box sets have never been seen on the panel, the banner asserts `ready` unconditionally, there is no line editor, the 32-byte key ring in `att.rs` drops keys silently, the counters are absent from `/proc/net/rns`, the Reticulum shell has two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 76 COMMIT Unreleased 2026-12-12T03:02:00-07:00

#### Coming From:

Unreleased 2bb3ad5

#### Purpose:

Drive the onboard RGB bead on GPIO 38 from RMT channel 0 and expose it through devfs and an `led` userland tool, so the first RMT output in this kernel is confirmed by eye and BRD-006 can move to VERIFIED.

#### Outcome:

The bead works and BRD-006 is VERIFIED, with one correction to it: the fitted bead takes its colour bytes red, green, blue, not the green, red, blue of the Worldsemi V5 sheet and Espressif's led_strip WS2812 model. The new `kernel/src/drivers/rgb.rs` builds esp-hal 0.23.1's `Rmt` at 80 MHz from APB with a channel divider of 1, so a tick is 12.5 ns, and sends each colour as one 26-entry frame of a 350 us low lead, 24 data bits at T0H 300 ns, T0L 800 ns, T1H 800 ns and T1L 800 ns, and a 350 us low tail ending in the zero length that stops the transmitter, every interval placed mid-window because the bead runs at 3.3 V. The channel idles low because R21 pulls DIN high until the RMT claims the pin. The kernel mutex is held only to take the channel out and put it back, so interrupts are not masked for the roughly 0.74 ms a frame takes. `init` sends one black frame, so a failure at boot means the RMT path itself did not complete a frame. The device is `/dev/rgb0`, with ioctls 0x5201 to set a 0x00RRGGBB colour, 0x5202 to read it back and 0x5203 for off, plus the text verbs `set RRGGBB` and `off`; `userland/apps/src/bin/led.rs` wraps them as `led <r> <g> <b>`, `led #RRGGBB`, `led off`, `led get` and `led status`, and is listed in `kernel/build.rs`. `led status` prints the driver counters and reads back the RMT, SYSTEM, GPIO-matrix and IO_MUX registers next to the value each should hold, as entry 74 asked for before a first flash. Reading GPIO and IO_MUX required `esp32s3 = "=0.30.0"` as a direct dependency in `kernel/Cargo.toml`, because esp-hal keeps `peripherals::GPIO` private; the pin to the version esp-hal already resolves adds one line to `Cargo.lock` and no second copy of the crate. The build used esp-16.1.0_20260609 as the xtensa GCC, because the esp-13.2.0_20240530 directory TOL-006 named is no longer installed, so TOL-006 now names the path pattern instead of one version. The final image is 2515648 bytes, 59.98 percent of the 4 MB slot, sha256 `4e19472e241a9cf9bd104a58e8c0e5818db63818dc003fc254999c983daa7c4c`, written by esptool at 0x20000 with a verified hash. After boot the readout showed the black frame complete with one frame and no errors, `rmt_clk_en` 1, `sclk_sel` 1, `div_cnt` 1, idle output enabled at level 0, the transmitter's read address at 26, GPIO 38 routed to `RMT_SIG_0` as `out_sel` 81 with output enabled, IO_MUX function 1, and the pad low at idle. The first image sent green first, and the operator reported that `led 255 0 0`, which put `00 FF 00` on the wire, lit the bead solid green; `led 0 255 0`, putting `FF 00 00` on the wire, then lit it red, which shows the bead reads its first byte as red. Waveshare's demos could not have shown the swap, because both cycle a colour table through a GRB encoder and never display a named colour. The driver now holds the order in an `ORDER` constant set to RGB, and `led status` prints it. With the rebuilt image the operator confirmed red, green, blue, white, a dim magenta at 20 0 20 and off, each by eye. That confirms the timing works at 3.3 V on this unit; it is not a measurement of the bead's thresholds, which were not probed. One limit remains in the driver: esp-hal's `SingleShotTxTransaction::wait` spins with no timeout, so a frame that never completed would hang the caller until the 10 s RTC watchdog reset the board, and that is the one failure the counters cannot record. During the cycle the operator rewired the board and it re-enumerated from `/dev/ttyACM0` to `/dev/ttyACM1`, identified as the same unit by MAC `7c:0c:5f:4a:2b:94`. A console opened on `ttyACM0` during that reset captured an `IllegalInstruction` register dump with PC `0x42088e11` and every address register zero. The next boot and every boot after it were clean, so the dump is noted and not explained. In `.ai/core-reference.md`, BRD-006 is moved to VERIFIED with the byte-order finding and its evidence, its fast-index line and the section-7 SOURCED note are updated, and TOL-006 is revised for the GCC version; the index and the 77 records still agree in order, and both revised records parse as YAML. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 75 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and seventy-six entries against the hundred allowed.

#### Next Steps:

The RMT path is now a confirmed reference for this kernel: a peripheral claimed through esp-hal with its clock gated on by the driver, its output routed through the GPIO matrix, and its configuration read back through the PAC. That makes it the comparison to make against the parked LEDC backlight, whose own-register configuration entry 74 left failing to reach GPIO 46, alongside the Waveshare ESP-IDF configuration BRD-002 records. If the unbounded `wait` is ever observed to hang, bound it by polling the channel's done flag against a tick deadline rather than calling `wait`. The `IllegalInstruction` dump has not recurred; if it does, resolve its PC against the ELF of the image then on the board before guessing at a cause. Otherwise the queue is unchanged from entry 75: TOL-001's espflash claim, the dead `panel.rs` and the seven unparseable reference records are candidates for a cleanup cycle, then `pwm disable` panics, the backlight has two owners, the shell's startup line duplicates the banner, the heavy and double box sets have never been seen on the panel, the banner asserts `ready` unconditionally, there is no line editor, the 32-byte key ring in `att.rs` drops keys silently, the counters are absent from `/proc/net/rns`, the Reticulum shell has two open questions, the SSH reconnect floor is unexplained, the espfs corruption from entry 59 is unexplained, and the compiled credential at `a5d0161` awaits the operator's decision.

#### Files Modified:

- kernel/src/drivers/rgb.rs
- kernel/src/drivers/mod.rs
- kernel/src/vfs/devfs.rs
- kernel/src/main.rs
- kernel/build.rs
- kernel/Cargo.toml
- Cargo.lock
- userland/apps/src/bin/led.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 77 COMMIT Unreleased 2026-12-12T03:11:53-07:00

#### Coming From:

Unreleased e3b5c75

#### Purpose:

Choose by eye the set of colours the RGB bead can show as status indications that a user names reliably when the bead is seen alone, and fix their values in the repository.

#### Outcome:

The operator accepted seven status colours, red at 255 0 0, green at 0 255 0, blue at 0 0 255, yellow at 255 210 0, cyan at 0 255 255, magenta at 255 0 255 and white at 255 255 255, as the project's palette from here on. Seven is the number of hues that are named reliably on a single isolated indicator: orange, amber, purple and pink are told apart only beside a reference, which a status light never has, and brightness cannot carry meaning because it depends on ambient light, so neither was offered. The colours were shown with no firmware change by a host script typing `led <r> <g> <b>` at the console for 1 s each, ten loops at a time, against the image from entry 76. Yellow was the only colour adjusted: the first run sent 255 160 0, which the operator reported as too orange, and the run at 255 210 0 was accepted, which matches BRD-006's warning that mixed colours on this 3.3 V bead must be tuned on the unit rather than taken from a table. The script is committed as `tools/led_palette.py`, which holds the palette as the one source of its values and can cycle it, hold one colour with `--show` and print it with `--list`; it opens the port with raw termios and never touches DTR, as `tools/sd_console_soak.py` does, and picks the first `/dev/ttyACM*` because the board moved from `ttyACM1` back to `ttyACM0` during this cycle. One run of the committed tool cycled all seven colours and left the bead off, read back as `#000000`. BRD-006 in `.ai/core-reference.md` now records the yellow tuning, the palette and where it is held; it still parses as YAML and the index and the 77 records still agree in order. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 76 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and seventy-seven entries against the hundred allowed.

#### Next Steps:

The palette is for a kernel-side status layer, which is the next cycle to propose: a table of named system states, each mapped to one palette colour and one pattern from solid, a slow blink near 1 Hz, a fast blink near 4 Hz and a slow breathe, driven by a kernel timer over `drivers::rgb::set` with a priority rule so a fault overrides a background state, and a `led state <name>` command to force one for testing. The kernel's values should be copied from `tools/led_palette.py` and the two kept in step. Red and green must not be the only difference between any two states, because red-green colour deficiency is common, so the important states also differ by pattern. The operator has to supply, or approve a draft of, which states the light reports before the plan is written. The rest of the queue is unchanged from entry 76.

#### Files Modified:

- tools/led_palette.py

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---

## 78 COMMIT Unreleased 2026-12-12T03:31:16-07:00

#### Coming From:

Unreleased f094fcc

#### Purpose:

Start a status heartbeat on the RGB bead at boot that flashes one palette colour per status bit every 10 s, wire its Wi-Fi and Bluetooth bits to the kernel's own state, and stop the inherited heartbeat from toggling header pin GPIO 2.

#### Outcome:

The heartbeat works as the operator specified it and was accepted on hardware, including after a power cycle. The new `kernel/src/drivers/statusled.rs` runs as the kernel task `statusled`, spawned in `kernel/src/main.rs` after the scheduler starts and only if `rgb::is_ready()`, and repeats a 10 s beat in which slot 0 flashes white at 0.00 s, slot 1 green at 0.50 s and slot 2 blue at 1.00 s, each lit for 0.25 s and dark for 0.25 s, followed by about 8.5 s dark. The operator chose that shape from two host-side previews that typed `led` commands at the console: 0.5 s solid slots first, then 0.25 s flashes, which were preferred. A clear bit leaves its slot dark rather than closing the gap, so each colour keeps its offset and the beat reads by position. Bit 0 is reserved for a general status not yet defined and is lit on every beat, so it doubles as proof that the kernel is scheduling the task. Bit 1 is lit when `wifi::status()` reports `Connected`, which `kernel/src/drivers/wifi.rs` sets only after DHCP assigns an address, so connecting, failed and down all leave it dark. Bit 2 is lit once `ble::init` has stored the BLE connector, recorded by a new `ENABLED` flag and `ble::is_enabled()` in `kernel/src/drivers/ble.rs`, because the connector itself is taken out of its mutex for every HCI exchange and would flicker. Bit 2 means the controller is up, not that a peer is connected, so nothing can turn it dark at runtime today, and `ble_hci::handle()` is the source if it should mean a connection instead. Beats are anchored to the first beat's start rather than chained, so they do not drift, and the task re-anchors if it falls more than a period behind. Waits yield to the scheduler as `sleep_ms` does, because this kernel has no timed sleep. In `kernel/src/drivers/rgb.rs` a manual colour from `/dev/rgb0` now goes through `set_manual`, which pauses the heartbeat and then retries `Busy` for up to 10 ms. The heartbeat's own frames go through `set_gated`, which checks the enable flag after taking the RMT channel, so a manual colour always ends up on the bead whichever frame wins the channel. The new ioctl `0x5204` and the text verb `heartbeat on|off` resume or stop the heartbeat. `led status` appends the heartbeat's state, beat count, current slot and each bit's live and last-beat value. `userland/apps/src/bin/led.rs` gains `led heartbeat on|off`, and its status buffer was raised to 2048 bytes for the longer readout. The upstream `heartbeat_task` had configured GPIO 2 as an output and toggled it every 500 ms; GPIO 2 is a header pin on this board (BRD-001), so it had been carrying a 1 Hz square wave since boot. The toggle and `LED_GPIO` were removed, and the task keeps its watchdog feed, deferred FAT frees and GNSS time offer at 500 ms. The build was clean with esp-16.1.0_20260609. The image is 2519008 bytes, 60.06 percent of the 4 MB slot, sha256 `2bb3808f4e6adae66a2b6c398fcdb2f4fc5991958700ff3065f8bff40d179a2a`, written by esptool at 0x20000 to `/dev/ttyACM0` with a verified hash. After boot `led status` showed the heartbeat running with all three bits lit, Wi-Fi `Connected` on `yogurt` at `10.10.0.32`, and 11 frames after two beats, consistent with Wi-Fi coming up during the first beat. `led 255 0 255` paused it mid-beat and the colour was still `#ff00ff` after a full period. `led heartbeat on` resumed it. GPIO 2's output bit read 0 on six `gpio status` samples 2.5 s apart, an interval the old toggle would have shown alternating. The operator confirmed the beat, the Wi-Fi bit going dark on `wifi disconnect`, the heartbeat starting by itself after a power cycle, and manual colour with resume, all by eye. BRD-001 now records the removed GPIO 2 toggle and BRD-006 records the heartbeat as the bead's default owner; both parse as YAML and the index and the 77 records still agree in order. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 77 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and seventy-eight entries against the hundred allowed.

#### Next Steps:

This is the handoff at the end of the 2026-12-12 session, and the board is running this entry's image with the heartbeat live. The open decision for the next session is what bit 0, the general status, should report, and whether bit 2 should mean a Bluetooth peer connected rather than the controller up. Each bit is one `lit` function in the `SLOTS` table of `kernel/src/drivers/statusled.rs`, and a new bit is a new slot. Its colour must come from `tools/led_palette.py`, and red and green must never be the only difference between two states. A pattern layer beyond the 0.25 s flash, such as blink rates or a fault override, was discussed in entry 77's Next Steps but not approved. The heartbeat busy-yields like every waiting task in this kernel, so a timed sleep in the scheduler would benefit it along with `sleep_ms` and the userland `sleep`. The port number alternates between `/dev/ttyACM0` and `/dev/ttyACM1` across resets and rewiring, so tools glob for it, and MAC `7c:0c:5f:4a:2b:94` identifies the board. The rest of the queue is unchanged from entry 76: the parked LEDC backlight, now with a working RMT reference to compare against; an unbounded RMT `wait`; the unexplained `IllegalInstruction` dump from entry 76; TOL-001's espflash claim; the dead `panel.rs`; the seven unparseable reference records; then the older items carried since entry 74. `.ai/core.md` still names the Arduino Nano ESP32 and the T Watch Ultra and duplicates workflow step 7; it is restricted and changes only at the operator's explicit request.

#### Files Modified:

- kernel/src/drivers/statusled.rs
- kernel/src/drivers/rgb.rs
- kernel/src/drivers/ble.rs
- kernel/src/drivers/mod.rs
- kernel/src/main.rs
- userland/apps/src/bin/led.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 79 COMMIT Unreleased 2026-12-12T08:36:33-07:00

#### Coming From:

Unreleased 946a26f

#### Purpose:

Repair the seven unparseable records in `.ai/core-reference.md`, remove the dead SSD1351 driver, and correct the espflash claim that `BRD-004` had already superseded.

#### Outcome:

The reference parses again and the dead driver is gone. Seven records in `.ai/core-reference.md` broke the section-5 YAML: `SSH-005`, `RNS-015`, `RNS-017` and `RNS-018` each ended their verification line without the closing quote, and `RNS-016`, `RNS-019` and `TOL-007` each carried a stray lone quote line after it; with those repaired a PyYAML load of all 77 records reports zero failures and the fast-lookup index still names the same 77 ids in the same order, so the file is machine-readable rather than only readable by eye. `TOL-001` was the espflash claim the log had flagged since entry 70: its index line and consequence said espflash cannot connect over the native USB port, which `BRD-004` now contradicts, so both now say espflash 3.3.0 connects for board-info over `303a:1001` but has not been confirmed to flash, leaving esptool the writer, and the stale clause in `BRD-004`'s own verification was corrected to match; `TOL-001` gained a revision note and `verified_date` 2026-12-12. The dead `kernel/src/drivers/panel.rs`, 387 lines of SSD1351 driver for the Nano carrier that left at entry 54, was removed along with its `pub mod panel;` declaration, and `DEV-001` records the removal; no live reference to the module remained. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc, `cargo build --release` finishing in 20.38 s with no kernel warnings beyond the userland size reports; there was no behavioural change to deploy, so Deployment and User Test are N/A. `.ai/core.md` was not changed.

#### Next Steps:

The status-light decision is the next hardware cycle and the operator asked for options first, so the immediate work is to draft candidate meanings for bit 0 and bit 2 in `kernel/src/drivers/statusled.rs` for approval before any code is written; behind that the queue is unchanged from entry 78: the parked LEDC backlight now has the working RMT path as a comparison, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, `pwm disable` panicking, the backlight's two owners, the shell startup line duplicating the banner, the heavy and double box sets never seen on glass, the banner asserting `ready` unconditionally, no line editor, the 32-byte `att.rs` key ring that drops keys silently, the BLE and ATT counters absent from `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential in history at `a5d0161`.

#### Files Modified:

- kernel/src/drivers/mod.rs
- kernel/src/drivers/panel.rs

#### Status:

- Build: PASS
- Deployment: N/A
- User Test: N/A

---

## 80 COMMIT Unreleased 2026-12-12T09:51:42-07:00

#### Coming From:

Unreleased d39665f

#### Purpose:

Find why a Reticulum client on the bench could watch telemetry arrive from the node but never get an answer to `ping`, and settle what the status heartbeat's blue slot should report.

#### Outcome:

The node answers again, and the cause was the Bluetooth keyboard watch, not Reticulum and not the network configuration. Wi-Fi and BLE share this chip's antenna, and the watch's scan never ended: `begin_watch_attempt` stored a window deadline in `NEXT_ATTEMPT_MS` but no code path expired an attempt, so from boot the radio scanned continuously, about eighteen advertising reports a second, waiting for a K06 that was not on the bench. Wi-Fi got the remaining airtime and dropped most of what was addressed to it: host-to-board ICMP lost 50 to 75 percent with round trips of 27 to 272 ms, a UDP probe delivered 15 of 50 datagrams at 100 ms spacing and then none at all, and only one of six Reticulum links ever reached ACTIVE because a lost LINKREQUEST is retried by nobody. The operator's own hypothesis, that the second host adapter was at fault, was half right and was measured rather than dismissed: with `wlp5s0` up delivery fell to between 0 and 30 percent, and turning it off improved the numbers without fixing them, which is what sent the search to the board's own radio. In `kernel/src/drivers/ble_hci.rs` an attempt now ends when its window expires, the window is 1 s of scanning every 15 s rather than 10 s on a 2 s retry with nothing stopping it, and `stop_scan` clears `SCANNING` when the disable is written instead of waiting for an acknowledgement that an earlier poll had already consumed, which is why `ble scanstop` used to report success while `ble scanstat` still said `scanning: yes` and the reports kept arriving; `ScanDisablePending` is gone. `watch_start` no longer issues HCI itself: `ble watch K06` ran the first attempt on the caller's stack, outside the net task where the esp-wifi runtime is live, and the board reset -- found while verifying this cycle and fixed here, the same hazard as `D-4`. Separately, `kernel/src/drivers/netdiag.rs` and `kernel/src/drivers/wifi.rs` now call `esp_wifi_set_ps(WIFI_PS_NONE)` through the blob after `controller.start()`, because esp-wifi defaults to `PowerSaveMode::Minimum` and its safe wrapper is compiled out when esp-wifi is built with `coex`, which this kernel is; `/proc/net/diag` reports the mode as `ps=`. That change was kept on measurement rather than on theory: with modem sleep left at the driver default and the scan already fixed, ICMP averaged 96 ms with a 176 ms maximum, and with the setter in place it averaged 9 to 12 ms with a 34 ms maximum. `kernel/src/drivers/statusled.rs` is documentation only: the operator settled the open question from entry 78 by leaving bit 0 as it is and confirming that bit 2 means the Bluetooth radio is on, not connected, paired or bonded, so nothing about a peer may feed that slot. After the final flash host-to-board ICMP lost 5 percent at 5.5 to 34 ms, UDP delivered 100 of 100 datagrams at 20 ms, 100 ms and 500 ms spacing, six of six links reached ACTIVE in 0.3 s, the watch's report rate fell from about 18 a second to 0.4, and `ble unwatch` froze the counter where it used to keep climbing; `ping` answered `pong` and a text message answered `espressonode received: telemetry` over DIRECT links with state DELIVERED, sent from a copy of the operator's own Sideband identity in a scratch directory. The operator then confirmed Sideband itself works. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`), linking against esp-13.2.0_20240530, plus 468 of 468 host tests; the image is 2520128 bytes, 60.08 percent of the 4 MB slot, sha256 `b1581a319fab93b749b724cf93b3a5c936628704f0b1a281456ecd58932baa62`, and espflash 3.3.0 flashed it at 0x20000 to `/dev/ttyACM1` reporting the app segment already matched the built image, so the board runs the artifact described here; the console moved from `ttyACM0` to `ttyACM1` when a deliberate crash test re-enumerated the port. Three defects were found and left alone rather than folded in: `rns announce` builds a packet and discards it, so `announces_built` reached 18 against `announces_tx` 2, which is what a client sees as a node that never re-announces; the peer key table in `kernel/src/drivers/rns/transport.rs` is RAM-only and filled only from announces, so after a reboot an allowlisted client that has not re-announced is refused silently with `lxmf_refused` climbing while `allow_refusals` stays at zero, which is the earlier phase of this same symptom; and `LINK_TABLE_LEN` is 4 with an expiry that requires `rx_packets > 0`, so links a client opened and abandoned are never reclaimed. The first two of those are cheap and certain. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 79 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty entries against the hundred allowed.

#### Next Steps:

The node is accepted and the radio is no longer the constraint, so the two certain defects should be fixed next: `trigger_announce` in `kernel/src/drivers/rns/mod.rs` must queue what it builds instead of discarding it, and the peer key table in `kernel/src/drivers/rns/transport.rs` needs to survive a reboot, either by persisting it beside the allow list or by learning the peer's signing key from the authenticated DIRECT link handshake that already carries it, so that an allowlisted client is not refused for not having re-announced. Behind those, `LINK_TABLE_LEN` should be sized or expired so abandoned links are reclaimed, and the queue is otherwise unchanged from entry 79: the parked LEDC backlight with the working RMT path as a comparison, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, `pwm disable` panicking, the backlight's two owners, the shell startup line duplicating the banner, the heavy and double box sets never seen on glass, the banner asserting `ready` unconditionally, no line editor, the 32-byte `att.rs` key ring that drops keys silently, the BLE and ATT counters absent from `/proc/net/rns`, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential in history at `a5d0161`. The port alternates between `/dev/ttyACM0` and `/dev/ttyACM1` across resets and re-enumeration, so tools must glob for it, and MAC `7c:0c:5f:4a:2b:94` identifies the board.

#### Files Modified:

- kernel/src/drivers/ble_hci.rs
- kernel/src/drivers/netdiag.rs
- kernel/src/drivers/statusled.rs
- kernel/src/drivers/wifi.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 81 COMMIT Unreleased 2026-12-12T10:20:58-07:00

#### Coming From:

Unreleased a366a75

#### Purpose:

Fix the three defects entry 80 named as cheap and certain: the manual announce that built a packet and discarded it, the peer key table that forgot every client on reboot, and the link table entries that never expired.

#### Outcome:

All three are fixed and the operator reports Sideband working perfectly. `trigger_announce` in `kernel/src/drivers/rns/mod.rs` built an announce with `announce_packet` and returned without queueing it, so `rns announce` printed success and put nothing on the wire; it now calls `transport::announce_now`, which is the only function that builds and queues, and that function returns the queued length so a refused build is reported as an error instead of a success with a printed excuse. On the board `announces_built` and `announces_tx` now agree, where they read 18 against 2, and a 167-byte announce was captured leaving `10.10.0.32:4242` addressed to the node's own destination. The peer key table was RAM-only and filled only by announces, so after a reboot an allowlisted client that had not re-announced was refused silently with `lxmf_refused` climbing while `allow_refusals` stayed at zero, which was the earlier phase of the same symptom entry 80 chased; it is now persisted as an `ERPK` record in NVS sector 5 at `0x0000_E000`, the first sector the project has not already assigned, written from the transport pump rather than where the key is learned, because that runs inside the announce handler and a flash erase there would stall the radio, and dirtied only when a key is new or changed so a client announcing every few seconds does not wear the sector. Load merges into the live table rather than overwriting it, because an announce can be heard before the first message asks for a key. Verified across two real reboots: a client that did not announce received `pong`, and the console logged `[rns] loaded 1 peer key from flash`. The link table held four entries and its expiry required `rx_packets > 0`, which meant a link that completed its handshake and then carried nothing was exactly the kind that never expired; a link that carried no application payload is now dropped after 120 s while one that carried payload keeps the 24-minute keepalive window, silence is measured from the later of the last receive and the last transmit so a link this node is answering on is not reaped mid-conversation, and eviction with four Active links takes the least recently heard instead of slot 0 blindly. The first criterion written for this was still wrong and the hardware said so: `rx_packets` counts the peer's keepalive, so an abandoned link looked used within a second, and a separate `data_in` counter was added for decrypted application payloads only, which `/proc/net/rns` now prints as a `data` field. Verified by opening four links and abandoning them without a LINKCLOSE, which reaped to `links_live: 0` after 140 s with the board continuously up, while a link that carried a ping was closed by the client itself at 52 s and the node logged `closed by peer` rather than reaping it. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, with no new warnings and 468 of 468 host tests; the image is 2522720 bytes, 60.15 percent of the 4 MB slot, sha256 `3d195058981644c2acfec2a0b3ef53527b6748723492a29bdd8bc9764e209229`, flashed by espflash 3.3.0 at 0x20000 to `/dev/ttyACM0`, and the operator confirmed the result in Sideband on that image. Two limits belong with this cycle rather than after it. One reset was not explained: four separate client processes opening links at once left the board at `reset_reason: RTC Watchdog Reset` with no panic text, and the same test run twice on the final build did not reproduce it, so it is recorded as unreproduced rather than fixed. And the console still goes silent after a flash until `espflash reset` is issued, which is entry 70's finding and was used three times here. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 80 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-one entries against the hundred allowed.

#### Next Steps:

No defect from this cycle remains open, and the node now survives a reboot without forgetting who may talk to it, so the Reticulum path is closed end to end and the next work is the queue rather than repair. `pwm disable` should be reproduced before it gets a cycle, because the current `disable_channel` in `kernel/src/drivers/pwm.rs` has no panic, unwrap or expect and bounds-checks its channel first, so the log line may be stale. Then the smaller certain items: the 32-byte key ring in `kernel/src/drivers/att.rs` that drops keystrokes silently, the BLE and ATT counters that exist in `ble_hci::render` but are reachable only through an ioctl rather than `/proc/net/rns`, and the panel banner in `kernel/src/drivers/panelterm.rs` that asserts `ready` and names `ble wifi ssh` as literal text nothing computes. The rest is unchanged from entry 80: the parked LEDC backlight with the working RMT path as its comparison, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the backlight's two owners, the shell startup line duplicating the banner, the heavy and double box sets never seen on glass, no line editor, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential in history at `a5d0161` awaiting the operator's decision. The port alternates between `/dev/ttyACM0` and `/dev/ttyACM1` across resets and re-enumeration, so tools must glob for it.

#### Files Modified:

- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/transport.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 82 COMMIT Unreleased 2026-12-12T10:41:40-07:00

#### Coming From:

Unreleased bf6c288

#### Purpose:

Make the `rnsh` remote-shell client usable against this node by implementing the side of Reticulum's Channel protocol it needs, and fix the peer-key regression that entry 81's own persistence change introduced.

#### Outcome:

`rnsh` works from the operator's terminal and was accepted. The blocker was not configuration: the client installs with RNS 1.5.7 and derives its address from app name `rnsh`, so it was asking for `6cddf55309935ac98d74a69f77d9e702`, an address nothing announced and no link request was answered for. What it needed was Reticulum's **Channel**, a reliable ordered bidirectional message stream on top of a Link that this kernel did not have. The new `kernel/src/drivers/rns/rnsh.rs` is the server half: it registers the `rnsh` destination, accepts link requests addressed to it, and implements the envelope framing (`>u16 msgtype, >u16 sequence, >u16 length`, carried as a link DATA packet with context `0x0E`), the receive window with out-of-order holding, the send window with delivery proofs and retransmission, and the rnsh message set -- VersionInfo, ExecuteCommand, StreamData, CommandExited, Error and Noop -- against `RNS/Utilities/rnsh/protocol.py`. A command runs in its own task on a session channel exactly as the SSH channel does, because running it inside the net task would take wi-fi and SSH down with it; a new `ChannelKind::Rnsh` carries that session's bytes, and `kernel/src/session.rs` gained the arms for it. Getting there took three defects that the hardware found and reading would not have. The first was structural: `DestinationName::new` hashes `"app.aspects"`, so an application with no aspects needs `SHA256("rnsh")[:10]` as its name hash rather than an empty aspect, which hashes `"rnsh."` and yields an address no client would use; `address_with_name` and `announce_with_name` exist for that. The second was that channel packets were sent twice, because `flush_one` queued a packet and also returned it to a caller that queued everything it received, so the peer saw a duplicate sequence and declared the channel broken. The third was that inbound channel packets were never proved: a Channel packet holds its window slot until the sender sees a delivery proof, so the client retried five times, tore the link down and showed nothing, while the node had quietly run the command three times -- the fix is a `delivery_proof` on that context, and the client's failure mode is recorded because it presents as a silent node rather than as a protocol error. A fourth defect was in how output was read: the shell's bytes land in the session's output ring and `read` drains the input ring, so the drain looked like a command that printed nothing until it used `take_output`. The regression is the more serious finding. Entry 81 persisted peer keys but `save_peer_keys` could run before `load_peer_keys`, so the first announce after a boot wrote a record holding only the peers heard since that boot and overwrote the stored table -- the exact failure the mechanism was added to prevent, and it surfaced during this cycle as Sideband pings going unanswered. Both `remember_peer_key` and `save_peer_keys` now load first. Verified on the board: `rnsh <dest> -- uname -a` printed the kernel's own uname line, `ls /` printed the root listing, `cat /proc/net/rns` returned 71 lines so multi-packet output and windowing hold, `echo hello | tr a-z A-Z` returned `HELLO` so the shell pipeline path is intact, `rnsh -m ... -- nosuchcommand` exited 127 and `-- true` exited 0 so the remote status reaches the caller, and an interactive request under a pty printed the deliberate refusal `this node has no PTY`. Counters after eleven sessions read 11 links, 9 commands, 9 exits, zero malformed envelopes and zero retransmissions, and every session cleaned up. The peer-key fix was verified by announcing a second identity, rebooting, and receiving `pong` from the Sideband identity that had not announced. LXMF, telemetry and the allow list were re-tested on the final image and still answer. Four limits are deliberate and recorded rather than hidden: there is no PTY, so no interactive shell; stdin is accepted and discarded; stdout and stderr merge into one ring because a session has one output ring; and the command runs as root, so the allow list decides who may ask and not what runs, which should be settled before this is exposed beyond a LAN. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, with no new warnings and 468 of 468 host tests; the image is 2534224 bytes, 60.42 percent of the 4 MB slot, sha256 `1008fb48ec43910082558c7702793c20caad13e57ad5b9298c3f8e2722c1aa52`, flashed by espflash 3.3.0 at 0x20000 to `/dev/ttyACM0`. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 81 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-two entries against the hundred allowed.

#### Next Steps:

The interactive case is now the only structural gap on the remote-shell path, and it is a scheduler problem rather than a protocol one: `rnsh` without a command asks for a terminal, and this kernel has no PTY, so the honest next step is either a PTY built on the session channel or a decision that line-oriented execution is the intended shape. Stdin is discarded for the same reason and would follow the PTY. Two smaller items belong with the protocol as it stands: stdout and stderr are merged because a session has one output ring, which a second ring per session would fix, and commands run as root, so the uid an allow entry carries is still reported but not enforced -- that enforcement has to be written at the call site before a privileged verb exists to protect. Beyond `rnsh` the queue is unchanged from entry 81: `pwm disable` should be reproduced before it gets a cycle because the current `disable_channel` has no panic and bounds-checks first, then the 32-byte key ring in `kernel/src/drivers/att.rs` that drops keystrokes silently, the BLE and ATT counters reachable only by ioctl rather than through `/proc/net/rns`, the panel banner that asserts `ready` as literal text, the parked LEDC backlight, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, no line editor, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential in history at `a5d0161`. The NVS map is now sectors 0 to 4 in use with sector 5 free, which should be written into `.ai/core-reference.md` before another record needs one. The console goes silent after a flash until `espflash reset` is issued, and the port alternates between `/dev/ttyACM0` and `/dev/ttyACM1`.

#### Files Modified:

- kernel/src/drivers/rns/link.rs
- kernel/src/drivers/rns/lxmf.rs
- kernel/src/drivers/rns/mod.rs
- kernel/src/drivers/rns/rnsh.rs
- kernel/src/drivers/rns/transport.rs
- kernel/src/session.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 83 COMMIT Unreleased 2026-12-12T10:44:12-07:00

#### Coming From:

Unreleased 8ff04e8

#### Purpose:

Write the hand-drawn NVS sector map into `.ai/core-reference.md` before a sixth record needs a sector and has to infer the layout from per-file comments.

#### Outcome:

The map is now a record and it was taken from the board rather than from the source. `FLS-003` states that partitions.csv gives `nvs` 0x6000 bytes at 0x9000 -- six 4096-byte sectors running to 0xf000, where `otadata` begins -- and that no NVS library is involved: each record owns one whole sector behind a four-byte magic, with the Wi-Fi credentials `EWC1` at 0x9000, the SSH host key seed `ESHK` at 0xa000, the Reticulum identity `ERNS` at 0xb000, the allow list `ERAL` at 0xc000 and the announced peer keys `ERPK` at 0xd000, leaving sector 5 at 0xe000 unclaimed. The verification is a reading of flash, not of code: `espflash read-flash 0x9000 0x6000` returned 24576 bytes and the first four bytes of each sector read `EWC1`, `ESHK`, `ERNS`, `ERAL`, `ERPK` in order with sector 5 entirely 0xff, and only the magics were inspected because four of the five records hold secrets. The consequence paragraph records what the layout costs, which is the part a future cycle would otherwise rediscover: every writer erases its whole sector before writing, so a record must fit in 4096 bytes including header and checksum; `ERPK` is the largest at 1292 bytes for its full 16 peers, which puts its array's ceiling at 51 entries with nothing checking it; `ERAL` reaches 332 bytes at its maximum; and with one sector free the next persistent record exhausts the partition. The catalog description for `FLS`, the fast lookup index and the active routing table were updated with it, so the record is reachable by question rather than only by reading. The file still parses: all six YAML blocks load in PyYAML, the records block holds 78 entries, and the 78 index lines name the same ids in the same order with no duplicate. Numbers quoted in the record were recomputed from the constants rather than estimated -- 1292 bytes for `ERPK` at 16 peers, 4092 at its 51-entry ceiling, 332 for `ERAL` -- and each of the five offsets was checked against the constant it is declared with. No source file changed, so there was nothing to build, deploy or test on hardware; all three stages are N/A. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 82 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-three entries against the hundred allowed. The reference's own section 7 records that a `core-syntax.md` audit is required whenever that file changes, and this is it.

#### Next Steps:

The next persistent record has no sector and that is now a known limit rather than a surprise, so the decision to make before one is needed is where it goes: widen the `nvs` entry in partitions.csv, which moves the `otadata` partition and therefore every offset after it, or keep the partition as it is and treat the remaining sector as reserved for something that must survive a reflash. `ERPK`'s missing bounds check is a smaller and cheaper defect worth its own pass, because the array is a constant that a future change could raise past the sector without a comment or a compile-time assertion objecting, which is exactly the failure `SLOTS`-style assertions elsewhere in this kernel already guard against. Everything else is unchanged from entry 82: the PTY question for interactive `rnsh`, stdin being discarded, stdout and stderr sharing one ring, the uid on an allow entry being reported but not enforced, `pwm disable` needing a reproduction before it gets a cycle, the 32-byte key ring in `kernel/src/drivers/att.rs`, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, the parked LEDC backlight, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, no line editor, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, and the compiled credential in history at `a5d0161`.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 84 COMMIT Unreleased 2026-12-12T11:32:24-07:00

#### Coming From:

Unreleased 4194510

#### Purpose:

Stop the PWM driver from being pointed at a pad another driver or a fitted part already owns, which rebooted the board when the pin happened to be a live bus line.

#### Outcome:

PWM now refuses a pin it does not own and says who does, and the operator accepted it. The defect was not in the disable path, where the log had carried it: `disable_channel` in `kernel/src/drivers/pwm.rs` has no panic, no unwrap and bounds-checks its channel first. The fault was confinement. `configure_channel` accepted any pin up to 48 and never asked whether something was already on it, so `pwm config 0 4 1000 50` pointed the LEDC block at I2C SDA and succeeded, and `pwm disable 0` then left the board in an RTC watchdog reset three times out of three with no panic text, while the same sequence on GPIO 6 was clean. A `CLAIMED` table of 25 pins with their owners is now checked in `configure_channel` before any register is written, because a refusal that had already written CONF0 would report damage rather than prevent it; a compile-time assertion rejects a pin listed twice, the same shape as the SLOT assertions in `drivers::statusled`; the status readout lists the claimed pins so an operator can see what is free without reading source; and the text-command handler no longer answers `Ok` for a verb, field count or number it could not parse, which had made `pwm nonsense` and a truncated `pwm config` print success for work that never happened. The first version of the table was incomplete and the board proved it: 47, 48, 17, 18 and 1 were omitted, and `pwm config 0 48` was accepted, although BRD-001 puts the onboard QMI8658 IMU on 47 and 48 and BRD-003 puts the TF slot's D1 and D2 on 18 and 17. Being fitted matters as much as being configured, and the table now says so. Verified on hardware: all 25 claimed pins refused with their owner named, including the four that had been wrongly free; the eight genuinely free header pins 2, 3, 6, 7, 8, 9, 10 and 11 each accepted, configured, disabled and left the board up; pin 49 rejected as out of range; uptime monotonic through every test with no reset in any of them; the I2C sensors still reading, `rnsh -- uname -a` still answering and LXMF `ping` still returning `pong` on the same image. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings and 468 of 468 host tests; the image is 2535168 bytes, 60.44 percent of the 4 MB slot, sha256 `660d1edea39399434108d338a7d8ec19eccbb6a0922bd4672d02d9cf1a8a1228`, and re-flashing reported the app segment already matched it, so the board runs the artifact described here. One fault is recorded as unreproduced rather than fixed: about a minute after an early test on this image the board took an RTC Watchdog Reset, and it did not recur across 190 seconds of idle polling, three repetitions of the refused-configure-then-`cat /proc/net/rns` sequence, or any later test, while the console moved from `/dev/ttyACM0` to `/dev/ttyACM1` at that point as it has after every flash this session. One consequence is deliberate and worth naming: the table refuses GPIO 46, so the parked LEDC backlight work needs the panel to stop claiming it first, which is an ownership change and not something PWM should skip. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 83 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-four entries against the hundred allowed.

#### Next Steps:

The board can no longer be crashed by a PWM command, so the pins that remain interesting are the ones this table now guards: the LEDC backlight on GPIO 46 is the parked item that needs the panel to release it, and no driver in this tree drives GPIO 2 to 11 yet, which is where a header output belongs. The unreproduced reset after flashing is worth one deliberate attempt before it is forgotten, since a watchdog reset with no panic text is the same signature as the BLE scan defect in entry 80 and may not be a second fault at all. Everything else is unchanged from entry 83: the PTY question for interactive `rnsh`, stdin being discarded, stdout and stderr sharing one ring, the uid on an allow entry being reported but not enforced, the 32-byte key ring in `kernel/src/drivers/att.rs` that drops keystrokes silently, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, no line editor, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, and the decision about where a sixth NVS record goes now that `FLS-003` records only one free sector.

#### Files Modified:

- kernel/src/drivers/pwm.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 85 COMMIT Unreleased 2026-12-12T11:45:44-07:00

#### Coming From:

Unreleased 6712447

#### Purpose:

Stop the HID key ring from losing keystrokes without saying so, and fix the two concurrency defects that reading it exposed.

#### Outcome:

The ring is correct, observable and proven under real typing. The defect the log carried was a silent drop, and there were two worse ones beside it. `read_char` in `kernel/src/drivers/att.rs` loaded `tail` outside the lock and only then locked to read the slot, so two consumers asking at the same moment both saw the same `tail`, both read the same byte and both stored `tail + 1`: one keystroke delivered twice and the next still pending. There really are two consumers -- the panel session at `panelterm.rs` and the `BLE_KEY_READ` ioctl -- so the window was reachable, and on a keyboard it presents as a doubled character rather than as a queue fault. `push_char` had the matching check-then-act, testing fullness outside the lock and writing inside it. The buffer and both indices now live under a single `Mutex`, the depth is 128 rather than 32, and three counters report what was previously invisible: `hid_keys_pending`, `hid_keys_taken` and `hid_keys_dropped`, printed by `ble att` and by `ble panel` alongside its own `panel_keys_*`. A latent trap was closed while there: the slot is `counter % KEY_RING` while the counters wrap at 2^32, which stays aligned only if `KEY_RING` divides 2^32, so a power of two is now asserted at compile time -- set to 100 the build fails with `assertion failed: KEY_RING.is_power_of_two()`, which was checked rather than assumed. Seven host tests port the ring to Python in `tools/tests/logic_tests.py` beside the existing ports: order, capacity, counted drop, a drop not corrupting what is queued, slot reuse across three full cycles, counter wrap from 2^32-2, single delivery per keystroke, and the divisibility of the modulus; the suite is 475 of 475 where it was 468. Verified on hardware with the real keyboard: `hid_keys_taken` reached 60 with `hid_keys_dropped` at 0, and `panel_keys_taken` reached 60 with `panel_keys_dropped` at 0, the two layers agreeing exactly, so the panel consumed every keystroke the ring produced. `ble att` from the serial console returned its full readout including the four new lines. The operator reported that `ble att` "returned nothing", and the cause is worth recording because it is an observability trap rather than a fault: the command had been typed on the K06 into the panel session, so its output went to the LCD and not to the serial terminal, and the panel's own scrollback still held `esp32s3:/bin$ ble att` when checked. A readout is only where it is typed. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings and 475 of 475 host tests; the image is 2535504 bytes, 60.45 percent of the 4 MB slot, sha256 `36806254c2946df3ffb2b895fcbad35bde66a5703f3952e1ca07699aafcb4417`, and re-flashing reported the app segment already matched it. One design question is named and deliberately not changed: the panel and the `BLE_KEY_READ` ioctl compete for one queue, so a character goes to whichever asks first, and on a machine with a real seat the panel should own it while the ioctl is a debugging path that can currently steal input. That is a routing decision rather than a defect. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 84 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-five entries against the hundred allowed.

#### Next Steps:

Input routing is the next decision on this path and it is a design choice rather than a repair: the panel should own the keyboard on a machine with a seat, and `BLE_KEY_READ` should not be able to take a character the panel is waiting for, which means either a claim on the ring or a demotion of the ioctl to a diagnostic that reports state without draining it. The other open input item is unchanged from entry 82 and larger: there is no PTY, so the panel runs a line-oriented shell with no job control and `rnsh` cannot serve an interactive session. Everything else is unchanged from entry 84: the unreproduced watchdog reset after flashing, the LEDC backlight parked behind the panel's claim on GPIO 46, the PTY question, stdin being discarded by `rnsh`, stdout and stderr sharing one ring, the uid on an allow entry being reported but not enforced, the BLE and ATT counters still reachable only by ioctl rather than through `/proc/net/rns`, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, no line editor, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/att.rs
- tools/tests/logic_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 86 COMMIT Unreleased 2026-12-12T12:55:22-07:00

#### Coming From:

Unreleased 461785f

#### Purpose:

Make the arrow keys work on the panel console, which also makes the shell's existing command history reachable for the first time.

#### Outcome:

The arrow keys work on the glass and the operator accepted them, and the premise that prompted the cycle was wrong in a way worth recording. Command history already existed and was working: `userland/apps/src/bin/sh.rs` keeps twelve entries in memory plus `/root/.sh_history` on flash, and the board held 1134 lines and 13843 bytes of it from this session's typing. What was missing was the way to reach it. `hid_to_ascii` in `kernel/src/drivers/att.rs` returns `None` for HID keyboard-page usages 0x4F to 0x52 -- right, left, down and up -- so every arrow keycode was dropped before it reached the key ring, and the shell's line editor, which has understood `ESC [ A` through `ESC [ D` for recall, cursor movement and the return to a draft, never received one. The arrows were not merely slow or mis-mapped; they produced nothing at all, and the same was true of left and right, which had never been exercised. A new `hid_escape` table maps the four usages to the standard cursor sequences and is consulted before the character table, `push_bytes` pushes a sequence whole or not at all so a consumer cannot take the `ESC` without the bytes behind it, and the panel now drains what is queued and forwards it in one `push_input` call instead of one character per loop iteration -- otherwise the loop could yield between the `ESC` and the `[`, and the shell gives up on a partial sequence after 20 ms per byte and draws the bracket as text. A fifth counter, `hid_keys_escaped`, makes an arrow that arrives but goes nowhere distinguishable from one that never arrived, which is exactly the ambiguity that made this take a cycle to find. Both halves were verified separately on hardware, since the receiving half does not need Bluetooth: the serial console runs the same userland `sh`, so a genuine `ESC [ A` sent down the wire redrew the prompt as the previous command followed by `ESC [ K`, and Enter re-ran it, printing `ARROW-MARKER` a second time. The mapping is covered by five new host tests in `tools/tests/logic_tests.py` beside the existing ports: the four usages map, the neighbouring usages 0x49 to 0x4E and 0x53 do not, a sequence arrives whole, a sequence that does not fit is refused without leaving a partial tail, and the ring is unaffected by a sequence that was accepted. The suite is 480 of 480 where it was 475. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2535760 bytes, 60.46 percent of the 4 MB slot, sha256 `e2f3fddd36da19d1cdd573bf4bcbf3bb194bafbd7ad389132390d674b391168a`, flashed at 0x20000 and confirmed on the board by reading `ble att` and `ble panel` after the reset. One limit is unchanged and now matters more: history is twelve entries, so a recalled line survives a dozen commands and no more, and the file on flash grows without a ceiling. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 85 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-six entries against the hundred allowed.

#### Next Steps:

History depth is the obvious follow-on now that it is reachable: twelve entries is a round number rather than a useful one, and `/root/.sh_history` has no ceiling at all, so the work is a chosen limit on both and a trim when the file is rewritten, on the card if one is fitted and in ramfs otherwise. The keys the escape table still omits are worth a decision rather than a default: Home, End, Delete, Page Up and Page Down (usages 0x4A, 0x4D, 0x4C, 0x4B and 0x4E) are read by no editor here and are dropped, and Tab is sent as a bare `0x09` with no completion behind it. Everything else is unchanged from entry 85: the panel and `BLE_KEY_READ` competing for one key queue, the PTY question and the line-oriented shell it leaves the panel with, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry being reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/att.rs
- kernel/src/drivers/panelterm.rs
- tools/tests/logic_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 87 COMMIT Unreleased 2026-12-12T13:08:02-07:00

#### Coming From:

Unreleased e88267d

#### Purpose:

Stop the panel's prompt from moving when an input line wraps, both during a redraw from history and while the line is first being typed.

#### Outcome:

Two off-by-one errors, found in sequence because the second was hiding behind the first, and the second had been there all along. The first was reported by the operator: scrolling back through history to a command longer than the grid made the prompt jump down a row as though a command had been entered. `put_cp()` calls `commit()` when the column reaches `GRID_COLS`, pushing that row into the scroll ring and advancing `HEAD`, but the shell redraws its input line by sending `\r` and the whole line again, and a carriage return only reset the column. So every redraw began on the continuation row and the prompt marched down the glass by one row per Up press. A logical line is not a row, and the panel now knows it: `SPAN` counts the physical rows the line in progress occupies, a wrap extends that span rather than ending the line, and a carriage return on a span of more than one row records the span and defers, because `\r` is also the first half of a CRLF and rewinding on a line ending would erase the line it just ended -- the next byte decides, `\n` making it punctuation and anything else making it the start of a redraw. `rewind()` then takes those wrapped rows back off the ring and blanks the current row, so the redraw writes the whole line from column zero where it started. This is the one place the panel knowingly departs from a terminal, which would treat `\r` as column zero of the current physical row and leave the rows above alone; a faithful terminal is wrong here because a real line editor tracks its own row count and emits an explicit cursor-up, which needs a screen width the shell does not have and a cursor-up the panel does not implement. The operator then reported the second fault while typing, not while recalling: at the first wrap the hostname row was pushed up but not redrawn, and it appeared only on the next wrap. That is a display-window error independent of the rewind, and `redraw()` had it because it reserved the last grid row for the line being typed and then filled the twenty-nine rows above from `HEAD - 30`, while the newest committed row is `HEAD - 1` -- so the most recently committed row was never drawn. Before a wrap that hidden row is output which has already scrolled and nobody notices; at the first wrap the row just committed is the prompt row, so typing past it made the prompt vanish and the next wrap brought it back, and every later wrap also hid one row mid-line. The prompt is eleven cells and the grid is twenty-four, so any command longer than thirteen characters was affected, which is most commands. Both `redraw()` and `ring_lines()` now call one `window_index()`, the same expression having been written out twice in the same file, and the tests were strengthened where they had been weak: the host model asserted on ring contents and `HEAD` but never on what the window selects, which is precisely why the first fix passed while the picture was still wrong. A new `PanelRows.screen()` reproduces the drawn rows, eight tests cover the wrap and rewind arithmetic, four cover the window, and two of them assert that the previous formula would have failed, so the regression is pinned rather than described. The fix was also confirmed on the board without the glass: `ring_lines()` shares the window, so the `ble panel` dump is a receipt for row selection, and the startup banner's wrapped line read `--- EspressoOS Shell (Us` before the change and `--- EspressoOS Shell (Us` followed by `erland) ---` after it -- the missing row was in the window. The suite is 492 of 492 where it was 480. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2536016 bytes, 60.46 percent of the 4 MB slot, sha256 `3983e6477f19e3ac570476be9f2df8d40670b2491e1a7217eac01d0d530eb52d`, flashed at 0x20000 and confirmed by readout and banner after the reset, and the operator accepted both faults on the glass. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 86 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-seven entries against the hundred allowed.

#### Next Steps:

The line editor still has no cursor-up and the shell still cannot know its own width, so the rewind relies on the panel inferring a redraw from a carriage return; a line that wraps while the span is being reduced, or a program other than this shell sending bare carriage returns, is outside what that inference was argued for and would be the place to look if the picture ever moves again. Doing it properly means an `ESC [ A` the panel honours and a column count the shell gets from somewhere, which is the same missing PTY conversation as the line-oriented console below. Everything else is unchanged from entry 86: the twelve-entry history that is now reachable and the uncapped `/root/.sh_history`, the keys the escape table still omits (Home, End, Delete, Page Up and Page Down at usages 0x4A, 0x4D, 0x4C, 0x4B and 0x4E) and Tab with no completion behind it, the panel and `BLE_KEY_READ` competing for one key queue, the PTY question, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry being reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/panelterm.rs
- tools/tests/logic_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 88 COMMIT Unreleased 2026-12-12T13:23:52-07:00

#### Coming From:

Unreleased 8d23a15

#### Purpose:

Give a console a way to report its own geometry, so a program can stop assuming one and the panel can stop being described as 80x24.

#### Outcome:

The first half of the terminal question, scoped to geometry alone and taken deliberately before the PTY itself. The session console now answers `TC_WINSIZE` with its text size packed `rows << 16 | cols`, reusing the ioctl number space that `TC_RAW` already occupies because the syscall table is full at 0..=49 and ioctl is where POSIX puts `TIOCGWINSZ` anyway. The geometry is a packed return rather than an `arg` naming a winsize struct, so no user pointer appears on the fd path and there is no copy-out to get wrong -- the same reasoning `getuid` uses to pack uid and gid into one `usize`. Where the number comes from matters: the panel is the only console whose geometry the kernel genuinely owns, because it *is* a display of fixed size, so `SessionChannel::winsize()` reads `GRID_COLS` and `TEXT_ROWS` from the display driver rather than repeating them, and the two cannot drift. Everything else answers zero, and the distinction between zero and a failure is the part that made this verifiable: `libc::winsize()` returns an enum of `Known(cols, rows)`, `Unknown` and `Unsupported` where the obvious spelling returned `Option`, because collapsing no-geometry into failure would leave a caller unable to tell a console that honestly has no size from a kernel that has never heard of the request -- and would make the ioctl's presence unobservable from userland, which turns "the feature shipped" into "the feature cannot be checked". `stty size` was the consumer, and it was telling a lie worth naming: it printed the string `24 80`, which nothing computed and nothing could, an assumption about a development board's serial console baked into a program that runs on three different ones. On the panel that was wrong in both dimensions -- 24 columns of 7 pixels across a 172-pixel strip and 30 rows clear of the bezel -- so it now queries, printing `0 0` when the console answered that it does not know and `unsupported` when the console refused the question, the first being the conventional spelling Linux uses for a pty with no size set. The verbose report says `rows unknown` rather than `rows 0` for the same reason, since a terminal of no size and a terminal that cannot report one are different facts and the difference matters to anyone deciding whether to wrap. `stty` also gained `raw` and `sane`, which drive the existing `TC_RAW` bit and had been reachable only from C. Hardware evidence came from three arms: the serial console and `rnsh` both printed `0 0` rather than `unsupported`, which is what shows the ioctl is implemented and answering rather than absent, and `stty raw; stty sane; echo RESTORED-OK` round-tripped without corrupting the console. The panel then printed `30 24` when the operator typed it at the K06, which is the one arm that cannot be driven remotely because the panel's shell is interactive. The scope limit is stated rather than implied: `sh`'s line editor was not rewired, because width alone does not fix the wrap redraw -- to move the cursor back up a wrapped line the shell needs a cursor-up the panel does not implement, so `esc[A` handling and the shell's row tracking are one indivisible change and belong in the next cycle. The suite is 498 of 498 where it was 492, including a test that parses the display driver's own constants instead of copying them, one that asserts the geometry is not the `80x24` the command used to claim, and one that keeps `Unknown` and `Unsupported` from collapsing into each other. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, after one compile error worth recording: `Result` is shadowed in libc's prelude by `core::fmt::Result`, which made the obvious fallible signature a mistake and is a small argument for the enum that replaced it. The image is 2538464 bytes, 60.52 percent of the 4 MB slot, sha256 `ba89cb4875ceeab64c50f7eb101f307646b25e72b74ee08a3817d3b188239ea1`, flashed at 0x20000 and confirmed on the board. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 87 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-eight entries against the hundred allowed.

#### Next Steps:

The PTY itself is next and is the larger piece: `/dev/ptmx` and `/dev/pts/*`, a master and slave driver over the session rings, a line discipline where the shell currently edits its own lines, `isatty`, and job control wired to the `fg_pgid` that `tcsetpgrp` already stores but nothing acts on -- after which `rnsh` can serve an interactive session instead of refusing at `rnsh.rs:584`, and full-screen programs become possible. One piece of it is small enough to do first and pays for itself immediately: `ESC [ A` in the panel plus `sh` querying `TC_WINSIZE` to count its own rows, which removes the `\r`-rewind inference that entry 87 left in `panelterm.rs` as an argument rather than a mechanism. Alongside that, SSH clients report a size in the pty request of the session channel, so the `Ssh` arm of `winsize()` could answer truthfully once connecting a channel reads it, and the serial arm will stay zero for as long as its geometry belongs to an emulator on the far end of a cable. Everything else is unchanged from entry 87: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/session.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/stty.rs
- userland/libc/src/lib.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 89 COMMIT Unreleased 2026-12-12T13:43:18-07:00

#### Coming From:

Unreleased 4310bf9

#### Purpose:

Replace the panel's guess at when a wrapped line is being redrawn with a cursor-up the shell asks for, so the shell's line editor can position itself instead of the terminal inferring what it meant.

#### Outcome:

Three faults, one feature, and the second and third only existed because the first was fixed and made the display path honest enough to expose them. The panel gained `ESC [ A`. There is no pixel cursor here, so "up" has a concrete meaning: the last row the current logical line pushed into the ring becomes the line in progress again, popped back into `CUR` with `HEAD` stepped down, which is display-neutral -- the window slides down a row and the row that left it reappears at the bottom -- so a redraw does not flicker on the way to rewriting itself. It is bounded by `SPAN`, the count of rows the logical line occupies, so a stray `ESC [ A` cannot eat scrollback and a program asking for more rows than it owns gets the rows it owns. With that available, the inference from entry 87 is deleted rather than left beside it: `\r` is now column zero of the current physical row, exactly as a terminal treats it, and `CR_SPAN`, `rewind()` and the next-byte heuristic are gone. That inference was argued for one line editor and would have been wrong for any program ending a wrapped line with `\r\n`, which is the sort of thing that stops being acceptable once the honest mechanism exists. On the shell side, `read_line` queries `TC_WINSIZE` once per command and `redraw_line` emits `ESC [ n A` before rewriting; the count is the *previous* render's rows and not the new one, because going up by the old count is what lets a line get shorter and reclaim the rows the long version used. The prompt's visible width is measured by skipping CSI sequences rather than counting bytes, since the green prompt travels as nine bytes and zero cells and counting it whole would overstate every wrapped redraw by a row. An unknown width means no cursor-up at all, so the serial console keeps exactly the behaviour it had before and the shell never guesses a width it cannot know. The second fault was found by inspection while adding a third path into the lock: `feed()` holds `CUR` and reaches for `SCROLL` inside `commit()` and now `cursor_up()`, while `redraw()` and `ring_lines()` took them in the opposite order. These are spinlocks, so that inversion is a permanent hang and not a stall, and `ring_lines()` is reachable from another task because `ble panel` renders through it, which made it reachable rather than theoretical; both readers now take `CUR` first. The third fault was reported by the operator after testing: typing a character past the first wrap worked, but one character typed and erased at that boundary moved the rows up and repeating the cycle walked the previous entries up one row per pass. The shell has a fast path for typing at the end of the line which writes the single character straight to the terminal instead of redrawing, and that path updated neither `TERM_PREV_ROWS` nor anything else -- but the panel's cursor moved and, on the last character before a wrap, the panel wrapped on its own and incremented its span. The two sides then disagreed by one row, each backspace moved up by one row too few, and the line settled a row higher every cycle. Both paths now call one `note_rows()`, so a cheap path and a thorough one cannot drift apart again, and the prompt width is cached per line rather than per keystroke because measuring it opens `/etc/hostname` and calls `getcwd`. The tests were rewritten rather than extended, and that was the point: the previous model still implemented the rewind-on-`\r` inference and passed 498 of 498 against a panel that no longer existed, which is worse than failing. The model now mirrors `cursor_up()` and the fast path, four tests that encoded the deleted inference were replaced by shell-plus-panel joint tests, and three tests pin the new failure: typing at the end crosses the wrap once, the type-and-backspace cycle holds steady, and with the accounting disabled the same cycle reproduces the upward drift -- the last one being what makes the other two mean anything. The suite is 505 of 505 where it was 498. Serial was exercised with real keystrokes as far as it can go, which is not far: it reports no width, so it takes the fallback path and physically cannot reach this code. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2539088 bytes, 60.54 percent of the 4 MB slot, sha256 `958f6dabe64c6400428809b87f15fa81e9ee3a9cead55fd31c0a2a876426eeea`, flashed at 0x20000, boot confirmed by readout and by `stty size` and `ble panel`, and the operator accepted the glass on the third round. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 88 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and eighty-nine entries against the hundred allowed.

#### Next Steps:

The PTY is what remains of the terminal work, and one part of it is now cheaper than it was: `ESC [ A` exists and the shell already counts rows, so a real terminal layer has one less thing to invent. What a PTY still needs is `/dev/ptmx` and `/dev/pts/*`, a master and slave over the session rings, a line discipline to replace the editing the shell does for itself, `isatty`, and job control wired to the `fg_pgid` that `tcsetpgrp` stores but nothing reads -- after which `rnsh` can serve an interactive session instead of refusing at `rnsh.rs:584` and full-screen programs become possible. Two smaller pieces sit alongside it: the `Ssh` arm of `winsize()` still answers zero because connecting a channel does not read the size from the pty request, and the fast path deserves a second look at the wrap boundary now that it is known to matter -- a character typed exactly at the end of a full row is echoed without a redraw, so anything depending on the shell's own count has to agree with what the panel did on its own. Everything else is unchanged from entry 88: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/panelterm.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/sh.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 90 COMMIT Unreleased 2026-12-12T16:26:22-07:00

#### Coming From:

Unreleased 3472ddf

#### Purpose:

Give the kernel pseudoterminals: a master and slave pair with a line discipline on the slave, so a program can be run under a terminal instead of under pipes.

#### Outcome:

The terminal work is now an interface and not a set of workarounds. `/dev/ptmx` mints a fresh pair on each open and `/dev/pts/N` resolves by name, backed by four static slots each holding two byte rings, a line buffer, a geometry and two wait lists. The part that makes it a terminal rather than a pipe with extra steps is the discipline: in canonical mode the kernel consumes erase and kill-line itself, accumulates until a newline, and echoes back to whoever is typing, so the program on the slave reads finished lines and never sees a backspace. The probe is built around exactly that, because it is the one thing a pipe cannot fake -- it types `abX`, a backspace, `c` and Enter into the master and runs `/bin/head -n 1` on the slave, then checks both halves of what comes back: `abX` + BS-space-BS + `c` + CRLF is the echo the discipline produced without the program's involvement, and `abc\r\n` is what the program received. `head` has no line editor and no notion of backspace, so if `abc` comes back then the kernel removed the `X` before the program could see it. It also reports `isatty` on both ends and, honestly, `false` for `/dev/null`, and a geometry set through the slave that the master reports back, because a size only one end knows about is not a shared terminal. Four things had to change outside the driver. `devfs` held `Arc<dyn Device>` and therefore could not contain a directory, since a device has no `lookup` and a name beneath it could never resolve; it now holds `Arc<dyn Inode>` with `register` wrapping a device as before, so nothing that already called it changed. `vfs::open` gained one hook, `open_fresh`, because `/dev/ptmx` is a factory and the inode a path resolves to must not be the object the fd ends up holding -- before this `open` had no per-open step at all, which is right for a file and wrong for a multiplexer. The terminal ioctls moved to module level in `session.rs` so a program holding an fd does not have to know which kind of terminal it holds, and gained `TC_SETWINSIZE`, `TC_ISATTY` and `TC_PTSNAME`; `isatty` is a request rather than a `tcgetattr` probe because a program that only wants to know whether to colour its output does not need a termios struct to find out. Two faults found on hardware were worth more than the feature. The first: a pty read returned `EAGAIN` when the ring was empty, and `cat` treats a failed read as fatal -- it printed "read error" and exited. That is the ordinary behaviour of ordinary programs and not a bug in `cat`, so a terminal read has to wait, which is why POSIX gives one `VMIN` and `VTIME` at all; the pair now blocks on the pipe's established pattern, enqueue the tid and go Blocked while still holding the state lock so a waker cannot see the tid without also seeing it Blocked, and wakes the opposite end on write and both ends on close. The second: `cleanup_process_fds` removed a dead process's descriptor table and never called `on_close` on anything in it, so a child that exited while holding a pty left the pair permanently open and its slot unrecoverable -- four runs of the probe used all four slots and `/dev/ptmx` answered ENOSPC forever afterwards. The same omission means FAT32's volume-clean flag, which the driver defers to `on_close` precisely so it does not fire between chunks of one upload, has never fired on process exit either. Fixed by collecting the inodes, dropping the table lock, and notifying each one whose last reference is gone, the same way `close` does; verified by six consecutive runs of the probe all reusing slot 0. The probe itself was wrong twice before the kernel was, and that is worth recording rather than hiding: the first two hangs were a drain loop waiting for end of file on a pair whose other end was deliberately still open, and the fix that found it was splitting the probe into an echo-only mode that needs no child process at all, which separated a sound discipline from a broken test. Two smaller confusions cost build cycles: `AtomicU64` does not exist on this target, the same constraint that made `getuid` pack two ids into a `usize`, and `open` returns `isize` while `dup2` takes an `i32`, so the probe needed casts. The operator then ran `pytest` instead of `ptytest` and got "Error executing", which was a bad name on my part and not a fault in the system. The suite is 516 of 516 where it was 505, including eleven tests for the discipline model covering erase, kill-line, the CRLF that must not produce a blank line, raw mode passing bytes and echoing nothing, ONLCR on the program's output, and a line that overflows `MAX_CANON` being delivered cut rather than growing without bound. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2554416 bytes, 60.90 percent of the 4 MB slot, sha256 `24c23ee51632f8f28810f947ffd7cba9c233e8e37b3c48cf49f08a165c8dd5f7`, flashed at 0x20000 and confirmed by the probe on the board and by the operator on the glass. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 89 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and ninety entries against the hundred allowed.

#### Next Steps:

Job control is the next piece and the one that makes this a terminal a shell can run under: `^C` currently passes through as a byte rather than becoming `SIGINT` to the foreground group, the `fg_pgid` that `tcsetpgrp` stores is still read by nothing, and there is no `SIGWINCH` when a size changes. Then `sh` needs to notice that it is running under a pty and stop editing its own lines, which without the check will double-echo and re-order keystrokes against the discipline -- that check is `isatty(0)`, which now answers. With those two, `rnsh` can serve an interactive session instead of refusing at `rnsh.rs:584`, and full-screen programs become possible. Smaller and nearer: the `Ssh` arm of `winsize()` still answers zero because connecting a channel does not read the size from the pty request, and `ptytest` deserves a rename, since `pytest` collides with a well-known name and the operator typed it first. Everything else is unchanged from entry 89: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/build.rs
- kernel/src/drivers/mod.rs
- kernel/src/drivers/pty.rs
- kernel/src/session.rs
- kernel/src/vfs/devfs.rs
- kernel/src/vfs/inode.rs
- kernel/src/vfs/mod.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/ptytest.rs
- userland/libc/src/lib.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 91 COMMIT Unreleased 2026-12-12T16:37:04-07:00

#### Coming From:

Unreleased 239bf42

#### Purpose:

Make a terminal able to interrupt the job running on it, which is the first half of job control and the half a user meets first.

#### Outcome:

The pty gained `TC_SETPGRP` and `TC_GETPGRP`, so a pair now records which process group owns it, and the discipline gained `ISIG`: `^C` and `^\` are signals rather than characters. Before this the match fell through to the default arm, so a `^C` was pushed into the line buffer and handed to the program as data whenever the line was submitted -- which is why `session.rs` had been translating the same keystroke by hand for years while a pty had no such logic, and why the two consoles disagreed about what a keyboard was. The line being typed is discarded on `^C`, because a terminal does that and the interrupted command is not going to run, and the echo is the `^C` a terminal shows so the interruption is visible. `SIGQUIT` was added to the default terminating actions alongside `SIGINT`, since POSIX makes its default "terminate and dump core" and leaving it out meant a `^\` did nothing at all, which reads as a broken terminal rather than an unimplemented default. `TC_SETWINSIZE` now raises `SIGWINCH` to the owning group, and only when the geometry actually changes, because a program that redraws on `SIGWINCH` would otherwise redraw on every redundant set. Signal delivery is refused when no group owns the pair, rather than going to group 0, which would mean "every process in the caller's group" and would turn one keystroke into a system-wide event. The probe is `ptytest isig`: it spawns `/bin/sleep 5`, gives the child its own group with `setpgid`, names that group as the terminal's owner, types `^C` into the master and waits. The child knows nothing about terminals, so the exit status is the whole assertion -- `-2` means the kernel turned a keystroke into `SIGINT`, delivered it to the right group, and the default action ended the process; a `sleep` that was never signalled would have returned 0 after five seconds. Timing is deliberately not asserted, because a slow pass is not a wrong pass. Two faults were found by running it. The first was mine and small: `^C` appeared twice in the echo, because that branch pushed the bytes to the output ring directly and also appended them to the buffer the loop drains at the end -- the same two bytes, once by each route. The second was the reason this cycle matters. `ptytest isig` printed `[sched] current was 19 but the CPU is on 5's stack (SP ...) - correcting` once per run, and running it several times in a row reset the board. The cause is that `check_signals` called `scheduler::exit`, which marks the task zombie and then invokes the Exit syscall -- a *nested* trap entered from inside a trap's return path. That nested trap reached its own `preempt_switch` while the outer frame was still on the dying task's stack, leaving `current` stale; the scheduler's existing stack-owner repair then corrected it, which is exactly why this looked like noise rather than a fault, and why it took running the probe repeatedly to see the reset it was causing. The fix is one trap, one switch: `terminate_current_on_fault()` marks both the task and the process, the parent is woken, and `preempt_switch(save_frame)` carries the new context back out through the exception return -- the same shape the fault path two branches above already relies on. Four consecutive runs then passed with no warning and the board stayed up. This is recorded as a mistake of judgement as much as a defect: the first reading of that warning was "self-healing, probably pre-existing" and the reset is what proved it was neither safe to ignore nor old. Stop and continue are not in this cycle and the boundary is stated: `^Z` reaches the discipline and does nothing useful, because `SIGTSTP` needs a `Stopped` process state and `WUNTRACED` in `wait`, which is a scheduler change rather than a driver one. The suite is 523 of 523 where it was 516, with seven tests for `ISIG`: `^C` raises `SIGINT` and never reaches the buffer, the line in progress is discarded, the echo is exactly one `^C`, `^\` raises `SIGQUIT`, raw mode passes `^C` through untouched because a program that interprets its own keystrokes wants the byte, a line already delivered by a newline survives a later `^C`, and backspacing before `^C` leaves nothing behind. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2556416 bytes, 60.95 percent of the 4 MB slot, sha256 `56fac5f0fd8e9db470fb21f04600f174201bb361ae9c735a49b8a52059978daf`, flashed at 0x20000 and confirmed on the board by four consecutive `isig` runs, a full `ptytest`, an echo-only run and `echo STILL-ALIVE`, and accepted by the operator. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 90 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and ninety-one entries against the hundred allowed.

#### Next Steps:

Stop and continue are what is left of job control: `^Z` needs `ISIG` to raise `SIGTSTP`, a `Stopped` process state so a stopped task is not scheduled, `SIGCONT` to resume it, and `WUNTRACED` plus the stop status encoding in `wait`, after which a shell can suspend a job and bring it back with `fg` and `bg`. Then `sh` needs to notice it is running under a pty and stop editing its own lines, which without the check will double-echo against the discipline; that check is `isatty(0)`, which answers now. With those, `rnsh` can serve an interactive session instead of refusing at `rnsh.rs:584`, and full-screen programs become possible. Smaller: the `Ssh` arm of `winsize()` still answers zero because connecting a channel does not read the size from the pty request, `ptytest` deserves a rename given that `pytest` collides with a well-known name and the operator typed it first, and every pty's serial-numbered test leaves the operator typing a name that is one letter from a package tool. Everything else is unchanged from entry 90: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/pty.rs
- kernel/src/scheduler/process.rs
- kernel/src/session.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/ptytest.rs
- userland/libc/src/lib.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 92 COMMIT Unreleased 2026-12-12T16:49:15-07:00

#### Coming From:

Unreleased 419586a

#### Purpose:

Finish job control by letting a terminal suspend the job running on it and resume it afterwards.

#### Outcome:

`ProcessState` gained `Stopped` and `Process` gained `stop_signal`, and the pair is what makes the rest possible: a stopped process has not finished, cannot be reaped, and can be resumed, so keeping it out of `Zombie` is what lets `wait` report a stop without consuming it. `^Z` at a terminal now raises `SIGTSTP` through the discipline, and `SIGSTOP` and `SIGTSTP` joined the default actions beside the terminating ones, suspending rather than ending: the task is blocked, the process marked stopped with the signal that stopped it, and the parent woken so a shell can say so. `SIGCONT` is acted on by the sender and not the receiver, which is the one part that could not follow the obvious shape -- a suspended process is never scheduled, so it can never reach the code that drains its pending signals, and delivery would hang on a task that is not running. Delivery therefore collects the pids under the process-table lock, drops it, and calls `continue_process` on each, which keeps that lock order away from the scheduler's. Resuming needs a primitive that did not exist either: every blocking call in the scheduler blocks the caller, and job control suspends somebody else, so `block_task(tid)` was added beside `block_current_noswitch`, deliberately switching nothing so the deliverer can finish and report. `wait` gained `WUNTRACED`, checked after the zombie path and never before it, because exiting is final and stopping is not, so a shell must never be told "stopped" about a process that has since died; the status is the POSIX encoding `signal << 8 | 0x7f`, with `wifstopped` and `wstopsig` in libc, and exit statuses here are the plain code so the low byte separates the two without ambiguity. `ps` reports the task state and shows `blocked` for a stopped process, which is correct and insufficient, so the probe reads `/proc/<pid>/stat` instead, where the process state appears as `T` -- and finding that state byte has the usual trap, since the command name can contain spaces and parentheses, so it is located after the last `)` rather than by splitting on whitespace. The probe answers the whole question in one run: `ptytest stop` spawns `/bin/sleep 1`, gives it its own group, names that group as the terminal's owner, types `^Z`, and then checks four things that could each be faked alone -- that `wait` with `WUNTRACED` returns the child with a stop status naming `SIGTSTP`, that a following `WNOHANG` wait does not take the job again so it was reported rather than reaped, that `/proc` shows `T`, and that after `SIGCONT` to the group the child finishes on its own with status 0. A stop that actually killed the child would satisfy the first check and fail the last two, which is why all four are there. The complaint that prompted folding `/proc` into the probe is worth recording as a lesson about the evidence rather than the code: the previous cycle asked the operator to run one command and then a second and then a third in another window, and the answer was that they were not going to, and they were right not to -- a test whose steps live in an instruction is a test that does not run. Everything a cycle needs verified should be one command that prints its own verdict. Hardening was checked rather than assumed: the stop probe ran three times, `isig` twice, and the full and echo probes once each in sequence, seven runs with no `[sched]` repair line and the board still answering afterwards. The suite is 533 of 533 where it was 523, with ten tests for the state machine: `^Z` stops and reports `SIGTSTP`, a stopped process cannot be reaped, the stop reports exactly once so a polling shell is not told the same news twice, `SIGCONT` clears the signal and wakes the task, both `SIGSTOP` and `SIGTSTP` stop, stopping or continuing a zombie does nothing and does not resurrect it, a stop status can never be mistaken for an exit status in either direction, and a process that exits after being resumed is still reapable with its own code. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2566048 bytes, 61.18 percent of the 4 MB slot, sha256 `624999389ef6734a282f6d5c2089079fe6e34c433d3689b38648dd9f1a1fa748`, flashed at 0x20000 and confirmed on the board by the seven runs above. The operator declined to run the steps by hand, so `User Test` is the operator accepting the automated evidence in this entry rather than a manual pass of their own; that is stated plainly rather than dressed as a manual result. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 91 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and ninety-two entries against the hundred allowed.

#### Next Steps:

Job control is complete: `^C`, `^\`, `^Z`, `SIGCONT`, `SIGWINCH` and foreground process groups all work through a terminal, which means a shell can run a job under a pty and take it back. What is left for an interactive session is `sh` noticing it is running under one -- it should query `isatty(0)` and, when true, stop editing its own lines, because otherwise the discipline echoes and the shell echoes on top of it. That is the last piece before `rnsh` can serve a session instead of refusing at `rnsh.rs:584`, and before full-screen programs are worth attempting. Worth considering alongside it: `ps` shows the task state and so prints `blocked` for a stopped process, and a shell listing jobs would want the process state instead; and `ptytest` has grown four modes and a name one letter from a package tool, so it wants renaming before it becomes load-bearing. Everything else is unchanged from entry 91: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, `rnsh` discarding stdin and merging stdout with stderr, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/pty.rs
- kernel/src/fs/procfs.rs
- kernel/src/scheduler/mod.rs
- kernel/src/scheduler/process.rs
- kernel/src/session.rs
- kernel/src/syscall/handler.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/ptytest.rs
- userland/libc/src/lib.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 93 COMMIT Unreleased 2026-12-12T17:01:21-07:00

#### Coming From:

Unreleased 0ff5f4f

#### Purpose:

Make `sh` work when it is running under a pty, by having it take the terminal over while editing a line and give it back before running a command.

#### Outcome:

The interactive shell runs on a pseudoterminal with one echo and working arrows, which is the last piece before `rnsh` can serve a session. The change is smaller than the problem suggested because the split was already right: `sh` has always edited its own lines, and the pty has always had a discipline, and the only thing missing was for the shell to say which of them owns the terminal at any moment. So `read_line` asks `isatty(0)` once per line and, when true, sets `TC_RAW`, and the caller gives the terminal back before anything runs. Under a pty this is not an optimisation but a requirement: the discipline runs in canonical mode, so it buffers everything until a newline and the shell's per-character `read` would return nothing at all until Enter -- the arrows could not work even in principle, and every keystroke would be echoed once by the discipline and once by the shell's own redraw. Raw mode turns both off together, which is the same decision seen twice, and giving it back before execution matters for the other direction: a command that reads stdin wants lines and echo, and a background job started from that line inherits whatever mode is in force when it is spawned. A session console introduced the one piece this depended on: `SessionConsole` answered `TC_RAW` and `TC_WINSIZE` but not `TC_ISATTY`, so `isatty` said false for the panel, the serial console and every SSH channel -- the shell would have taken the non-terminal path on all three. It now answers 1, and also answers `TC_SETPGRP` and `TC_GETPGRP` against the `fg_pgid` it has carried since before there was a pty, so a caller can use one spelling on every kind of console instead of branching on which it has. The probe answers the question in one command: `ptytest sh` spawns `/bin/sh` on the slave, types `echo PZQ7`, then `exit`, reaps the child, and counts the marker in everything the master received. Two occurrences is correct -- one from the shell drawing the line it is editing, one from the command's own output -- three or more means something else is echoing. Reaping before draining is deliberate and is the same lesson as entry 90: this kernel closes descriptors at reap time, so the slave only reads as closed once the child has been waited for, and end of file is what ends the read loop. The probe was then made to prove it discriminates rather than merely pass: with the takeover disabled, the same run reported three occurrences and `echo PZQ7..echo PZQ7..PZQ7` on the wire, which is the double echo this cycle exists to remove, and the takeover was restored and rebuilt afterwards. The regression this could have caused was checked on the hardware rather than argued about: since a session console now reports itself a terminal, `sh` also takes over the serial console, and `TC_RAW` there turns off output post-processing -- so the serial console was given real commands and inspected byte by byte, and its output still carries CRLF with prompts at column zero. The suite is 539 of 539 where it was 533, with six tests for the mode-switch decision: a pty is taken over and echoes once, a non-terminal is left alone, the disabled takeover produces the double echo that was measured on the board, the terminal is given back so a child does not inherit raw, each line takes it again, and a single echo yields exactly two marker occurrences. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2568336 bytes, 61.23 percent of the 4 MB slot, sha256 `2c55cabdecbdbd4f42ed0a4aeb1e3cc92f8a1c69f3b11297e5680e8ede037a21`, flashed at 0x20000 and confirmed on the board by two consecutive `ptytest sh` runs plus the full, stop and isig probes, and by the serial inspection above. One repair in this cycle is worth naming because it caused two build cycles of confusion: `isatty` returning false was invisible until the probe was run, since nothing else in the shell consulted it, and the first two attempts at the probe hung because a pty read blocks and the drain loop had no end to wait for. Both are recorded rather than smoothed over. Operation is left to the harness: the earlier cycle's request that the operator run several commands by hand was declined, and the standing arrangement is that anything a cycle needs verified is one command that prints its own verdict, which is why the probe grew a mode rather than the entry growing instructions. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 92 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and ninety-three entries against the hundred allowed.

#### Next Steps:

`rnsh` is the reason all of this exists and is now one step away: it refuses an interactive session at `rnsh.rs:584`, and with a pty that answers `isatty`, carries a foreground group, honours `TC_RAW`, and can be given a geometry, it can open a pair, put the slave on the session's three descriptors, and hand the master to the Reticulum link. That is a session-layer change rather than a terminal one, and it is worth doing before full-screen programs, because an interactive `rnsh` is what would make one usable from a desktop. Three things to settle alongside it: the pty's geometry defaults to zero until someone sets it, so a session should set it from whatever the client reports or fall back to something stated; `ptytest` now has six modes and a name one letter from a package tool, so it wants renaming; and the read-until-end-of-file loop that `ptytest sh` now carries is the third time this session has written that same shape, so a small helper would pay for itself. Everything else is unchanged from entry 92: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, `rnsh` discarding stdin and merging stdout with stderr until it has a pty, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/session.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/ptytest.rs
- userland/apps/src/bin/sh.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 94 COMMIT Unreleased 2026-12-12T17:36:07-07:00

#### Coming From:

Unreleased a3d9600

#### Purpose:

Serve interactive sessions over Reticulum by giving an `rnsh` session a pseudoterminal and running the userland shell on it.

#### Outcome:

`rnsh` with no command now opens an interactive shell over the link, with a working prompt, line editing, arrows, `^C` and a window size taken from the client, which closes the loop the pty work began. The design that made it small is that the terminal belongs to the session channel and not to a task: `start_command` attaches a pair, and `SessionChannel`'s `read`, `write`, `push_input` and `take_output` reach the pair instead of their byte rings when one is attached. Nothing above the channel had to learn what a pty is -- not the fd table, not the ELF loader, not the shell -- so the feature is a delegation rather than a second kind of session. The alternative was to seed an interactive session's descriptors with a different inode, which would have put a pty-shaped branch into every consumer of a session. Four faults were found by running it, and the first three all presented as the same symptom. The shell echoed every keystroke twice, and the probe that settled it was `stty raw` typed into a live session: after that the line appeared once, which proved the plumbing worked and the shell was simply not asking for it. The reason was that `run_session` runs the kernel shell and not `/bin/sh` -- the kernel shell has its own line editor and knows nothing about termios, so it echoed on top of the discipline. Interactive `rnsh` now runs `run_userland_at("sh")`, the same shell the panel runs, and an interactive session over radio is the same shell as the local console rather than a different one that happens to be reachable. Second, `stty size` answered `0 0` because the client's geometry travels inside the `ExecuteCommand` array at indices 6 and 7 and nothing read it; `parse_exec_size` now does, and the probe reports `24 80` from what the client sent. Third, once raw mode was on, the shell's own newlines stopped being turned into CRLF, because the discipline that would have done it is exactly what raw mode switches off -- so every line stair-stepped. The shell now writes `\r\n` itself while it holds the terminal. Fourth, and the one that mattered most: `^C` at an interactive session echoed and did nothing, because the pair's foreground group was never set -- `tcsetpgrp` went to the channel, and the discipline reads the pair. `SessionChannel::set_fg_pgid` now propagates to the attached pair, which is the one place both the syscall and the ioctl funnel through, and `^C` then interrupted `sleep 5` and returned the prompt. A leak of the same shape as entry 90's was written and caught before it shipped: `detach` existed but nothing called it, so four pairs would have been allocated once each and never returned, refusing the fifth interactive session on a boot. `session::destroy` now releases the pair, and six consecutive interactive sessions were run to prove the pool recycles. Verified on hardware: an interactive session prints the userland banner and prompt, executes a command with one echo, reports the client's `24 80`, interrupts a running `sleep 5` with `^C` and returns a prompt, and six such sessions in a row all succeed. Regressions checked rather than assumed: one-shot `rnsh -- uname -a` and `-- ls /` still work and still exit 0, the serial console is unaffected, and `ptytest` and `ptytest sh` still pass. The module documentation in `rnsh.rs` claimed there was no PTY on this kernel and that stdin was discarded, both of which stopped being true, and it now describes what the server actually does and keeps only the limitation that is still real, which is that stdout and stderr are merged because a session channel has one output ring. The suite is 546 of 546 where it was 539, with seven tests for the attachment: four simultaneous sessions fit and a fifth does not, a finished session returns its pair, six sequential sessions all get one, and the size is parsed as `(cols, rows)` from indices 6 and 7 while an absent geometry stays absent rather than becoming 80x24. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2571328 bytes, 61.31 percent of the 4 MB slot, sha256 `d2a24fb58c2ff785047100387785bdbeead8b547e6f355fc13834377b546b83a`, flashed at 0x20000 and confirmed by the runs above. All of that verification was performed by the harness with the Reticulum client on this machine, because the operator stated plainly that they were not going to run a list of commands by hand, and the evidence here is the client transcripts rather than a manual pass. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 93 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and ninety-four entries against the hundred allowed.

#### Next Steps:

Six entries remain before the hundred-entry ceiling and the log has no defined behaviour there, which is a decision for the operator and not a thing to discover by hitting it. Work that would earn those entries: a full-screen program is now the only thing the terminal cannot do, and trying one would show whether anything else is missing; `ps` still reports the scheduler's task state and so prints `blocked` for a process that is stopped; `ptytest` has six modes and a name one letter from a package tool and has become load-bearing enough to deserve a rename; the pty pool is a fixed four and a session that leaks one refunds nothing until it is destroyed, which held for six runs but is not the same as being bounded by construction; and the `Ssh` arm still reports no geometry because connecting a channel never reads the size from the pty request, which is the same gap this cycle just closed for `rnsh` and would close the same way. Everything else is unchanged from entry 93: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/pty.rs
- kernel/src/drivers/rns/rnsh.rs
- kernel/src/session.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/sh.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 95 COMMIT Unreleased 2026-12-12T17:42:16-07:00

#### Coming From:

Unreleased f8b82b6

#### Purpose:

Make an SSH session report the terminal size its client asked for, which the `Ssh` arm had been answering zero to since the geometry work began.

#### Outcome:

An SSH session now reports the size the client sent, and a resize reaches the program while it runs. The fault was a gap between two working halves rather than a mistake in either: the `pty-req` parser had read columns and rows out of the request into the `Channel` since the server was written, and `TC_WINSIZE` had answered honestly since entry 88, and nothing joined them -- `SessionChannel::winsize()` matched on the panel and returned zero for every other kind. The size is now recorded on the session channel when the shell starts, carried from the `Channel` that parsed it, and `winsize()` answers from the client first, the panel second, and zero last. The panel keeps its place because it is still the one console whose geometry the kernel owns outright; the client wins because its size is a fact about the screen a person is looking at. Recording the size on the channel rather than only at shell start means an `exec` also gets it, since a program started by one may still ask how wide it is. `window-change` was handled for the first time as well: it had been in neither the parser nor the dispatcher, so a client that resized got nothing, and the session now takes the new geometry live. Testing it required provisioning, which is state on the board and is recorded here rather than done quietly: SSH password login is disabled and there was no account, so `/etc/authorized_keys` was written from the serial console with this machine's public key. With that, four things were verified against real clients. An SSH `exec` with no pty reports `0 0`, which is the honest answer and was not true before. An interactive `ssh -tt` reports the size the client's terminal had, checked at 43x132, 24x80 and 50x200 because three values that differ catch an off-by-transposition that one would not. A resize mid-session moves a live session from `24 80` to `40 120`, which is `window-change` reaching a running shell. And an interactive SSH session runs the userland shell with a `root@esp32s3` prompt, which is the entry-93 path still working. Testing also found a fabrication worth removing: `Channel::new` defaulted `pty_cols` and `pty_rows` to 80 and 24, so an `exec` with no pty claimed a geometry nobody sent -- the exact thing the `TC_WINSIZE` design rejected, sitting one layer away in a default. Both now start at zero, and an `exec` reports `0 0` because a client that asked for no terminal has no terminal to describe. Regressions checked rather than assumed: one-shot `rnsh -- uname -a`, interactive `rnsh`, `ptytest` and `ptytest sh` all still pass, and the serial console is untouched. Two documentation corrections belong with the change: the `winsize()` comment still said only the panel had a geometry and that everything else answers zero, and it now names the three sources in order and says that a channel carrying a number it never passed up is what made this arm wrong; the `rnsh` module docs, corrected in entry 94, were left alone. The suite is 553 of 553 where it was 546, with seven tests for the size rules: no pty means unknown rather than 80x24, the client's number wins, a zero-size request does not erase a size sent earlier, the panel is the fallback and loses to the client, `stty size` prints rows before columns, and a resize applies live. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2572000 bytes, 61.32 percent of the 4 MB slot, sha256 `923415c3167d75fbba9db605fe3e8330b679d840df1ce389a0f82209ad14b39f`, flashed at 0x20000 and confirmed by the four client checks above after the final rebuild. All verification was performed by the harness against real SSH clients on this machine. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged and entries 1 to 94 are untouched, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, eligible repository-relative paths only in Files Modified, allowed Status values, and ninety-five entries against the hundred allowed.

#### Next Steps:

Five entries remain before the ceiling and the log still has no defined behaviour there, which is the operator's decision and the most pressing item on this list. Beyond it: the SSH server now has three sizes to reconcile and no way to report them, so `stty` on an SSH session names the geometry but nothing surfaces which source answered, and a debug line in the boot log or a `TC_WINSIZE` variant that names its source would make a future regression one readout instead of a client test. The pty pool is a fixed four, which held for six interactive `rnsh` sessions and is not bounded by construction. `ptytest` has six modes and a name one letter from a package tool. A full-screen program is still the only thing the terminal cannot attempt, and trying one would show whether anything else is missing. `ps` reports the scheduler's task state, so a stopped process reads `blocked`. And the log should say what happens at a hundred before it is reached rather than after. Everything else is unchanged from entry 94: the twelve-entry history and the uncapped `/root/.sh_history`, the keys the escape table still omits, Tab with no completion, the panel and `BLE_KEY_READ` competing for one key queue, the uid on an allow entry reported but not enforced, the BLE and ATT counters reachable only by ioctl, the panel banner asserting `ready` as literal text, an unbounded RMT `wait`, the unexplained `IllegalInstruction` dump from entry 76, the shell startup line duplicating the banner, the Reticulum shell's two open questions, the SSH reconnect floor, the espfs corruption from entry 59, the compiled credential in history at `a5d0161`, the missing bounds assertion on `PEER_KEY_LEN`, the LEDC backlight parked behind the panel's claim on GPIO 46, the unreproduced watchdog reset after flashing, and where a sixth NVS record goes.

#### Files Modified:

- kernel/src/drivers/ssh/channel.rs
- kernel/src/drivers/ssh/mod.rs
- kernel/src/session.rs
- tools/tests/logic_tests.py

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---
