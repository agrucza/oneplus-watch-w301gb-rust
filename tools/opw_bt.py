#!/usr/bin/env python3
"""Bluetooth client for the OnePlus Watch W301, for Linux (BlueZ).

It speaks the stock firmware's own protocol over the Bluetooth serial port
(RFCOMM, not BLE). The Rust firmware answers the same protocol, so the
commands work with both; the Rust firmware serves a file only after a yes
on the watch (tools/ota.sh asks for it).

The protocol:
  Commands are text with two digits in front: "00" for AT^..., "01" for
  FI^... (files), for example "01FI^LS=1:". The watch stays silent until it
  has been sent "00AT^BLUETOOTH".
  Volumes: 0: factory data, 1: installed firmware and updates, 2: user data
  and pairings, 3: log and music.
  To the watch, a file goes in pieces of 47996 bytes, each followed by its
  CRC32 (zlib, little-endian). The watch answers each with 310 (taken) or
  311 (send it again).
  From the watch, "061<volume>:<path>" brings frames of 0x40, the length
  (4 bytes, big-endian) and the data; each is answered with "062". The end
  is "AT^FILE_EXPORT_OVER".

The computer has to be paired with the watch first (bluetoothctl pair, then
trust). Only Python's standard library is needed.

examples:
  opw_bt.py ls 1: --mac AA:BB:CC:DD:EE:FF
  opw_bt.py pull 1:packetA/stm32/stm32_app.bin app.bin --mac ...
  opw_bt.py mirror 1:packetA backup/packetA --mac ...
  opw_bt.py repl --mac ...
"""
import argparse
import os
import re
import socket
import struct
import sys
import threading
import time
import zlib

CHUNK = 47996  # bytes of a file in one piece to the watch
PFX_AT = "00"
PFX_FI = "01"
MAX_RETRY = 3

# BlueZ socket option for the security of the connection.
SOL_BLUETOOTH = 274
BT_SECURITY = 4
BT_SEC = {"low": 1, "medium": 2, "high": 3, "fips": 4}


def frame(data: bytes) -> bytes:
    """A piece of a file with its CRC32 behind it."""
    return data + struct.pack("<I", zlib.crc32(data) & 0xFFFFFFFF)


