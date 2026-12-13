## 1 COMMIT Unreleased 2026-12-12T17:49:00-07:00

#### Coming From:

Archived log `archived_logs/core-log-2026-12-12T1747.tar.gz`, holding entries 1 to 96 from `a366a75` through `f0ca76e`, archived at the operator's instruction with five entries of headroom remaining rather than at the hundred-entry ceiling.

#### Purpose:

Hand off the live project state at the first rollover of this log, so a reader starting here knows what the system does, what it is built from, and what is known to be unfinished.

#### Outcome:

EspressoNode is a `no_std` unikernel in Rust for a Waveshare ESP32-S3-LCD-1.47B, and the work this log recorded leaves it with a terminal stack that is complete end to end. The kernel now has pseudoterminals: `/dev/ptmx` mints a pair per open, `/dev/pts/N` resolves by name, and a line discipline on the slave does erase, kill, line buffering, echo and `ISIG` itself, so a program under one reads finished lines and never sees a backspace. Sessions report their geometry through `TC_WINSIZE`, which answers from what the client reported first, from the panel's own display second, and with zero last, where zero means unknown rather than an assumed 80x24. `isatty` is a request rather than a `termios` probe, and both session consoles and pty pairs answer it. Job control is complete: `^C`, `^\` and `^Z` raise `SIGINT`, `SIGQUIT` and `SIGTSTP`, `SIGCONT` resumes, `SIGWINCH` follows a resize, a `Stopped` process state exists that cannot be reaped and a `wait` status distinguishes a stop from an exit. The userland shell runs on all of it, taking the terminal into raw mode while it edits a line and giving it back before executing, so the panel, the serial console, an SSH session and an interactive `rnsh` session all run the same shell with one echo and working arrows. `rnsh` serves interactive sessions over Reticulum on an attached pair, and SSH reports the size its client asked for and follows a mid-session resize. What the log also records is how much of this was found by running it rather than by reading it: a lock inversion between two spinlocks that would have hung the board, a `cleanup_process_fds` that never notified inodes and so leaked pty slots and never fired FAT32's clean flag, a signal exit that entered a nested trap and reset the board under repeated interrupts, a fast path in the shell that bypassed its own row accounting, and a display window one row short that only showed when a line wrapped. Verification at this point is 553 host tests, an image of 2572000 bytes at 61.32 percent of the 4 MB slot with sha256 `923415c3167d75fbba9db605fe3e8330b679d840df1ce389a0f82209ad14b39f`, and a board reachable at 10.10.0.32 over SSH and over Reticulum at destination `6cddf55309935ac98d74a69f77d9e702`. Two changes to the board's own state were made while testing and are recorded rather than left implicit: SSH password login is disabled and no account existed, so `/etc/authorized_keys` was written from the serial console with the operator's public key, and the `ptytest` probe was added to exercise all of the above. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry as the archival handoff the syntax defines: it identifies the archive by filename, summarises the live project state, uses `N/A` for the stages that do not apply to a rollover, and numbers the new log from one.

#### Next Steps:

The terminal work is done, so the useful next question is what the terminal cannot yet do rather than what is missing from it: a full-screen program is the only thing it has never attempted, and trying one would show whether anything else is absent. Alongside that, `ps` lists tasks and so prints `blocked` for a process that is stopped, when the `T` state exists and is correct in `/proc/<pid>/stat`; `ptytest` carries seven modes and a name one letter from a package tool, which the operator has already mistyped once; the pty pool is a fixed four, returned at session end and verified over six consecutive runs but not bounded by construction; history keeps twelve entries against an uncapped `/root/.sh_history`; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; and the shell startup line duplicates that banner. Two items carried from earlier are unverified and should be looked at before anyone acts on them: a note about an SSH reconnect floor, since no reconnect logic could be found in the SSH driver when the size work was done, and the bounds assertion on `PEER_KEY_LEN`, where the buffer is sized for exactly the sixteen-slot array and the loop cannot exceed it, so the gap is robustness rather than a live overflow. The older and genuinely unexplained items remain the espfs corruption from the original entry 59, the `IllegalInstruction` dump from the original entry 76, and an unreproduced watchdog reset after flashing. Two items sit outside this repository and are reported rather than edited because `.ai/core.md` is operator-only: it still names the Arduino Nano ESP32 and the T Watch Ultra, and the README still describes UART0 and a `uart` feature where the kernel uses `jtag-serial`. Finally, the prior log recorded in its entry 96 a correction worth carrying forward: this log has always documented what it does at a hundred entries, and four cycles asserted otherwise without checking, which is the reason a question with a written answer should be looked up before it is written down as open.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 2 COMMIT Unreleased 2026-12-12T17:51:47-07:00

#### Coming From:

Unreleased bff338b

#### Purpose:

Correct the README where it described hardware and numbers this project no longer has, and document the terminal stack that the last several cycles built.

#### Outcome:

The README described a board the project stopped using. It named the ESP32-S3-WROOM-1-N16R8 in the badge, the introduction, the hardware table and the closing verification line, and it described the console as UART0 through a CH343 USB bridge with a note telling a reader to switch `esp-println` from `uart` to `jtag-serial`. The board is a Waveshare ESP32-S3-LCD-1.47B whose console is the ESP32-S3's native USB Serial/JTAG with no bridge fitted, and `kernel/Cargo.toml` selected `jtag-serial` already, so the note was instructing a reader to make a change that had been made long before. The hardware table gained the fitted 172x320 ST7789 with its SPI3 pins, the BLE keyboard as the seat's input, and the header pins U2 actually breaks out, all taken from `BRD-001`, `BRD-002` and `BRD-004` in the reference library rather than from memory. The note now states what is true, including that `esp-println` admits exactly one of `jtag-serial`, `uart` and `auto` and that asserting DTR resets the chip, which is the reason a raw `termios` open behaves differently. Three numbers were wrong and all three were measured before being changed: the userland suite is 220 ELFs and not 210, the image occupies 61.32 percent of the 4 MB factory partition and not 51.69, and the host suite is 553 tests across 11 harnesses and not 255 across seven. The two subsystems the last cycles produced had no documentation at all beyond a device-table row, so they gained one: a new section 3.9 covers sessions and channel delegation, the pseudoterminal pair and its pool, the line discipline including `ISIG` and `MAX_CANON`, the three sources `TC_WINSIZE` answers from, job control and the `Stopped` state, the panel console as `seat0` with its scroll ring and CSI handling, and what has actually been verified on hardware. The device table gained the nodes that were never listed: `ptmx` and `pts` with their seven terminal ioctls, `lcd0`, `sd0`, `rgb0` and `btn0`. The prompts in section 6 were wrong in a way a reader would notice immediately, since they were documented as `EspressoOS:~$` when the shell builds `hostname:cwd$` and prints `esp32s3:~$` or `root@esp32s3:~$`, so they were corrected and the panel and Reticulum sessions were added beside the serial and SSH ones. Two errors were found while checking the work rather than while writing it. A ToC anchor for section 3.2 had been broken since the heading gained `& Protection` and the link did not; a scan of every internal anchor found it, and the scan's first version reported five false positives because it collapsed the double hyphen GitHub produces where an em-dash was removed, which is worth recording as the reason a tool's output was checked rather than trusted. And the historical changelog was left alone deliberately: Phases 26 and 27 record 255 tests across seven harnesses and 210 ELFs at 51.69 percent, which was true when they were written, so those lines keep their numbers and the current figures live in the status section instead, where one edit had to be undone because it had put a present-day count inside a past record. One claim was narrowed rather than shipped as written: an earlier draft said `SIGWINCH` works on the panel, and the panel has no size to change and never raises it, so the sentence now says what was verified and over which transports. The suite is unchanged at 553 of 553 because no code was touched, and no image was built or flashed. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, one path in Files Modified, allowed Status values with `N/A` where no build or deployment happened, and the second entry of the new log.

