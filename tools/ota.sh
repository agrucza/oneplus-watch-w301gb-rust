#!/usr/bin/env bash
# Build the Rust app, wrap it into an OTA package and install it through the
# stock firmware's Bluetooth OTA.
#
#   tools/ota.sh            build + package only
#   tools/ota.sh send       build + package + push + trigger install
#   tools/ota.sh trigger    only trigger the install of an already pushed package
#   tools/ota.sh stock      tell the running Rust app to return to the stock firmware
#   tools/ota.sh panic      have the running Rust app panic, to try what a fault leads to
#   tools/ota.sh hang       have the running Rust app hang, to try what the watchdog's reset leads to (about 20 s)
#   tools/ota.sh where ADDR...   name the function and line of addresses the log gives (of the image built last)
#   tools/ota.sh time     set the watch's clock to this computer's local time (Rust app only)
#   tools/ota.sh log        fetch 3:log/rust.log into target/rust.log and show its end
#   tools/ota.sh oldlog     fetch 3:log/rust.old (the log before the last fresh start) into target/rust.old
#   tools/ota.sh clock      compare the watch's clock with this computer's (appends to target/clock.txt)
#   tools/ota.sh put FILE NAME   put a small file into 3:log/ under a short name (Rust app only)
#   tools/ota.sh amplifier   fetch the stock app from the watch, cut the speaker amplifier's files out of it and put them into 3:log/ (Rust app only)
#   tools/ota.sh music FILE   send an .mp3 or .aac file to the watch's music player (Rust app only)
#   tools/ota.sh music-ls     list the music files on the watch (Rust app only)
#   tools/ota.sh music-rm NAME   delete a music file on the watch, by the name the list shows (Rust app only)
#
# `send` finds out which firmware is running. To the Rust app it sends a
# compact package over a single connection (a few seconds). To the stock app
# it sends the padded package with the stock procedure (about two minutes).
#
# Settings come from the environment or from the untracked file `local.env`
# in the project root (see `local.env.example`):
#   OPW_MAC       the watch's Bluetooth address (required)
#   OPW_CHAN      RFCOMM channel                  (default 2)
set -euo pipefail
cd "$(dirname "$0")/.."

# Before anything is built: the addresses are those of the image built
# last, which is the one on the watch only if nothing was built since.
if [ "${1:-}" = where ]; then
    shift
    exec arm-none-eabi-addr2line -f -C -i -p -e target/thumbv7em-none-eabihf/release/stm32_app "$@"
fi

if [ -f local.env ]; then
    set -a
    # shellcheck disable=SC1091
    . ./local.env
    set +a
fi
: "${OPW_MAC:?set OPW_MAC (copy local.env.example to local.env)}"
OPW_CHAN=${OPW_CHAN:-2}
OUT=target/B280STM32_ota.rust.bin
OUT_COMPACT=target/B280STM32_ota.rust.compact.bin

cargo build --release
cargo objcopy --release -- -O binary target/stm32_app.bin
python3 tools/mkota.py target/stm32_app.bin "$OUT"
python3 tools/mkota.py --compact target/stm32_app.bin "$OUT_COMPACT"
export OPW_MAC OPW_CHAN

# One opw_bt.py call = one RFCOMM connection. The watch needs a moment to
# release the channel after the previous connection closes, so pause first
# and retry a refused connect a few times.
bt() {
    local try
    for try in 1 2 3 4 5; do
        sleep 3
        if python3 tools/opw_bt.py "$@" --mac "$OPW_MAC" --chan "$OPW_CHAN"; then
            return 0
        fi
        echo "[ota.sh] '$1 ${2:-}' failed (try $try/5), retrying..." >&2
    done
    return 1
}

case "${1:-}" in
send)
    rc=0
    python3 tools/send.py "$OUT_COMPACT" || rc=$?
    if [ "$rc" = 3 ]; then
        echo "[ota.sh] stock firmware is running: using the stock procedure" >&2
        bt push "$OUT" 1:B280STM32_ota.bin
        bt cmd "FI^SETUNCOMPFLAG"
        bt cmd "FI^OTAUPDATE"
    elif [ "$rc" != 0 ]; then
        exit "$rc"
    fi
    ;;
put) # a small file the firmware reads but does not carry
    python3 tools/offer.py PUT
    python3 tools/put.py "${2:?file}" "${3:?name}"
    ;;
amplifier) # the speaker amplifier's patch and settings, from the watch's own stock app
    python3 tools/offer.py GET 1:packetA/stm32/stm32_app.bin
    bt pull 1:packetA/stm32/stm32_app.bin target/stock_app.bin
    python3 tools/amplifier_files.py target/stock_app.bin target/amplifier
    for name in AW8896FD.BIN AW8896FE.BIN AW8896CF.BIN AW8896CV.BIN; do
        python3 tools/offer.py PUT
        python3 tools/put.py "target/amplifier/$name" "$name"
    done
    ;;
music) # a music file (.mp3 or .aac) for the watch's music player
    python3 tools/music.py "${2:?file}"
    ;;
music-ls) # the music files on the watch
    python3 tools/music.py --list
    ;;
music-rm) # delete a music file on the watch, by the name the list shows
    python3 tools/music.py --delete "${2:?name}"
    ;;
log) # fetch the Rust app's log (works with either firmware) and show its end
    python3 tools/offer.py GET 3:log/rust.log
    bt pull 3:log/rust.log target/rust.log
    tail -n 40 target/rust.log
    echo
    echo "[ota.sh] last 40 lines shown; full log: $PWD/target/rust.log"
    ;;
oldlog) # the previous generation of the log, kept when the log was started afresh
    python3 tools/offer.py GET 3:log/rust.old
    bt pull 3:log/rust.old target/rust.old
    echo "[ota.sh] previous log: $PWD/target/rust.old"
    ;;
time) # Rust app is running: set its clock to this computer's local time
    python3 tools/settime.py
    ;;
clock) # Rust app is running: how far its clock is from this computer's
    python3 tools/clock.py
    ;;
stock) # Rust app is running: ask it to hand back to the stock firmware
    python3 tools/offer.py STOCK
    bt cmd "AT^W301STOCK"
    ;;
panic) # Rust app is running: have it panic (see src/boot/faults.rs)
    python3 tools/offer.py TEST
    bt cmd "AT^W301PANIC"
    ;;
hang) # Rust app is running: have it hang (see src/boot/hang.rs)
    python3 tools/offer.py TEST
    bt cmd "AT^W301HANG"
    ;;
trigger) # package is already on the watch: only start the install
    bt cmd "FI^SETUNCOMPFLAG"
    bt cmd "FI^OTAUPDATE"
    ;;
esac