class Watch:
    def __init__(self, mac, chan=2, timeout=20.0, verbose=True, sec="high", handshake=True):
        self.mac, self.chan, self.verbose, self.sec, self.handshake = mac, chan, verbose, sec, handshake
        self.sock = socket.socket(socket.AF_BLUETOOTH, socket.SOCK_STREAM, socket.BTPROTO_RFCOMM)
        self.sock.settimeout(timeout)
        self._rxbuf = bytearray()
        self._lock = threading.Lock()
        self._maxbytes = 0  # for a raw pull: stop after this many bytes (0: no limit)

    def _wait_ack(self, timeout=10.0):
        """Wait for 310 or 311 and read past anything else, such as
        "^OTA: msg_otaupdateOK", which also ends in OK."""
        end = time.time() + timeout
        buf = bytearray()
        while time.time() < end:
            d = self.recv_some(timeout=0.6)
            if d:
                buf += d
                if b"311" in buf:
                    self._log(f"<- 311, send again ({pretty(bytes(buf))})")
                    return "FAIL"
                if b"310" in buf:
                    self._log("<- 310")
                    return "OK"
        self._log(f"<- no 310 or 311 in {timeout} s ({pretty(bytes(buf))})")
        return "TIMEOUT"

    def connect(self):
        # Without an encrypted connection the watch drops what it is sent
        # without a word. "high" is authenticated and encrypted.
        level = BT_SEC.get(self.sec, 3)
        try:
            self.sock.setsockopt(SOL_BLUETOOTH, BT_SECURITY, struct.pack("BB", level, 0))
            self._log(f"BT_SECURITY = {self.sec} ({level})")
        except OSError as e:
            self._log(f"BT_SECURITY could not be set ({e}); going on without")
        self._log(f"RFCOMM connect {self.mac} channel {self.chan} ...")
        self.sock.connect((self.mac, self.chan))
        self._log("connected")
        greeting = self.recv_some(timeout=1.5)
        if greeting:
            self._log(f"<- on connecting: {pretty(greeting)}")
        if self.handshake:
            self.send_cmd("AT^BLUETOOTH", prefix=PFX_AT)
            if b"OK" not in self.read_response():
                self._log("warning: AT^BLUETOOTH was not answered with OK")

    def close(self):
        try:
            self.sock.close()
        except Exception:
            pass

    def _log(self, *a):
        if self.verbose:
            print("[opw]", *a, file=sys.stderr, flush=True)

    # --- sending and receiving bytes ---
    def send_raw(self, data: bytes):
        with self._lock:
            self.sock.sendall(data)

    def recv_some(self, timeout=None) -> bytes:
        """What is there now or comes within the timeout; b"" if nothing."""
        old = self.sock.gettimeout()
        if timeout is not None:
            self.sock.settimeout(timeout)
        try:
            return self.sock.recv(65536)
        except socket.timeout:
            return b""
        finally:
            self.sock.settimeout(old)

    def send_cmd(self, text: str, prefix: str = None):
        """Send a command; `prefix` is put in front unless it has one."""
        if prefix is not None and text[:2] not in (PFX_AT, PFX_FI):
            text = prefix + text
        self._log(f"-> {text!r}")
        self.send_raw(text.encode("utf-8", "replace"))

    def read_response(self, settle=0.8, total=6.0, until_ok=True) -> bytes:
        """Collect an answer up to "OK\\r\\n" or "ERROR" (with `until_ok`),
        else until `settle` seconds of silence or `total` seconds in all."""
        end = time.time() + total
        buf = bytearray()
        while time.time() < end:
            d = self.recv_some(timeout=settle)
            if d:
                buf += d
                if until_ok and (buf.endswith(b"OK\r\n") or b"ERROR" in buf):
                    break
            elif buf:
                break
        if buf:
            self._log(f"<- {len(buf)} bytes: {pretty(buf)}")
        return bytes(buf)

    # --- a file to the watch ---
    def push_file(self, local_path, remote_path):
        payload = open(local_path, "rb").read()
        total = len(payload)
        name = remote_path.split("/")[-1]
        ext = name.rsplit(".", 1)[-1] if "." in name else ""
        self._log(f"push {local_path} ({total} bytes) -> {remote_path} (ext={ext})")
        self.send_raw(b"300\r")
        self._log(f"<- 300: {pretty(self.read_response(settle=0.4, total=3.0))}")
        arm = f"33{ext},{remote_path},{total}\r"
        self._log(f"-> {arm!r}")
        self.send_raw(arm.encode("latin1"))
        r = self.read_response(settle=0.6, total=6.0)
        self._log(f"<- {pretty(r)}")
        if b"330" not in r and b"OK" not in r:
            self._log("warning: no 330 or OK; the watch may not take the file")
        pos, piece, t0 = 0, 0, time.time()
        while pos < total:
            chunk = payload[pos:pos + CHUNK]
            retry = 0
            while True:
                self.send_raw(frame(chunk))
                ack = self._wait_ack(timeout=10.0)
                if ack == "OK":
                    break
                if ack == "FAIL":
                    retry += 1
                    if retry >= MAX_RETRY:
                        raise RuntimeError(f"piece {piece} was refused {MAX_RETRY} times")
                    continue
                raise RuntimeError(f"piece {piece} was not answered")
            pos += len(chunk)
            piece += 1
            print(f"\r  push {pos * 100.0 / total:6.2f}% ({pos}/{total}) {piece} pieces", end="", file=sys.stderr, flush=True)
        print(file=sys.stderr)
        self._log(f"done: {piece} pieces in {time.time() - t0:.1f} s")

    # --- a file from the watch ---
    def _flush(self, quiet=0.5):
        """Drop what is still coming from the transfer before."""
        self._rxbuf.clear()
        n = 0
        while True:
            d = self.recv_some(timeout=quiet)
            if not d:
                break
            n += len(d)
        if n:
            self._log(f"  ({n} bytes left over from before, dropped)")

    def read_n(self, n: int, idle=12.0) -> bytes:
        """Exactly `n` bytes, or fewer if nothing comes for `idle` seconds.
        What is read beyond them is kept for the next call."""
        last = time.time()
        while len(self._rxbuf) < n:
            d = self.recv_some(timeout=1.0)
            if d:
                self._rxbuf += d
                last = time.time()
            elif time.time() - last > idle:
                break
        out = bytes(self._rxbuf[:n])
        del self._rxbuf[:n]
        return out

    def pull_file(self, remote_path: str, local_path: str, raw=False, ack=True, idle=15.0):
        """Fetch a file. `raw` keeps the stream as it comes, unanswered."""
        m = re.match(r"\s*(\d):(.*)", remote_path)
        volume, path = (m.group(1), m.group(2)) if m else ("1", remote_path)
        req = f"061{volume}:{path}\r"
        self._flush()
        self._log(f"-> {req!r}")
        self.send_raw(req.encode("latin1"))
        if raw:
            out = open(local_path, "wb")
            total = 0
            last = time.time()
            self._log(f"raw -> {local_path} (idle {idle} s, at most {self._maxbytes or 'no limit'})")
            while True:
                d = self.recv_some(timeout=1.0)
                if d:
                    out.write(d)
                    total += len(d)
                    last = time.time()
                    print(f"\r  raw {total} bytes", end="", file=sys.stderr, flush=True)
                    if b"FILE_EXPORT_OVER" in d:
                        break
                    if self._maxbytes and total >= self._maxbytes:
                        break
                elif time.time() - last > idle:
                    break
            out.close()
            print(file=sys.stderr)
            self._log(f"raw: {total} bytes -> {local_path} (frames not taken apart)")
            return
        out = open(local_path, "wb")
        total = frames = 0
        t0 = time.time()
        first = True
        while True:
            if not first and self._resync(idle) == "END":
                break
            first = False
            hdr = self.read_n(5, idle=idle)
            if len(hdr) < 5 or hdr[0] != 0x40:
                self._log(f"end of the stream ({pretty(hdr)})")
                break
            length = int.from_bytes(hdr[1:5], "big")
            payload = self.read_n(length, idle=idle)
            out.write(payload)
            total += len(payload)
            frames += 1
            print(f"\r  pull {total} bytes ({frames} frames, last={length})", end="", file=sys.stderr, flush=True)
            if ack:
                self.send_raw(b"062\r")
            if len(payload) < length:
                self._log(f"\nshort frame ({len(payload)} of {length} bytes), taken as the last")
                break
        out.close()
        if ack:
            self.send_raw(b"AT^FILE_EXPORT_OVER\x00")
        dt = time.time() - t0
        print(file=sys.stderr)
        self._log(f"done: {total} bytes in {frames} frames, {dt:.1f} s ({total / 1024 / max(dt, 1e-3):.1f} KiB/s) -> {local_path}")

    def _resync(self, idle):
        """After a frame was answered: drop bytes up to the next frame's
        start, 40 00 00. "END" if the end is announced or nothing comes."""
        last = time.time()
        while True:
            i = self._rxbuf.find(b"\x40\x00\x00")
            if i >= 0:
                del self._rxbuf[:i]
                return "FRAME"
            if self._rxbuf.find(b"FILE_EXPORT_OVER") >= 0:
                return "END"
            d = self.recv_some(timeout=1.0)
            if d:
                self._rxbuf += d
                last = time.time()
            elif time.time() - last > idle:
                return "END"

    # --- folders ---
    def list_dir(self, path):
        """The folder's entries as (kind, name, size), kind "D" or "F"."""
        self.send_cmd(f"FI^LS={path}", prefix=PFX_FI)
        resp = self.read_response(settle=0.6, total=20.0).decode("latin1", "replace")
        entries = []
        for line in resp.replace("\r", "").split("\n"):
            if line.startswith("D "):
                name = line[2:].strip()
                if name not in (".", "..", ""):
                    entries.append(("D", name, 0))
            elif line.startswith("F "):
                m = re.match(r"F\s+(\d+)\s+(.+)$", line)
                if m:
                    entries.append(("F", m.group(2).rstrip(), int(m.group(1))))
        return entries

    def walk(self, base, depth=0, maxdepth=12):
        """Everything below `base` ("1:" or "1:packetA") as
        ("FILE" or "DIR", path, size)."""
        try:
            entries = self.list_dir(base)
        except Exception as e:
            self._log(f"  could not list {base}: {e}")
            return
        for kind, name, size in entries:
            child = base + name if base.endswith(":") else base + "/" + name
            if kind == "D":
                yield ("DIR", child, 0)
                if depth < maxdepth:
                    yield from self.walk(child, depth + 1, maxdepth)
            else:
                yield ("FILE", child, size)