#### Next Steps:

The README now matches the board and the terminal work, so the documentation drift that remains is in places a cycle cannot reach without approval: `.ai/core.md` still names the Arduino Nano ESP32 and the T Watch Ultra and is operator-only, and a comment in `kernel/src/drivers/uart.rs` still attributes the native-USB case to the Nano and the NORA-W106 rather than to the board in hand. The status section carries several claims older than this cycle that were not audited, including the PSRAM carve-up figures, the 128 KB SRAM heap, the syscall table and the filesystem capacities, and a future doc cycle should measure rather than re-read them. Beyond documentation the open items are unchanged: a full-screen program is the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; history keeps twelve entries against an uncapped file; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified and should be looked at before anyone acts on them.

#### Files Modified:

- README.md

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 3 COMMIT Unreleased 2026-12-12T17:59:09-07:00

#### Coming From:

Unreleased 9586ba0

#### Purpose:

Make shell history recall reach the commands most recently typed instead of the oldest ones, and stop the history file growing without bound.

#### Outcome:

Both halves of the defect were in the same file and each made the other worse. `load_history` read 768 bytes from offset zero, which is harmless while a file is small and wrong the moment it grows: the board's `/root/.sh_history` held 1299 lines and 15781 bytes, so the loader was filling its twelve slots from roughly the first sixty commands ever typed. Pressing the up arrow reached into the project's early days and never into the command before last, which is worse than having no history at all because it looks like it works. The loader now seeks to the end, steps back by a 4096-byte window, and reads from there; a window that begins mid-file begins mid-line, so it skips to the first newline and the first entry loaded is whole. A failed seek falls back to reading from the start rather than losing history entirely. The second half is that nothing ever trimmed the file, which is what allowed it to reach fifteen kilobytes while twelve entries were shown. `record_history` now calls `trim_history_file`, which reads the size, and once it passes 8192 bytes rewrites the file with its last 4096, starting at a line boundary for the same reason the loader does. Checking against a size rather than trimming on every command keeps the read and write amortised: the file doubles and is then halved, so a rewrite happens once per several thousand commands rather than once per keystroke. Four filesystem behaviour claims were verified rather than assumed before relying on them, and one of them was worth the check: `seek` is generic over inodes and `SeekFrom::End` resolves through `inode.size()`, so a seek works on the espfs root where the history file lives, and `SEEK_SET`, `SEEK_CUR` and `SEEK_END` had to be added to libc because only the raw `seek` wrapper existed. Verified on hardware in three places. Over SSH, typing `echo FIRSTAAA` then `echo SECONDBBB` and pressing up once recalled `echo SECONDBBB`, the most recent command. The evidence that this is the defect and not a coincidence is the file itself: its first bytes are `uptime` and `pwm config 0 4 1000 50`, commands from early in the project, while its tail holds what had just been typed, so the old loader was demonstrably reading from the wrong end. The trim then took the file from 15781 bytes to 4103, and recall across a fresh session on the trimmed file returned `exit` and then `echo SECONDBBB` in that order. The serial console was checked separately because it runs the same shell with its own history, and it recalled `echo SERTEST` correctly. Regressions checked rather than assumed: `ptytest`, one-shot `rnsh` and an interactive `rnsh` session all still pass. The suite is 563 of 563 where it was 553, with ten tests for the two rules: the newest command is the first recalled, a long file does not hand back its earliest entries, a window cut mid-line never yields half a command, a small file is read whole, the file stays bounded after two thousand commands, the trim keeps what is recent and drops what is old, the memory after a trim still holds the newest entries, a trim starts on a whole line, the memory holds twelve, and one test asserts that reading the head would have produced a different answer than reading the tail so the fix cannot silently revert. That last test was also run against a model of the old code outside the suite, which recalled `cmd0095` where the new code recalls `cmd1199`. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2572448 bytes, 61.33 percent of the 4 MB slot, sha256 `1654b4b8016e5dde388bf022268653af4bb503665ff5c37d715009bf03384d2b`, flashed at 0x20000 and confirmed by the checks above. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, three paths in Files Modified, allowed Status values, and the third entry of the new log.

#### Next Steps:

The history defect is closed, so what remains in that file is the twelve-entry depth: `HISTORY_MAX` is unchanged, which is fine now that the twelve are the right twelve, but a shell with a bounded file could afford to recall more than a dozen and the number is a round one rather than a useful one. Beyond it the open items are unchanged: a full-screen program is the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified and should be looked at before anyone acts on them. The oldest unexplained items are still the espfs corruption from the original entry 59, the `IllegalInstruction` dump from the original entry 76, and an unreproduced watchdog reset after flashing. Documentation outside this cycle's reach: `.ai/core.md` still names the Arduino Nano ESP32 and the T Watch Ultra, `kernel/src/drivers/uart.rs` attributes the native-USB case to the same retired board in a comment, and the README's status section carries figures older than any cycle in this log that a future documentation pass should measure rather than re-read.

#### Files Modified:

- tools/tests/logic_tests.py
- userland/apps/src/bin/sh.rs
- userland/libc/src/lib.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 4 COMMIT Unreleased 2026-12-12T20:09:47-07:00

#### Coming From:

Unreleased 33a2091

#### Purpose:

Fix the espfs corruption recorded as unexplained since the original entry 59, which turns out to be the watchdog resetting the board while compaction erases a half of flash.

#### Outcome:

