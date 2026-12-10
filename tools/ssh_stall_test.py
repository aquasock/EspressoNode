#!/usr/bin/env python3
"""Reproduce and attribute the SSH bulk-transfer stall by measurement.

Runs N bulk SSH transfers of a known file from the board's microSD while the
board's own sampler (`netmon`) prints /proc/net/diag once a second on the USB
console, and records both sides with host timestamps:

  * every received byte is checked: total size against the expected size, and
    each block's sha256 against the known digest of the source file, so a
    short, padded or corrupted transfer is a distinct outcome from a stall;
  * a transfer that receives nothing for --stall-timeout seconds is a STALL,
    and its byte offset and time are recorded;
  * after a STALL the tool checks whether the console sampler is still
    printing and whether port 22 accepts connections again, which separates
    "session died", "net task wedged" and "whole board wedged".

The console capture (console.log), one JSON record per run (runs.jsonl) and a
summary with the netmon lines around every failure (summary.txt) are written to
the output directory. Nothing here is a protocol or device limit: the stall
timeout and run counts are this test's choices.

Opening the USB Serial/JTAG port on Linux resets the board (core-log entry 2),
so the tool opens it once, waits for SSH to come up, and keeps it open.

Credentials: the account is --user; the password is read from the
ESPRESSO_SSH_PASSWORD environment variable through tools/askpass.sh, so it is
never on a command line or in a file. Without it, OpenSSH's own key auth is
used instead (--key-auth).

Requires: python3 with pyserial, and OpenSSH (ssh) 8.4 or newer for
SSH_ASKPASS_REQUIRE. paramiko cannot be used: it does not offer the
chacha20-poly1305@openssh.com cipher this server requires.

Example:
  ESPRESSO_SSH_PASSWORD=... python3 tools/ssh_stall_test.py \\
      --host 10.10.0.37 --user vash --runs 12 --copies 16
"""

import argparse
import datetime
import glob
import hashlib
import json
import os
import selectors
import socket
import subprocess
import sys
import threading
import time

import serial  # pyserial

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

# sha256 of /mnt/sd/blk64k.bin, the 64 KiB patterned test file on the card,
# as recorded on the host before the card was fitted (core-reference SSH-002).
DEFAULT_SHA = "4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2"
DEFAULT_BLOCK = 65536


def iso_now():
    return datetime.datetime.now().astimezone().isoformat(timespec="milliseconds")


class Console:
    """Reads the USB console on a thread, timestamping every line."""

    def __init__(self, port, log_path):
        self.ser = serial.Serial()
        self.ser.port = port
        self.ser.baudrate = 115200
        self.ser.timeout = 0.1
        self.ser.dtr = False
        self.ser.rts = False
        self.ser.open()
        self.log = open(log_path, "w", encoding="utf-8")
        self.lines = []  # (monotonic, iso, text)
        self.lock = threading.Lock()
        self.stop = False
        self.t = threading.Thread(target=self._run, daemon=True)
        self.t.start()

    def _run(self):
        pending = b""
        while not self.stop:
            try:
                chunk = self.ser.read(4096)
            except serial.SerialException as e:
                self._add("[ssh_stall_test] serial error: %s" % e)
                return
            if not chunk:
                continue
            pending += chunk
            while b"\n" in pending:
                raw, pending = pending.split(b"\n", 1)
                self._add(raw.decode("utf-8", "replace").rstrip("\r"))

    def _add(self, text):
        mono, iso = time.monotonic(), iso_now()
        with self.lock:
            self.lines.append((mono, iso, text))
        self.log.write("%s %s\n" % (iso, text))
        self.log.flush()

    def send(self, text):
        self.ser.write(text.encode())

    def netmon_since(self, t0, t1=None):
        with self.lock:
            return [
                (m, i, s)
                for (m, i, s) in self.lines
                if s.startswith("netmon ") and m >= t0 and (t1 is None or m <= t1)
            ]

    def last_netmon(self):
        with self.lock:
            for m, i, s in reversed(self.lines):
                if s.startswith("netmon "):
                    return m
        return None

    def close(self):
        self.stop = True
        self.t.join(timeout=1)
        self.ser.close()
        self.log.close()


def port_open(host, port, timeout=2.0):
    try:
        with socket.create_connection((host, port), timeout=timeout):
            return True
    except OSError:
        return False


def wait_for_ssh(host, limit_s):
    end = time.monotonic() + limit_s
    while time.monotonic() < end:
        if port_open(host, 22):
            return True
        time.sleep(1)
    return False


def ssh_cmd(args, workdir):
    cmd = [
        "ssh",
        "-T",
        "-o", "UserKnownHostsFile=%s" % os.path.join(workdir, "known_hosts"),
        "-o", "StrictHostKeyChecking=accept-new",
        "-o", "ConnectTimeout=10",
        "-o", "ServerAliveInterval=0",
        "-o", "LogLevel=ERROR",
    ]
    env = dict(os.environ)
    if not args.key_auth:
        cmd += [
            "-o", "PubkeyAuthentication=no",
            "-o", "PreferredAuthentications=password",
            "-o", "NumberOfPasswordPrompts=1",
        ]
        env["SSH_ASKPASS"] = os.path.join(HERE, "askpass.sh")
        env["SSH_ASKPASS_REQUIRE"] = "force"
        env.setdefault("DISPLAY", ":0")
    else:
        cmd += ["-o", "BatchMode=yes"]
    cmd += ["%s@%s" % (args.user, args.host), args.remote_cmd]
    return cmd, env