def pretty(b: bytes, maxlen=400) -> str:
    """Bytes as text and hex, for the messages."""
    b = b[:maxlen]
    hexs = b.hex(" ")
    asc = "".join(chr(c) if 32 <= c < 127 else "." for c in b)
    return f"[{len(b)}] {asc!r}  {hexs[:120]}{'...' if len(hexs) > 120 else ''}"


# --- the command line ---
def open_watch(args):
    w = Watch(args.mac, args.chan, timeout=args.timeout, verbose=not args.quiet, sec=args.sec, handshake=not args.no_handshake)
    w.connect()
    return w


def cmd_repl(args):
    w = open_watch(args)
    print("Type a command; 00 or 01 is put in front by itself.")
    print("Also: :raw HEX, :listen SECONDS, :quit")
    while True:
        try:
            line = input("watch> ").strip()
        except (EOFError, KeyboardInterrupt):
            break
        if not line:
            continue
        try:
            if line in (":quit", ":q"):
                break
            if line.startswith(":listen"):
                secs = float(line[len(":listen"):].strip() or 5)
                end = time.time() + secs
                total = 0
                while time.time() < end:
                    d = w.recv_some(timeout=0.5)
                    if d:
                        total += len(d)
                        print(pretty(d))
                print(f"({total} bytes in {secs} s)")
                continue
            if line.startswith(":raw "):
                w.send_raw(bytes.fromhex(line[5:].replace(" ", "")))
            else:
                w.send_cmd(line, prefix=PFX_AT if line.upper().startswith("AT") else PFX_FI)
            resp = w.read_response()
            print(pretty(resp, 2000) if resp else "(no answer)")
        except Exception as e:  # a bad line does not end the session
            print(f"(error: {e})")
    w.close()