The mechanism is now established and reproduced, and it was the one entry 59 could not find because it looked for data damage rather than for a reset. `compact()` erases an entire half of the log -- 999 sectors, 3.9 MB -- in a loop with no `watchdog::feed()`, while holding a `Mutex<FsState>` that calls `interrupts::disable()` for as long as the guard lives, so no task runs and no periodic feeder gets a turn either. The RTC watchdog is armed at 10 s, confirmed by asking the board rather than reading the source. `format()` erases the same amount and already carried this feed, and its own comment says why: without it the timer reset the board mid-format, the next boot found no superblock, and the node boot-looped. Compaction never got the same treatment, and there was exactly one `feed()` call in the whole module, inside `format`. Reproduced before fixing. Writing 600 KB of random data over the serial console printed `[espfs] compacting half 1 -> 0` and then the board reset with `reset_reason: RTC Watchdog Reset` and no panic text, which is the signature of a watchdog rather than a fault. The fix is three feeds: one per sector in the erase loop, one per file while writing the plan, and one per chunk while copying extents out of the old half. Verified in three parts. First, the same 600 KB write that had reset the board completed. Second, a bounded test on a clean filesystem wrote 2.4 MB, triggered a compaction, and saw zero resets. Third, and this is the one that matters, four files were digested, a further write forced a compaction, and the same four digests came back byte-identical, so compaction both survives and relocates live data correctly -- a count of files readable after the fact would not have shown that. Two things about this cycle belong in the record because both were mine. My first overloaded the filesystem: 14 files of 300 KB is 4.2 MB into a 3.9 MB half, which compaction cannot relocate, so every write triggered a compaction that could never succeed and the board sat thrashing for minutes. That was a bad test, not a kernel defect, and it obscured the result until the operator suggested restoring the backup instead of waiting it out. The board was restored from `backups/esp32s3-flash-2026-12-12T1802-waveshare-pty.bin`, verified by hash before writing, and the fixed kernel flashed over 0x20000 so the restored espfs was untouched; `/etc/authorized_keys` and `/root/.sh_history` were both confirmed present afterwards and SSH was confirmed working. Second, I compared a flash readback against `target/xtensa-esp32s3-none-elf/release/kernel` and got a mismatch, which is wrong because that file carries debuginfo at 18 MB while the flashed image is 2.5 MB; compared against the saved image instead it matched exactly, and that check is how the board is known to be running this build rather than assumed to be. The same mistake was made once in the backup cycle and once here, so it is worth writing down that the artifact to compare is the output of `espflash save-image`, not the cargo binary. A fresh 16 MiB backup was taken from the repaired state, `backups/esp32s3-flash-2026-12-12T2006-waveshare-espfs-fix.bin`, sha256 `0587bda5714501627185f58a29fccf0a81bb5e99c591b18106be0dd4b61858f1`, whose app region matches the built image and whose five NVS records all read back. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2572720 bytes, 61.34 percent of the 4 MB slot. The suite is unchanged at 563 of 563 because the change is three calls in a driver path no host test exercises, and that gap is recorded rather than glossed: the evidence for this fix is the hardware reproduction and the digest comparison, not a unit test. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, one path in Files Modified, allowed Status values, and the fourth entry of the new log.

#### Next Steps:

The espfs item leaves the unexplained list, which now holds the `IllegalInstruction` dump from the original entry 76 and an unreproduced watchdog reset after flashing, and that second one deserves a second look now that a watchdog reset has been shown to be reachable from a long flash operation -- the two may be the same shape. A host test for the compaction path would close the gap this cycle leaves: the fix is verified only on hardware, and a test that drives `compact()` through a small geometry on the host would catch a regression without needing 2.4 MB of writes and a board. Also worth reconsidering is that compaction is invoked from inside a mutex that disables interrupts, since feeding the watchdog works around the timeout but does not shorten the window during which nothing else on the machine can run; a full filesystem currently stalls everything for the better part of a minute. Everything else is unchanged: a full-screen program is the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- kernel/src/fs/espfs/mod.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 5 COMMIT Unreleased 2026-12-12T20:27:36-07:00

#### Coming From:

Unreleased a13b454

#### Purpose:

Add the first user-facing application that is not a system utility: a clock drawn as a box from the panel's own glyph set.

#### Outcome:

`/bin/clock` prints the current time inside a 24-cell frame built from U+250C, U+2500 and friends, the same characters the panel's welcome banner uses, so it looks deliberate on the glass rather than like ASCII pretending. The width is not a style choice: 24 cells is `GRID_COLS`, exactly one panel row, and a frame any wider would wrap there and break its own border while a narrower one would sit off to the left of an otherwise full-width display. The program prints text and nothing else, which is the decision this cycle was actually about. There is no "draw this string at this cell" ioctl on `lcd0` -- `LCD_IOC_CHARS` exists but calls `char_test`, a hardcoded ruler for diagnosing glyph placement -- and the panel's terminal redraws its grid whenever the session has output, so anything written straight to the display would be wiped by the next prompt. Writing to the display directly would therefore have needed a new API and a screen-ownership mode, and it would have produced an application that only exists when somebody is standing at the board. Printing instead makes the same program work over the serial console, SSH, the panel and an interactive `rnsh` session, which matters because the last several cycles were spent making those four paths equivalent. The cost is stated in the program's own documentation: on a serial terminal the box glyphs render at whatever the emulator does with them, which may not be the panel's font. A board with no RTC and no NTP has neither the time nor the date, so the program reports `no clock set` and uptime rather than printing 00:00:00, which would look like a working clock that happens to be wrong. Three things went wrong before it printed correctly and all three were mine. The first version used `static mut` scratch buffers and hand-rolled padding, which was needless complexity in a first application. The second used `format!`, which does not exist in `no_std`, and the build failed on three call sites. The third replaced it with `{:^22}` centring through `format_args!` and printed `ESPRESSO NODE` flush against the left bar with no padding at all, because the width does not apply that way -- that one is worth recording because it compiled, ran, and produced a visibly wrong result rather than an error. The final version centres by slicing a run of spaces and formats numbers through a small `put_num` that writes digits into a stack buffer, which is deterministic and needs no allocator. The date conversion is Howard Hinnant's civil-from-days, copied deliberately from `/bin/date` rather than reinvented, and that algorithm is already covered by the host suite. Verified on three consoles: the serial console, SSH and `rnsh -- clock` all print the same box, and the frame was confirmed to be exactly 24 cells in all three variants so it cannot wrap on the panel. Not verified on the panel itself, because the panel's shell cannot be driven remotely and there is no way to type into it from here; the output path is the same plain text the banner already uses and the width is right, but that is an argument rather than a sighting. `ptytest` still passes and the suite is 570 of 570 where it was 563, with seven tests for the two pieces written by hand: zero-padding to width including the year, a number longer than its width not being truncated, every row being exactly 24 cells so the frame cannot wrap, content staying centred to within one cell, long content being truncated rather than breaking the border, and the minute and second bounds. The application compacts to 6840 bytes, well inside the 32 KB PSRAM slot, and appears in the `APPS` list in `kernel/build.rs` -- which is required, since a source file alone is not built, a trap the `button` tool fell into once. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2579856 bytes, 61.51 percent of the 4 MB slot, sha256 `cac0652395c50f10537de93fe991f53a22c4f500425e96905e692c63dfec9cb0`, flashed at 0x20000 and confirmed by the three console runs above. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, three paths in Files Modified, allowed Status values, and the fifth entry of the new log.

#### Next Steps:

The clock is deliberately the smallest thing that could work, so the next question is whether an application may own the display at all. `lcd0` has no cell-addressed text API and the panel redraws over anything written directly, so a program that wants a full screen needs both a draw call and a mode in which `panelterm` suspends its redraw while someone else owns the glass. That is a real design decision and should be taken explicitly rather than grown around. Two smaller things this cycle leaves: the clock prints once and exits, so a `clock -w` that repainted on a timer would show what a long-running panel application feels like, and that would immediately run into the redraw problem above. Everything else is unchanged: a full-screen program is still the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- kernel/build.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/clock.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 6 COMMIT Unreleased 2026-12-12T20:41:30-07:00

#### Coming From:

Unreleased e79abdb

#### Purpose:

Let a program repaint rows it has already printed, so the clock can refresh once a second in place instead of being a one-shot timestamp.

#### Outcome:

