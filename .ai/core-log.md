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