def cmd_cmd(args):
    w = open_watch(args)
    w.send_cmd(args.text, prefix=PFX_AT if args.text.upper().lstrip("0").startswith("AT") else PFX_FI)
    print(pretty(w.read_response(total=args.wait), 4000))
    w.close()


def ask(args, command):
    w = open_watch(args)
    w.send_cmd(command, prefix=PFX_FI)
    print(w.read_response(total=args.wait).decode("latin1", "replace"))
    w.close()


def cmd_ls(args):
    ask(args, f"FI^LS={args.path}")


def cmd_size(args):
    ask(args, f"FI^FSIZE={args.path}")


def cmd_crc(args):
    ask(args, f"FI^CRC={args.path}")


def cmd_pull(args):
    w = open_watch(args)
    w._maxbytes = args.max
    w.pull_file(args.remote, args.local, raw=args.raw, ack=not args.no_ack, idle=args.idle)
    w.close()


def cmd_push(args):
    w = open_watch(args)
    w.push_file(args.local, args.remote)
    w.close()


def cmd_map(args):
    w = open_watch(args)
    manifest = []
    files = total = 0
    for volume in args.drives.split(","):
        print(f"\n=== {volume} ===")
        for kind, path, size in w.walk(volume, maxdepth=args.depth):
            manifest.append(f"{kind}\t{path}\t{size}")
            if kind == "DIR":
                print(f"  [DIR]  {path}")
            else:
                print(f"  {size:>10}  {path}")
                files += 1
                total += size
    w.close()
    print(f"\n{files} files, {total} bytes ({total / 1024 / 1024:.1f} MB)")
    if args.out:
        open(args.out, "w").write("\n".join(manifest) + "\n")
        print(f"list -> {args.out}")


