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
