#!/usr/bin/env python3
"""Cut the speaker amplifier's files out of a stock app.

The speaker amplifier (an Awinic AW8896) plays nothing until it has been
given a patch and its settings. This firmware does not carry them: it
reads them from the watch's log volume (see src/system/audio/files.rs).
The stock app carries them in its start-up data, packed. This tool
unpacks that data from a copy of the stock app and writes the four
files the firmware reads:

    AW8896FD.BIN  308 bytes   patch for the amplifier's ROM version 0
    AW8896FE.BIN  412 bytes   patch for its ROM version 0xDEAC97D6
    AW8896CF.BIN  124 bytes   settings for playing
    AW8896CV.BIN  124 bytes   settings for a phone call

They are found by size and check sum, not by address: they are the same
in the stock apps B.07, B.66, B.70, A.52 and A.71.

The start-up data: a record of three words in the app, the packed data's
distance from the record, its length times two, and the RAM address it
is unpacked to. The packing: a byte says how many bytes follow as they
are (bits 0-1, less one; 0: the next byte plus 2) and how many bytes
are then copied from earlier output (bits 4-7, plus 2; 15: the next
byte plus 17; 0: none); a copy is followed by its distance, one byte,
and bits 2-3 above it (3: one more byte).

`tools/ota.sh amplifier` fetches the stock app from the watch, runs this
and puts the files on the watch.

usage: amplifier_files.py STOCK_APP_BIN OUT_DIR
exit:  0 all four written, 1 not found
"""
import os
import struct
import sys
import zlib

FILES = [  # name, size, CRC32
    ("AW8896FD.BIN", 308, 0xE3023EBF),
    ("AW8896FE.BIN", 412, 0x7105165A),
    ("AW8896CF.BIN", 124, 0xF9DC6507),
    ("AW8896CV.BIN", 124, 0x0843F338),
]


def unpack(app, at, end):
    """The packed data from `at` to `end`, unpacked; None if it does not
    end exactly at `end` or refers to before its own beginning."""
    out = bytearray()
    while at < end:
        head = app[at]
        at += 1
        plain = head & 3
        if plain == 0:
            plain = app[at] + 3
            at += 1
        copy = head >> 4
        if copy == 15:
            copy = app[at] + 15
            at += 1
        out += app[at:at + plain - 1]
        at += plain - 1
        if copy:
            high = (head >> 2) & 3
            distance = app[at]
            at += 1
            if high == 3:
                high = app[at]
                at += 1
            distance += high << 8
            if not 0 < distance <= len(out):
                return None
            for _ in range(copy + 2):
                out.append(out[-distance])
    return bytes(out) if at == end else None


def start_up_data(app):
    """Every block of packed start-up data found in the app, unpacked."""
    for record in range(0, len(app) - 12, 4):
        distance, length, ram = struct.unpack_from("<iII", app, record)
        at, length = record + distance, length >> 1
        if not 0x20000000 <= ram < 0x200A0000 or not 16 <= length < 0x40000 or not 0 < at < at + length <= len(app):
            continue
        try:
            data = unpack(app, at, at + length)
        except IndexError:
            continue
        if data:
            yield data


def find(blocks, size, crc):
    for data in blocks:
        for at in range(len(data) - size + 1):
            if zlib.crc32(data[at:at + size]) == crc:
                return data[at:at + size]
    return None


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    app = open(sys.argv[1], "rb").read()
    blocks = list(start_up_data(app))
    os.makedirs(sys.argv[2], exist_ok=True)
    missing = 0
    for name, size, crc in FILES:
        content = find(blocks, size, crc)
        if content is None:
            print(f"{name}: not found in {sys.argv[1]}", file=sys.stderr)
            missing += 1
            continue
        with open(os.path.join(sys.argv[2], name), "wb") as f:
            f.write(content)
        print(f"{name}: {size} bytes")
    sys.exit(1 if missing else 0)


if __name__ == "__main__":
    main()
