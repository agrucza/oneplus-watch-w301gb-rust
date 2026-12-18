# Rust firmware for the OnePlus Watch W301

> [!NOTE]
> This repository was made with the help of AI: the code, the tools and
> the documents were written together with Anthropic's Claude, a large
> language model. What the table below marks as working was seen
> working on the watch.

An own firmware for the OnePlus Watch (2021), written in Rust with
[Embassy](https://embassy.dev). It replaces the stock firmware on the
watch's main processor, an STM32L4R9, and is installed over Bluetooth;
the watch does not have to be opened. The stock firmware stays in the
watch's storage, and you can go back to it at any time.

It is not a rebuild of the stock firmware and contains none of its files.
It is not connected with OnePlus in any way.

## Before you start

- **This is at your own risk.** It is one person's project, worn and tested
  on the global version of the watch. There is no working debug port to
  rescue a watch with; Bluetooth and the watch's own bootloader are the
  only ways in.
- **Worn and tested on the W301GB** (global version, stock firmware B.70).
  On a W301CN (Chinese version, stock firmware A.71) it was tried once,
  for a few minutes: the display, touch, both buttons, the raised wrist,
  the sensors and the heart rate worked, and so did the way back to the
  stock firmware. Not tried there: Bluetooth music, calls, the speaker,
  GPS, and staying on this firmware.
- **The stock files on the watch are needed.** The sounds and the files for
  the audio chip are read from where the stock firmware keeps them
  (`1:packetA/`). Do not delete them.
- There is no phone app. Nothing here talks to OnePlus' app.

## What works

"Built" below means that it is in the firmware but has not been seen
working on the watch yet.

| Hardware | State |
|---|---|
| AMOLED display, 454 x 454 | works: in step with the panel, brightness, powered down while dark |
| Touch | works: tap, long press, swipes in four directions, a covering hand darkens the display. Not done: underwater mode, the controller's own settings |
| Both buttons | work: click, double click (lower button), long press |
| Light sensor | works: automatic brightness |
| Raised wrist | works: lights the display, a lowered wrist darkens it |
| Worn / not worn | works |
| Steps, distance, energy, floors | work: today and the last seven days, daily goal, reminder to move |
| Heart rate | works: by hand and in the background. An alert when it stays high at rest is built |
| Compass | works |
| Barometer, temperatures | work, shown as values |
| GPS | works, but the first position takes minutes under open sky: no orbit data is loaded |
| Speaker | works: the stock sounds, once the amplifier's files are on the watch (step 6 below) |
| Microphone | a short trial recording works; whether the other side hears it in a call is not confirmed |
| Vibration | pulses work; the motor's effects are not done |
| Bluetooth: pairing | works, on the watch |
| Bluetooth: phone calls | work: ringing, answering, hanging up, the caller's voice from the watch (needs the amplifier's files too). Rejecting a call is built |
| Bluetooth: headphones | work: music stored on the watch (MP3 tested, AAC not) |
| Bluetooth Low Energy | not done, and with it no notifications from the phone |
| Battery and charger | percent, charging and time left work. The warning at 5 %, the one for a charging fault and switching off when empty are built |
| Clock | works, also through restarts; set from a PC |
| Storage (eMMC) and external memory | work |
| Blood oxygen, sleep, workouts, stress | not done |
| NFC | not done; the chip was seen to answer, no more |

Battery use, measured on the wrist: 0.58 % an hour over a day and a night
with no phone connected, 1.6 % an hour with one connected.

## What you need

- A Linux computer with Bluetooth (BlueZ) and Python 3. The tools use
  Linux' Bluetooth sockets and do not run on macOS or Windows.
- Rust 1.100 or newer, the target for the processor, and `cargo objcopy`:

  ```sh
  rustup target add thumbv7em-none-eabihf
  rustup component add llvm-tools
  cargo install cargo-binutils
  ```

- Only for `tools/ota.sh where`, which names the functions behind the
  addresses a crash leaves in the log: `arm-none-eabi-addr2line`, on
  Debian and Ubuntu in the package `binutils-arm-none-eabi`.

- The watch, charged, with the stock firmware running.

## First installation

1. Pair the computer with the watch while the stock firmware runs. This
   firmware reads the stock firmware's list of paired devices, so the
   computer is known to it from the start.

   ```sh
   bluetoothctl
   scan on
   pair AA:BB:CC:DD:EE:FF
   trust AA:BB:CC:DD:EE:FF
   ```

2. Write the watch's address into `local.env`, which git ignores:

   ```sh
   cp local.env.example local.env
   ```