`/bin/clock --watch` repaints the same five-row box every second until interrupted, and the panel gained the one behaviour that makes repainting possible. The mechanism is `cursor_up` on the panel. Its bound was `SPAN`, the row count of the logical line being edited, which resets to one at every newline -- so after a five-line box the escape that a refreshing program emits could never step back into the rows it had written, and the repaint would have appended and scrolled. The rule now allows a step past the line's own rows when the current line is empty, which is exactly the case at the top of a redraw, and keeps refusing it when the line holds text, which is the case a stray escape would arrive in. Only the first such step is conditional, because once it is taken the cursor really is on a committed row and every further step is the same operation. This is not a full-screen mode: the box is seven rows of ordinary scrollback that happen to be rewritten, and printing past it scrolls it away like anything else. Exiting needed no work at all, which is worth recording because it is the part that looked like it would be hard: `^C` already becomes `SIGINT` to the terminal's foreground group on every console, and the program installs no handler, so the kernel ends it. Verified before writing any of it -- `sleep 30` was interrupted on the serial console and returned a prompt in under a second, and `sleep_ms` busy-yields through `uptime_ms`, a syscall, so a looping process traps often enough for the signal to be delivered. The loop itself is draw, `sleep_ms(1000)`, `ESC[7A` and `\r`, repeat. On hardware the serial console showed four cursor-up escapes and five distinct advancing timestamps, and SSH showed the box repainting from `03:41:21` to `03:41:22`. The model tests caught a defect in my own second attempt that the hardware would have shown only as a slowly growing display: `cursor_up` leaves the column at the end of the row, exactly as a terminal does, so the carriage return is not decoration -- without it the first cell of each repaint wraps and adds a row, and the box grows by one row per second. The escape is sent as `ESC[7A\\r` together and there is now a test asserting that omitting the `\\r` makes the repaint accumulate rows, so the trap cannot be reintroduced silently. One test that encoded the old invariant was rewritten rather than deleted: an escape on a blank line used to be refused and is now permitted, so that test now asserts the permission and a new one asserts the protection that still holds, that an escape cannot leave a line containing text. Not verified: the panel itself, because its shell cannot be driven remotely and there is no way to type into it from here. The kernel side is exercised by the model and the same bytes are proven on three other consoles, but seeing the box repaint on the glass is an argument rather than a sighting and the operator has not reported one. The suite is 578 of 578 where it was 570, with eight new tests: a blank line can step into committed rows, a line holding text cannot, one step past the line is allowed and further steps are unconditional, the ring start is never crossed, three seven-row repaints return to the same head, and the same cycle without the carriage return grows. The application compacts to 8452 bytes, well inside the 32 KB slot. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2581536 bytes, 61.55 percent of the 4 MB slot, sha256 `7a025a98cc05a87f63885545246c0fa62317416e75074b2fd1582d3834e6653e`, flashed at 0x20000 and confirmed by the serial and SSH runs above. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, three paths in Files Modified, allowed Status values, and the sixth entry of the new log.

#### Next Steps:

The panel has still not been seen repainting, and that is the one thing this cycle leaves open; the next opportunity to load a program there should run `/bin/clock --watch` and confirm the box updates rather than scrolling. Two things follow from the mechanism once it is confirmed. The relaxation is bounded by `SCROLL_ROWS` and by the ring start, but it is a real weakening of the invariant that a stray escape cannot reach scrollback, and a program that emits `ESC[nA` on an empty line with no intention of repainting will now move the cursor; if that ever bites, the tighter rule is to allow the step only for a counted number of rows matching what the program printed, which would need the panel to remember a second span. And a `clock --watch` that repaints every second is the cheapest possible test bed for anything that redraws on a timer, including whether the panel's redraw rate can keep up with a one-second refresh on a display that shares its task with the BLE stack. Everything else is unchanged: a full-screen program is still the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- kernel/src/drivers/panelterm.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/clock.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 7 COMMIT Unreleased 2026-12-12T21:20:32-07:00

#### Coming From:

Unreleased a9eaacb

#### Purpose:

Make the panel's clock refresh usefully and let it be interrupted, which turned out to need four separate things rather than one.

#### Outcome:

Four faults, none of them where the symptom pointed. Reported first as the panel being slow to refresh and Ctrl+C not working, and the second turned out not to be a signal problem at all: `hid_to_ascii` had no control-modifier handling, only shift, so Ctrl+C from the keyboard arrived as a plain `c` and the kernel never saw `0x03`. The signal path had been correct since the job-control cycles. Letters now map through the modifier to the ASCII control block, Ctrl taking precedence over Shift because a control code has no case, which is the same shape as the arrow keys that were missing from this function once before: the decoder is a table and an unlisted case is silence rather than an error. A counter, `hid_keys_control`, was added so the two failures stay distinguishable -- a keystroke that never arrives and one that arrives and is dropped look identical from the outside, and the number says which. On the board it read 1 after a single Ctrl press, so the decode path is live and confirmed. The slowness was two independent costs. The first was a false premise: the panel ran at 8 MHz because it was believed to share its bus with the SD card, and on the board this project actually uses it does not. The card is SPI2 on GPIO 14, 15, 16 and 21; the panel is SPI3 on GPIO 40, 45 and 42, with separate drivers and separate locks and no shared pin. That was true of the ASX00061 carrier the SD driver was written for, and the module header and a comment in the mount path still said so, which is why the caution outlived the hardware. Measured with `time lcd fill`, which pushes 110,080 bytes: 140 ms at 8 MHz, 50 ms at 40, 39 ms at 80. Past 40 the transfer overhead dominates the wire time and the ST7789 write cycle is specified to about 62.5 MHz, so 40 is the default and 80 would have been both slower to gain and outside the part's rating. The second cost was mine: each `println!` is one `write` syscall and the panel redraws when new output appears, so a seven-line box caused about seven redraws per frame. A redraw measured 144 ms at the old clock, so seven of those is the second the operator saw. The clock now assembles the whole frame in a stack buffer and emits it in one write, and `panel_redraw_ms` reports 35. A third fault was found while looking: `redraw()` held four interrupt-disabling spinlocks across the entire thirty-row draw, and since `Mutex::lock` calls `interrupts::disable` the timer tick was stopped for the length of a full screen push -- nothing was preempted, the shell task never ran, and a keystroke whose delivery needs the shell could not have been processed even after the decode was fixed. It now copies one row out under the locks and releases them before touching the bus. Row skipping was added at the same time, so a frame whose rows have not changed pushes nothing at all: `panel_rows_drawn` and `panel_rows_skipped` are the readout, and at boot 18 of 60 rows were skipped. `lcd spi` was added to report the rate and `lcd spi <hz>` to change it, because the panel has no read line (DEV-001) and a clock too fast for the wiring shows up as garbled pixels rather than as an error, so the rate has to be steppable without a reflash. The operator confirmed the screen looks correct at 40 MHz, which is the only evidence there can be for that. Not verified: none of the panel-side behaviour was observed by the harness, since the panel's shell cannot be driven remotely; the clock on that console, the Ctrl+C interrupt there, and the visual result all rest on the operator's report, which is what the last line of Status records. The suite is 586 of 586 where it was 578, with eight tests for the modifier: Ctrl+C is 0x03, Ctrl+Z is 0x1A, the right-hand Ctrl counts the same, Shift still produces capitals when Ctrl is absent, Ctrl wins over Shift, every letter in the block is reachable, and no control code lands in the printable range. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2584960 bytes, 61.63 percent of the 4 MB slot, sha256 `566935b85dea2c6e85de4cf8ccfaaeb7c554a66cedf967c07ac4bbf1eda4a634`, flashed at 0x20000 and confirmed by the counters above and by the operator on the glass.

#### Next Steps:

