#!/usr/bin/env python3
"""Soak the console read path and report the scheduler panic it used to cause.

`sdbench <path> <chunk> <passes> bench` reads the card on the console session and
prints one line per pass. Between 2026-12-09 and the fix in this cycle, a board
running that command panicked at random after 5 to 170 passes with

    Kernel Mutex deadlock detected: core 0 re-entered Mutex

which parked the kernel until the watchdog reset it; before the watchdog was
armed it needed a hard reset. The cause was `preempt_switch` restoring
`PS.INTLEVEL` while the scheduler lock was still held on the foreign-stack path,
and the fix is recorded in `.ai/core-log.md` entry 5.

This tool is the regression check: it runs the same command N times and reports,
per run, how many passes printed and whether the summary line was reached. A run
that ends in a panic, or short of its summary, is a failure.

Port handling matters. `serial.Serial` asserts DTR on open, which resets the
chip, so this tool opens the port with `os.open` and raw termios attributes and
never touches DTR or RTS: the board keeps running and the soak starts from a
known uptime. That is the same finding as `.ai/core-reference.md` BRD-004.

Example:
  python3 tools/sd_console_soak.py --runs 3 --passes 200
"""

from __future__ import annotations

import argparse
import os
import re
import select
import sys
import termios
import time

DEFAULT_PORT = "/dev/ttyACM0"
DEFAULT_FILE = "/mnt/sd/blk64k.bin"


def open_console(port: str) -> int:
    """Open the USB Serial/JTAG port without asserting DTR (which resets the chip)."""
    fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
    attrs = termios.tcgetattr(fd)
    attrs[0] = 0  # no input flags: no CR/NL translation, no IXON
    attrs[1] = 0  # no output flags
    attrs[2] = termios.CS8 | termios.CREAD | termios.CLOCAL
    attrs[3] = 0  # no local flags: no ECHO, no ICANON
    attrs[6][termios.VMIN] = 0
    attrs[6][termios.VTIME] = 0
    termios.tcsetattr(fd, termios.TCSANOW, attrs)
    return fd


def read_for(fd: int, seconds: float) -> bytes:
    end = time.time() + seconds
    out = b""
    while time.time() < end:
        ready, _, _ = select.select([fd], [], [], 0.05)
        if not ready:
            continue
        try:
            chunk = os.read(fd, 8192)
        except OSError:
            break
        if not chunk:
            break
        out += chunk
    return out


def run_once(fd: int, path: str, chunk: int, passes: int, timeout: float) -> dict:
    command = f"sdbench {path} {chunk} {passes} bench\n"
    os.write(fd, command.encode())
    deadline = time.time() + timeout
    text = ""
    while time.time() < deadline:
        text += read_for(fd, 0.5).decode("utf-8", "replace")
        if "PANIC" in text or "\nsdbench: total" in text:
            break
    # Drain the rest of the summary if the loop stopped on the marker.
    if "PANIC" not in text:
        text += read_for(fd, 0.5).decode("utf-8", "replace")
    return {
        "passes": len(re.findall(r"^\s+pass \d+:", text, re.M)),
        "summary": bool(re.search(r"sdbench: total \d+ B", text)),
        "panic": "PANIC" in text,
        "text": text,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--port", default=DEFAULT_PORT)
    ap.add_argument("--path", default=DEFAULT_FILE)
    ap.add_argument("--chunk", type=int, default=4096)
    ap.add_argument("--passes", type=int, default=200,
                    help="sdbench passes per run (one 64 KiB file per pass)")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--timeout", type=float, default=120.0,
                    help="seconds allowed for one run before it is called a stall")
    args = ap.parse_args()

    fd = open_console(args.port)
    read_for(fd, 1.5)  # discard whatever the shell has already printed

    failures = 0
    try:
        for run in range(1, args.runs + 1):
            result = run_once(fd, args.path, args.chunk, args.passes, args.timeout)
            status = "PANIC" if result["panic"] else (
                "ok" if result["summary"] and result["passes"] == args.passes
                else "SHORT")
            if status != "ok":
                failures += 1
            print(f"run {run}/{args.runs}: {result['passes']}/{args.passes} passes, "
                  f"summary={'yes' if result['summary'] else 'no'} -> {status}")
            if status != "ok":
                marker = result["text"].find("PANIC")
                print(result["text"][max(0, marker - 300):marker + 400]
                      if marker >= 0 else result["text"][-600:])
                # A panic parks the board; stop rather than type into a dead shell.
                break
    finally:
        os.close(fd)

    print(f"{args.runs - failures}/{args.runs} runs clean")
    return 0 if failures == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