3. See whether the watch answers. This lists its folders and changes nothing:

   ```sh
   tools/opw_bt.py ls 1: --mac AA:BB:CC:DD:EE:FF
   ```

4. Build and install. From the stock firmware this takes about two minutes,
   then the watch restarts and installs the image:

   ```sh
   tools/ota.sh send
   ```

   Seen once, on a W301CN that still showed its first-setup screen: after
   the package had arrived, the watch stopped answering over Bluetooth
   and stayed at "99% Receiving upgrade package"; it refused to shut down.
   Holding the lower button for 10 seconds restarted it on the stock
   firmware with the package kept, and this started the install:

   ```sh
   tools/ota.sh trigger
   ```

5. When the watch face is there, set the clock **within 30 minutes** and tap
   ACCEPT on the watch:

   ```sh
   tools/ota.sh time
   ```

   This also tells the firmware that a computer can reach it. Without that
   it goes back to the stock firmware by itself after 30 minutes, or at any
   restart before.

6. Once, for the speaker: its amplifier needs a patch and settings that
   are not in this repository. They are inside the stock app, which is
   still on the watch. This fetches it, cuts the four small files out
   on the computer and puts them on the watch. The watch asks five
   times; tap ACCEPT each time:

   ```sh
   tools/ota.sh amplifier
   ```

   Without them the watch stays silent: no sounds, and no caller's voice
   from the watch. Music to Bluetooth headphones does not need them.

Later versions go on the same way with `tools/ota.sh send` and then
`tools/ota.sh time`. They take seconds to send, and the watch asks first.

## Back to the stock firmware

- On the watch: hold the upper button for 1 second, then choose
  STOCK FIRMWARE.
- From the computer: `tools/ota.sh stock`, then ACCEPT on the watch.

It takes a few minutes. What the bootloader installs is the stock app in
`1:packetA/`, the version the watch had before.

The way back also works without you:

- A new image goes back to stock if no computer reaches it (see above).
- If the firmware hangs, a watchdog restarts the watch after 20 seconds.
- If it fails three times in a row within ten minutes of starting, it
  gives itself up and the stock firmware is installed. This rule has only
  been tested on the PC.

Holding the upper button for 10 seconds restarts the watch.

Music you have put on the watch is deleted by the stock firmware when it
starts.

## Using the watch

| Button | Click | Double click | Hold 1 second |
|---|---|---|---|
| Upper | display on, back to the watch face, display off | | POWER page |
| Lower | status page | next brightness | heart rate on or off |

From the launcher: activity, alerts, compass, GPS, music, power, settings,
sounds, status.

## The PC tool

`tools/ota.sh` builds the firmware and then does what it is told. The watch
asks before it takes or gives anything.

| Command | What it does |
|---|---|
| `tools/ota.sh` | only builds the image and the update package, in `target/` |
| `tools/ota.sh send` | installs the firmware |
| `tools/ota.sh time` | sets the clock |
| `tools/ota.sh log` | fetches the log into `target/rust.log` |
| `tools/ota.sh amplifier` | puts the speaker amplifier's files on the watch, once |
| `tools/ota.sh music FILE` | puts an MP3 or AAC file on the watch |
| `tools/ota.sh music-ls`, `music-rm NAME` | lists and deletes music |
| `tools/ota.sh stock` | goes back to the stock firmware |

The rest is described at the top of the file. Under it are
`tools/opw_bt.py`, the Bluetooth client, which can also list folders and fetch
files from the stock firmware, and `tools/mkota.py`, which wraps the image
into an update package.

## Working on it

```sh
tools/check.sh                                          # rules, tests, build, stack use
cd tools/host && cargo run --bin preview -- face.ppm    # draws a page on the PC
```

| Folder | Holds |
|---|---|
| `src/boot` | the way back to stock, the watchdog, faults |
| `src/hal` | what Embassy has no driver for on this chip |
| `src/drivers` | one driver for each chip of the watch |
| `src/bus` | what the parts tell each other |
| `src/logic` | rules that need no hardware, tested on the PC |
| `src/system` | battery, Bluetooth, storage, sound, buttons |
| `src/ui` | the display: pages, gestures, drawing |

- [docs/hardware-plan.md](docs/hardware-plan.md): every chip, its pins and
  what was found out about it
- [docs/system-design.md](docs/system-design.md): how the firmware is put
  together
- [docs/system-requirements.md](docs/system-requirements.md): what it is
  meant to do

## Licence

MIT, see [LICENSE](LICENSE).