The panel is now fast enough to be worth watching, and the next question is whether a repaint can be made cheaper still by having the panel skip the ring scan as well as the row push, since `panel_redraw_ms` at 35 still includes thirty row comparisons and four lock acquisitions per row. The larger item this cycle exposes is the assumption that only one application will ever draw at a time: row skipping uses a shadow of the whole visible grid, so a second writer to the same session would make the shadow describe the wrong thing and rows would stop updating until they changed back. Nothing does that today because there is one shell per console, but it is the kind of invariant worth writing down before something relies on it. Otherwise unchanged: a full-screen program is still the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- kernel/src/drivers/att.rs
- kernel/src/drivers/panelterm.rs
- kernel/src/drivers/sd.rs
- kernel/src/drivers/st7789.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/clock.rs
- userland/apps/src/bin/lcd.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: PASS

---

## 8 COMMIT Unreleased 2026-12-12T21:27:28-07:00

#### Coming From:

Unreleased e6881be

#### Purpose:

Make the panel redraw only the row that changed when the clock refreshes, instead of every row on the screen.

#### Outcome:

Row skipping had already been built in the previous cycle and it worked -- 704 rows drawn against 886 skipped at the time of measurement -- but the clock was defeating it, and the reason is worth recording because it is a shape that will recur. The program moved the cursor with one write and then painted the box with another, and the panel redraws whenever new output arrives. So each second produced two redraws, and the first of them showed the screen shifted by seven rows: moving the cursor up pulls those rows out of the scroll ring and back into the line being written, so the visible window genuinely changes content. Twenty-nine rows looked different and were repainted, then the second redraw repainted them back. The fix is not to make the redraw smarter but to stop asking for two. The escape is now written into the same buffer as the frame, so the reposition and the repaint arrive as one write and produce one redraw, and the row comparison then sees what actually changed. A model of the panel confirms the result: painting the box, then sending `ESC[7A\\r` and the box again as one stream, leaves the head unchanged and leaves exactly one row different -- the clock line -- where the same steps sent separately move the view and differ on many rows. Both cases are pinned as tests, the second so the fix cannot be undone by someone helpfully splitting the writes again. The remaining question was whether to go further and repaint cells rather than rows. Measured rather than guessed: one text row pushes 3,440 bytes, which at 40 MHz is 688 microseconds, and repainting six cells instead of twenty-four inside that row would save 516 microseconds. That is half a millisecond out of a thousand, and it would cost a new ioctl for cell-addressed output plus a second way for text to reach the panel, so rows are the right granularity and the arithmetic is recorded to save anyone re-deriving it. Verified on the serial console that the combined write still repaints in place and that `^C` still ends it; not verified on the panel itself, since its shell cannot be driven from here, so what the operator saw before -- every row updating each second -- is what the board showed and what the model says is now one row. `ptytest` still passes and the suite is 588 of 588 where it was 586, with two tests for the write structure. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2583376 bytes, 61.59 percent of the 4 MB slot, sha256 `f376d324522afcaaf2baebef1cfe24d23dedc5d3e2c1bfc237e631bddccda7bc`, flashed at 0x20000.

#### Next Steps:

The panel should now push one row per second rather than thirty, which `panel_rows_drawn` against `panel_rows_skipped` will show if the operator reads `ble panel` while the clock runs; that readout is the confirmation this cycle could not make itself. The general lesson worth carrying into any application that refreshes: every `write` is a redraw trigger, so output that belongs to one logical update has to arrive in one call, and a program that paints in several pieces will be slow on this console no matter how efficiently the panel draws. Two things remain adjacent: the row comparison still scans all thirty rows and takes four locks per row, so a future refinement could compare fingerprints of whole rows before locking, and the shadow assumes a single writer per console, which is true today because there is one shell per console but is not enforced anywhere. Everything else is unchanged: a full-screen program is still the only thing the terminal has never attempted; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- tools/tests/logic_tests.py
- userland/apps/src/bin/clock.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 9 COMMIT Unreleased 2026-12-12T22:12:45-07:00

#### Coming From:

Unreleased 884ca61

#### Purpose:

Record the operator's acceptance of the panel behaviour that entry 8 could not confirm, and close the row-skipping question it left open.

#### Outcome:

Entry 8 is superseded in one respect only: it recorded `User Test: NOT RUN` because the panel's shell cannot be driven from this side, and the operator has since reported that the result is accepted. Nothing else in that entry is affected and no code was touched, so this entry carries the acceptance and leaves the rest of the record as written. The substance is that the previous cycle's claim holds on the hardware -- a `clock --watch` frame now updates one row per second rather than all thirty, which is what the combined single-write change was for. The mechanism it depended on is worth restating because it is the reusable part: every `write` to a console is a redraw trigger, so output belonging to one logical update has to arrive in one call, or the panel performs an intermediate redraw that shows the screen shifted and repaints rows that are about to be repainted again. The row counters, `panel_rows_drawn` and `panel_rows_skipped`, remain the way to check this on any future application without watching the glass. Build and Deployment are `N/A` here rather than repeated from the superseded entry, because no build or flash happened in this cycle; restating them would claim an action that did not occur. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, `None` for Files Modified since only project-control metadata changed, and allowed Status values with `N/A` where a stage did not apply.

#### Next Steps:

With the clock accepted, the panel is at a state worth consolidating rather than extending: text refreshes one row at a time, the clock runs at 40 MHz, `^C` interrupts, and `lcd spi` can step the rate without a reflash. The next substantial item is unchanged and is the only thing the terminal has never attempted -- a full-screen program, which the row-skipping shadow would support if the single-writer assumption it rests on were made explicit. Alongside that: `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---

## 10 COMMIT Unreleased 2026-12-12T22:20:14-07:00

#### Coming From:

Unreleased cbbe6a9

#### Purpose:

Remove the row-skipping shadow from the panel, because it did not render correctly, and raise the SPI transfer chunk that was costing more than the wire time.

#### Outcome:

The shadow that made partial redraws possible is gone. It was built two cycles ago, it measured correctly -- 704 rows drawn against 886 skipped -- and the operator reported after using it that the clock still did not update correctly, with the fair observation that the panel may simply not tolerate it. Rather than keep a cache whose correctness on this glass is unproven, every redraw now repaints all thirty rows. The justification is arithmetic: one full redraw is 20 ms of wire time at 40 MHz and a refresher that draws once a second spends two percent of its time on it, so the saving was never worth an unverifiable cache. The two counters that existed to prove the skip worked went with it instead of being left reading zero. What was kept is the per-row lock release, which is unrelated and load-bearing: `Mutex::lock` disables interrupts until the guard drops, so holding four of them across a whole-screen push stops the timer tick and starves every other task, which is what made `^C` undeliverable before that was fixed. The redraw timing counter also stays, since it is the only way to say whether a redraw is fast enough. Measuring it turned up something worth fixing: a redraw reported 200 ms where the wire time for 103 KB at 40 MHz is 21 ms. Comparing that against `lcd fill`, which moved 110 KB in 50 ms and so achieved 17.6 Mbps of the 40 the bus is set to, showed the loss was per-transfer overhead rather than clock. `push` chunked at 64 bytes, so a text row -- ten pixel rows of 172 pixels at two bytes each -- cost six transfers per pixel row and sixty per text row. The chunk is now 512 bytes, which fits an entire pixel row in one call, and the measured redraw fell from 200 ms to 129 ms. That is still above the wire time and the remainder is not isolated; it is recorded as an open number rather than explained, because guessing at it would be worth less than measuring it later. No regression was masked: the panel renders its banner and prompt correctly after the change, which was confirmed by reading the screen dump, and the suite is unchanged at 588 of 588 because the change is a driver constant and a removal, neither of which the host tests reach. Build PASS with the esp toolchain and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) linked against esp-13.2.0_20240530, no new warnings; the image is 2580912 bytes, 61.53 percent of the 4 MB slot, sha256 `66120abdc9d49c3251830cd4619f818821f7abc55bb0c70212f54fdc62f9c025`, flashed at 0x20000. The operator has not yet reported on this build, so `User Test` is `NOT RUN`.

#### Next Steps:

A full-screen application is the next thing and the reason the skip was removed rather than repaired: nothing else in the terminal has ever attempted one, and it is the honest test of whether the display path is finished. It needs two things the kernel does not have. First, a way for a program to address the panel by cell rather than by scrolling text, since `lcd0` can fill and draw a fixed character ruler but nothing else. Second, a decision about ownership, because `panelterm` redraws its grid whenever the session produces output and would paint over a program that drew directly -- the row-skipping shadow assumed one writer and the same question is now unavoidable. Worth measuring first: 129 ms for a full repaint is the floor a full-screen application would start from, and the unexplained gap between that and the 21 ms of wire time is probably the first thing to close, since a screen that repaints in eight frames a second justifies more than one that takes most of a second. Everything else is unchanged: `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- kernel/src/drivers/panelterm.rs
- kernel/src/drivers/st7789.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 11 COMMIT Unreleased 2026-12-12T22:26:00-07:00