def cmd_mirror(args):
    w = open_watch(args)
    exts = [e if e.startswith(".") else "." + e for e in args.ext.split(",")] if args.ext else None
    excluded = [x for x in args.exclude.split(",") if x]
    files = [(p, s) for k, p, s in w.walk(args.drive, maxdepth=args.depth) if k == "FILE"]
    if exts:
        files = [(p, s) for p, s in files if any(p.lower().endswith(e) for e in exts)]
    files = [(p, s) for p, s in files if not any(x in p for x in excluded)]
    print(f"{len(files)} files, {sum(s for _, s in files) / 1024 / 1024:.1f} MB -> {args.localdir}")
    for i, (path, size) in enumerate(files, 1):
        local = os.path.join(args.localdir, path.split(":", 1)[1].lstrip("/"))
        os.makedirs(os.path.dirname(local) or ".", exist_ok=True)
        print(f"\n[{i}/{len(files)}] {path} ({size} bytes)")
        try:
            w.pull_file(path, local)
        except Exception as e:
            print(f"  failed, going on: {e}")
    w.close()
    print(f"\ndone: {args.localdir}")


def main():
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--mac", required=True, help="the watch's Bluetooth address")
    common.add_argument("--chan", type=int, default=2, help="RFCOMM channel (default 2)")
    common.add_argument("--timeout", type=float, default=20.0)
    common.add_argument("--sec", choices=list(BT_SEC), default="high", help="security of the connection (default high)")
    common.add_argument("--no-handshake", action="store_true", help="do not send AT^BLUETOOTH on connecting")
    common.add_argument("--quiet", action="store_true")

    p = argparse.ArgumentParser(description="Bluetooth client for the OnePlus Watch W301")
    sub = p.add_subparsers(dest="sub", required=True)

    def add(name, fn, text):
        s = sub.add_parser(name, parents=[common], help=text)
        s.set_defaults(fn=fn)
        return s

    add("repl", cmd_repl, "type commands and see the answers")
    s = add("cmd", cmd_cmd, "send one command")
    s.add_argument("text")
    s.add_argument("--wait", type=float, default=6.0)
    for name, fn, text in (("ls", cmd_ls, "list a folder"), ("size", cmd_size, "a file's size"), ("crc", cmd_crc, "a file's check sum")):
        s = add(name, fn, text)
        s.add_argument("path")
        s.add_argument("--wait", type=float, default=6.0)
    s = add("pull", cmd_pull, "fetch a file from the watch")
    s.add_argument("remote", help="for example 1:packetA/stm32/stm32_app.bin")
    s.add_argument("local")
    s.add_argument("--raw", action="store_true", help="keep the stream as it comes")
    s.add_argument("--no-ack", action="store_true", help="do not answer the frames")
    s.add_argument("--max", type=int, default=0, help="with --raw: stop after this many bytes")
    s.add_argument("--idle", type=float, default=15.0, help="seconds of silence that end it")
    s = add("push", cmd_push, "send a file to the watch")
    s.add_argument("local")
    s.add_argument("remote", help="volume and path on the watch")
    s = add("map", cmd_map, "list whole volumes")
    s.add_argument("--drives", default="0:,1:,3:", help="default 0:,1:,3:")
    s.add_argument("--depth", type=int, default=12)
    s.add_argument("--out", default="", help="also write the list to this file")
    s = add("mirror", cmd_mirror, "fetch a whole folder")
    s.add_argument("drive", help="for example 1: or 1:packetA")
    s.add_argument("localdir")
    s.add_argument("--ext", default="", help="only these endings, for example bin,img")
    s.add_argument("--exclude", default="", help="leave out paths with these parts, for example stm32_res1.bin")
    s.add_argument("--depth", type=int, default=12)

    args = p.parse_args()
    try:
        args.fn(args)
    except PermissionError:
        sys.exit("permission denied: is the watch paired and trusted (bluetoothctl)?")
    except OSError as e:
        sys.exit(f"Bluetooth: {e} (check the address and that the watch is paired)")


if __name__ == "__main__":
    main()
