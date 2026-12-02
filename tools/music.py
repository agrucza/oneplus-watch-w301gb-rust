#!/usr/bin/env python3
"""Music files on the watch: send one, list them, delete one.

The Rust app takes an MP3 or AAC file after the wearer accepted it on the
watch, and lists it under the name it has here. Characters the watch's
display does not have, and those that mean something in the transfer's
command, are replaced by "_"; a name longer than 64 characters is cut. A
file of a name that is on the watch already takes that file's place.

Listing and deleting need the wearer's yes on the watch too. A file is
deleted by the name the list shows. The file that came with the watch
cannot be deleted.

usage: music.py FILE          send a file
       music.py --list        list the files: name and size
       music.py --delete NAME delete the file of that name
       (settings: OPW_MAC, OPW_CHAN, OPW_DIR)
exit:  0 done, 3 stock firmware is running, 1 failed
"""
import os
import sys
import time

sys.path.insert(0, os.environ["OPW_DIR"])
import opw_bt  # noqa: E402

NAME_MAX = 64


def title_for(path):
    """The name the watch lists the file under."""
    stem, ending = os.path.splitext(os.path.basename(path))
    if ending.lower() not in (".mp3", ".aac"):
        sys.exit("the watch plays .mp3 and .aac files only")
    stem = "".join(c if " " <= c <= "~" and c not in "/\\,:" else "_" for c in stem).strip()
    return (stem[: NAME_MAX - len(ending)] or "_") + ending


def connect():
    last = None
    for _ in range(5):
        watch = opw_bt.Watch(os.environ["OPW_MAC"], chan=int(os.environ.get("OPW_CHAN", "2")), handshake=False)
        try:
            watch.connect()
            return watch
        except OSError as e:  # the watch needs a moment after a previous connection
            last = e
            watch.close()
            time.sleep(3)
    sys.exit(f"could not connect: {last}")


def offer(watch, what, ask):
    """Ask the wearer; True after a yes."""
    watch.send_cmd(f"AT^W301OFFER={what}", prefix=opw_bt.PFX_AT)
    print(f"{ask} (tap ACCEPT or press the upper button)", file=sys.stderr)
    answer = watch.read_response(total=40.0)
    if b"DENIED" in answer:
        print("denied on the watch, or not answered in 30 s", file=sys.stderr)
        return False
    if b"OK" not in answer:
        print("the watch did not accept the offer (a firmware without this command?)", file=sys.stderr)
        return False
    return True


def rust_app(watch):
    watch.send_cmd("AT^BLUETOOTH", prefix=opw_bt.PFX_AT)
    if b"W301RUST" in watch.read_response():
        return True
    print("the stock firmware is running; this is for the Rust app", file=sys.stderr)
    return False


def list_files():
    watch = connect()
    try:
        if not rust_app(watch):
            return 3
        if not offer(watch, "LIST", "accept the request for the list of music on the watch"):
            return 1
        watch.send_cmd("AT^W301MUSIC?", prefix=opw_bt.PFX_AT)
        answer = watch.read_response(settle=1.5, total=20.0).decode("latin1")
        if "ERROR" in answer or "OK" not in answer:
            print("the watch did not send the list", file=sys.stderr)
            return 1
        for line in answer.splitlines():
            if "\t" in line:
                name, size = line.rsplit("\t", 1)
                print(f"{int(size):>10}  {name}")
        return 0
    finally:
        watch.close()


def delete(name):
    watch = connect()
    try:
        if not rust_app(watch):
            return 3
        if not offer(watch, "MUSICRM", f"accept deleting \"{name}\" on the watch"):
            return 1
        watch.send_cmd(f"AT^W301MUSICRM={name}", prefix=opw_bt.PFX_AT)
        answer = watch.read_response(total=20.0)
        if b"OK" not in answer:
            print("the watch did not delete it: no file of that name, or the one that came with the watch", file=sys.stderr)
            return 1
        print("deleted", file=sys.stderr)
        return 0
    finally:
        watch.close()


def main():
    if len(sys.argv) == 2 and sys.argv[1] == "--list":
        return list_files()
    if len(sys.argv) == 3 and sys.argv[1] == "--delete":
        return delete(sys.argv[2])
    if len(sys.argv) != 2 or sys.argv[1].startswith("--"):
        sys.exit(__doc__)
    path = sys.argv[1]
    title = title_for(path)
    size = os.path.getsize(path)
    if size == 0:
        sys.exit("the file is empty")
    watch = connect()
    try:
        watch.send_cmd("AT^BLUETOOTH", prefix=opw_bt.PFX_AT)
        if b"W301RUST" not in watch.read_response():
            print("the stock firmware is running; this is for the Rust app", file=sys.stderr)
            return 3
        watch.send_cmd("AT^W301OFFER=MUSIC", prefix=opw_bt.PFX_AT)
        print(f"sending {size} bytes as \"{title}\"", file=sys.stderr)
        print("accept the music on the watch (tap ACCEPT or press the upper button)", file=sys.stderr)
        answer = watch.read_response(total=40.0)
        if b"DENIED" in answer:
            print("the file was denied on the watch, or not answered in 30 s", file=sys.stderr)
            return 1
        if b"OK" not in answer:
            print("the watch did not accept the offer (a firmware without music transfer?)", file=sys.stderr)
            return 1
        started = time.time()
        try:
            watch.push_file(path, "3:music/" + title)
        except RuntimeError as e:
            print(f"the file was not stored ({e}); the watch's log says why (tools/ota.sh log)", file=sys.stderr)
            return 1
        print(f"stored on the watch in {time.time() - started:.0f} s", file=sys.stderr)
        return 0
    finally:
        watch.close()


if __name__ == "__main__":
    sys.exit(main())