#### Coming From:

Unreleased 6955d3f

#### Purpose:

Hand the project to the next agent at a clean boundary, with the state of the terminal work and the decision that is waiting on the operator written down.

#### Outcome:

The work since the log was rolled over has all been terminal work, and it is finished enough to stop describing and start using. There is now a pseudoterminal stack with a kernel line discipline, geometry from three sources, `isatty`, and job control including `^C`, `^Z`, `SIGCONT` and `SIGWINCH`; the userland shell runs under all of it on the panel, the serial console, SSH and an interactive `rnsh` session over Reticulum; and the panel console has working arrows, history, scrollback, wrapping, cursor-up and a real `Ctrl` modifier that was simply absent from the HID table until the clock would not stop. The first user-facing application, `/bin/clock`, prints a box drawn from the panel's own glyph set and can refresh in place. Two things this log records as found by running rather than by reading are worth an incoming agent knowing: a `cleanup_process_fds` that never called `on_close` was leaking pty slots and had never fired FAT32's clean flag either, and espfs compaction erased a whole half of flash without feeding the watchdog, which was the unexplained corruption carried since the original entry 59. Both are fixed. What is not fixed and is the next substantial piece: no application can own the display. `lcd0` has no cell-addressed draw call, and `panelterm` repaints its grid whenever the session produces output, so anything drawn directly is painted over on the next prompt. The row-skipping shadow that briefly made partial redraws possible was removed in the last cycle because the operator reported the clock still rendering incorrectly; it measured correctly and the removal was the right call anyway, since a full redraw is 20 ms of wire time at the clock the panel now runs and the cache was unverifiable on that glass. A full repaint currently measures 129 ms, which is above the 21 ms of wire time for the same bytes and the remainder is not isolated -- that gap is the first thing to close if a screen is going to repaint more than a few times a second. Board state: the node answers at 10.10.0.32, SSH is key-only with `/etc/authorized_keys` holding this machine's public key, and Reticulum destination `6cddf55309935ac98d74a69f77d9e702` serves both one-shot commands and interactive sessions. A fresh 16 MiB backup of the repaired state is at `backups/esp32s3-flash-2026-12-12T2221-waveshare-noskip.bin`, sha256 `17a09d0d758c8504ebdf6926ef2fdec5f302cf0af3355bd9afe87b929f42523a`, whose app region matches the built image and whose five NVS records all read back. The suite is 588 of 588, the image is 2580912 bytes at 61.53 percent of the 4 MB slot with sha256 `66120abdc9d49c3251830cd4619f818821f7abc55bb0c70212f54fdc62f9c025`, and that build was flashed and running when this entry was written, with no operator report on it yet -- the last acceptance on the glass was for the clock's row behaviour two cycles earlier. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: six sections in canonical order, single-paragraph prose, a one-sentence Purpose, `None` for Files Modified since this cycle changed no engineering file, and allowed Status values with `N/A` where a stage did not apply.

#### Next Steps:

The pending decision is the operator's and it is this: an application that owns the panel needs both a cell-addressed draw call and an answer to what happens when `panelterm` wants to draw too. Three shapes were put to the operator and none has been chosen. A takeover mode, where `lcd takeover` stops the terminal drawing and `lcd release` repaints, is the smallest thing that makes a full-screen application possible and the recommendation. Window regions, where the panel reserves rows for an owner and the terminal keeps the rest, avoid stale-screen risk at the cost of shrinking the terminal. A real framebuffer device would replace the ST7789 primitives rather than extend them and is the largest of the three. The suggested first application is a big-digit clock, because it exercises takeover, drawing and input with a result anyone can judge at a glance, but that is also unconfirmed. Independent of that decision, the 129 ms redraw against 21 ms of wire time is worth closing before anything repaints quickly, and the obvious next measurement is how much of the remainder is the glyph scan -- `glyph_cp` is called 7,200 times per redraw on mostly box-drawing cells, and each of those walks a 43-entry table. Alongside all of it: `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log and a documentation pass should measure rather than re-read them; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified and should be looked at before anyone acts on them.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: N/A

---

## 12 COMMIT Unreleased 2026-12-13T08:23:24-07:00

#### Coming From:

Unreleased b6d4c74

#### Purpose:

Make the kernel's GPIO character device refuse the commands it cannot understand instead of reporting them as applied, so a userland `gpio` failure names its own cause rather than surfacing as a generic one.

#### Outcome:

