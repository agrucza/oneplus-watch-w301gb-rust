#!/usr/bin/env python3
"""Send a music file to the watch, for its music player.

The Rust app takes an MP3 or AAC file after the wearer accepted it on the
watch, and lists it under the name it has here. Characters the watch's
display does not have, and those that mean something in the transfer's
command, are replaced by "_"; a name longer than 64 characters is cut. A
file of a name that is on the watch already takes that file's place.

usage: music.py FILE          (settings: OPW_MAC, OPW_CHAN, OPW_DIR)
exit:  0 stored, 3 stock firmware is running, 1 failed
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


def main():
    if len(sys.argv) != 2:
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