def run_once(idx, args, workdir, console):
    expected_len = args.copies * args.block
    cmd, env = ssh_cmd(args, workdir)
    rec = {
        "run": idx,
        "start": iso_now(),
        "expected_bytes": expected_len,
    }
    t_start = time.monotonic()
    proc = subprocess.Popen(
        cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, env=env,
    )
    sel = selectors.DefaultSelector()
    sel.register(proc.stdout, selectors.EVENT_READ)
    data = bytearray()
    t_first = None
    t_last = t_start
    stalled = False
    while True:
        events = sel.select(timeout=0.5)
        now = time.monotonic()
        if events:
            chunk = os.read(proc.stdout.fileno(), 65536)
            if not chunk:
                break
            if t_first is None:
                t_first = now
            data += chunk
            t_last = now
            continue
        if proc.poll() is not None and not events:
            # Drain anything still buffered, then stop.
            rest = proc.stdout.read()
            if rest:
                data += rest
                t_last = time.monotonic()
            break
        if now - t_last > args.stall_timeout:
            stalled = True
            break
    if stalled:
        proc.kill()
    try:
        _, err = proc.communicate(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
        _, err = proc.communicate()
    t_end = time.monotonic()

    # The server runs `exec` through its interactive shell, which writes a
    # banner, a prompt and the echoed command before the program's output
    # (core-log entry 2). Strip everything up to and including the echoed
    # command line, and record how much that was.
    marker = args.remote_cmd.encode() + b"\r\n"
    cut = data.find(marker)
    preamble = cut + len(marker) if cut >= 0 and cut < 512 else 0
    payload = data[preamble:]

    bad_blocks = []
    full = len(payload) // args.block
    for b in range(min(full, args.copies)):
        h = hashlib.sha256(payload[b * args.block:(b + 1) * args.block]).hexdigest()
        if h != args.sha:
            bad_blocks.append(b)

    # rc 255 with a complete payload is the server closing without an
    # exit-status (core-log entry 2), recorded in "rc" but not a data failure.
    if stalled:
        outcome = "STALL"
    elif proc.returncode == 255 and not data:
        outcome = "CONNECT_FAIL"
    elif len(payload) < expected_len:
        outcome = "SHORT"
    elif len(payload) > expected_len or bad_blocks:
        outcome = "CORRUPT"
    elif proc.returncode not in (0, 255):
        outcome = "EXIT_%d" % proc.returncode
    else:
        outcome = "OK"

    rec.update({
        "end": iso_now(),
        "outcome": outcome,
        "bytes": len(payload),
        "preamble": preamble,
        "rc": proc.returncode,
        "seconds": round(t_end - t_start, 3),
        "first_byte_s": round(t_first - t_start, 3) if t_first else None,
        "last_byte_s": round(t_last - t_start, 3),
        "kib_per_s": round(len(data) / 1024 / max(t_last - (t_first or t_start), 1e-6), 1),
        "bad_blocks": bad_blocks[:16],
        "bad_block_count": len(bad_blocks),
        "stderr": err.decode("utf-8", "replace").strip()[-400:],
        "_t_start": t_start,
        "_t_last": t_last,
        "_t_end": t_end,
    })

    if outcome != "OK":
        # Is the board's sampler still printing, and does SSH come back?
        time.sleep(3)
        last = console.last_netmon()
        rec["netmon_alive"] = last is not None and time.monotonic() - last < 3.5
        t0 = time.monotonic()
        rec["ssh_back"] = wait_for_ssh(args.host, args.recover_timeout)
        rec["ssh_back_s"] = round(time.monotonic() - t0, 1)
    return rec


def parse_diag(line):
    out = {}
    for tok in line.split()[1:]:
        if "=" in tok:
            k, v = tok.split("=", 1)
            out[k] = v
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--host", required=True)
    ap.add_argument("--user", required=True)
    ap.add_argument("--port", default=None, help="serial port, default first /dev/ttyACM*")
    ap.add_argument("--runs", type=int, default=12)
    ap.add_argument("--copies", type=int, default=16, help="passes over the file per run")
    ap.add_argument("--chunk", type=int, default=4096, help="sdbench read size")
    ap.add_argument("--file", default="/mnt/sd/blk64k.bin")
    ap.add_argument("--sha", default=DEFAULT_SHA, help="sha256 of one copy of --file")
    ap.add_argument("--block", type=int, default=DEFAULT_BLOCK, help="size of --file in bytes")
    ap.add_argument("--stall-timeout", type=float, default=10.0)
    ap.add_argument("--recover-timeout", type=float, default=30.0)
    ap.add_argument("--gap", type=float, default=2.0, help="seconds between runs")
    ap.add_argument("--netmon-ms", type=int, default=1000)
    ap.add_argument("--key-auth", action="store_true", help="use ssh keys, not a password")
    ap.add_argument("--out", default=None, help="output dir, default target/ssh-stall/<time>")
    args = ap.parse_args()

    if not args.key_auth and not os.environ.get("ESPRESSO_SSH_PASSWORD"):
        sys.exit("set ESPRESSO_SSH_PASSWORD, or pass --key-auth")
    args.remote_cmd = "sdbench %s %d %d stream" % (args.file, args.chunk, args.copies)

    port = args.port or (sorted(glob.glob("/dev/ttyACM*")) or [None])[0]
    if not port:
        sys.exit("no serial port found")
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    out = args.out or os.path.join(ROOT, "target", "ssh-stall", stamp)
    os.makedirs(out, exist_ok=True)

    console = Console(port, os.path.join(out, "console.log"))
    print("console %s -> %s" % (port, out))
    try:
        if not wait_for_ssh(args.host, 90):
            sys.exit("%s:22 never came up" % args.host)
        time.sleep(2)
        console.send("\r\n")
        time.sleep(0.5)
        console.send("netmon %d 0\r\n" % args.netmon_ms)
        time.sleep(2.5)
        if console.last_netmon() is None:
            print("warning: no netmon output yet; continuing")

        recs = []
        with open(os.path.join(out, "runs.jsonl"), "w") as jf:
            for i in range(1, args.runs + 1):
                rec = run_once(i, args, out, console)
                recs.append(rec)
                jf.write(json.dumps({k: v for k, v in rec.items() if not k.startswith("_")}) + "\n")
                jf.flush()
                print("run %2d %-12s %8d/%d B  %6.1f s  %7.1f KiB/s%s" % (
                    i, rec["outcome"], rec["bytes"], rec["expected_bytes"],
                    rec["seconds"], rec["kib_per_s"],
                    "" if rec["outcome"] == "OK" else
                    "  netmon_alive=%s ssh_back=%s" % (rec.get("netmon_alive"), rec.get("ssh_back"))))
                if rec["outcome"] != "OK" and not rec.get("ssh_back") and not rec.get("netmon_alive"):
                    print("board wedged: console sampler silent and SSH down; stopping")
                    break
                time.sleep(args.gap)

        console.send("\x03")
        time.sleep(1.5)
        write_summary(out, args, recs, console)
    finally:
        console.close()
    print("summary: %s" % os.path.join(out, "summary.txt"))


def write_summary(out, args, recs, console):
    lines = []
    counts = {}
    for r in recs:
        counts[r["outcome"]] = counts.get(r["outcome"], 0) + 1
    lines.append("ssh_stall_test %s" % iso_now())
    lines.append("command: %s" % args.remote_cmd)
    lines.append("runs: %d  %s" % (len(recs), "  ".join("%s=%d" % kv for kv in sorted(counts.items()))))
    ok = [r for r in recs if r["outcome"] == "OK"]
    if ok:
        lines.append("OK throughput KiB/s: min %.1f  max %.1f" % (
            min(r["kib_per_s"] for r in ok), max(r["kib_per_s"] for r in ok)))

    all_nm = [parse_diag(s) for (_, _, s) in console.netmon_since(0)]
    if all_nm:
        first, last = all_nm[0], all_nm[-1]
        keys = ["sched_deferred", "sched_repaired", "drops", "disc", "bcn_to", "rssi_err", "win_stall", "cap_stall", "pump_err", "sessions"]
        lines.append("diag over whole test: " + "  ".join(
            "%s %s->%s" % (k, first.get(k), last.get(k)) for k in keys))
        rssis = [int(d["rssi"]) for d in all_nm if d.get("rssi", "na") not in ("na", None)]
        if rssis:
            lines.append("rssi dBm: min %d  max %d  samples %d" % (min(rssis), max(rssis), len(rssis)))
        lines.append("last bssid %s ch %s disc_reason %s" % (
            last.get("bssid"), last.get("ch"), last.get("disc_reason")))

    for r in recs:
        if r["outcome"] == "OK":
            continue
        lines.append("")
        lines.append("run %d %s: %d of %d bytes, last byte at %.1f s, rc %s, netmon_alive %s, ssh_back %s (%.1f s)" % (
            r["run"], r["outcome"], r["bytes"], r["expected_bytes"], r["last_byte_s"], r["rc"],
            r.get("netmon_alive"), r.get("ssh_back"), r.get("ssh_back_s") or 0))
        if r["bad_block_count"]:
            lines.append("  bad blocks: %s (%d total)" % (r["bad_blocks"], r["bad_block_count"]))
        if r["stderr"]:
            lines.append("  ssh stderr: %s" % r["stderr"].replace("\n", " | "))
        for (_, iso, s) in console.netmon_since(r["_t_last"] - 4, r["_t_end"] + 4):
            lines.append("  %s %s" % (iso, s))

    with open(os.path.join(out, "summary.txt"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
