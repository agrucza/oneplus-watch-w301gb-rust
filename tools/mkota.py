#!/usr/bin/env python3
"""Wrap stm32_app.bin into an uncompressed B280STM32_ota.bin for the stock OTA.

The package, which begins with "~ZZZ" (the stock firmware's own downloads
begin with "~ZZ_": they are the same form, compressed):
    0x00..0x67   head, taken over from a stock package; what its numbers
                 say is mostly not known
    0x68..0xAF   directory: "~ZZ[", two bytes 00 01, the number of files
                 (here 1), then 64 bytes for each file: two bytes of
                 flags, its offset, its size, its path on the watch
    0xB0..0xB3   CRC32 (zlib) of the directory
    0xB4..       the app image
    last 4       CRC32 (zlib) of the image
All numbers are little-endian.

The stock updater has only been tried with an image of the stock app's size
that ends in the stock app's last 8 bytes, so the image is padded to that.
What those 8 bytes say is not known. With --compact the image is only
rounded up to 8 bytes. The Rust app's updater accepts that; it is much
faster to send and to flash.

usage: mkota.py [--compact] APP_BIN OUT_PACKAGE
"""
import struct
import sys
import zlib

HEAD = (b"~ZZZ" + struct.pack("<II", 0, 0x30)).ljust(0x48, b"\0") + b"7654321" + bytes.fromhex(
    "02 00 09 58 d2 e5 10 6d b3 e6 10 00 00 74 12 00 00 6b 32 1e 00 06 cb 17 81")
PATH = b"1:ota/stm32/stm32_app.bin"
IMAGE_AT = 0xB4
STOCK_SIZE = 1974264  # the stock app, the same in B.07, B.66, B.70, A.52 and A.71
STOCK_TAIL = bytes.fromhex("19 2a 9a a6 43 00 00 00")  # of B.70


def header(size):
    """Everything in front of an image of `size` bytes."""
    directory = b"~ZZ[" + bytes.fromhex("00 01 01 00") + bytes.fromhex("00 f0") + struct.pack("<II", IMAGE_AT, size) + PATH.ljust(54, b"\0")
    return HEAD + directory + struct.pack("<I", zlib.crc32(directory))


def main():
    args = [a for a in sys.argv[1:] if a != "--compact"]
    compact = "--compact" in sys.argv[1:]
    if len(args) != 2:
        sys.exit(__doc__)
    app = open(args[0], "rb").read()

    room = STOCK_SIZE - len(STOCK_TAIL)
    if len(app) > room:
        sys.exit(f"app is {len(app)} bytes, max {room}")
    sp, reset = struct.unpack_from("<II", app, 0)
    if not (0x20000000 < sp <= 0x200A0000) or not (reset & 1) or not (0x0801E000 < reset < 0x08200000):
        sys.exit(f"app: implausible vector table (sp={sp:#x}, reset={reset:#x})")

    if compact:
        image = app + b"\xff" * (-len(app) % 8)
    else:
        image = app.ljust(room, b"\xff") + STOCK_TAIL
    out = header(len(image)) + image + struct.pack("<I", zlib.crc32(image))
    open(args[1], "wb").write(out)
    print(f"{args[1]}: {len(out)} bytes, app {len(app)} bytes, sp={sp:#x} reset={reset:#x}, "
          f"crc32={zlib.crc32(image):08x}")


if __name__ == "__main__":
    main()