`/dev/gpio` answered success to every command it did not understand, because `GpioDevice::write` fell through to `Ok(buf.len())` after its match found nothing, and the userland `gpio` app treated any positive byte count as success. The visible consequence was that `gpio mode xx out` printed "pin xx configured as out" and changed nothing, so a pin left in input mode looked configured and the next `gpio write` was refused with the generic "gpio: write command failed", which named neither the cause nor the remedy. The operator hit exactly that while toggling GPIO 7, 8, 9 and 10, where the first three worked and pin 10 did not; the pin itself was never at fault, and pin 10 was measured working on hardware before any code was changed. The handler in `kernel/src/drivers/gpio.rs` now returns `InvalidArgument` for anything it cannot parse or match, covering an unknown verb, a missing or non-numeric or out-of-range pin, a direction other than in/out, and a level other than 0/1, and `mode` no longer treats an unrecognized word as input. The app in `userland/apps/src/bin/gpio.rs` now ranges-checks the pin and validates the direction and the level itself, and decodes the kernel's errno into the actual reason: -13 becomes "pin N is not an output -- run 'gpio mode N out' first" and -22 becomes a rejected-command message, so the failure that started this cycle now names its own remedy. Fifteen host tests were added in `tools/tests/logic_tests.py` as a faithful Python port of the parser, and the suite is 603 of 603 against 588 before. Build PASS with the esp toolchain's cargo and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`), with no new warnings from either changed file; the two build failures along the way were environment rather than code, first the pruned `rust-src` inside the esp toolchain and then the xtensa gcc linker absent from PATH, which are the conditions TOL-002 and TOL-006 already record. The image is 2582384 bytes at 61.57 percent of the 4 MB slot with sha256 `2085aef37f1e0aa4f643af17a25217e489fb96fc930f3ef8fa3c946eb30154cd`, flashed at 0x20000 with esptool 5.4.0, and a read-back of that region matched the saved image byte for byte, so the board is known to be running this build. A 16 MiB backup of the prior state was taken first, `backups/esp32s3-flash-2026-12-13T0819-gpioparse.bin` at sha256 `630fa8d40dfbbefd091eccd4953b1292d907627f9e766076f35f6a7e657e6a2d`, and writing the app slot left the espfs root at 0x820000 untouched. Verified on hardware over SSH after the fresh boot: the four rejection paths each report their own cause, pin 10 left in input mode prints the not-an-output remedy instead of a generic failure, and all four of GPIO 7, 8, 9 and 10 configure, drive high, read back as 1 and settle at `out_lo=0x00200780`. The operator has not yet tested this build, so User Test is NOT RUN. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: twelve of a permitted hundred entries, a four-field header, six sections in canonical order, single-paragraph prose, a one-sentence Purpose, three eligible paths, and allowed Status values.

#### Next Steps:

The parser defect is closed, so what this cycle leaves is the adjacent finding it did not fix: the userland shell recognizes `for ... done` only when the loop is the whole command line, so `gpio mode 10 in; for p in 7 8 9 10; do ...; done` fails with `Error executing: /bin/for` while the same loop on its own line runs, which is a shell parser limitation rather than a `gpio` one and should be taken as its own cycle; the board shell also rejects a long pasted line outright with `-c command too long`, and that bound is unmeasured. Nothing else in the `gpio` path is known to be wrong, and the standing items are unchanged: no application can own the display, since `lcd0` has no cell-addressed draw call and `panelterm` repaints over anything drawn directly, and the operator's choice among takeover mode, window regions and a real framebuffer remains the gate for that work; a full repaint measures 129 ms against 21 ms of wire time with the remainder unisolated; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified and should be looked at before anyone acts on them.

#### Files Modified:

- kernel/src/drivers/gpio.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/gpio.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 13 COMMIT Unreleased 2026-12-13T08:25:41-07:00

#### Coming From:

Unreleased 1a8998a

#### Purpose:

Record the operator's acceptance of the GPIO parser behaviour that entry 12 could not confirm for itself.

#### Outcome:

Entry 12 is superseded in one respect only: it recorded `User Test: NOT RUN` because the functional evidence it had was the agent's own SSH session against the flashed build, and by this project's own rule a checksum comparison or a device-side diagnostic is not user acceptance. The operator has since tested the build and reported that it passed. Nothing else in that entry is affected and no code was touched, so this entry carries the acceptance and leaves the rest of the record as written. The substance is that the refusal path introduced in entry 12 behaves correctly on hardware as the operator exercised it, which closes the cycle that began with pin 10 appearing to fail while pins 7, 8 and 9 worked. Build and Deployment are `N/A` here rather than repeated from the superseded entry, because no build or flash happened in this cycle; restating them would claim an action that did not occur. The board is running the entry 12 image, 2582384 bytes at 61.57 percent of the 4 MB slot with sha256 `2085aef37f1e0aa4f643af17a25217e489fb96fc930f3ef8fa3c946eb30154cd`, and that is unchanged by this cycle. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: thirteen of a permitted hundred entries, a four-field header, six sections in canonical order, single-paragraph prose, a one-sentence Purpose, `None` for Files Modified since no engineering file changed, and allowed Status values with `N/A` where a stage did not apply.

#### Next Steps:

With the GPIO parser cycle closed, the adjacent finding it recorded is still open and is the natural next piece: the userland shell recognizes `for ... done` only when the loop occupies the whole command line, so a loop chained after other `;`-separated commands fails with `Error executing: /bin/for`, and the board shell also rejects a long pasted line with `-c command too long` at a bound nothing has measured. Independent of that, the display decision remains the operator's and is the gate for the next substantial work, since no application can own the panel while `lcd0` has no cell-addressed draw call and `panelterm` repaints over anything drawn directly; the three shapes put to the operator, takeover mode, window regions and a real framebuffer device, remain unchosen. Everything else is unchanged: a full repaint measures 129 ms against 21 ms of wire time with the remainder unisolated; `ps` lists tasks and so reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified and should be looked at before anyone acts on them.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---

## 14 COMMIT Unreleased 2026-12-13T08:34:46-07:00

#### Coming From:

Unreleased 77092a8

#### Purpose:

Let one command drive several GPIO pins so they switch together, because driving four relays with four `gpio write` invocations made the contacts click in sequence instead of simultaneously.

#### Outcome:

The operator reported that four relay contacts on GPIO 7, 8, 9 and 10 clicked in sequence rather than together, whether the four commands were typed or looped, and the cause was measured rather than assumed: one `gpio` invocation takes 14 ms on this board and most of that is the process itself, so four invocations spread the contacts across roughly 56 ms, which at relay pull-in times of a few milliseconds is plainly audible as four events. The kernel device had no way to move more than one pin per command, and `/dev/gpio` now takes a pin selector wherever it took a single pin: one pin (`7`), an inclusive range (`7-10`), or a comma-separated list of both (`7,9-10`). A selector naming several pins takes a matching run of `0` and `1` characters instead of a single level, so `gpio write 7-10 1001` drives 7 and 10 high while 8 and 9 go low, which is the mixed middle step the two-wire relay sequence needs and the one form a single level word could never express. The switch itself is one masked register write per direction through `GPIO_OUT_W1TS` and `GPIO_OUT_W1TC`, which are write-1-to-set and write-1-to-clear masks and therefore touch only the named bits; that is why a read-modify-write of `GPIO_OUT_REG` was rejected, since the SD select on GPIO 21 and the panel's control pins share that register and other drivers write them concurrently. Pins going the same way change in a single write, and a mixed pattern costs one set write and one clear write issued back to back, which is a few instructions apart and far below a relay's pull-in time. The same selector also applies to `mode`, so `gpio mode 7-10 out` configures all four in one command, and to `toggle`, which reads the latch once and issues the whole flip as one masked write. Every pin in a selector is checked as an output before any register is written, so a range that contains a pin left in input mode is refused wholesale rather than moving the pins it can, and the app names the whole selector in the remedy. The single-pin form is unchanged and still works. Sixteen host tests were added, taking the suite to 619 of 619 from 603, covering selector parsing, range and list forms, overrun past GPIO 48, inverted ranges, empty components, pattern length and character checks, the three relay steps, and the refusal of a range holding an input-mode pin. Build PASS with the esp toolchain's cargo and the `~/esp-rust/esp-os` rustc 1.97.0-nightly (`8ea53bcd7`) and no new warnings; the image is 2585536 bytes at 61.64 percent of the 4 MB slot with sha256 `e4615a4735d7c728d3e4b536b5f2b53043ed476a1eb3d6fc7de838f16a65ae53`, flashed at 0x20000 with esptool 5.4.0, and a read-back of that region matched the saved image byte for byte. Verified on hardware after the fresh boot: `gpio mode 7-10 out` set the output mask to `0x00200780` in one command; `gpio write 7-10 1001` read back as 7 high, 8 low, 9 low and 10 high; `gpio toggle 7-10` flipped all four at once; the sequence 0000 then 1001 then 1111 each held its pattern; a four-pin write timed at 12 ms as one command against four invocations at 14 ms each; `gpio write 10 1` and `gpio write 10 high` still behave as before; a malformed pattern and a malformed selector are both refused with their own message; and with pin 9 left in input mode, `gpio write 7-10 1111` was refused and pins 7, 8 and 10 were confirmed still low, so no partial move occurs. The one thing not verified here is the simultaneity itself, because this bench has no logic analyzer and the evidence available to the agent is register state rather than the ear: the contacts were left configured as outputs and driven low. User Test is NOT RUN for that reason, and the operator has not yet reported the result of this build. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: fourteen of a permitted hundred entries, a four-field header, six sections in canonical order, single-paragraph prose, a one-sentence Purpose, three eligible paths, and allowed Status values.

#### Next Steps:

The masked write is the mechanism the operator asked for, so the next step is the operator's own: confirming by ear that the four contacts now move together, since that is the acceptance this cycle could not make itself and the only evidence that distinguishes one register write from four. With the kernel side in place, the replacement for the two-wire relay script is the operator's to write, which is the boundary they set by taking the kernel change only; the sequence it needs is now three commands, `gpio write 7-10 0000`, then after the settle `gpio write 7-10 1001`, then after the boot wait `gpio write 7-10 1111`, each of which carries its whole four-bit state in one write. Two things worth knowing before that script exists are recorded rather than solved: a `gpio` invocation still costs about 12 to 14 ms because process start dominates, so if the script needs sub-millisecond gaps between steps it will need either a verb that takes a delay or a single process issuing all three, and the board's shell rejects a long pasted line with `-c command too long` at a bound nothing has measured, which limits how much of a sequence can be sent as one line. Everything else is unchanged: the userland shell recognizes `for ... done` only when the loop is the whole command line; no application can own the display, since `lcd0` has no cell-addressed draw call and `panelterm` repaints over anything drawn directly, and the operator's choice among takeover mode, window regions and a real framebuffer remains the gate for that work; a full repaint measures 129 ms against 21 ms of wire time; `ps` reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

- kernel/src/drivers/gpio.rs
- tools/tests/logic_tests.py
- userland/apps/src/bin/gpio.rs

#### Status:

- Build: PASS
- Deployment: PASS
- User Test: NOT RUN

---

## 15 COMMIT Unreleased 2026-12-13T08:47:25-07:00

#### Coming From:

Unreleased d5336c1

#### Purpose:

Record the operator's acceptance of the masked GPIO write that entry 14 could not confirm by ear, and record how a multi-step sequence is chained through `rnsh`, which was established while answering the question that acceptance prompted.

#### Outcome:

Entry 14 is superseded in one respect only: it recorded `User Test: NOT RUN` because the agent had register state and no logic analyzer, and simultaneity is an audible property this bench could not measure. The operator has since driven the four relay contacts with this build and reported that they move together, so the masked write does what it was added for and the cycle that began with four clicks in sequence is closed. Nothing else in that entry is affected and no code was touched. The second result is a documented behaviour rather than a change, and it is recorded here because it is the shape the replacement relay script will take. A chained line reaches the board's shell intact: `rnsh` joins the argv elements of its `ExecuteCommand` with spaces (`parse_exec` in `kernel/src/drivers/rns/rnsh.rs`) and `command_task` hands the result to `run_userland_exec`, which is `sh -c` with that line, so `;`, `&&`, redirection and grouping are the shell's own and behave as they do on any console. What that requires of the caller is the thing worth writing down: the whole sequence must be quoted, because an unquoted `;` is consumed by the local shell before `rnsh` ever sees it, which runs only the first command remotely and then tries to run the rest on the host, failing with a message about the host rather than the board and giving no sign that the chain was truncated. Timing inside the line comes from `usleep`, which takes microseconds and rounds to milliseconds, while `sleep` parses a `usize` and is whole seconds only. Verified on the board: the three-step sequence `gpio write 7-10 0000`, `usleep 1000000`, `gpio write 7-10 1001`, `usleep 2000000` and `gpio write 7-10 1111` sent as one line executed in order with both delays honoured and ended with all four pins reading 1; `&&` chaining was separately confirmed with `echo A && gpio write 7-10 1001 && echo B`; and the unquoted form was shown to split locally and run `usleep` on the host. The chaining path was verified over SSH rather than over radio, because the agent's own `rnsh` client stalled in path discovery for about ninety seconds and was cancelled rather than left blocking; both transports reach the same shell, and the operator's own single-command `rnsh` run is what establishes the radio path itself, but the quoted chain has not been exercised over `rnsh` by this agent. A 16 MiB backup of the accepted state was taken at `backups/esp32s3-flash-2026-12-13T0845-gpiomask.bin`, sha256 `076c9b6f38857514ca0a05ee3510109c88c30689912f7249c43633dd04f57c71`, whose 2585536-byte app region hashes to `e4615a4735d7c728d3e4b536b5f2b53043ed476a1eb3d6fc7de838f16a65ae53` and therefore matches the image flashed in entry 14 exactly, and whose NVS sectors read `EWC1`, `ESHK`, `ERNS`, `ERAL` and `ERPK` with the sixth erased, which agrees with FLS-003. Pins were left configured as outputs and driven low. Build and Deployment are `N/A` because no build or flash occurred in this cycle. The core-syntax audit re-read `.ai/core.md` and `.ai/core-syntax.md`, inspected the complete `.ai/` diff, confirmed `.ai/core.md` is unchanged, and validated this entry: fifteen of a permitted hundred entries, a four-field header, six sections in canonical order, single-paragraph prose, a one-sentence Purpose, `None` for Files Modified since no engineering file changed, and allowed Status values with `N/A` where a stage did not apply.

#### Next Steps:

The relay capability is complete and accepted, so what remains is the operator's own script, which is the boundary they set by taking the kernel change only; the sequence it needs is three `gpio write` commands carrying whole four-bit states, spaced with `usleep` and quoted as one argument if it is sent through `rnsh`. Two limits are worth knowing before it is written rather than after: a `gpio` invocation still costs about 12 to 14 ms because process start dominates, so a gap below that between steps cannot be had from separate commands, and the board's shell rejects a long pasted line with `-c command too long` at a bound nothing has measured, which caps how much of a sequence fits in one line. The unexercised combination is the quoted chain delivered over `rnsh`, which the next use of the script will settle on its own. Everything else is unchanged: the userland shell recognizes `for ... done` only when the loop is the whole command line; no application can own the display, since `lcd0` has no cell-addressed draw call and `panelterm` repaints over anything drawn directly, and the operator's choice among takeover mode, window regions and a real framebuffer remains the gate for that work; a full repaint measures 129 ms against 21 ms of wire time with the remainder unisolated; `ps` reports `blocked` for a stopped process whose state is correct in procfs; `ptytest` carries seven modes and a name one letter from a package tool; the pty pool is a fixed four; the panel banner still prints `ready` and `ble  wifi  ssh` as literal text nothing computes; the README's status section carries figures older than any cycle in this log; `rgb.rs:267` waits on RMT without a bound; and the SSH reconnect note and the `PEER_KEY_LEN` assertion remain unverified.

#### Files Modified:

None.

#### Status:

- Build: N/A
- Deployment: N/A
- User Test: PASS

---
