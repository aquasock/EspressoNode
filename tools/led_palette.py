#!/usr/bin/env python3
"""Show the project's seven status colours on the onboard RGB bead.

The bead on GPIO 38 is driven by `kernel/src/drivers/rgb.rs` and set from the
console with the `led` userland tool. This script types `led <r> <g> <b>` at the
board's console for each colour in PALETTE, so it needs no firmware change and
is the visual regression check for the palette: every colour should read as its
name when seen alone.

PALETTE is the project's status palette, chosen by the operator by eye on this
board on 2026-12-12 (`.ai/core-log.md` entry 77, `.ai/core-reference.md`
BRD-006). Pure red, green, blue, cyan, magenta and white are the channel values
themselves. Yellow is the one mix that had to be tuned: 255 160 0 read as
orange on this bead, and 255 210 0 reads as yellow. The bead runs from 3.3 V,
below its datasheet minimum, so a mixed colour's values are a property of this
unit and should be re-checked on another board rather than assumed.

Port handling is the same as `tools/sd_console_soak.py`: the port is opened
with `os.open` and raw termios attributes and DTR and RTS are never touched,
because asserting DTR resets the chip (BRD-004). The port is the first
/dev/ttyACM* unless --port is given, because its number changes across resets.

Examples:
  python3 tools/led_palette.py                  # cycle 5 times, 1 s each
  python3 tools/led_palette.py --loops 10 --hold 2
  python3 tools/led_palette.py --show yellow    # hold one colour
  python3 tools/led_palette.py --list
"""

from __future__ import annotations

import argparse
import glob
import os
import sys
import termios
import time

# Name, (r, g, b). The order is the order of the cycle.
PALETTE: list[tuple[str, tuple[int, int, int]]] = [
    ("red", (255, 0, 0)),
    ("green", (0, 255, 0)),
    ("blue", (0, 0, 255)),
    ("yellow", (255, 210, 0)),
    ("cyan", (0, 255, 255)),
    ("magenta", (255, 0, 255)),
    ("white", (255, 255, 255)),
]


def open_port(path: str | None) -> int:
    if path is None:
        ports = sorted(glob.glob("/dev/ttyACM*"))
        if not ports:
            sys.exit("led_palette: no /dev/ttyACM* port found")
        path = ports[0]
    fd = os.open(path, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
    attrs = termios.tcgetattr(fd)
    attrs[0] = 0
    attrs[1] = 0
    attrs[3] = 0
    attrs[2] = (attrs[2] | termios.CS8 | termios.CREAD | termios.CLOCAL) & ~termios.HUPCL
    termios.tcsetattr(fd, termios.TCSANOW, attrs)
    print(f"port {path}", flush=True)
    return fd


def drain(fd: int) -> None:
    try:
        while os.read(fd, 4096):
            pass
    except BlockingIOError:
        pass


def send(fd: int, command: str, hold: float) -> None:
    start = time.monotonic()
    os.write(fd, f"{command}\r".encode())
    while time.monotonic() - start < hold:
        time.sleep(0.05)
        drain(fd)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--loops", type=int, default=5, help="cycles through the palette (default 5)")
    parser.add_argument("--hold", type=float, default=1.0, help="seconds per colour (default 1.0)")
    parser.add_argument("--show", metavar="NAME", help="set one palette colour and leave it on")
    parser.add_argument("--list", action="store_true", help="print the palette and exit")
    parser.add_argument("--port", help="serial port (default: first /dev/ttyACM*)")
    args = parser.parse_args()

    if args.list:
        for name, (r, g, b) in PALETTE:
            print(f"{name:8s} led {r} {g} {b}   #{r:02x}{g:02x}{b:02x}")
        return 0

    colours = dict(PALETTE)
    if args.show is not None and args.show not in colours:
        sys.exit(f"led_palette: unknown colour '{args.show}', expected one of {', '.join(colours)}")

    fd = open_port(args.port)
    try:
        if args.show is not None:
            r, g, b = colours[args.show]
            send(fd, f"led {r} {g} {b}", 0.5)
            print(f"{args.show} led {r} {g} {b}", flush=True)
            return 0
        for n in range(args.loops):
            for name, (r, g, b) in PALETTE:
                print(f"loop {n + 1} {name:8s} led {r} {g} {b}", flush=True)
                send(fd, f"led {r} {g} {b}", args.hold)
        send(fd, "led off", 0.5)
        print("done, bead off", flush=True)
    finally:
        os.close(fd)
    return 0


if __name__ == "__main__":
    sys.exit(main())
