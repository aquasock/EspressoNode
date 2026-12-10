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
