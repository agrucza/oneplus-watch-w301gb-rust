# W301 hardware bring-up plan

Written 2026-11-21, updated as chips come up. Addresses in the stock app are from the factory copy B.66 unless marked B.70; the watch runs B.70 (schema and data tables are identical in both, checked). The aim is every feature of every chip; a chip is not finished while its section lists open items, from the firmware files in the watch dump
(`~/opwatch/work/dump/mirror`), the stock bootloader and app disassembly, and
what the Rust firmware has measured on the watch so far.

Every statement is marked by how it is known:

- **measured**: seen on the watch from the Rust firmware
- **stock code**: read from the stock bootloader or app
- **strings**: inferred from names and log texts in a firmware image
- **guess**: my inference, to be checked

## 1. Inventory

The watch has two processors that own hardware: the STM32L4R9 (this
firmware) and the Apollo co-processor. A third, the Cypress Bluetooth chip,
runs its own stack. Each chip below hangs off one of them.

### Attached to the STM32

| # | Chip / function | Interface | Firmware file | State in Rust |
|---|---|---|---|---|
| 1 | eMMC, ~3.6 GB, four FAT32 volumes | SDMMC1 (PC8-12, PD2) | none | works at the stock bus settings (4-bit, 48 MHz), reads and writes up to 64 sectors per command |
| 2 | Cypress CYW20721 Bluetooth | USART3 3 Mbaud (PC4, PC5, PB13, PB14), PB2, PC6, PB9, PC7 | `cypress/appdriver.bin`, `minidriver.bin` | works for existing pairings |
| 3 | Apollo co-processor | SPI1 slave (PA5-7), PG1, PA15, PF10, PG12, PF7 | `apollo/apollo_app.bin` | link works; start-up exchange done through time, name, setup status, screen status and raise-to-wake; its own log can be read (see 3.5) |
| 4 | AMOLED panel 454 x 454 | DSI + LTDC, TE on PF11, PG5, PF12, PF5, PA11 | none | works: frames in step with the panel, two frame buffers, only what changed is drawn, hardware blitter, watch face and status page, brightness, blanking by button and by wrist gesture |
| 5 | PSRAM 16 MB | FMC bank 1, ~30 pins, CRE on PE2 | none | works |
| 6 | Touch controller | I2C3 (PB4, PC0), address 0x24 | `tp/tp_firmware.bin` | partly: position and events of one finger; tap and long press recognised; drags act in all 4 of the stock app's directions (pages left and right, two panels up and down, the panels with placeholder content). covering hand blanks the display. Open: what the panels and the long-press pages hold, sleep and wake (see 3.1) |
| 7 | Audio codec Cirrus CS47L15 with DSP (by the user's datasheet; ID register not read yet) | SPI (control), SAI1 (audio) | `codec/adsp_for_*.bin` (13 files) | works for playback and recording: files loaded, speaker path, microphone path (3.6) |
| 8 | Speaker and microphone | through the codec | tones in `audio/*.wav` | works: the six stock sounds at four volumes, sounds for events, a 2 s recording played back (3.6) |
| 9 | NFC controller NXP SN100T with secure element | I2C2, address 0x28 | `nfc/nfc_firmware.bin`, two `.conf` files | nothing; does not answer on the bus yet |
| 10 | Ambient light sensor STK31800 | I2C2 (PF1, PF0), address 0x45 | none | works: calibrated lux, automatic brightness as in the stock app |
| 11 | Buttons: upper on PC13, lower through the Apollo (message kind 51) | GPIO; Apollo link | none | both work; they control the display. The Apollo's key logic is read; short presses of the lower one are counted on our side |
| 12 | GPS Airoha AG3335, firmware side | shared with the Apollo | `gps/*.bin` (5 files) | not touched: the chip runs the firmware it has; the files are only for downloading one into it (3.9) |
| 13 | Real-time clock, backup domain | internal, LSE crystal | none | works: read, set over Bluetooth with time zone, shown on screen |
| 14 | Log UART | LPUART1 (PG7, PG8) | none | not used |

### Attached to the Apollo

The Rust firmware does not drive these directly. It gets their data, and
would send their commands, through protobuf messages on the Apollo link.
The Apollo names them itself in message kind 52 (**measured**).

| # | Chip | Function | State in Rust |
|---|---|---|---|
| 15 | LSM6DSO (firmware also carries BMI270 and ICM-40608 drivers) | accelerometer and gyroscope | raw data not decoded; the Apollo's wrist gestures from it are used (raise-to-wake) |
| 16 | MMC5603 | magnetometer | decoded: heading and calibration state, compass app (3.5) |
| 17 | ICP-101xx | barometer | decoded: pressure, altitude |
| 18 | MediaTek MT6670 | heart rate and SpO2 optical front end | single heart-rate measurement works; its infrared check is one input of wear detection |
| 19 | SX932x | capacitive wear detection | decoded: worn / not worn with reason |
| 20 | BQ25618 | battery charger | partly: USB power flag |
| 21 | CW2015 | fuel gauge | decoded: percent, millivolts |
| 22 | AW8695 | haptic motor driver | pulses work; effects not done |
| 23 | AG3335 | GPS, position data side | works: switched through the Apollo, reports decoded, GPS app; no orbit data (3.9) |
| 24 | NTC thermistors | three temperatures | decoded |

## 2. The STM32's own buses and pins

All from **stock code** (bus setup at `0x08090380`, the transfer wrappers and
their callers, and every GPIO setup call in the app), unless marked.

| Bus | Pins | Device | Address (7-bit) |
|---|---|---|---|
| I2C2 | PF1 clock, PF0 data | light sensor STK31800 (**measured**) | 0x45 |
| I2C2 | | second light-sensor driver, for a part with a Lite-On style register map (alternative fitting, **guess**) | 0x53 |
| I2C2 | | NFC controller SN100T; silent in a bus scan (**measured**), so unpowered or in reset until enabled | 0x28 |
| I2C2 | | device with 16-bit registers: the speaker amplifier, an Awinic AW8896 by the user's datasheet (address range 0x34 to 0x37, 16-bit data; see section 7); silent in a bus scan (**measured**) | 0x36 |
| I2C3 | PC0 clock, PB4 data | touch controller (**measured**) | 0x24 |
| I2C4 | PF14, PF15 (pull-ups) | the Apollo, for its firmware update only | 0x20 |
| SPI1 | PA5, PA6, PA7 | Apollo message link (STM32 is the slave) | |
| SPI2 | PB10 clock, PC1, PC2 data, PB12 chip select | not traced to a device; the audio codec is the likely one (**guess**) | |
| SAI1 | PA8, PA9, PA10, PB5 | audio samples | |
| LPUART1 | PG7, PG8 | log output | |
| ADC1 | PB0 (analog) | not traced | |

Other pins the stock app sets up:

| Pin | Setup | Likely role |
|---|---|---|
| PA0 | interrupt on falling edge, pull-up | touch interrupt (**measured**) |
| PF13 | output | touch reset, active low (**measured**) |
| PF4 | output | switched with the touch reset; high in use |
| PC13 | interrupt on both edges, pull-up | upper button (**measured**) |
| PF2 | output | unknown (not the touch reset) |
| PG2 | interrupt on rising edge, pull-down | unknown (not the touch interrupt) |
| PA4, PB3 | outputs, driven low at start | unknown |
| PB0 | analog input, ADC1 channel 15 | board revision (**from stock code**) |
| PB1 | output | audio codec supply enable on board revisions 1 and 3 (**from stock code**, running build B.70): the stock app drives it high at start (`0x0805CA2C`), low when it puts the codec to sleep and high when it wakes it (`0x080A9B88` and the function before it, which also stop and start SPI2 and SAI1). We hold it low until there is a codec driver |
| PG6, PB6, PG10 | outputs | switched in the same codec sleep and wake functions; roles not read yet |
| PB6, PB12 and two pins in a group of 6 and 10 | outputs | unknown |

Cross-check: the stock app's clock selections name exactly USART3, LPUART1,
I2C2, I2C3, I2C4, SAI1, SDMMC1, LTDC, DSI, RTC and ADC. There is no hidden
bus beyond the table.

## 3. Plan per chip

Effort is relative: S = an evening like the PSRAM, M = like the Apollo
link, L = several sessions.

### 3.1 Touch controller (item 6) - positions done, gestures partly

**Measured:** a Cypress/Parade TrueTouch controller on I2C3 (PC0 clock, PB4
data, 400 kHz) at address 0x24. Reset is PF13 (active low), the interrupt
line PA0 (low while a report is waiting). PF4 is switched with the reset as
in the stock app and is high while the chip is in use; what it feeds is not
known. After the reset the chip runs its touch firmware straight away (mode
byte 0xF7) and sends touch reports without further set-up.

Coordinates are display pixels, same orientation as the picture: X 0 (left)
to 453, Y 0 (top) to 453; the system information also gives 454 x 454. A
report carries the event per finger (down, move, lifted); reports come about
every 15 ms while a finger is on the glass.

`drivers::touch` resets the chip, logs its description and system
information and returns finger events. A lift never swallows the place
reported just before it: if both are waiting, the place is handed out first.
The messages sent to the chip are byte for byte the stock app's (driver at
`0x08077C74` to `0x08079270`).

Not exercised: the path for a chip that starts in its bootloader (the
command is the stock one, but the chip never was in that state).

A finger on the glass also shades the light sensor, so the brightness
drops a little while touching.

**What the stock app does with touch** (B.70, read 2026-11-22. "Checked"
means the instructions at the address were read twice, independently;
the rest was read once and is marked "one reading". Not read: about 90
of the other screens' own touch handlers.)

Below the user interface:

- **One finger.** The driver stores up to two touches of a report
  (`0x80790E2` to `0x8079162`, checked), the touch task drops reports
  with three or more (one reading), and the routine the interface
  samples the touch with takes only the first one's position and
  "pressed or not" (`0x819C79C`, checked).
- **A covering hand** is bit 5 of the report byte that also holds the
  touch count: "Large Object detected" (`0x8079082`, checked). One such
  report switches the display off through the "cover off" path, if
  always-on mode is off (one reading: `0x8034178`, `0x8022C6E`,
  `0x8033DB0`). No count or timing in the app.
- **A touch restarts the display's switch-off timer** (one reading:
  flag 0x4000, `0x803402C`).
- **The chip sleeps with the display**: deep sleep on every display
  suspend and during NFC card reads, woken when the display comes on
  (one reading: `0x8042648`, `0x8042670`). Entering sends `05 00 01 08`
  and waits up to 500 ms for an acknowledging report, three tries. So
  the chip's wake-up report (kind 4), which would switch the display
  on, normally cannot come on this build. No tap-to-wake or
  double-tap-to-wake setting was found.
- **A report-rate check**: after a press of over half a second with far
  fewer reports than expected, the chip is reset (one reading:
  `0x8078F60`).

In the user interface (the vendor's layer over TouchGFX,
`FrontendApplication`):

- **Four directions, not eight.** Once the finger is 3 pixels from where
  it went down, the drag is locked to horizontal if it moved further
  sideways, else to vertical, and the other axis is pinned to the press
  position for the rest of the touch (`0x8047780` to `0x80477B0`,
  checked). Before the lock no drag is passed on.
- **Speed** is three times the movement between the last two samples;
  on release that becomes a horizontal or vertical swipe with that speed
  (`0x8047756` to `0x8047778` checked; release handling one reading,
  `0x80475F8`). No least speed and no ageing at this level.
- **No long press, double tap, edge or two-finger handling** at this
  level (one reading). A press time is stored and never read.

On the watch face (63 dials share one set of handlers; one reading
unless marked):

| Gesture | What it does | Threshold |
|---|---|---|
| Left / right | pages side by side: the dial, then cards. Left goes on, right goes back; at the ends the page gives 50 pixels and springs back | a third of the width moved, or speed over 40, which is 14 pixels between the last two samples (`0x80F8CE8`, `0x80F8D00`: constants checked) |
| Down | pulls a panel down from above the picture; only on the dial page | half the height moved, or speed over 30, which is over 10 pixels between samples (`0x80F9324`: constants checked) |
| Up | pulls a panel up from below; only on the dial page | the same |
| Long press | on the dial page: goes to screen 0x4B (probably choosing a dial); on a card: to screen 0x3F1 (probably editing cards) | 60 ticks pressed without a drag, so under 3 pixels of movement (`0x80F6F80`, checked). The tick rate was not determined; at the panel's frame rate that is about a second |
| Tap | a per-dial routine that does nothing on 61 of the 63 dials | released within 60 ticks without a drag |
| Double tap | none found | |
| Swipe from the edge | none found; no handler compares the press position with the edge | |

Which of the two panels is notifications and which quick settings was
not determined. Elsewhere: on the launcher a drag of 41 pixels to the
right goes back to the watch face (`0x8118852`, one reading).

**Ours against that** (`services::gestures`, 2026-11-23; the recogniser's four directions measured on the watch):

| | Stock | Ours |
|---|---|---|
| Fingers | one | one |
| Drag begins after | 3 pixels, then locked to one of 4 directions | 15 pixels, as before (kept on purpose: a wobbling finger still taps), then locked to one of 4 directions by stock's rule |
| Left / right on the face | pages | page pull: yes |
| Up / down on the face | two panels | two panels that follow the finger (measured on the watch 2026-11-23: both come in and go out under the finger, nothing torn or left behind, no blitter error or missed pulse in about 55 moves): down pulls one in from the top edge, up one from the bottom edge, each is pushed back the way it came; finished past half the height (stock's share) or with a flick over 400 pixels a second (ours). The panel lies over the face, which stays in place: our choice, how stock moves them was not read. Their content is a placeholder |
| Page change finishes at | a third of the width, or 14 pixels a sample | a third of the width, or 400 pixels a second (kept on purpose: measured 40 of 40 swipes; stock's number is stricter at any likely sample rate). Our speed is taken over the last 90 ms, not the last two samples |
| Elastic end | 50 pixels | 50 pixels (measured on the watch 2026-11-23: 20 of 20 went back, clean): to the right on the face and to the left on the status page the page follows the finger that far, black behind it, and goes back on letting go. That it follows the finger one to one is our choice; how stock eases it was not read |
| Long press | 60 ticks, opens a screen | 0.6 s (our own number); opens a page of its own on the face and on the status page, left again by a tap (measured on the watch 2026-11-23: 12 of 12 long presses opened their page, 12 of 12 taps led back, clean). Both pages are placeholders: there is one face to choose from and one page to arrange. That a tap leaves them, and that they appear without a move, are our choices |
| Tap | per dial | what the page tapped makes of it |
| Covering hand | display off | the bit is read and blanks the display (measured on the watch 2026-11-23: 9 of 9 covers blanked it, 14 taps and 11 swipes did not; a thumb pressed flat counts as a large object too); it comes back by button or wrist raise. While the display is dark, gestures are not acted on |
| Touch restarts the switch-off timer | yes | done and measured: dark 15.0 s after the display came on, after a button, after the wrist gesture, and after the finger lifted (`DISPLAY_TIMEOUT`, a value of our own). A touch on the dark display does nothing |
| Chip sleeps with the display | yes | done and measured: the stock power command (`05 00 01 08` to sleep, `05 00 00 08` to wake) whenever the display goes dark or lit. Three sleeps, each confirmed at the first try within 11 to 33 ms (answer `05 00 f0 01 08`); three wakes, each answered within 1 ms (`05 00 f0 00 88`); no touch reports while asleep; touches read again after every wake. Not done: giving up the interrupt pin while the chip sleeps, as stock does |

The recogniser's tests run on the PC (`tools/host`).

Remaining:
1. The recogniser: four directions by stock's rule, with a test for
   each direction; measured on the watch (22 of 22 swipes, 10 of 10
   taps, 5 of 5 up, 5 of 5 down). The numbers stay our
   own where they are more forgiving than stock's (decided 2026-11-23).
   Not read: the tick rate, and what stock does with a touch after a
   long press (ours: nothing more).
2. On the watch face: the up and down panels work, with placeholder
   content; open are what they hold
   (notifications, quick settings) and what the two pages a long press
   opens hold (faces to choose from, pages to arrange). The elastic end
   and the long press work.
3. The covering hand: works. The chip reports a thumb pressed flat as a
   large object as well, so that blanks the display too; whether stock
   behaves the same on the watch was not tried. The stock path,
   read 2026-11-23 (checked): the driver logs "Large Object detected"
   and sets a flag (`0x8079082`); if the display has been lit since the
   last time (a flag the backlight routine sets, `0x8040B54`), it calls
   `0x8034178`, which sends event 0x800 to the main task if the first
   word of a settings block is 0, and otherwise only while screen 0x3F4
   is shown; with the word 0 the cover acts once per lighting. The
   routine `0x8033DB0` logs "[LCD_OFF] 3.cover off" and suspends the
   display. After a large object, a new touch no longer restarts the
   switch-off timer until the display has been suspended (`0x80791D2`).
   Not read: what the settings word is (always-on display, by one
   earlier reading), what screen 0x3F4 is, and the route from event
   0x800 to the routine. Ours acts on every large object while the
   display is lit.
4. The chip's deep sleep with the display, and waking it; belongs with
   blanking and low power.
5. The stock app's settings after start (`0x0807857A`) and its "underwater
   mode".
6. Read: the other screens' touch handlers, the tick rate, which panel
   is which, and the screens 0x3EB and 0x3ED that get TouchGFX's own
   events.
7. Firmware update of the chip from `tp_firmware.bin` (only if ever needed).

### 3.2 Buttons (item 11) - done; other chips not powered down when off

**Measured:** the upper button is PC13 (pull-up, pressed reads low). The
lower button is wired to the Apollo, which reports it in message kind 51.
PA0, once suspected to be a button, is the touch controller's interrupt
line (3.1).

**How the Apollo makes its key events** (read in its firmware: edge
handler `0x40FAC`, timer callback `0x40F00`, sender `0x40CF8`; not
checked: that the image read is the version running in the watch, but the
timings in the log fit):

| Event | When |
|---|---|
| 0 released, 1 pressed | on the edges |
| 2 clicked | 300 ms after a release, from a timer, if the button was held under 800 ms and is not pressed again in that time |
| 3 double click | in place of the second release, if the second press came within 300 ms and was let go within 300 ms; no "clicked" for either press |
| 4 long press | held 1.5 s |
| 5 very long press | held 5 s |

Consequences, all seen on the watch:

- Quick presses are merged; a second press held longer than 300 ms gives
  one "clicked" and the first press counts for nothing.
- A press held between 0.8 and 1.5 s gives pressed and released only.
- The button bounces now and then. A second release report while none is
  expected stops the click timer, and the "clicked" that was due never
  comes (in the log: two releases with the same Apollo time).

So wherever every press matters, short presses are counted on our side
from the press and release reports (`Apollo::take_short_presses`): a press
ended by a release or a double click after 10 to 800 ms by the Apollo's
clock. Measured: 28 presses as fast as possible gave 28 steps, where the
Apollo sent a single "clicked".

**What the buttons do** (`system::input`; seen working on the watch
2026-11-23, by the user's account - the log of that run was not pulled):
a table gives an action for every kind of press of each button. It can
be changed while the firmware runs (`Bindings::set`); nothing changes it
yet, and nothing stores it. This is our own design, not the stock app's.
To come (the user's wish): a setting for it. Before that the settings
are to be rebuilt, which are not flexible enough for it today.

| Button | Press | Action at start |
|---|---|---|
| Upper | click | home or sleep: a dark display is shown; a lit one goes back to the face from another page, and dark from the face |
| Upper | held 1 s | the power page |
| Upper | held 10 s | restart at once; fixed, cannot be changed |
| Lower | click | status page; from there back to the face |
| Lower | double click | brightness step |
| Lower | long (1.5 s, the Apollo's) | start or stop a heart-rate measurement |
| Lower | very long (5 s, the Apollo's) | nothing |

The upper button's presses are told apart from how long it is held
(`Hold`); it has no double click, which would make every click late. The
lower button's short presses are told apart as click and double click
here (`Taps`, 300 ms), and a click waits those 300 ms only while a
double click does something.

**The power page** (`app::power`): restart, power off, stock firmware. A
tap chooses a row, a second tap on it does it, a tap elsewhere takes the
choice back. Restart and the return to stock work.

**Power off** (two halves; the second not yet tried on the watch).

1. The Apollo. Read in the stock app: "model sys shutdown" (0x0807FAB2)
   calls 0x0805C6C6, which sends the Apollo message kind 102 with field
   1 = 3. Read in the Apollo: its dispatcher (0x3EC88) logs "shut down
   event!" and the routine at 0x54164 stops the sensors, switches supply
   pins and puts the Apollo to sleep. Measured: the Apollo acknowledges
   after 31 ms and then takes no more messages; the STM32 keeps running.
   On the charger the STM32 was restarted within 10 s instead (by what
   was not seen; the Apollo holds the STM32's reset line).
2. The STM32. Read in the stock app: after the acknowledgement a task
   runs 0x08024776: a power-down of the other chips (0x08024702, not
   read), PF3 as input with pull-down and that pull-down kept through
   PWR_PDCRF, then Shutdown mode (0x0804C9EA). No wake-up pin is enabled
   there. This firmware does the same 500 ms after the message
   (`hal::shutdown::enter`), without the power-down of the other chips,
   Measured: the display stays dark, the lower button does nothing,
   the clock keeps running.
3. Switching on. Measured: on the charger the Apollo wakes and restarts
   the STM32 through its reset line (reset cause "pin"), and the watch
   comes up with the Apollo talking. Tried and dropped: the upper button
   as the STM32's wake-up pin 2. It starts the STM32 (reset cause
   "brown-out pin"), but the Apollo sleeps on, and neither the reset
   pulse on PG12 nor holding the upper button for up to 8.5 s wakes it.

Read in the Apollo, and seen on the watch by the user (a hold of the
lower button of about 3 s started it; no log read for that run): how a
button switches the watch on.
When it starts after a shutdown ("isShutDown is valid", 0x41414) and no
charger is there, the Apollo marks the STM32 as off and waits. Its key
handler (lcPowerPowerKeyParse, 0x40CF8) then answers a long press of its
own key with "Wake stm32!" and a pulse on the STM32's reset line
(0x33E24, pin 16); with the STM32 marked as on, the same handler sends
the key events of kind 51 instead, so the key is the lower button. A
press that stays short does not count, and after 10 s without a long
press the Apollo sleeps again ("Shutdown apollo !"). The Apollo has to
start up first after the press that wakes it (in our logs its first
message comes about 5 s after a reset), so the hold has to outlast
that; how long exactly has not been measured. The upper button does not
reach the Apollo as far as the code read shows.

Not known: how much current the watch draws while off without the
power-down of the other chips.

A restart comes back to this firmware only once a PC has been in touch
since the start (the bootloader is then booked to install it again);
before that it leads to the stock firmware, and the page says which.
The same goes for the upper button's 10 seconds.

Remaining:
1. Power off, tried by the user on 2026-12-05 (no log read for it):
   POWER OFF tapped twice, the display went dark; after 10 s a hold of
   the lower button of about 4 s started the watch, the bootloader
   showed its "Upgrading" screen and this firmware came up. Not known:
   the current the watch draws while off.
2. Keeping the table: a settings file and a page to change it.
3. The rule that a start without a PC within 30 minutes returns to the
   stock firmware, and that a restart before a PC was seen does: both
   belong to the bring-up and stand in the way of stand-alone use. To
   be decided by the user.

### 3.3 Display (item 4) - pipeline done; one open limit

**How the stock app sends pictures** (read in B.70; its display layer is
TouchGFX, as its assertion texts show):

- Whole frames, never regions: before every frame it sends the column
  window again, always the full width (`0x08039D56`, `0x080ABE1A`).
- Each frame is started in its handler for the panel's tearing-effect
  pulse; the pulse is set to line 444 with the "tear scanline" command
  before the first frame (`0x08039D1C`).
- Two frame buffers behind each other in the PSRAM, 512 x 454 pixels each
  (464,896 bytes); before a frame the display controller is pointed at
  the other one (`0x080ABBD0`, `0x080ABC0A`).
- It reckons with up to 60 frames a second (`0x080ABDDE`).
- It draws with the chip's hardware blitter (DMA2D; its base address is
  referenced at `0x0808EE14`).

**What is built** (all measured on the watch, 2026-11-22):

- **Frames in step with the panel.** The tear scanline is set as in the
  stock app, and the tearing-effect pulse starts the frame in the DSI
  interrupt handler, as the stock app does: host off, the display
  controller pointed at the new frame, immediate reload, host on, frame
  requested. The link carries 58 frames a second.
- **Eight frames in the PSRAM**, 0x71800 bytes apart (the stock app has
  two, at that distance). Every page has frames of its own
  (`app::pages::Page::frames`): two for a page that changes while it is
  shown (the face, the status page), one for a page that always looks
  the same. A picture is drawn into the page's frame that is not shown,
  then presented; `Panel::present` returns while the frame travels. A
  page's picture stays in its frames while another page is shown.
- **Only what changed is drawn** (`ui::display::changes`): a list of changed
  rectangles for each of the two frames (96 entries; more than that
  repaints the whole picture). A page is a set of elements, each with a
  rectangle, a key that says what it shows, and a drawing routine; an
  element is redrawn when its key changes.
- **The blitter** (`services::canvas`, through the HAL's DMA2D driver)
  fills rectangles of 320 pixels and more, copies frames, and blends
  text. Measured: filling 22 ns a pixel against the processor's 116,
  copying 49 against 245, about 30 us for one operation in all. The
  driver's operation must be asked exactly twice with the blitter's own
  flags watched in between; asking again and again restarts a transfer
  that has just finished. An operation that has not finished after 50 ms
  is aborted, and the processor draws from then on (logged).
- **Text from character bitmaps** (`services::font`, data generated by
  `tools/mkfont.py`): coverage bitmaps of one byte a pixel, DejaVu Sans
  Mono Bold in 10 x 19, 12 x 24 and 16 x 33, blended into the frame by
  the blitter, one operation a character. The status page drawn from
  scratch: 29 ms (65 ms with the library's fonts); an update of it:
  1.6 ms.
- **A watch face** (`app::face`) as the real workload: three rings for
  hours, minutes and seconds with soft edges, seven-segment time, date,
  status line, two dials and moving marks. About 5 to 6 ms of drawing a
  picture, a picture every 66 ms by choice; its first full picture takes
  about 100 ms.
- **Page changes follow the finger** (`app.rs`); how the pictures of a
  move are made is described below.

**The limit: the frame memory must be left alone while a frame travels.**
Measured on the watch, 2026-11-23:

- A frame takes 10.44 to 10.47 ms from its start to "end of refresh",
  every time (timed in the DSI interrupt). The panel's pulses are 17.1 ms
  apart, so 6.6 ms of every period are free.
- Any use of the external memory while a frame travels shifts the picture
  sideways from some line on. Shown with a white bar crossing a black
  screen, a new picture on every pulse: whole when nothing else happened
  (293 pictures in 5 s), displaced when the blitter copied one spare
  frame over the other during each frame's travel, and displaced as well
  when the processor only read a spare frame. Neither spare frame is ever
  shown.
- It is not what was suspected at one time or another: the frames in
  memory stay intact (511 pictures of page changes compared with what
  they should be, 0 pixels wrong); the panel is sent the frame that was
  just drawn and not the one before (four plain colours presented once
  each were seen in order); the display controller's underrun and
  transfer-error flags and the DSI host's two error registers stay 0;
  and the frame's travel time does not change.
- How the shift comes about inside the chip is not known. The display
  controller reads the frame through the same memory controller as
  everything else; that a late read moves the rest of the picture along
  without a flag is inferred from what it looks like.

So `Panel::settle` waits for the travelling frame before every access,
and that is a rule, not a diagnosis. What fits into the free 6.6 ms runs
at the panel's full rate.

**Moves are made by the display controller** (measured on the watch,
2026-11-23). It has two layers, each showing a rectangle of a frame
somewhere on the screen. During a move the page on the screen stays in
its frame, the page coming is drawn once into the other frame, and every
picture of the move is a piece of each (`app::motion::Motion::pieces`),
set at the frame's start in the DSI interrupt with the layers' windows
and addresses (`hal::dsi::refresh_layers`). Nothing is copied for a
picture. After a move one blitter copy makes the two frames equal again.

- Under the finger a picture comes every 17.5 ms (135 pictures in
  2365 ms), where copying gave one every 34 ms; after letting go the run
  takes 17 to 19 ms a picture.
- Preparing a move is only bringing the picture of the page coming up
  to date, in its own frame: what changed since it was last shown.
  Measured: 1 to 9 ms towards the status page, 5 to 15 ms towards the
  face (once 31 ms after 23 seconds away), 4 to 14 ms for a panel. With
  every page drawn from scratch it was 29 ms and 121 ms.
- No copy after a move, and no state of the page being left to save and
  put back.
- 43 moves of all kinds (pages, both panels in and out, the give, falling
  back): no missed pulse, no starved frame, nothing displaced.

Remaining:
3. A shared "page of elements" loop before a second real screen, and
   the ring and digit routines in a shared graphics module.
4. Scrolling lists.
5. Full power-down and power-up with the stock sequences (`0x08039464`,
   `0x080397E2`); blanking keeps the panel powered. Belongs with low power.
6. Always-on mode (`lcd_alwayson` in the stock strings): later.
7. The stage timing in the log can go once it is no longer needed.

**Dark display** (done; measured: 13 times off and on by button, timer and covering hand, every power-up 184 ms, none failed, no command refused, the page shown before comes back). Read in the stock
app (B.70, `0x08039B72`): to switch the display off it sets the
brightness to 0, writes 0x15 to the vendor register 0x6A on page 1,
waits 15 ms, sends "display off" and "sleep in", shuts the DSI host and
the display controller down (`LCD_DeInit`, `0x08039464`), pulls the
panel's reset low and 2 ms later cuts its power (PF5). The supplies on
PG5 and PF12 stay on. To switch it on it runs the whole start-up again,
up to several times if a step fails (`0x0803989C`), with the brightness
at 0; the backlight level follows later. With its always-on setting it
takes another path (`0x08040C34`), not read. `Panel::set_visible` does
the same; the level is set once the first picture has gone out, since
the panel's frame memory is lost with its power. Not done: stopping the
pixel clock's PLL (PLLSAI2) while the display is off.

**The look of every page: the user's "Nightwatch OS" design** (built
and drawn on the PC with `tools/host`'s preview; not yet on the watch).
The design is the base for everything the watch shows. Its parts live
in one place, `app::theme`: the colours (signal red, cyan, yellow,
green, the greys), the page title over a line, the tag with leaning
sides, the frame and the plate with two corners cut, the handle bar.
`tools/mkfont.py` makes the bitmaps from the design's three fonts
(Orbitron, Rajdhani, JetBrains Mono; fetched once, not in the
repository) and from its icon sheet; the plain DejaVu fonts are gone.
`services::font` has fonts with a width per character and drawings of
any size (`Art`), both blended by the blitter like text.

- Watch face (round kit, screen 01): sixty ticks that light up with the
  seconds and a dot going round with them, hours in red with a glow over
  minutes in white, a date tag, an arc and a value for the battery, two
  pills (pulse, messages), a line of text bent along the top and the
  bottom. The glow is a second, blurred bitmap of each digit, at about
  half the design's strength (the user found the full one too much).
- Status page: title, a line with date and time, nine rows of label and
  value with dividers. It no longer reads the clock and the Apollo's
  readings itself but is handed plain values, so the preview draws it.
- Power page: three framed rows with icon, title and note in the row's
  colour (cyan restart, red power off, yellow stock); the row tapped
  once becomes a plate in its colour with black text.
- Settings (`app::settings`; built and drawn on the PC, not yet on the
  watch): the panel pulled down from the top, the design's "quick
  access". Three settings, each of which the firmware acts on: the
  brightness (by the light, or one of the four fixed steps, as a row of
  buttons), the time after which the display goes dark (10, 15, 30 or
  60 s; was fixed at 15), and whether raising the wrist lights the
  display (a switch). What is chosen is a yellow plate, as in the
  design. A tap changes the setting at once; the main task writes the
  file. The file is `log/RUST.CFG` on the log volume, three lines of
  text ("brightness=auto", "display_off=15", "raise_to_wake=on"), read
  once at start; a missing or senseless file gives the start values.
  Raising the wrist, when switched off, is ignored by this firmware
  and, from the next image on, switched off in the Apollo too (message
  121 with "off", which is what the stock app sends when the user
  switches the feature off; built, not yet tried on the watch): the
  Apollo then sends no "raised" and no longer wakes the processor. The button action that
  steps the brightness changes the same setting.
- Quiet hours and the reminder to move (built 2026-11-24, not yet tried
  on the watch): two more switches on the settings page, each with a
  daily time (22:00 to 07:00 and 09:00 to 21:00, the stock firmware's
  start values; set on the page for setting a time, or in the file,
  lines `quiet_time=` and `move_time=`). Quiet hours are the Apollo's do-not-disturb
  (message 122): inside them it reports no raised wrist. The reminder
  is the Apollo's sedentary reminder (message 125, which it does not
  acknowledge); when it fires (message 40) this firmware vibrates
  twice, lists it on the alerts page and brings that page up, except
  in the quiet hours, where it is only listed. Both are sent once at
  start, also when off, and on every change; the Apollo keeps neither
  across its restart. What each does inside the Apollo is in
  `drivers::apollo::messages`. Not read: how often the motion
  library repeats a reminder, and whether the Apollo holds message 40
  back while it was told the screen is off.
- Launcher (`app::launcher`; built 2026-11-24; on the watch the same
  evening, two minutes in the log: fifteen swipes between face and
  launcher, all four apps opened, the upper button back to the launcher
  and on to the face, no starved frame. Seen once: the touch controller
  reported one touch as two taps 54 ms apart, which chose a tile and
  opened it at once; dealt with in the gestures since): the page beside the watch face, after the design's radial
  launcher, from which every other page is opened. The apps are tiles
  on a ring; a tap chooses one (its piece of the outer ring lights up,
  the middle names it), a tap on the chosen tile or the middle opens
  it. Four apps so far, those there are pages for: settings (the quick
  settings panel), alerts, status, power. The status page is no longer
  beside the face but one of them. The upper button leads from a page
  opened here back to the launcher, and from there to the face. The
  ring has room for eight tiles; for more it is to turn under the
  finger (worked out in the code, not switched on: turning and swiping
  back to the face have to be told apart first). Next: a settings app
  with a list that scrolls, and the design's vitals page. The launcher
  has a frame of its own; the picker now shares the frame of the two
  long-press pages.
- Launcher as a list (2026-11-30; decided by the user; on the watch
  the same day, four minutes in the log: all eight apps opened from the
  list after 24 drags up and down, the shelf filled and pushed its
  oldest out each time, an app opened twice kept its place, the
  settings file was written at every change of the shelf, four swipes
  between face and launcher with no starved frame. The log does not
  time the list's own pictures, and the shelf read back after a
  restart was not seen). The ring showed eight
  apps and would have hidden the rest; the user chose a list, which
  grows by a row for every app. The apps are rows in the order of the
  alphabet. The row in the middle of the display is the largest (a
  filled tile, the name in the title font, a band behind it); towards
  the top and the bottom the rows get smaller and darker and move in
  with the round edge, two of them in sight on each side. A row's tile, place
  and name change size evenly as it moves: the name is the title font
  made smaller as it is drawn (`font::scaled`; first built with three
  fixed fonts, which the user found ugly on the watch; the scaled
  names were first worked out with a mean over every pixel under each
  new one, in 64-bit sums, and the user found the list less smooth
  than before; now each pixel is taken from the four around its
  middle, in one pass, and the log tells how long the list's pictures
  take to draw. Measured with that version: the user found the
  scrolling much better; 404 pictures of the list were each drawn in
  9.6 to 14.6 ms, the whole page every time, which fits the panel's
  16.7 ms a picture without much to spare. Where those milliseconds go
  (clearing, tiles, names) is not measured). The shelf
  was read back from the settings file after two restarts. The icons keep their size. The list follows the finger
  with the settings list's scrolling (`menu::Scroll`, now shared), runs
  on when let go, comes to rest with a row in the middle, stops at its
  ends, and stands where it was left when the launcher is opened
  again. A tap on any row in sight opens its app. A finger that pulls
  the page away to the watch face puts the list back where it stood.
  Above the first app stands a shelf with the apps opened last, up to
  three, as tiles side by side; a tap on one opens it. An app on the
  shelf keeps its place when opened again, only another app pushes the
  oldest out, and it stays in its place in the alphabet as well. With
  nothing opened yet there is no shelf. The shelf is kept in the
  settings file (`last_used=`).
- Activity page (`app::activity`; 2026-11-30, decided by the user;
  built and tested on the PC, not yet seen on the watch): a row
  ACTIVITY in the launcher. It shows the Apollo's summary of the day,
  which was decoded before but shown nowhere except for the steps on
  the face: the steps over the goal with a bar, distance in km, energy
  in kcal, floors, minutes of exercise, and a strip of the day's 24
  hours in which the hours with activity stand tall. Until a summary
  has come it says so. On the watch the same evening: opened from the
  launcher and shown for 28 s while the Apollo's summary stood at 2632
  steps, 1881 m, 168 kcal, no floors, 3 minutes, 6 active hours; the
  user took the strip for the past days, so it got the hours of the
  day under it (0, 6, 12, 18) and the text ACTIVE IN n HOURS TODAY
  (that not yet seen on the watch). A count that changes while the
  page is open has not been seen. Still to come, decided with it: the wearer's
  body data for distance and energy, an alert when the goal is
  reached, and the past days.
- The wearer's body (2026-11-30, decided by the user; read in both
  firmwares, built and tested on the PC, not yet seen on the watch).
  Four rows in the settings app: BODY (female or male by a tap), BORN,
  WEIGHT and HEIGHT, the last three set on one wheel of the page that
  sets a time (`picker::Picker::number`; year 1920 to 2020, 30 to 250
  kg, 100 to 230 cm). Each is "not set" until it is set. Once anything
  is set the Apollo gets kind 128 (`messages::body`): a byte that picks
  the motion library's constants for a man (1) or a woman (0), the age
  worked out from the year of birth and the clock as the stock app
  does, the weight and the height. What is not set goes as zero, for
  which the Apollo takes its own value: until now it reckoned distance
  and energy for a woman of 30 years, 70 kg and 175 cm. That fits the
  watch's summary of 2632 steps and 1881 m: 71.5 cm a step, against
  0.413 x 175 = 72.3. The Apollo keeps the message in its flash. The
  values are in the settings file (`body_sex=`, `body_born=`,
  `body_weight_kg=`, `body_height_cm=`; the file's buffer grew from
  256 to 384 bytes) and stay out of the log, which only says that the
  body was given (the first image wrote the message's bytes with every
  send, as for all messages; that is off for this kind). Measured the
  same evening: all four rows set on the watch and kept; with the
  Apollo's own log switched on for a start (modules 0x40800, with the
  user's leave) it printed exactly the values sent, in its receiver
  and in `CWM_AP_set_userInfo`, and before that, at its own start, the
  values it had kept. Not shown: the effect on the distance. A step is
  not simply 0.415 of the height: the library takes a factor for the
  body-mass index and a deduction for the age (see `messages::body`),
  and by a side agent's reading, not checked, 0.85 or 0.75 of it at a
  slow pace. Two short walks indoors after the setting gave 72.2 cm
  (133 steps) and 64.7 cm (34 steps); the wearer's values give 76.1 cm
  and at the slow pace 64.7, the Apollo's own body 70.8 and 60.2. An
  ordinary day's total is to show it.
- Goal reached (2026-11-30, decided by the user: the Apollo's own
  reminder; read in both firmwares. On the watch the same evening,
  with an image that told the Apollo a goal of 2000 steps while the
  count stood at 3148: 13 ms after the goal was sent the Apollo's
  message came, read as "goal 1 at 3148", and the alert, the
  vibration and the sound followed, as the user saw. A goal reached by walking, and with
  the display dark, has not been seen. Until then the Apollo had
  still held the stock app's goals of 8000 steps, 300 kcal and 12
  active hours, as its own log showed). The Apollo is told the day's goal in steps
  (kind 137, `messages::daily_goals`) at every start and whenever the
  setting changes; the other four goals it knows (energy, distance,
  minutes of exercise, active hours) stay off. When it says the goal
  is reached (kind 96) the watch raises the alert GOAL REACHED with
  the vibration and the sound of the reminder to move, neither in the
  quiet hours. The Apollo notes that it has said so only until its
  next start and until the goal is next sent, so on a day when the
  goal is reached every start of the firmware brings the alert again.
- Settings app (`app::menu`; built 2026-11-24, not yet tried on the
  watch): what the launcher's "settings" opens. Every setting as a row
  of a list, with what it is set to; a tap switches it or takes the
  next of its choices, the rows with a daily time lead to the page for
  setting one (which goes back to where it was opened from), and the
  first row opens the quick-settings panel. The list is longer than
  the page: it follows the finger from the touch controller's own
  places, as the wheels do, runs on when let go and stops at its ends;
  a mark at the right says how far down it is. New with it: the step
  goal (6000 to 15,000, line `step_goal=` in the file), which the
  face's arc now takes. It shares the frame of the picker and the two
  long-press pages.
- Heart-rate monitoring (built 2026-11-26): a row of the settings app, "off", "10 min" (the Apollo's
  periodic kind: its green light for 30 s in every ten and a half
  minutes while worn) or "always"; line `heart_monitor=` in the file.
  Sent as message 123 with the mode, at start and on every change;
  "off" is field for field what the stock app sends at its start. With
  monitoring on the Apollo is asked for a result every 10 s while its
  light is on, which the stock app does not do (it sends "no results"
  and takes the values from the Apollo's records): read in the Apollo,
  not a path stock takes. The face's pulse pill shows the latest
  result the Apollo called valid, or the running one during a
  measurement by hand; after such a measurement the monitoring is sent
  again, because the Apollo keeps only the latest heart-rate message.
  The Apollo's own report of its lights going on and off (message 58)
  is logged, to see on the watch what the setting switches on.
  Measured 2026-11-26, worn: set to "10 min" at 53 s, the green light
  came on at 652.6 s, 600 s after the message, stayed on for 30.0 s, and
  came again 630 s later each time (1282.5 s, 1912.5 s); three results
  10 s apart in each, also while the display was dark, of which the
  last was valid in two of three measurements (100 with quality 1,
  then 70 with quality 6; none in the third, where the wear check
  dropped out meanwhile). "Always" gave a result every 10 s (63 to 77);
  "off" put the light out in the same instant. A value now counts as
  the latest only with quality 3 or more. Not measured: what the
  monitoring costs.
- Compass (`app::compass`, 2026-11-26): a fifth app in the launcher.
  While its page is on a lit screen the chip is switched on with the
  stock compass page's own message (kind 120, sensor 0, on, gap 20 ms)
  and off again with its other one when the page is left or the
  display goes dark. Measured with a first page that showed the report
  as numbers: reports come about 23 times a second; field 2 is the
  heading in degrees as a float (137, 291, 306, 335 as the watch was
  turned); field 3, the calibration's quality, did not come at all; the
  three further floats stay small and are not understood. The Apollo's
  count of the compass's users went to 1 on entering and back to 0 on
  leaving and each time the display went dark, six times over. The
  page now is a dial that turns under a fixed mark, with the heading as
  a number and its name of sixteen, and "not calibrated" while the
  quality is 0. On the watch the same day: the quality went up after
  moving the watch about; the heading jumped while the arm moved. The
  dial now follows the heading with a delay of a third of a second. A
  notice "magnet nearby" for a field outside 0.2 to 0.8 was tried and
  taken out again: it showed all the time. The three floats being about
  1.8 together had been taken for a magnet close by; they are that
  large whenever the chip counts as not calibrated (0.39, 1.91, 0.35
  right after switching on), so they are no measure of a disturbance,
  and what they are in that state is not known. The four readings a
  quarter turn apart in that day's log prove nothing: the watch was
  aimed by its own needle.
  Against a phone's compass the user found the heading to point about
  the same way (by eye, no numbers taken). Open:
  whether the heading is right against a known north, how the chip
  gets calibrated (the stock app's compass page was not read). On this
  page the display stays lit without a touch, for five minutes at most.
- One touch reported twice (seen in the launcher, 54 ms apart) now
  counts as one tap: a touch that begins within 100 ms of a tap lifting
  is that tap again (`services::gestures`).
- Setting a time (`app::picker`; built 2026-11-24, not yet tried on
  the watch): a page of its own with a wheel for the hours and one for
  the minutes, "cancel" and "save". A wheel follows the finger from where
  it comes down, and let go it runs out, slowing, to the nearest value
  or after a flick to one further on (the finger's speed taken to last
  150 ms); a tap above or below the middle row steps by one. The first
  version, tried on the watch, turned the wheel from drag gestures: it
  only took hold after the 15 pixels a gesture needs and jumped to its
  value when let go, which the user found awkward. Now the page takes
  the finger's places straight from the touch controller (built, not
  yet tried on the watch). Opened by a tap on
  the time beside a switch on the settings page: first "from", whose
  "save" leads on to "until", whose "save" stores both; "cancel" or
  leaving the page changes nothing. It is a page and not a view of the
  settings panel because a vertical drag on a panel pushes it shut. Its
  On the settings page only the switch itself switches: with the
  whole row doing it, a tap meant for the time below switched "raise
  to wake" (seen in the log). Tried on the watch (2026-11-24): the
  old three-line file read with the new settings at their start
  values, both times set through the page and stored, raise to wake
  switched off and on with the Apollo taking message 121 each time.
  The picker's
  frame is the one the two long-press pages used to have one each of:
  those two now share a frame and are drawn afresh when opened.
- Alerts (`app::alerts`): the panel from below lists the latest three
  alerts as framed cards, newest first; kept in memory only. The
  reminder to move is the one source so far.
- The two long-press pages: title, the page's icon in a frame, and how
  to leave ("faces", "pages").

Differences from the design, on purpose: its text of 9 to 12 pixels is
17 to 19 here (under a millimetre otherwise); no scan lines and no
vignette; glows only where a bitmap exists (the big digits); no status
strip along the top of every page (on a round screen that strip is a
few characters wide); the face's ticks are shorter and the bent text
sits right inside them; the bent lines say what is true of this watch.
Shown as dimmed dashes until there is data: unread messages, and the
steps before the Apollo's first summary. The steps (2026-11-24; on
the watch the first summary after a start said 7629) are the count as
of the last time the display was lit, with the arc full at 10,000.
Not built yet, for lack of anything to show in them: the design's
launcher, vitals, call, the brightness bar.
For later, the size of the image (616 KB of the 1,974 KB there are,
2026-11-24): 397 KB of it are the bitmaps, one byte a pixel, the glow of
the big digits alone 166 KB; the code is 170 KB. Not pressing. When it
is wanted: four bits a pixel, which the blitter takes as it is (about
200 KB less; not tried on this panel), and the glow worked out at start
into the PSRAM, of which 12 MB are unused (166 KB less). Large content
(more faces, pictures, animations) belongs in a file on the eMMC,
loaded into the PSRAM, as the stock app has it.

Host tests check that every element of the face draws only inside its
rectangle and that the rows of the status and power pages and the
buttons of the settings lie on the round glass; that the settings file
gives back what was written and that every button sets what it says. The image is about 625 KB (294 KB before the fonts).

### 3.4 Ambient light sensor (item 10) - done

**Measured:** STK31800 on I2C2 at address 0x45, product ID 0x82. Register 2
holds the light channel's gain (bits 5:4: x1, x4, x16, x64) and measurement
time (bits 3:0); register 0x4E the second channel's gain.

**Settings:** the stock driver's table of 14 register settings, recovered
from the app's packed start-up data by running its own unpacking routine
(`0x081A8638`) in an emulator. It sets the light channel to x16 and the
second channel to x1; what the other twelve registers do is not known. The
sensor does not keep its settings across the switch from the stock
firmware to ours (a register dump showed reset defaults).

**Lux:** the stock formula (`0x08077948`) scales the light channel by 1.36,
1.00, 0.78 or 0.63 depending on the ratio of the two channels, then
multiplies by a calibration factor measured for each watch at the factory
(`0x080779E8`; 1000 divided by the reading under a reference light). The
factor is in the device block in internal flash at `0x08019000`, the block
that also carries the bootloader's update record, in a checksummed record
at offset 0x50; `system::storage::factory_file` reads it. With it a desk in daylight
reads about 20 to 30 lux, a phone torch at the glass about 3000.

The formula jumps where the ratio crosses a limit: the same light read 18
and 32 lux alternately with the ratio at 0.23. That is the stock
behaviour.

**Not taken over:** the stock app subtracts two offsets that it derives
from what the display shows (`0x08077B58`), because the sensor sits under
the display. Measured here, the display's light made no clear difference.

**Automatic brightness** (`services::brightness`): the stock app's seven
steps (`0x0804149A`): below 11 lux 57, 11-40 80, 41-360 110, 361-1200 133,
1201-5000 172, 5001-8000 200, above 8000 215. Ours in addition: four
readings a second averaged over about a second, a 10 % margin at each
limit, and a fade between values. The lower button steps through automatic
and four fixed levels.

Remaining:
1. The display-dependent offsets, if the reading ever turns out to follow
   the picture.

### 3.5 Apollo (item 3 and items 15-24) - L, in progress

Works: transport, heartbeat, acknowledgements, sending messages, the
vibration motor's "custom pulses" command. Decoded reports: barometer,
battery, temperatures, lower button, sensor chip names, reset info, wear.

**The Apollo's firmware file** (`0:packet/apollo/apollo_app.bin`) is stored
in 98 chunks, each with a 0x60-byte header (load address at +0x58, length
at +0x5C). Reassembled it is one image at 0xC000. Its functions carry their
names as text, which makes it readable as the other half of every message.

**Start-up exchange (from both firmwares; ours is incomplete):**

| Step | Stock behaviour | Ours |
|---|---|---|
| Handshake | Apollo sends its heartbeat every second until answered (`lcMainDualComHandshake`) | done |
| Announcement | Apollo sends its sensor chip list (kind 52); stock acknowledges and starts its own messages (`0x0806CFE8`, `0x080AB4BC`) | acknowledged; used as trigger |
| Time | stock sends kind 5: GMT seconds and time zone in minutes | done and measured (2026-11-22): the Apollo logged `Time set:UTC=1795365228 timeZone=60` and `Time set:2026-11-22 17:33:48 7 is OK!`; its clock had read 2026-11-21 12:54 before. It sets its running clock and its clock chip, stores the zone and tells its daily algorithms the time is valid (0x4010C in its image). The time zone comes from RTC backup register 3, where the stock app keeps it (`hal::rtc::time_zone`); `tools/ota.sh time` sets it. Sent again when the clock is set while running (`clock::take_changed`); that path is not tested yet |
| Version | stock sends kind 6: its version text | done and measured (2026-11-22): the Apollo keeps the text, logged `st version:W301_RUST` and answered with its own, `CONBINE_LTAQ4002_0704_202112141814` (0x3F27A in its image) |
| Setup status | stock sends kind 140 = 3 when first-time setup is over; the Apollo then switches its capacitive wear detection on (`lcAlgoOOBEStatusSet`) | sent on the announcement, repeated until acknowledged; **measured: acknowledged, capacitive sensor on, wrist detected about 4 s after putting the watch on** |
| Settings | stock then sends its settings in this order (`0x08033D38`): do-not-disturb (kind 122), sedentary reminder (125), raise-to-wake (121), heart-rate monitoring (123) with stress monitoring (135), kind 142, SpO2 monitoring (124), screen status (130) | **done and measured:** raise-to-wake (on, all day) and screen status. **Built from the user's settings, not yet tried on the watch (2026-11-24):** raise-to-wake off, do-not-disturb, sedentary reminder with its incoming reminder (kind 40). **Not read through:** heart-rate monitoring, stress, kind 142, SpO2 |
| Board revision | Apollo asks "get pin 11" (kind 7) once after its start; stock answers with the revision it measured at start on PB0 (ADC1 channel 15: five samples, highest and lowest dropped, `0x0805C7A4`) | **measured: reading 3411 of 4095 (1.50 V), revision 3, which the Apollo calls B281_DVT.** Answered with the stock app's bytes. The Apollo's handler (`0x3F020`) takes an answer with field 4 = 2 and field 2 = 0, stores field 3 and sends nothing back, so the watch cannot show that it was taken. For revision 3 it only prints its banner; revision 1 would reconfigure two of its pins, revision 0 changes a pull on its link pin 9 |
| Battery identification | kept inside the Apollo (its stored item 0x25); together with its revision question it sends the value to the STM32 (kind 7, field 2 = 0x25, field 4 = 2; measured: value 0) and it can be set or read with kind 24 | the value is logged; nothing else done with it |
| Sensor switches | stock switches sensors with kind 120 (see "Sensor switches and what arrives unasked" below) | **not sent; read through 2026-11-24** |

**Wear detection** (read through in the Apollo's `lcAlgoWearWristCheckExe`
and around it; the Apollo's own log texts name the inputs):

- Inputs: the capacitive sensor ("cap near" / "cap far") and the optical
  sensor's infrared check ("ir near" / "ir far").
- Put on: both near, each for at least one second. Report: on the wrist,
  reason 4.
- Taken off: infrared far (reason 1), or capacitive far confirmed by a
  second check (reason 2; the report then carries three status bytes of
  the capacitive sensor in field 4).
- Inside the Apollo the state is 8 (worn) or 3 (not worn); these are the
  only two values its code sets. The report (kind 45) carries 2 or 1 in
  field 2, the reason in field 3. It is sent on a change that lasted half
  a second, and once after start (reason 0).
- Enabled by: the setup status (kind 140 = 3), which switches the
  capacitive sensor on. The Apollo's status message (kind 54: compass,
  barometer, motion, gyroscope, GPS, capacitive, optical) shows the switch.
- Off-wrist timeout: kind 11 from the STM32 (field 1 = 0, field 2 =
  minutes, 0 = off) sets it; the Apollo answers with kind 11 (field 1 = 1,
  field 2 = reached or not) once the watch has been off the wrist that
  long. It only counts while it has been told that the screen is off.
- What depends on the wear state in the Apollo: the heart-rate sensor
  (`lcAlgoHeartRateEnable`), the sedentary reminder ("offbody, sedentary
  algo off"), heart-rate result sending and reminders.

Done and measured: setup status, detection of putting on (about 4 s) and
taking off, full decoding of the report (`readings::Wear`), screen status.

**The infrared check** (the Apollo's "OPPO_Wrist_algo", 0x3B23C in its
image): the infrared reflection is averaged over a number of samples and
compared with a fixed limit, 20001; at or above it is "near". Measured:
while the wearer moves the arm, the report flips to "not on the wrist:
infrared sees no skin" and back within a few seconds; while sitting still
it is stable. More exactly (measured over some 25 cycles): 1 to 5 s after
the arm is let hang the report goes to "not on the wrist", and about 1.5 s
(once 4.5 s) after the arm is raised it returns. This happens with the
display on as well as off, so it is the arm's posture and not the screen
status; nothing in the code ties the check to the screen status either.
The Apollo's own log shows the numbers (2026-11-22): its wear check
samples the infrared reflection about six times a second at LED level 10,
which puts the limit at 200,000. Arm raised: 350,000 to 550,000. Arm
hanging: the reading slides down over 5 to 8 s to 120,000 to 165,000 and
crosses the limit ("ir far"). The capacitive sensor says "near" throughout;
infrared alone decides.

**The stock firmware behaves the same.** Measured the same day with the
stock firmware (B.70) running and the Apollo log recorded by stock
(`AT^LOGSETPARA=APOLLO=0x1801CF04`, file `3:log/apollo/log_ap*.log`): same
LED level, same slide, six "ir far" in 160 s of raising and lowering the
arm. So this is not caused by anything this firmware sends or leaves out.
The stock log's old counters (14 wear changes for 7,000 raises in 2022)
were written under other wearing conditions.

**What the stock app does with a wear report** (handler 0x0806CC70,
B.66 addresses; read, not all of it followed to the end):

| Step | Stock | Here |
|---|---|---|
| Count "put on" and "taken off" (0x08033566) | `wear_cts`, `unwear_cts` in its log | done (`link.rs`, minute summary) |
| Add up the worn time (0x08034816) | yes | done |
| Not worn and screen off: 5 s one-shot timer, then event 0x10 to a service task (0x08033552) | yes; the task's reaction is not read (the nearby text is `service_screen_change_lock_create`, so probably the screen lock) | open, needs the lock first |
| Tell other tasks (message 0x58, 0x08052C74; sport module 0x080A71E0) | yes | open, no such features yet |
| Automatic do-not-disturb: not worn and a setting set starts a 10-minute timer (30 with an argument), worn cancels it (0x08034644, 0x08034724) | yes | open, no do-not-disturb yet |
| Hide short drops from the user | it never shows the wear state | `app::WearView`, 3 s hold |

No place was found where the stock app (B.70) sends the off-wrist timeout
(kind 11). Checked: a search of the whole image for code that loads the
constant 11 and stores it as a 16-bit value (eight hits, none of them a
message to the Apollo), and the kinds set at all 52 direct calls of the
two send routines. Not ruled out: a sender that gets its kind from a table
or a parameter. The stock app does receive the Apollo's off-wrist
notification (text `offWrist=%d`). This firmware sends it, with 10
minutes (the user's choice): see below.

In the Apollo (read in its image): an arriving kind 11 with field 1 = 0 is
logged as `argOffWrist set <minutes>` (0x10CF4), then stored by its main
event loop (0x1554E; the minutes end up at RAM 0x10030370) and
acknowledged. That store is the only write to the value found; its start
value is 0. `lcAlgoOnOffControl` uses it (0x372B8): with 0 minutes the
"off the wrist for long" check never fires; otherwise it fires once the
time since the watch left the wrist reaches minutes x 60 s, and the
notification (kind 11, field 1 = 1) is only sent while the minutes are not
0 (0x37310). So with the start value the Apollo never sends the
notification. Not ruled out: the value being restored from the Apollo's
own flash by a block copy. What the check does beyond the notification
(0x1302C, gone through by the sensor task once the setup status is 3):
while it holds, the wrist-raise detection (algorithm 13) is off and so
are algorithm 14, whose meaning was not read, and the motion library's
algorithms for sitting long and three others, if they were on;
the time starts anew and all come back when the watch is worn or the
screen is lit. Sent here after every start of the Apollo, so that a
watch in a bag does not light its display. Seen on the watch: taken
off, the display dark, the Apollo reported the time as passed 599 s
later; moved about by its strap after that it did not light up; put on,
it reported the time as over and a raised wrist lit the display.

The stock app's table of handlers for incoming messages is at 0x081B67D8
(B.66), one pointer per kind. Its entry for kind 11 is 0x0806D466, and
that routine only writes `offWrist=%d` to the log and returns. So the
stock app does nothing with the notification; the feature is unused there.

Both stock send routines (B.66: 0x0806C35C, 0x0806C40A) start with a gate:
while the byte at RAM 0x2009152C is not 0, only the kinds 3, 6 to 8, 20,
47, 50 to 52, 101, 102 and 130 are sent and every other message is
dropped. The byte is an "update running" flag (writers read in B.66): set
to 1 when the update task starts unpacking an update package (0x08045356)
and when it starts updating the touch controller's firmware (0x08046722);
cleared when either ends, in success or failure (0x08045494, 0x0804676C,
0x080467C0, 0x080467E8), and at start (0x0804380E). In normal operation it
is 0 and every message goes out.

The Apollo log can be had under this firmware too: message kind 100
(`messages::log_setting`), text arrives in blocks starting with 0x7F
(`link.rs`, `APOLLO_LOG_WINDOW`). `app::WearView` can hold a "not worn"
back on the status screen for 3 s. The log window is off (`None`) in the
normal image. Whether
the stock firmware sees the same cannot be checked (it does not log wear
changes).

**Sensor switches and what arrives unasked** (read in the Apollo's
image 0704 and the stock app B.70, 2026-11-24; nothing of it tried on
the watch):

- Kind 120 has five fields: 1 the sensor (0 compass, 1 barometer, 2
  battery, 3 motion, 4 GPS, 5 capacitive, 6 temperature, 7 the optical
  sensor's test switch, which was taken for "power control" before),
  2 on or off, 3 the gap between samples in ms, 4 a sub-command, 5 a
  value for it. "On" sets the gap to field 3 as it stands and counts
  one user of the sensor; "off" takes the user away again. An "on"
  without field 3 sets the gap to 0, and the encoder here leaves zero
  fields out: every "on" has to carry a gap. The gaps are kept in the
  Apollo's flash once it flushes (start values: motion 40, barometer
  600,000, compass 20, battery 8000, temperature 15,000).
- Never to be sent in passing: sensor 2 with sub-command 1 (ship mode)
  or 3 (charging off), and sensor 7 (takes the heart-rate algorithms
  down and sets them up again).
- In normal use the stock app sends kind 120 only for: the barometer
  page (gap 1000 on entering, 600,000 on leaving, never "off"), the
  compass page (on with gap 20, off on leaving), GPS, ship mode and
  the charging switch. Motion, temperature, capacitive and optical are
  only switched by its test pages.
- Battery (kind 47): sampled every 8 s; every sample is sent while the
  screen is reported on, and while it is reported off only when the
  percent or the USB flag changed (as measured). Temperatures (kind
  50): every 15 s while on; while off only outside 5 to 40 degrees.
  Barometer (kind 43): one record every 540 s through the record
  store, which holds records back while the screen is off; with the
  gap at 1000 one a second, which every "screen off" undoes. There is
  no message that asks for one fresh value: after "screen on" battery
  follows within 8 s and temperatures within 15 s.
- Kind 54 counts the users of compass, barometer, accelerometer,
  gyroscope, GPS, capacitive and optical, and is sent when a count
  changes: it shows what is really switched on.
- Steps: the Apollo's daily-activity algorithm runs from its start
  unasked, counts in RAM, and starts at zero with a new day (it needs
  the time) and with an Apollo restart. Its summary is kind 81, whose
  field 3 begins with the step count (four bytes); it is sent when
  something changed and only while the screen is reported on. All 42
  bytes of it are read (2026-11-26, both sides) and decoded in
  `readings::Day`: steps, minutes of exercise, energy, a mask of the
  hours with activity, distance in metres, floors, the day's stress,
  time in five heart-rate zones. A summary from the watch (16:18 on a
  working day): 3396 steps, 2518 m, 201 kcal, 2 floors, 12 minutes of
  exercise, 9 active hours. Kind 80 is the same per minute (19 bytes),
  which the stock app keeps in a table and hands back summed as kind 95
  so that the day's totals outlast an Apollo restart. Distance and
  energy are the motion library's and take a body of 30 years, 70 kg
  and 175 cm unless message 128 says otherwise (gender, age, weight,
  height; the Apollo keeps it in its flash; the stock app sends it only
  when the phone sets it). The Apollo sends kind 96 when a goal is
  reached. Kinds
  92 and 95 can hand a count back after a restart (not read).
  Measured 2026-11-24: 11 s after a restart of this firmware the
  summary said 7629 steps, in the evening of a worn day, so the count
  outlasts our restart, against what the reading suggested.
- Compass: kind 120 sensor 0 on gives kind 42 (a word that is probably
  the heading, an accuracy byte, the field vector); to be switched off
  on leaving. Raw motion: kind 48, test pages only.
- Not read: what the drivers do to the chips (pins, modes), GPS, the
  other fields of kinds 47, 43 and 81.

**How the Apollo detects a raised wrist** (read in its image 0704,
2026-11-24): `OPPO_API_lift_wrist_input` (0x23E88) feeds every
acceleration sample and the screen state to a detector (0x488E8) that
reads nothing else: no gyroscope, no wear state, no setting. Every
limit is a constant in its code, so there is no sensitivity to set.
While the screen is reported off it looks for a raise only (rising
stretches of the y and z axes and of two angles over the last 25
samples, two of three or the z pair needed), while it is reported on
for a lowering only; 20 samples must pass after either. So every
"raised" needs a "screen off" before it, and the 690 of the worn day
(2026-11-24) were 690 arm movements the detector took for raises. What
can keep a "raised" from being sent, all in the Apollo: the feature
switched off (message 121); do-not-disturb active (message 122, inside
its windows, outside sport); the off-wrist timeout (message 11), which
switches the feature off while the watch is off the wrist for long.
The stock app (B.70, handler 0x0806CBE0) lights the screen on every
"raised" without any filter of its own. Not read: the sample rate, and
so what 20 or 25 samples are in seconds.

**Screen status and wrist gestures** (measured): the Apollo starts with
"screen off". Told "off", it sends almost nothing but wear changes; told
"on", it releases its held-back records and the live reports return.
Its wrist-raise algorithm runs on every motion sample with the screen
state: "lowered" (kind 41, value 2) is always reported, "raised" (value 1)
only while its algorithm 13 is on, which the raise-to-wake setting (kind
121: on, daily window, start state off) switches. The firmware now sends
that setting and shows the display on "raised"; on "lowered" it blanks
a lit display however it was lit, while the setting is on (until
2026-11-27 only if a raise had shown it).

Open:
1. The other two ways the stock app can switch the capacitive sensor:
   kind 120 with sensor 5, and "power control" (sensor 7). The stock app
   uses them only in a timed test mode (`0x080A7290`); not read further.
2. Reason 2 (capacitive far) has not been seen on the watch yet.
3. The stock app's reactions to a wear change that need features this
   firmware does not have yet (see the table above): the 5 s timer, the
   messages to other tasks, automatic do-not-disturb.

**Heart rate:** command kind 123 (field 8 = mode: 3 single measurement, 2
with the stress measurement, 0xFF test), results kind 44 (field 2 = beats
per minute, 5 SpO2, 7 stress, 8 type, 25 status). The Apollo's
`lcAlgoHeartRateEnable` does nothing unless its wear state is "on the
wrist", so this depends on wear detection.

Read in the Apollo's image 0704 and the stock app B.70 (2026-11-24;
addresses in `drivers::apollo::messages` and below):

- Kind 123, field 8 is the mode: 0 off, 1 periodic, 2 continuous, 3 one
  measurement by hand (counted: every "on" needs its "off", nothing
  ends it by itself), 4 sport (the Apollo's own), 0xFF factory test
  (sets a flag that stays; not to be sent). Field 1 switches mode 3 and
  decides for every mode whether results are reported; 7 is the seconds
  between reports; 2 and 4 are the switch and the limit of the warning
  for a high heart rate; 3, 5 and 6 are never read.
- Periodic monitoring cannot be given an interval: the Apollo lights
  the green light for 30 in every 630 s while worn, both constants
  (`lcAlgoHeartRateMonitor`, 0x31AB0), about 5 % of the time.
  Continuous keeps it on while worn. Neither looks at the screen
  status, do-not-disturb or sleep. The stock app's start values:
  monitoring off, warning limit 100; from the phone it sets mode 1 or 2
  and always field 1 = 0, so it gets no live reports while monitoring.
- Warning for a high heart rate: kind 55 from the Apollo (start time,
  lowest, highest) after 30 quiet samples at or above the limit, with
  cooldowns of 600 and 1800. No warning for a low one was found.
- Stress, kind 135 (`lcSensorStressSet`, 0x149BC): 1 on (reports), 2
  and 3 warning switch and limit, 4 seconds between reports, 5 mode
  (0 off, 1 and 2 follow the heart mode, 3 by hand, counted). Uses the
  heart rate's green light and only runs with it: by hand the stock app
  first sends kind 123 with field 1 = 1, 7 = 1, 8 = 2, then kind 135
  with 1 = 1, 4 = 1, 5 = 3, and at the end both back. Result: kind 44
  with field 8 = 1, the value (1 to 100) in 7. Warning: kind 56.
- SpO2, kind 124 (`lcSensorSpO2Set`, 0x148E0): 1 on, 2 seconds between
  reports, 3 mode (1 every 720 for 30 while asleep, 2 all through
  sleep, 3 by hand, counted). Red light. Result: kind 44 with field
  8 = 2, the value in 5 once field 25 says valid (3 = not worn, 4 =
  arm held wrong); values of the night come later with field 8 = 4 and
  their own time. An oddity in the code (0x38F12): a value of 91 or
  more with algorithm status 0 is replaced by 97 or 98 at random.
- Kind 142 hands the Apollo back today's resting heart rate after a
  restart (bpm, day number); the stock app keeps it in
  `2:temp_info.txt`. Not acknowledged.
- Kind 58 from the Apollo says when a light goes on or off (4 green
  on, 5 green off, 6 red on, 7 red off): the way to check on the watch
  what a message switched on.
- Nothing of this is kept by the Apollo across its restart.
- Not read: how the monitor's "seconds" are counted (tick count /
  1024), the Apollo's sleep state, the raw-sample fields of kind 44.

Measured: a long press of the lower button starts a measurement, the
green light comes on, and one report a second arrives. No value for the
first 21 s, then early values (106 to 122 with field 4 = 1), settling at 61
to 69 with field 4 = 4 to 6; field 4 looks like the confidence of the
value. Not done: SpO2, stress, the other fields of the report.

**The warning for a high heart rate at rest (built, not yet tried on
the watch).** A setting, HEART ALERT: off, or a limit of 100 to 150
beats a minute in steps of 10; sent with the monitoring (kind 123,
field 2 the switch, field 4 the limit). The Apollo's kind 55 raises
the alert HIGH HEART RATE with a vibration and the message's sound,
without both in the quiet hours. Read in the Apollo's image 0704
(`lcAlgoHeartReteEarlyWarnning` 0x322A8, `lcAlgoNotifyHrReminder`
0x32190; the details are at `messages::heart_monitor`):

- It is a warning at rest: the count begins with a rate at or above
  the limit while the arm is still, takes 30 rates in a row, and is
  dropped by motion or by a gap of 4 s between two rates. The mean of
  the 30 has to be at or above the limit.
- It needs the monitoring, periodic or continuous; a measurement by
  hand alone does not count. The periodic kind lights the sensor for
  30 s at a time, so 30 rates will hardly come of it (how many rates a
  second the algorithm puts out was not read).
- Before the warning is sent the Apollo asks its capacitive sensor
  once more whether the watch is on the body, and drops the warning on
  any answer but one. That exchange was read in these two routines
  only, not in the sensor's driver: whether it completes on the watch
  is not known.
- Kind 55 carries when the count began, and its lowest and highest
  rate.

**A measurement by hand ends by itself (built, not yet tried on the
watch):** when the Apollo's report says "not worn" (field 25 = 3) and
after two minutes at the latest (the user's decisions), with the two
pulses of a stop by the button. The status page has a row HEART in
place of the row for the last button or touch: with nothing running
the monitoring's latest rate; while a measurement runs "measuring",
its rate, "not worn" or "failed" (field 25 = 2, shown only once three
reports in a row say so, the user's decision of 2026-12-01: the Apollo
sends a single one about 7 s into a measurement that then goes well);
and for ten seconds
after one ended by itself, why (drawn on the PC with the preview, not
yet seen on the watch). Not known: whether a report
with "not worn" comes at all when a measurement is started off the
wrist (the Apollo's `lcAlgoHeartRateEnable` does nothing then); the
two minutes end it if none does.

**Vibration motor:** command kind 84. Works: type 2, pulses with length,
pause and count. Not done: type 1 and type 3 (the Apollo's built-in effects
by number), stop, the stock app's table of about 30 effects
(`0x081C54C0`), motor calibration.

Steps:
1. Finish the start-up exchange above, in the stock order: do-not-disturb,
   sedentary, heart-rate monitoring, stress, kind 142, SpO2.
2. Sensor switches (kind 120).
3. Name the rest of the schema (about 80 kinds; see
   `src/drivers/apollo/messages/mod.rs` for those known).
4. Motion data (LSM6DSO), compass (MMC5603): switches, rates, reports.
5. Heart rate, SpO2, stress: all modes, automatic monitoring, limits.
6. Vibration: all types and the effect table.
7. GPS position data: see 3.9.
8. Battery and charger: all fields of kind 47, charge control.
9. Records (kinds 80-96): daily activity, sleep, sport.
10. Sleep: the stock app tells the Apollo when the STM32 sleeps.
11. Apollo firmware update over I2C4 (PF14, PF15, address 0x20), from the
    stock task at `0x08079A64`.

### 3.6 Audio codec, speaker, microphone (items 7, 8) - L

Known: Cirrus CS47Lxx, controlled over SPI
(`cs47lxx_spi_read_single_reg`), with register and DSP firmware loaded at
start (`cs47lxx_load_reg_fw`, `cs47lxx_load_dsp_fw`), state switching, a
sleep pin (`BSP_GPIO_Audio_Codec_Exit_Slp`), and SAI1 for the samples. The
13 `adsp_for_*.bin` files are DSP images and tunings for playback, voice,
and a "tfa" voice path, which suggests a separate speaker amplifier
(**guess**).

SPI2 (PB10, PC1, PC2, chip select PB12) is the only free SPI and the likely
control bus (**guess**). A device at 0x36 on I2C2 with 16-bit registers,
whose register 3 is read at start, is the speaker amplifier: an Awinic
AW8896 by the user's datasheet (section 7), not an NXP part as first
guessed. The "tfa" in a file name is then only a name.

Steps:
1. Confirm SPI2 as the codec's bus; find the reset and sleep pins.
2. Read the codec's ID register.
3. Port the register init and the firmware loader; load
   `adsp_for_playback_48.bin`.
4. SAI1 output; play one of the `audio/*.wav` tones.
5. Microphone path.

Risk: the largest single driver in the stock app. The codec needs its
register file in the right order before it makes a sound.

**First contact, measured 2026-11-26** (a probe run at
start, each chip as the stock app approaches it, on the first try):
the codec's register 0 reads 0x6370, so it is the CS47L15 and SPI2,
PB1, PB6 and the 3 MHz clock are right; the amplifier's register 0
reads 0x0310 (its register 3 reads 0x3FFF), so the fitted part is the
Awinic AW8896 and PG6 was what it lacked; the NFC controller took the
core reset (see 3.7). All three were switched off again afterwards.

**Read in the stock app B.70, 2026-11-26** (addresses in
the notes kept outside the repository):

- The codec's control bus is SPI2 (PB10, PC1, PC2, chip select PB12;
  mode 0, 7.5 MHz). A transfer is four address bytes, top bit set for
  a read, two bytes of padding, then two bytes of value (four from
  address 0x3000 up). PB6 is its reset, PB1 high takes it out of sleep
  (on board revisions 1 and 3), PA3 carries a 3 MHz clock from timer 2
  that the playback settings multiply up. No interrupt pin was found.
  Register 0 is expected to read 0x6370.
- The amplifier at 0x36 may be one of two parts, told apart at start:
  register 3 reading 0x1B96 is an NXP TFA, otherwise register 0 reading
  0x0310 an Awinic AW8896; which one is fitted also selects the set of
  voice files. PG6 high and PG10 low (its reset, active high) are the
  stock app's state from its start, and PG6 is the likely reason
  neither part answered a bus scan so far.
- Nothing is loaded into the codec at start: after the ID read the
  stock app switches audio off again and sets it up for each use. For
  playback that is one file of register writes
  (`adsp_for_playback_48.bin` or `_441`: a length, then address and
  value pairs, 102 of them), no DSP image; for voice a register file, a
  DSP file and a second register file. The codec is clock master of the
  sample lines; SAI1 (PA8, PA9, PA10, PB5) is slave, I2S, 16 bit. The
  file's routing suggests the codec's first port feeds the amplifier,
  the second is the STM32 and the third the Bluetooth chip.
- The microphone is analog on the codec's input IN1L, powered from
  the codec's own bias output; no STM32 pin switches it.
- AW8896 start for playback: 18 register writes from a table
  (0x081E3058) and two blobs written through registers 0x40 and 0x41,
  whose format is not read. The TFA's init is not read.
- Off, as the stock app leaves things between uses: amplifier muted
  and powered down, PG6 low (with the AW part), PB1 low, SPI2, SAI1 and
  timer 2 off, PG10 low, PB6 low.
- Not found: what PG6 and PA12 switch electrically; PF4 in any audio
  or NFC path.

**The stock app's playback, read in full 2026-11-26** (B.70; the
numbers, the amplifier's tables and data blocks and the codec file
decoded line by line are kept outside the repository with the other
reading notes; nothing of this is built yet):

- The stock app's ordinary tones do not go through SAI1 at all: the
  tone routine (0x0806769E) loads the 44.1 kHz codec file and streams
  the wav file to the Bluetooth chip, which feeds the codec on its
  third port. SAI1 is used by the factory's speaker test (`wav_play`,
  0x080BCACC, with `tone/spkT.wav`, 48 kHz mono) and by the playback of
  a recording. That path is the one read and the one to take here: it
  needs nothing from the Bluetooth chip.
- Codec file for playback: a software reset, the datasheet's init
  sequence, the FLL from the 3 MHz clock, the system clock from the
  FLL, three audio ports (first and second: codec is master, I2S, 16
  bit, 32 clocks a frame; third: slave), the first port's output mixed
  from the second and third ports' inputs. The codec's own analog
  outputs stay off. By the routing the first port feeds the amplifier,
  the second is the STM32, the third the Bluetooth chip (inferred, no
  schematic). The stock app writes the file without any wait, also
  after its reset, and reads no status.
- The file's FLL numbers do not give 48 kHz by the datasheet: with the
  synchroniser on they come to 96.004 MHz where 98.304 are wanted,
  2.3 % low, unless the Bluetooth chip's clock on the third port pulls
  it right. The SAI is slave, so it plays either way, possibly flat.
- Volume is the codec's: four mixer registers (0x701, 0x703, 0x709,
  0x70B; for the STM32's port 0x703 and 0x70B), 0x80 = 0 dB, 0x40 =
  -32 dB, the stock app's sixteen steps 2 dB apart but for the last,
  which is 4 dB above the one before (0x78, then 0x80). The file leaves
  them at 0 dB.
- Amplifier start: its I2S format (register 5), 18 register writes
  from a table, a check that its PLL has locked to the codec's bit
  clock, a read of its ROM version that decides between two patches
  for its processor, mute, the patch and 62 words of settings written
  into its memory through registers 0x40 and 0x41, a watchdog check,
  power up, wait for the PLL, unmute. Stop: mute, power down. There is
  no speaker calibration in this driver (that belongs to the other
  amplifier the stock app supports).
- SAI1 block A: slave transmitter, 16 bit in 2 slots of 16, frame 32,
  frame sync low and one bit early, mono mode for one-channel data;
  started last, on a buffer of silence, refilled by halves from the
  file; at the end everything is cut and powered down at once.
- The sound files: all 44.1 kHz stereo 16 bit except the two test
  files; several peak at full scale.
- Cautions: the amplifier's PLL needs the codec's bit clock for 5 ms
  before it is configured; the table's last write unmutes before the
  patch is in (stock mutes again three transfers later); the wrong
  patch for the ROM must not be written; the codec's volume has to be
  set after its file, which resets it to 0 dB.

**The amplifier's patch, looked up 2026-11-26.** The maker's Linux
driver for this chip is public (github.com/awinic-driver/aw8896, GPL 2
or later, 2017 to 2019) and does what the stock app does, value for
value: chip ID 0x0310, the patch to memory 0x8C00, the settings to
0x8380, the ROM version at 0x0F80 and 0x0F81 (0 or 0xDEAC97D6), all
through registers 0x40 and 0x41 in pieces of 128 bytes with the byte
pairs swapped, the PLL checked before and the watchdog register after.
It loads four files it does not contain: `aw8896_fw_d.bin` (ROM
version 0) or `aw8896_fw_e.bin` (0xDEAC97D6), `aw8896_cfg.bin` and
`aw8896_reg.bin`; without them it stays muted, so there is no playing
without a patch. A second public repository of the maker's
(awinic-driver/aw889x, for the same chip ID, 2018) does contain two
such files: a patch of 368 bytes and settings of 124. Compared with the
stock app's: that patch is neither of the stock app's two (308 and 412
bytes), but begins like the one for ROM version 0 and jumps to the same
six ROM addresses, so it is another revision for that ROM and of no use
on a chip of the other version; the settings have the same size and
layout and other values (another speaker's tuning). Proposed, not
yet decided by the user: no patch in this repository, but read from
files on the watch's storage, as the Linux driver reads its files.
Which patch that has to be depends on the chip's ROM version, which a probe at start
reads at start (the codec's playback file in, the amplifier clocked,
kept muted, nothing loaded, nothing played). Measured 2026-11-26: the
codec started again 1 ms after its file's reset and took all 102
settings (system clock register 0x0444, status 0x1881 = 0x0100, which
is its FLL locked, volume 0x0040); the amplifier took its format and
table and reported status 0x0311, its PLL locked to the codec's bit
clock; its ROM version reads 0xDEAC97D6, the one patch "e" is for. So
the public patch (for the other ROM) is of no use here and the one to
load is the stock app's 412 bytes. The watchdog register read 0, as it
should with nothing loaded.

**First sound (`system::audio`, 2026-11-26).** First try on the watch:
both files put on the watch with the new command; codec settings
taken, clock locked; amplifier ROM 0xDEAC97D6, patch (412 bytes) and
settings loaded, its watchdog register counting (0x19, 0x1F), up and
unmuted with status 0x1311; then no samples went out, because the
HAL's buffer for sending has to be filled before the port is started
and reports the port running dry as an error of the next write. The
user heard at most a very faint noise. Corrected: silence into the buffer first, then start, and a dry port
is counted and carried on from. With that the speaker played, the
same evening: the user heard the test tone (a sweep); 68,349 samples
sent in 1.5 s, the port never dry, the amplifier's status 0x1311 before
and after, everything off again afterwards; twice in a row. So the
whole chain is right as read: the codec's second port is the STM32,
its first feeds the amplifier, and the patch cut from the stock app
runs on this chip's ROM. Not judged: the pitch (the 2.3 % of the
codec file's clock settings). Agreed with the user: the amplifier's patch and settings
are not in this repository but files on the watch, read when a sound
starts: `3:log/AW8896FE.BIN` (the patch for this chip's ROM; `...FD.BIN`
would be the other) and `3:log/AW8896CF.BIN`, cut once from the user's
own copy of the stock app outside the repository and put there with
`tools/ota.sh put FILE NAME` (a new command of the update server,
`AT^W301PUT`, for files of up to 440 bytes in the log folder). A tile
"sound" in the launcher plays the factory's speaker test tone
(`packetA/audio/spkT.wav`, 48 kHz, one channel, 1.4 s) once: codec and
amplifier up in the stock app's order, the codec's playback file, the
volume at the stock speaker test's own value (0x54, 22 dB below full),
the amplifier's table, PLL, ROM version, patch and settings, watchdog,
power up, unmute, the samples through SAI1 by DMA with a little silence
around them, then everything off again. Every step is logged and the
first that fails ends it. Different from the stock app, each time to
the careful side: muted until all is loaded, the amplifier's processor
left in the path (the factory test bypasses it and plays at -1 dB), the
patch written in pieces of 64 bytes because this bus allows a transfer
10 ms. The main task does nothing else for the two seconds. The probe
of the three chips at start is gone again; what it found is above and
in 3.7.

**The watch's own sounds (2026-11-26).** On the watch the same
evening: thirteen sounds played, all six of the list, at all four
volumes; the port never ran dry and nothing failed; the alarm played
whole (1,223,424 samples, 13.9 s) and sounds were cut short on a tap
four times; the user found the sound very good. Stack 17,076 of 65,536
bytes at most. The driver is in two parts now: the main task's `Audio`,
which has the sensor bus, brings codec and amplifier up for a file
(`start`) and takes them down (`stop`); a task of its own (`player`)
sends the samples, so a sound of some seconds no longer holds the
firmware up, says when it is through and can be cut short. A file's
head is read (`services::wav`: the chunks walked to "data", so the
files with a longer "fmt " or a "bext" chunk first are right too) and
decides the rest: the codec's file for 48 or for 44.1 kHz (they differ
in the clock's numbers only), the amplifier's rate, one channel or two
on the port. Only the file's samples are sent, not what follows them.
The stock files are 44.1 kHz in two channels but for the two test
files; the alarm is 13.9 s, the ring 8.3 s. A "sounds" app in the
launcher lists six of them (alarm, call, message, low battery,
charging, test tone); a tap plays one, a tap while one plays ends it.
Volume is a setting now (line `volume=` in the file, a row in the
settings app): four steps of 6 dB, from the stock speaker test's value
(0x54) to 4 dB below full (0x78).

**Sounds for what happens (2026-11-26; built, not yet tried on the
watch).** A switch "event sounds" in the settings app (line
`event_sounds=`, off unless switched on): the charger put on plays
`connect_charging.wav`, the battery's two warnings play
`low_battery.wav` (at 10 % or less and at 5 % or less, each once, and
again only after it was charged or back at 15 %; each is also an alert
in the list, with the vibration), the
reminder to move plays `sms.wav` with its vibration. None of them in
the quiet hours, and none while another sound plays.

**The microphone (2026-11-26; read and built, not yet tried on the
watch).** Read in the stock app: its only plain recording is the
factory's microphone test (`wav_recorder`, 0x080BE440, and 0x080BE39A),
which loads nothing but the codec's settings for playing at 48 kHz
(`switch_state(1, 7)`; the earlier note here said the voice branch,
which was wrong): that file already switches the input IN1L on, analog
with +15 dB, a 40 Hz high-pass, the microphone's supply, and routes it
to both slots of the codec's second audio port. No DSP program, no
voice file, no amplifier. The voice files are for calls only: there
the microphone goes through the codec's DSP to the Bluetooth chip and
not to the STM32 at all. On the STM32: SAI1 block B, a slave receiver
that goes by block A's clock and frame, PB5 (AF13), mono mode, FIFO
threshold 3/4, DMA2 channel 2 (request 37); stock records two seconds
of 48 kHz in one channel to `0:tone/micRec.wav` and plays that back.
Built here the same way: a row "record 2 s" on the sounds page; the
codec comes up with the playing settings and without the amplifier,
block B is started and then block A (the order of the stock app's loop
test, 0x080BE81C; the HAL switches a block on when it is made, so A
cannot stay off as in the stock app's plain recording), the first
0.2 s are dropped, 96,000 samples go into the PSRAM at 0x6080_0000,
the log tells the largest and the mean sample, and then the recording
is played through the speaker.

On the watch the same evening: three recordings, 96,000 samples each,
none lost, and the voice came back from the speaker, but faint: the
largest sample was 1,076 to 1,191 of 32,768 (29 dB below full) at the
file's +15 dB. Changed after that (not yet tried): the input at +31 dB
for a recording (0x310 = 0x80BE, as the stock app's second set of
voice files has it), and a recording is played back up to 8 times as
loud, until its largest sample is 3 dB below full. The charger's sound
played six times; with the display dark it came late, because a sound
set while the Apollo's messages are read was started by the next pass
of the main loop, and that pass waited: now it does not wait.

Tried: at +31 dB two recordings had 6,390 and 10,142 as their largest
sample, so the input does not clip; played 3 and 2 times as loud at
the loudest volume they sounded a little overdriven. The aim for
playing back is now 9 dB below full, which leaves recordings like
these as they are. The charger's sound now starts 29 ms after the
Apollo's report, with the display dark too.

With that the user found the played-back recording pretty good
(2026-11-26).

### 3.7 NFC (item 9) - L, low priority

Read in the stock app B.70, 2026-11-26: PF2 is the controller's supply,
PB3 its enable, PA4 its download request, PG2 its interrupt (rising).
The factory check (0x08026C4C): PF2 high, 100 ms, PB3 low, 100 ms, PB3
high, 100 ms, then the four bytes `20 00 01 01` (core reset) written;
that the chip takes them is the check. An answer is read as three bytes
and then as many as the third says. Off: PB3 low, PF2 low.
A probe at start did exactly this and logged the answer (since
removed). Measured 2026-11-26: the controller took the four bytes and answered
`40 00 01 00` (reset accepted), then by itself `60 00 0a 02 01 20 04 05
00 a4 01 10 53`: by the NCI standard's layout a reset notification
saying NCI version 2.0, manufacturer 0x04 (NXP) and five bytes of its
own, which would be hardware 0xA4 and firmware 01.10.53 (the layout of
those five is taken from NXP's usual one, not read).

Known: NXP SN100T with secure element, NXP's `SeApi` middleware in the
stock app, a firmware image and two RF configuration files.

On I2C2 at address 0x28 (**stock code**, transfers with a 5 s timeout at
`0x08060768`).

The controller does not answer in a scan of the bus (**measured**), so it
needs power or an enable first.

Steps:
1. Find the power, enable and interrupt pins.
2. Reset the controller and read its version (NCI core reset / init).
3. Stop there unless NFC is wanted: card emulation with the secure element
   is a large protocol stack.

### 3.8 Bluetooth, remaining work (item 2) - M

Works: existing pairings, serial port, update protocol.

Steps:
1. Address from factory data: done. `0:flash_device.txt` (1024 bytes,
   checksummed) holds a record at 0x28 with the address as twelve hex
   digits; `system::storage::factory_file` reads and checks it as the stock app does
   (`0x08031ED0`). The address is no longer built into the image.
2. Pairing: handle the chip's pairing events and store new keys in
   `2:bluethooth_pair.cfg` in the stock layout, so both firmwares keep
   sharing pairings.
3. Device name and visibility as the stock app sets them.
4. BLE side (the chip reports GATT and LE groups) for a phone companion.
5. Heartbeat towards the chip (`heartbeat timeout %d` in the stock app).
6. Chip firmware update (`minidriver.bin` / `appdriver.bin` at 115200
   baud): only if ever needed.

**Pairing as the stock app does it (read in B.70, 2026-11-27; nothing
built yet).** The chip's packets go through a dispatcher by group
(`0x0802C320`); group 0, the device itself, at `0x0802BBFC`:

| Event | Meaning | What the stock app does |
|---|---|---|
| 0x0004 | a record to keep: id (chosen by the chip) and data | copies it to a waiting place behind the nine slots |
| 0x0005 | chip started | the whole set-up below |
| 0x0008 | pairing ended | shows a failure (first byte 5); nothing on success |
| 0x0009 | encryption changed; last byte the transport | notes an LE one |
| 0x000B | "is this number right?": peer address, number (u32) | answers yes at once (0x000B, address and 1) and only then shows the number; no when a phone is already connected |
| 0x000D | the chip's address | compares, log only |
| 0x0011 | connection status | |
| 0x0012 | answer to the heartbeat question 0x0013 | |

The stock app never looks at the command status and never asks the
wearer: whoever sees the watch while it can be found can pair.

A slot of `2:bluethooth_pair.cfg` (175 bytes): 0 id, 2 peer address,
9 classic key, 0x1A LE address type, 0x22 LE keys, 0x8C a name of 33
bytes (headsets), 0xAD type (0 phone by serial port, 1 phone by LE, 2
headset, 3 a device paired in a special mode), 0xAE connection state
(zeroed at every load). What is pushed to the chip is the id and bytes
2 to 0x89. The waiting record is filed when the device then connects:
serial port connected: type 0; LE encrypted and a further record: type
1; audio connected: type 2. Type 0 goes to slot 0, type 1 to slot 1,
type 2 to slots 2 to 6, type 3 to slots 7 and 8; the same address in
the range is overwritten, else the first free slot is taken, else the
oldest is pushed out. So a second phone replaces the first. The file
is written whole in place (`0x0802BB3C`), no checksum, no second copy;
a file of another size than 1575 bytes is ignored at start and all
pairings are gone for that run.

Set-up after "chip started" (`0x0802AF58`), in order: 0x0009 `01`
(pairing allowed; never switched off again), 0x0002 `01 01`, 0xFF02,
0x0016 `04 04`, the address, the name (0x0012), 0x000F, 0x0015 with
four bytes, 0x0013, the records, then visibility (0x0008: to be found
and connectable while there is no phone record; only connectable with
one; neither while a phone is connected) and LE advertising (0x0116,
0x0102, 0x0114/0x0115). Ours sends the address, 0x000F, the records
and visibility `00 01` only, so nothing can pair with it.

**Coming back together after a restart or a lost connection
(2026-12-05).** Seen by the user: headphones come back by themselves,
the phone does not; it has to be connected by hand on the phone. This
firmware never opens a connection to a device it knows by itself; it
is only connectable. Read in the stock app (notes outside the
repository, and 0x08067C2E read anew): it does not call the phone
either. Nothing in it connects on its own after a start. The way back
is the phone's: the watch advertises over LE while its bonded phone
is not connected over LE (0x0114, 0x0115 with the phone's address,
0x0102; `0x0802B378`), the phone's companion app connects to that and
opens its serial port, and only then does the stock app ask for the
hands-free connection (0x0301 with the phone's address, `0x08064D10`,
from `0x08068042`). On a connection of the phone in slot 0 it sends
0x0603 with the phone's address and 0x0604 (`0x08067C2E`), if a flag
of the app is set (`0x08067C84`); by the WICED names these are the
keyboard service's host record and its connect, so not the phone's
calls. Without the companion app that way does not exist here.

A first trial (the user's decision; the question at a start measured on 2026-12-05, the one after a loss not seen):
this firmware sends 0x0301 itself, with the phone's address last byte
first as the stock app does, once when the chip has been set up (at a
start, or after the chip started again) and once when a hands-free
connection that was up has closed; never again by itself, and not
when a connection closes that never came up. Whether the chip takes
the command while nothing is connected to the phone is what the trial
is to show: the log says that the phone was asked, and then either
the connection's lines or "was not opened, status N". Which device is
the phone the table of paired devices does not say (every device
paired with this firmware has type 2), so the address of the device
whose hands-free connection last came up is kept in `LOG/RUST.PHN`
(`system::bluetooth::reconnect::phone_file`) and written when it changes; the phone has to
connect once by hand before the watch knows it. A device kept there
that is no longer in the table is not asked. Known and left for after
the trial: a connection ended on the phone on purpose is asked for
again at once, since the close does not say why; and one question
right after a loss finds a phone that has gone out of reach still out
of reach. How often to ask again is not decided.

Measured, one restart with the phone beside the watch: the question
went out 2.3 s after the start, 0.9 s after the chip was connectable;
the chip took it with nothing connected and reported the connection
to the phone 0.5 s later (0x0011), its encryption (0x0009) 0.36 s
after that, the hands-free connection opened (0x0301, handle 1)
0.9 s after the question and up (0x0303) 37 ms later, with the
phone's three indicators as when the phone connects by itself. The
user saw the watch connected on the phone without touching it. At
the start before, with no file yet, the log said that no device was
known as the phone; the phone was then connected by hand and the
file written 40 ms after the connection was up.

Measured the same day, the three ways a connection to the phone ends
(one run each, in this order; the chip's connection event 0x0011
carries the address, a byte for connected and a reason):
- Ended in the phone's Bluetooth settings: the hands-free connection
  closed (0x0302), 13 ms later 0x0604 with `00`; no 0x0011. The
  trial's question went out in the same millisecond and the
  connection was up again 0.97 s later, so the link itself was never
  seen to go.
- Bluetooth switched off on the phone: 0x0302 for the connection, the
  question, and 86 ms later a 0x0302 for handle 0 (by its place the
  question's failure); no 0x0011 and no 0x0604 in the 40 s until the
  phone was connected by hand.
- The watch carried out of reach: 0x0302 for the connection and 25 ms
  later 0x0011 with connected 0 and reason 0x08; 0x0604 with `08`
  5.1 s after the question, and the 0x0302 for handle 0 10.3 s after
  it. So a question to a phone that is not there keeps the chip
  trying for about 10 s.
Only the loss out of reach names itself, by 0x0011 with reason 0x08.

Built on that (2026-12-05, not seen on the watch; the numbers are a
first value, the user has not settled them): the question in the same
millisecond as the close is gone. A connection that ends stays ended
until the phone connects or the watch starts again (the user's
decision), unless the chip says that the phone's link was lost by a
timeout: then the phone is asked again 30 s after the loss, then 60,
120 and 300 s after the question before, then every 900 s for as long
as it stays away, and also when the display comes on, at most once
in 60 s. The same row runs after the question at the chip's set-up.
The Bluetooth link is woken from its sleep for a question
(`link_care`). It ends when the hands-free connection is up. The log
names the reason of every link of the phone that goes. Still to be
measured, a row each: whether the two endings without a reason look
alike every time once the watch no longer asks at once, and whether
the phone comes back by itself after its Bluetooth was off.

Measured with that image, in rows (2026-12-05):
- Ended in the phone's settings, three times: 0x0302, 0x0604 with
  `00` 14 to 16 ms later, and 0x0011 with reason 0x13 0.11 to 0.21 s
  after the close. The watch did not ask; the phone was connected by
  hand each time.
- Bluetooth switched off on the phone, four times: 0x0302, then
  nothing for 2.1 s, then 0x0604 with `13` and 15 ms later 0x0011
  with reason 0x13 (in one of the four the 0x0011 did not come). The
  phone was back 96 to 111 s after the close each time, after 30 s
  off, a minute of waiting and a connection by hand; that it would
  come back by itself within the minute was not seen.
- So both endings carry reason 0x13 once the watch leaves them
  alone, and they differ in the 0x0604 packet: `00` at once for an
  ending in the settings, `13` two seconds later for Bluetooth off,
  seven of seven.
- Out of reach, once: 0x0011 with reason 0x08 23 ms after the close;
  the questions went out 30.0 s after the loss and 60.2 s after the
  first, each given up after 10.2 s (0x0302 for handle 0); the third,
  123 s after the second (the link slept and is looked at every 5 s),
  found the phone: connection up 0.86 s later, the row ended. The
  user saw the phone connected without having touched it.

Decided by the user on that: Bluetooth switched off on the phone
counts as a loss, an ending in the phone's settings stays ended.
Built (not seen on the watch): 0x0604 with `13` within 5 s of the
close of the phone's connection starts the same row of questions as
reason 0x08 does; the packet names no device, hence the 5 s.

Whether the phone is connected is shown (the user's wish, after rows
of tests without anything to see; drawn with the preview, not seen on
the watch): the status page's LINK row says PHONE, PC, PHONE + PC or
IDLE, where it said CONNECTED for the PC alone; and the watch face
has a row under its two pills, as wide as both, with the words PHONE,
PC and AUDIO, each lit in cyan while that device is connected (the
phone's hands-free connection, the PC's serial connection, an audio
device) and dim while it is not; the row's outline is lit while any
is. The user asked for the row and for names in it: an audio device
that alone is connected is shown by its name, cut to the fourteen
characters the row holds, in place of the three words. The watch
knows no name for the phone or the PC (only an audio device says
its own, 0x0514), so those keep their words.

Where it lives (2026-12-05, after the user asked why this stood in
the unit for calls, and why none of Bluetooth's files said
Bluetooth): Bluetooth has a folder in each of the two layers,
`system/bluetooth/` (the chip's set-up in `mod.rs`; `pairing`,
`search`, `reconnect`, `calls`, `music`, `tone`) and
`logic/bluetooth/` (`call`, `inquiry`, `pair_table`, which `ui` uses
too). The rule for asking the phone is
`system::bluetooth::reconnect::rule`, tested on the PC against the rows
above; `system::bluetooth::reconnect` hands it the chip's packets,
sends the question and keeps the phone's file; `calls` is again only
about calls. The PC's commands and the handing out of the chip's
packets are `system/bluetooth/pc/server.rs`. The log's lines about
the phone's link begin with "phone:". The
tests found a fault of the first build, which the runs on the watch
could not have shown: a display that came on asked only the first
time, since the display going dark was never taken note of.

A connection that is opened and never comes up (seen 2026-12-05,
one run): the question went out 32 s after Bluetooth was switched
off on the phone, the phone's link came 7.2 s later (0x0011, while
the chip was still trying; the user had just switched Bluetooth on
again), 0x0301 opened the connection 0.4 s after that, and then
nothing: no 0x0307, 0x0308 or 0x0303 in the three minutes the log
goes on. The watch took the phone for connected, lit its word on the
face and asked no more. Read in the stock app: it takes the phone for
connected only at 0x0303 (its state 2) and sends 0x0301 again as
long as that state is not reached (`0x08064D10`); 0x0301 itself only
notes the address. Built the same (not seen on the watch): the phone
is connected when its connection is up, and the row of questions
goes on until then.

Seen again with that build, the same way (Bluetooth on again 35 s
after it was switched off, the first question under way): the link
came 6.0 s after the question, 0x0301 0.36 s later, 0x0601 6 s after
that, and no 0x0303. The phone showed the watch as connected; the
watch's face did not show the phone. The questions that followed 60
and 120 s later were sent and the chip said nothing at all to them.
So a second 0x0301 does not bring such a connection up. Why it
stays as it is is not known (a guess, not checked: the phone's
Bluetooth was not ready for it yet). The stock app is never in this
place: it asks only once the phone's app has connected.

A trial for it (built, not seen on the watch): a connection that was
opened and has not come up within 5 s (it takes 15 to 40 ms when it
does) is closed with 0x0302 and its handle, the stock app's command
for ending a connection that is up (`0x08064D52`); the Bluetooth
link is woken for that. The row of questions goes on as it was, so
the next one begins anew. What the chip does with 0x0302 for a
connection that is only opened is what the trial is to show.
One run with it (2026-12-05): Bluetooth was on again before the
question went out, the link came 0.9 s after it and the connection
was up 1.3 s after it; nothing stuck, nothing was closed. In the two
runs that stuck, the link had come 6 to 7 s after the question, so
Bluetooth had come on while the chip was already trying.
Seen with it the same day, Bluetooth switched on 40 s after off: the
link came 8.0 s after the question, 0x0301 0.4 s later, and nothing
more. The closing went out 6.3 s after the opening (the link slept
and was woken by the chip's 0x0601) and the chip answered with
0x0302 for that handle 28 ms later. The next question of the row,
61.9 s after the first, was answered at once: 0x0301 after 119 ms,
up 18 ms later, the phone's word lit. So 0x0302 ends a connection
that is only opened, and the question after it begins anew. From
Bluetooth on to connected it took about 55 s, most of it the wait
for the row's next question.

A limit of telling the two endings apart (seen 2026-12-05, one run):
Bluetooth was switched off on the phone 3.9 s after the hands-free
connection had come up. No 0x0604 came at all, and 0x0011 with
reason 0x13 came 134 ms after the close, so the watch took it for
an ending in the phone's settings and did not ask. In every run
before, 0x0601 had come 5 to 6 s after the connection was up (by the
WICED names the input-device connection opened) before anything was
ended; the 0x0604 that tells the endings apart is that connection's
close. So within the first seconds of a connection the two endings
cannot be told apart, and both stay ended.

Seen on the watch (2026-12-05, one run, before that move): Bluetooth switched off on
the phone was recognised 2.07 s after the close and before the
link's own word (reason 0x13, 16 ms later); headphones connected
meanwhile; the first question, 30.0 s after, found the phone, whose
Bluetooth was on again, and the connection was up 1.5 s later. The
user saw the row follow all of it, the headphones' name included.
Stack 26,824 of 65,536 bytes. Not seen: an ending in the phone's
settings with this image, the question when the display comes on,
the distances beyond the third.

A record is removed with 0x0006 and its id, then the slot's id zeroed
and the file saved. Every 30 minutes the stock app asks 0x0013 and
switches the chip off and on after four unanswered.

Never to be sent or done by accident: 0x0006 (removes a record on the
chip), the address command with another address (breaks what the
other side holds), a save of the table after ids were zeroed in RAM,
a file of another length, the raw HCI commands of the stock app's
factory AT handlers, its "cypress force update". Not known: what the
chip really sends during a pairing and in which order (only the host
side was read), the bytes of the name, what the commands 0x0013 to
0x0016 and 0x0114 to 0x0116 mean to the chip.

**Pairing here, first stage (2026-11-27; built, not yet tried on the
watch).** Decided by the user: the watch asks before it pairs, it can
be found only while a pairing page is shown, and the pairing file is
copied to the PC before anything writes it (`tools/ota.sh pairings`,
into a folder outside the project). Built: a row "pair device" at the
end of the settings opens the page; while it is shown the chip is told
that pairing is allowed (0x0009 with 1, once), given the name (0x0012:
"OnePlus Watch " and the last four digits of the address, as a PC
lists a watch of this kind; our firmware never set a name before, and
the PC lists it under the chip's own, "OPPO Watch RX 1122") and made
to be found (0x0008 `01 01`; `00 01` again when the page is left or
the display goes dark). The chip's question about a number goes to the
confirmation screen with the number; yes, no, or no after 25 s (the
other side gives up at 30) is answered with 0x000B. A device the
pairing file already holds is denied without asking: as long as
records are not kept, a new key on its side would no longer fit the
file, and for the PC that flashes that would be the end of flashing.
The chip's record (0x0004) is looked at (id, length, whose, which
keys are there) and not kept, nothing is written to the file, and its
bytes never go to the log. Not built: keeping the record, removing a
pairing, LE advertising, the rest of the stock set-up commands.

Decided by the user on 2026-12-02 (built, not yet tried on the
watch): the permission is taken back. The chip is told that pairing is
allowed (0x0009 with 1) when the pairing page or the search page is
shown, and that it no longer is (0x0009 with 0, which neither the
stock app nor this firmware has sent before) when both are left; with
a pairing the wearer accepted still under way, when its record has
come or after 40 s. Before, the 1 stayed from the first opening of the
pairing page until the chip's next start. The search page is new in
this: whether a pairing started from the watch needs the permission
was never measured, so it is given there as it was whenever the
pairing page had been opened before. A restart of the watch brings
the chip back to its state before any of the two commands. Measured
the same day: the pairing page opened and left 4.8 s later; the chip
took the 1 and the 0 with status 0 each, and 8 s after the 0 the
paired PC connected and pulled the log as always. So the 0 does not
shut out a device already paired. Not tried: a new device trying to
pair after the 0, and a pairing from the search page.

And for the log (same day): of an address only the last two bytes are
written, in the lines of the pairing slots at a start, of a device
that asks and of a record handed over. The bytes of chip packets this
firmware does not know are still written whole, and those of a
connection carry the other side's address.

Decided by the user after the first try: the pairing page keeps the
display lit for two minutes without a touch (which is how long the
watch can be found), and a lowered wrist does not blank the pairing
page, a question or a transfer.

First try on the watch (2026-11-27, with a phone): the three commands
were taken (status 0), the phone found the watch and asked, the number
came up, a tap accepted it 5.6 s later, the answer was taken (status
0), and 35 s after the question the chip reported the pairing failed
(0x0008, 7 bytes, first 5) and the connection ended; the same again on
a second try. No record came. Cause, read afterwards: the answer has
to carry the address in the other byte order than the question brings
it (the stock app's builder at `0x080689F0` turns the six bytes
round); ours sent them as they came, so the chip had an answer for a
device it was not pairing with. Corrected, not yet tried. The pairing
file as it is: slot 0 type 0 with a classic key (the PC), slots 1 and
2 type 2 with classic and LE keys, both under the same record id.
The copy to the PC worked (1575 bytes).

Second try, with the address turned round (2026-11-27, same phone):
question 18 s after the page was opened, accepted by a tap 3.5 s
later, and 1.9 s after the answer the chip reported the pairing ended
(0x0008, 7 bytes, first 0) and 4 ms later handed over the record
(0x0004): id 0x0012 (the file holds 0x0010 and 0x0011, so the chip
counts on), 138 bytes, which is the id and exactly the 136 bytes a
slot carries, a classic key and no LE keys. Then "encryption changed"
(0x0009) and the phone opening the hands-free service (group 3: codes
0x01, 0x07, 0x08, 0x03, three of 0x2A) and one event of group 6; no
serial port. So with a phone that has no app for the watch, the
events at which the stock app would file the record (serial port or
audio connected) do not come.

**Pairings are kept (2026-11-27; measured on the watch).**
Decided by the user: a record is stored as soon as an accepted pairing
succeeds, in the first free slot of 2 to 6 (where the stock firmware
put the PC), with type 2; nothing in the table is ever replaced, and
with no slot free the watch is not made to be found and the page says
so; a page lists the paired devices and removes one on request; and a
second copy of the table is kept on the watch. Built: the table's
rules in `services::pair_table` (tested on the PC); on the record of
the device just accepted, the table is changed and written, first to
`3:log/PAIRS.BAK`, then to `2:bluethooth_pair.cfg`, each read back and
compared; at a start the second copy is used if the file is not there
in its length. The pairing page has a button to the page of devices:
one at a time with its type and address, "next" and "remove"; remove
asks first, sends 0x0006 with the record's id unless another slot
carries the same id, clears the slot and writes the table. The last
device cannot be removed (without any the chip is not made
connectable at a start). The device that opened the serial port since
the start is marked as the PC that sends firmware, and the question
says so. A device already in the table is still denied a new pairing:
it has to be removed first. Measured on the way: the chip's question
carries the address first byte first, as the record does; only the
answer goes the other way round.

Measured: a phone's record (id 0x0012) was written to slot 3 and the
table read back 65 ms after the chip handed it over; the file pulled
to the PC was 1575 bytes with the three older slots unchanged byte for
byte. After a restart the chip took four records, and the phone
connected and encrypted 22 s after the start without a pairing
question. Removing slot 0 (record 0x0010, a phone of the watch's
previous owner): the chip answered 0x0006 with status 0, the table was
written and read back, and the PC connected afterwards as before. Not
measured: the second copy being used at a start, the page with no slot
free. The watch's name is given at every start now (step 4 of the
set-up), not only on the pairing page: a paired phone that connected
after a restart had shown the chip's own name, "OPPO Watch RX 1122".

**Headphones: the search (2026-11-27; measured on the watch) and
connecting (built, not yet tried).** Read in the stock firmware (notes outside the
repository): music for a headset does not go over an audio line. The
host sends the file's bytes as they are (`.mp3` or `.aac`) to the chip
over the same serial line, 0x1400 bytes a packet (command 0x0508),
one packet for each request of the chip (event 0x050A); the chip
decodes. Sounds go the same way as samples. A headset is connected
with 0x0501 (address last byte first, then 1), which is the only
thing the host does to pair one; play is 0x050C, 0x0706, 0x0503. The
search is 0x0007 with 1 to start and 0 to end, with no time limit on
the host's side; a result (event 0x0006) carries the address in six
bytes, the class of device in three, a signal strength, and from byte
10 the device's announcement, in which the name is the field of type
9 or 8. The stock firmware lists a result if byte 8 is 0x24 or byte 7
is 4, which is the class of an audio device. Checked in the
disassembly by hand so far: the search command (0x0802B050,
0x0802B062, 0x0806893C), the result's layout and rule (0x0802BD94),
the connect command (0x08063A76, 0x080BC7BC: the address goes out in
the byte order the result brought it) and the numbers of the audio
events (0x080643AC).

Decided by the user: the search is a button on the pairing page; only
audio devices are listed; a pairing question for a headset the wearer
tapped is answered with yes without asking again. Built: `SEARCH` on
the pairing page opens a page on which the search runs while it is
shown (`system::bluetooth::search`, `services::inquiry` for the report and the
list, tested on the PC); the five audio devices with the strongest
signal are listed by name, strongest first (the user's decision,
after the first search brought in neighbours' devices too); after the
chip says the search is over, `SEARCH AGAIN` starts another. The page stays lit for 2 minutes and a
lowered wrist does not blank it, as on the pairing page. The log gets
a line a report with class, signal strength, the length of the name
and the announcement's field types, never the address or the name.

Measured: a search ends by itself after 6.4 s (twice). A device is
often reported twice, first in 10 bytes without an announcement, then
with it; the name was field 9 in every report that had one. The
user's headphones came as class `04 04 24` at -44 dBm; the others in
range were at -66 to -92 dBm. One device of class `3c 24 08` was not
listed: its middle byte has a further bit set besides the 4, and the
stock firmware's rule, kept here, compares the whole byte.

Connecting (built): a tap on a listed device ends the search and
sends 0x0501. The tap is the yes: `pairing` answers that device's
question without asking and keeps its record like a phone's, until
the search page is left. With no slot free for a device not yet in
the table nothing is sent and the page says so. The page shows
connecting, then connected (event 0x0502) or failed (event 0x0504, or
nothing from the chip within 30 s), and whether the device is kept.
Nothing disconnects from the watch's side.

Measured (2026-11-29): 0.5 s after 0x0501 the chip reported the
connection, 6.3 s later the pairing's end (success) and the record
(id 0x0010, the one freed by the removal before), which was stored in
slot 4; no question was put by the chip. Event 0x0502 (9 bytes,
handle 1) came 9.3 s after the tap, then 0x0514 with the device's name
behind a length byte, 0x0701 and 0x070C `00 00 32`. The PC connected
and fetched the log with the headphones connected.

A sound to the headphones (measured 2026-11-29). Decided by the user:
first a watch sound from a test button; then the watch's sounds go to
the headphones while some are connected. Checked in the disassembly
by hand: the start (0x0806769E: 0x050C, the volume, 0x050D `44 AC`),
the data command's layout (0x080A795A: the piece's number in two
bytes, then the bytes), where the request's two numbers stand
(0x08096E06: bytes 2..3 and 4..5) and which piece answers it
(0x080642D6), and the end (0x0806767C: 0x0509 `02 00`). From the side
notes only: the silence around the samples (0x080678FC).
`system::bluetooth::tone` sends a sound file that way. The stock firmware
answers a request from its interrupt handler; here the main loop
does, which is fast enough:

- `sms.wav` (258,048 bytes of samples, with the silence 65 pieces)
  played cleanly twice. The chip asked for a piece every 19 to 46 ms,
  none twice; the first request came 130 to 150 ms after the start,
  following an event 0x0507 `01 00`. A request is 6 bytes: `00 14`
  (the piece's size), the piece wanted, the piece it has.
- Every command of the audio group is answered by event 0x0501 with a
  status; the first of the three start commands (0x050C with 1) got
  7, the others 0. What 7 says is not known; the sound played.
- 230 ms after the end was told the chip sent 0x0512 with 2 (played
  out), then 0x0508 `01 00`.
- After a restart the headphones, switched on, connected by
  themselves within 15 s (0x0502 without anything sent from here).

Built on that and measured the same day (the alarm's sound in full,
492 pieces in 14.3 s without a piece asked for twice; three sounds
ended by a tap, after which the chip reported "played out" within
0.25 s each time and the next sound played; the test tone and, with
the headphones off, the message's sound on the speaker): with
headphones connected the sounds app
and the event sounds send their file to them instead of the speaker,
at 3, 6, 9 or 12 of 15 for the four steps of the volume setting; a
file that is not 44.1 kHz, two channels, 16 bits (the test tone), and
the recording, still go to the speaker. A tap on the sounds page
while one plays to the headphones ends it: no more pieces, and the
end is told at the chip's next request. The search page, opened with
headphones connected, shows them instead of searching, with `PLAY`
for the message's sound. And decided by the user: a device tapped on
the search page that pairs anew gets its own entry in the table
renewed (`pair_table::renew`: the record in place, type and name
kept), the chip being told to forget the old record if its id is no
longer used; nothing else in the table is ever replaced.

**Music to the headphones (2026-11-29; playing, pause and the end of
a file measured; going on after a pause seen by the user on 2026-12-05, no log read).** Decided by the user: files come onto the watch with a
command of `tools/ota.sh` (not built yet), the player is an app in the
launcher, and it is built whole: pause, next and previous, playing on
to the next file, the headphones' buttons. Checked in the disassembly
by hand: the start (0x08063EAE: 0x050C with 1, 0x0706 with 1 and
eight zeros, 0x0503 with codec, handle, 2, 1; the builder 0x080BC81A),
pause (0x08063C9E: 0x0706 with zeros, 0x0504 with the handle), the
end of an MP3 file's data (0x08063C44: 0x0509 `01 00`), the answer to
a request (0x080642D6) and that 0x051A is sent on the way to a new
file (0x08063DD8). From the side notes only: what the events 0x0507,
0x050B, 0x050C, 0x050D and 0x0512 mean, that the chip names the piece
to go on with after a pause, and the buttons' events 0x0703 to 0x0707.
The stock firmware keeps music in `3:music/`, and a file came with
the watch: `1:packetA/tone/Flying freely.mp3`.

Measured in the first try: the file that came with the watch (472,354
bytes, 93 pieces) played; the chip asks for a piece about every 0.35 s
once it has started, after five quick ones. "Started" (0x0507) came
0.3 s after the start, which is also answered by 0x0513 without
bytes and a status 7 as with a sound; 0x0706 is answered by 0x07FF
with 0. The headphones' button came as 0x0705 (2 bytes). After the
end was told in the middle of a file (0x0509), 0x0512 with 1 followed
0.6 s later. After a pause (0x0706 with zeros, 0x0504), 0x050B
followed 0.57 s later, then 0x0508 `01 00`: 0x050B says that the
stream has stopped, not that the file is through. The first build
took it for the latter and went on to the next file at every pause;
corrected. After that wrong start of another file the chip first
asked for the piece after the one it had (47), then for 0. The music
folder already held a copy of the file that came with the watch, so
it stood in the list twice; the one on the image volume is now left
out when the folder has a file of that name.

Measured in the second try: a paused file stays paused; about 0.5 s
after 0x050B the chip sends 0x050D with 3, answered with 0x051A as
the stock firmware does. When the start is sent again the chip asks
for piece 0, whoever paused (the watch or the headphones' button,
whose "play" came as 0x0703): it does not keep the place, so the file
began anew. Now the watch keeps it: the first piece the chip asks for
after a pause is answered with the piece the file had come to, less
five (what the chip holds ahead and drops), and the chip's numbers
are counted from there. The file played to its end; 0.55 s after the
end was told the chip sent 0x0512 with 1.

Going on after a pause, looked into 2026-12-16. The stock firmware
does not answer 0x050D after a pause: at 0x050B its player leaves the
mode "music" (0x08064734, 0x08064992; the mode table unpacked to
0x20031B5C). Tried on the watch, nine pauses: the chip then keeps its
place and goes on with its next piece, but the wearer misses 0.5 to 1 s
each time. The pieces it took account for that: it goes on through the
file until 0x050B, 0.61 to 0.68 s after the pause. So the stock way is
not used. With 0x051A the chip counts from 0, as for a new file. The
bytes it got then began in the middle of a frame; two of three were
taken, the third was refused (0x050C, 80 ms after the piece). Now it
is given the file from the beginning of a frame (`music::frames`):
five pieces, and a quarter of a second for the way to the ears, before
the place the file was read to at the pause. The quarter second is not
measured. That the cut frame was the reason for the refusal is
inferred. Run on the watch: nine pauses in an MP3 file, no refusal,
and by the wearer's word it goes on accurately. Not run: an AAC file.

Measured 2026-12-16, a start too soon after a pause: 0.2 and 0.3 s
after it, four times, the chip took the file's pieces and asked for more to
the end of the file, but never sent "started" (0x0507) nor, for the
pause, 0x050B, and nothing was heard. After 0x050B and 0x050D (0.28 to
0.86 s later) the chip said "started" every time, the soonest start 1.25 s
after the pause. So a start now waits for both, 3 s at most for the first and
1 s for the second, which without an answer before it did not always
come (`music::settling`). Run on the watch: five starts asked for 0.15
to 0.27 s after a pause went out 0.9 to 1.2 s after it, and the chip
said "started" each time.

**Closed serial connections (2026-12-16).** 0x0404 names the
connection that is gone (two bytes); the stock firmware compares the
number with its own (0x0806806C). Ours took every such packet for the
PC's: a log on its way to the PC broke off with "the PC disconnected"
0.6 s after it began, while the PC's next packets still came over the
same connection 15 s later. Now the number is compared.

Built: `system::bluetooth::music` and `services::playlist` (the list and the
pieces, tested on the PC). The list is the music folder's `.mp3` and
`.aac` files, then the one that came with the watch; up to 24, names
up to 64 bytes. A request is answered with the piece it names, read
from the file at that piece's place, so the chip may ask for any;
after the last piece the end is told. When the chip says it is
through, the next file follows, and nothing after the last. Next,
previous or another file while one plays: the end is told and the new
file starts when the chip says it is through, or after 3 s. Without a
request for 3 s while playing the file is given up. The volume is the
watch's setting (3, 6, 9, 12 of 15), sent when the chip says it has
started and when the setting changes. While music plays, the watch's
sounds go to the speaker. The page (`app::music`) shows four names at
a time around the chosen one, the state, how far the file is, and
previous, play or pause, next; a tap on a name plays it, on the one
that plays stops it. File names stay out of the log.

**Music from the PC (2026-11-29; measured on the watch).**
`tools/ota.sh music FILE` (`tools/music.py`) offers a music file
(`AT^W301OFFER=MUSIC`), the wearer says yes on the watch as for a
package, and the file is pushed with the stock protocol's file push to
`3:music/<title>`, the title being the file's name on the PC with what
the display cannot show, and `/ \ , :`, replaced by `_`, 64
characters at most. The filesystem code cannot write long names, so
the watch stores the file in the music folder as `TRACK001.MP3` (the
first free number) and adds a line to `NAMES.TXT` there: the short
name, a tab, the title. The player shows the title. A file of a title
that is there already takes that file's place. A file that does not
arrive whole, is ended on the watch, or cannot be written is deleted,
and the sender is told to send the last part again, at which it gives
up with an error. No file is taken while music plays. Titles stay out
of the log, the command that carries one included. Not built: taking
a file off the watch again.

Measured: a file of 918,674 bytes arrived and was stored in 8 s, one
of 3,406,505 bytes in 31 s (about 110 KB a second), as `TRACK001.MP3`
and `TRACK002.MP3`; the player listed three files and played both new
ones. Between different files: next and a tap on another name started
the new file 0.55 s after the end of the old one was told; a file
that played to its end was followed by the next one by itself; going
on after a pause worked in a file from the PC too. With one of the
files the chip asked for piece 3 a second time 0.1 s after the first;
it was given again. Not seen: a file that does not arrive whole, one
ended on the watch, a title that is there already, an AAC file.

Open: the wearer found the music quiet at the setting's highest step
(12 of 15 sent). At connecting the headphones report 0x070C
`00 00 32`, which may be their own volume, 50 of 127; nothing from
here sets that one, and the stock firmware does not either.

**Paired audio devices: names, connecting, ending the connection
(2026-11-29; measured on the watch).** The name an audio
device gives when it connects (event 0x0514) is kept in its slot of
the pairing table, where the stock firmware keeps it (0x8C, 32 bytes
and a zero), and the table written. The page of devices shows a
device by that name, with its address under it. A device with a name
counts as an audio device and has a button: `CONNECT` sends 0x0501
with its address last byte first (inferred from the chip's other
commands; the table has it first byte first) and 1, without a search
and without the headphones being in their pairing mode; `DISCONNECT`
on the one that is connected sends 0x0502 with the connection's
handle (0x08063AF4, 0x080BC7F4, read by hand). While another audio
device is connected there is no button. A connection that does not
come about within 30 s brings the `CONNECT` button back.

Measured: the headphones' name (15 characters) was kept in slot 4 at
their first connection and the table written and read back.
`DISCONNECT` was followed by "disconnected" (0x0505) about 1 s later,
three times; `CONNECT` by "connected" (0x0502) 3.2 to 3.3 s later,
three times, so the address goes out the right way round; music
played after the last one. The headphones spoke their own
announcement only at the first connection after being switched on,
not at the later ones; nothing from here asks for it.

**The headphones' volume (2026-11-29; the command and the buttons
measured, the final steps not yet tried).** The chip maker's
published protocol (its header and its watch example, read on the
web) has what the stock firmware never uses: the headphones report
their own volume (event 0x070C: the remote-control connection's
handle, the volume in hundredths), and the host sets it (command
0x1113, the same two things). Measured: the user's headphones, which
have no volume buttons, report 50 at every connection; asked for 80,
50, 60, 70 and 80 they answered with 79, 50, 60, 69 and 79 within
0.1 s, the command being answered by 0x07FF with 0; the music grew
louder and quieter with it. With the chip's own level at 3, 6, 9 and
12 of 15 on top (0x051B), the lower steps were nearly inaudible and
the highest (12, and 80) still too quiet.

Decided by the user: the chip's level is always the full one (15),
and the four steps of the watch's volume setting set the headphones'
volume alone, 40, 60, 80 and 100; and the music page has a quieter
and a louder button. Built: both for music and for the watch's sounds
to headphones; the volume is asked for when the chip has started a
file, when a sound starts, and when the setting changes while music
plays. The music page lists three files instead of four and has, in
the freed line, `-` and `+` either side of four blocks; they change
the same setting as the settings app (`settings::Tap::Volume`).

Measured: each tap on `-` or `+` was followed within 0.06 s by the
headphones reporting the volume asked for (39, 60, 79, 100, 79). At
their next connection the headphones reported 81, not 50: they keep
what they were last set to. The user found 100 too loud and chose
40, 55, 70 and 85 for the four steps; with those the user found the
top step good. Not tried: a watch sound to the headphones at the new
volume.

**Phone calls, first stage: the call page (2026-11-30; the phone's
messages and the page for a call dialled on the phone measured; a
call that comes in built and not seen).**
Read in the stock firmware (notes outside the repository; the
hands-free handler is `0x08065798` in B.70, its commands go through
`0x080BC902`): the chip's packets of group 0x03 are the hands-free
connection to a phone. The call's sound never passes the STM32: the
Bluetooth chip and the audio codec are wired to each other, and for a
call the stock firmware loads a voice set-up into the codec and
switches the amplifier on. The host never asks for the sound; the
phone hands it over. Answering is command 0x0322, hanging up and
turning a call down 0x0327, each with the connection's handle and a
zero (both checked in the code: `0x080A96F6`, `0x080A973C`).

Measured with a phone and this firmware, which until now only logged
these packets: the phone opens the hands-free connection by itself
when it connects (0x0301 with the handle, 0x0307, 0x0308 with 1,
0x0303, then three indicators: 1 is 1, 6 is 0, 7 is 3). A call
dialled on the phone, three times: 0x0318, a second later 0x0311
twice, and at the end the indicators 2, 4 and 3 at 0 and then 0x0312.
No indicator comes at the start. The sound stays on the phone unless
the wearer picks the watch on the phone's call screen; then came
0x0308 with 1, 0x0304 with the handle, 0x0320 and 0x0324 (a volume of
7), and 0x0305 when the phone took the sound back 7.7 s later. No
0x0306 came, which the stock firmware would answer. A call that comes
in has not been captured (there was no second phone to call from): by
the stock firmware's code the caller's number (0x0329) starts the
ringing, 0x0311 says the call was answered and 0x0310 that it is
gone.

Decided by the user: the call page comes first, the sound after it; a
call that runs on the phone is shown too, with a button to end it;
and the incoming call is built from the code and marked as not
measured until one arrives. Built: `services::call` follows the call
from those packets (tested on the PC against the measured order),
`system::bluetooth::calls` hands it to the display and sends the two
commands, and the page `app::call` comes up by itself, lighting the
display once: CALL IS ON with the running time and HANG UP, or
INCOMING CALL with the number and REJECT and ACCEPT. The page can be
left with the upper button like any other; when the call is over,
the page it came up over is back. While the phone sends the sound to
the watch the page says so, and that the watch cannot play it yet.
While a call rings and its page is shown, the display stays lit:
neither the time without a finger nor a lowered wrist darkens it
(the user's decision, 2026-12-05, after a display that went dark
during a call; built, not seen on the watch). A hand over the glass
still darkens it. Once the call is on, the usual rules hold again,
counted from the answer; the call goes on in the dark and the upper
button brings its page back.
The number is shown and never logged, and the phone's address in
0x0301 no longer goes to the log either. Where the number stands in
0x0329 is not known from a phone, so the first run of digits in its
text is taken. Not handled: a second call that waits (0x0326 is only
noted), dialling from the watch, the call's volume, and ringing or
vibrating for a call that comes in, which is the user's to decide.

Measured on the watch, five calls to a mailbox: the page came up
within a millisecond of 0x0311 each time, over the watch face and
over the music page, and lit a dark display; HANG UP sent 0x0327, the
phone answered with 0x0320 and the call was over 0.8 s later; at the
end of every call the page it had come up over was back. A phone
that connects while a call is on says so at once (0x0311 right after
0x0303), and the page came up for that too. Since the wearer had
picked the watch on the phone's call screen once, the phone sent the
sound to the watch by itself 2 to 4 s into every call (0x0304), so
calls are silent until the wearer switches back on the phone; the
codec's voice set-up is the next stage. Seen once and not handled:
0x0317, 1.8 s into a call. Not seen: leaving the page with the upper
button. A call that comes in was seen with the third stage, below.

**Phone calls, second stage: the call's sound on the watch
(2026-11-30; the set-up measured by the log, the microphone not
judged).** Read in the stock
firmware and checked there: when the phone hands the sound over
(0x0304) it brings the codec up in a voice mode (`0x080A9C22`,
`0x080BDCB2`) from three files on the image volume: settings
(`packetA/codec/adsp_for_voice_config_16k.bin`, or the one without
`_16k` when 0x0308 did not say 1; the same format as the playback
file), a program for the codec's signal processor
(`adsp_for_voice_algo.bin`, 76 KB: a length, then blocks of address,
byte count and bytes, each written in one transfer, `0x080BDAC8` and
`0x080BD96E`), and that program's parameters
(`adsp_for_voice_parm.bin`, settings format again). By those settings
the codec's third port is the Bluetooth chip, which gives the clock;
what comes in there goes to the first port and so to the amplifier,
and the microphone goes through the signal processor, which takes the
speaker's echo out, back to the third port. The amplifier is started
as for playback, with the same register table and at 48 kHz (the
codec's settings for its first port are the same in both files), but
with a settings block of its own, 13 of 62 words different
(`0x080D8E9E`). The call's volume is codec register 0x701, 0x40 plus 4
a step for the phone's 16 steps, but 0x80 for the last (table
`0x081EAEBC`, all sixteen values read); the phone names
the step with 0x0324. At the hand-over the stock firmware sends the
phone 0x032B with 1 and the volume step with 0x0320, and nothing else.

Built the same way: `audio::chain` has `voice` beside `start` (the
settings and program files are now read in pieces of 512 bytes, so
none of them needs a buffer of its size), the main loop brings it up
when the phone hands the sound over and takes it down when the phone
takes it back or the call is over, cutting a watch sound that plays,
and `system::bluetooth::calls` sends the two commands. The amplifier's voice
settings are a file on the log volume like its other two,
`3:log/AW8896CV.BIN`, cut from the user's own copy of the stock app
outside the repository. The volume step is the phone's last one, and
7 until the phone has named one (it named 7 the first time). The page
says SOUND COMES TO THE WATCH, SOUND ON THE WATCH, or that the watch
could not play it. Not built: a volume control on the watch, muting
the microphone.

Measured on the watch, one call to a mailbox: the phone handed the
sound over 10.6 s into the call; 285 ms later codec and amplifier
were up (the program's 76,176 bytes in 37 blocks within 154 ms, the
codec's clock status 0x0100, volume register 0x005C for step 7, the
amplifier up with status 0x1311 as for playback); the phone answered
the two commands with 0x0320. The phone's volume buttons named steps
between 8 and 15, 16 times, and each was set within a millisecond.
When the phone took the sound back, amplifier and codec were off 2 ms
later. A watch sound played from the SOUNDS page afterwards as before
(14 s, the port never dry). Stack 17,920 of 65,536 bytes. Not judged:
how the other side hears the microphone (a mailbox does not say).

A second call, after a log pull, failed, by a mistake in
`services::call`: whenever the PC's serial connection ends the chip
sends 0x0302 with handle 0, and that was taken for the phone's
hands-free connection (handle 2) closing, which it is not; the stock
firmware acts only on its own handle (`0x0806582A`), and so does the
firmware now. What followed from it in that call: HANG UP sent
nothing for want of a handle, and the note that the sound is at
16 kHz was dropped (the chip says it at the connection and does not
repeat it for every call), so the 8 kHz settings were loaded; with
those the amplifier's PLL did not lock (status 0x0000), three times,
and codec and amplifier were taken down again each time. That the
wrong settings are why the PLL did not lock is inferred, not
measured. With the correction, measured: after two contacts by the PC
with the phone connected (each close with handle 0 left alone), two
calls in a row brought the sound up at 16 kHz, three times in all
(287 to 294 ms each, amplifier status 0x1311), and HANG UP ended both
calls within 0.9 s. The user heard the call from the watch's speaker
and found the volume at step 7 fine.

**Phone calls, third stage: ringing (2026-11-30; one call that came
in measured).** The stock firmware rings for
the first number message of a call that comes in, a second later,
with `packetA/audio/calling.wav` (8.3 s) sent through the Bluetooth
chip and vibration 0x17 of its table (section D of the notes outside
the repository; the vibration's effect type is not one this firmware
sends). Decided by the user: sound and vibration; both repeat until
the call is answered or gone; in the quiet hours the page alone; with
headphones connected the sound goes to them. Built in the main loop:
while `system::bluetooth::calls` has a call coming in, the watch vibrates
every 2 s (two pulses of 0.4 s, 0.2 s apart, the Apollo's kind 84 as
for the other vibrations) and plays the call sound through the
existing path for sounds of things that happen, again whenever it has
played out; so it obeys the setting for those sounds and the volume
setting, and goes to headphones when they are connected. Music that
plays is stopped for it (not paused: a paused file keeps the chip's
data requests, and the sound could not go to the headphones) and is
not started again afterwards. When the ringing ends, the sound is cut
and the motor told to stop; an answered call's sound is brought up
once the ring's has been taken down. The call is answered at once,
without the stock firmware's half second. The main loop does not go
quiet while it rings.

Measured on the watch, one call that came in: the phone's indicator
"3,1" came first, 1 ms later 0x0323 (`02 00 00 00 00`, not handled;
by its place and its rhythm the phone's ring) and 1 ms after that the
number message 0x0329, 20 bytes, in which a number of 12 characters
was found; 0x0323 and 0x0329 came again every 5 s while it rang and
changed nothing. The ringing began in the same millisecond as the
first number message: the amplifier was up with the call
sound 160 ms later and the call page stood on a display that had
been dark after 220 ms. The vibration command went out every 2.0 s,
six times; the sound had played out after 8.6 s and began again 45 ms
later. A tap on ACCEPT sent 0x0322 in the same millisecond, the phone
answered with 0x0320 after 29 ms and the call was on 0.78 s after the
tap (indicators "2,1", "4,0", "3,0", then 0x0311 twice), at which the
ringing stopped. The phone handed the sound to the watch 83 ms later
(0x0308, 0x0304); the ring's sound was cut and the call's sound was
up 355 ms after 0x0304, 16 kHz, step 7, amplifier status 0x1311. The
call lasted 14 s and was ended by the caller; the page the call had
come up over was back. The user saw the page with the right number,
heard the ring, felt the vibration, answered on the watch and heard
the call from the watch's speaker; the caller was a machine, so how
the watch's microphone is heard is still not known. Not seen: REJECT, a call given up by the caller
while it rings (0x0310), a caller who gives no number (whether 0x0329
comes at all then is not known, and the ringing hangs on it), the
ringing in the quiet hours, with headphones connected and over music.

**How long the battery will last (2026-11-30; one figure measured on
the watch).** The fuel gauge has a run time of its
own, but it hangs on the Apollo, and the Apollo's battery message
carries no more than voltage, percent, the charger flag and a
charge-fault value: the stock app's handler logs exactly these four
(`0x0806D05E`, text at `0x081E3298`), and a captured message holds the
time, the percent and the millivolts and nothing else. Decided by the
user: the watch works the time out itself from how fast the percent
fell since the charger came off, and shows it on the status page.
Built (`system::battery_life`): the gauge counts whole percent, so the
fall is taken from the first step down that was seen to the last, and
there is no figure before the second step; the time since the last
step counts for one step at most. The figure stands behind the voltage
in the BAT row ("4D 7H", "14H", "<1H"; with the charger on, "USB" as
before) and every step is a line in the log. The charger, a percent
that rises without one, and a start of the firmware begin it afresh;
the figure runs to the gauge's 0 %. Measured: worn from 18 %, the step
to 16 % was seen 9 min after a start and the one to 15 % 74 min later;
the log said "1 % fell in 74 min, so about 18 h 33 min are left" and
the wearer read 18 H on the status page. That figure rests on a single
percent; how well such figures hold has not been compared with the
time the battery then lasted. Seen as well: the low-battery warning
came at 15 %, and again 7 s after the next start of the firmware (an
image was sent), since a start does not know that it was given.

**An empty battery and charge faults (2026-11-30; read in both
firmwares, built, not seen on the watch).** Read (notes outside the
repository; the stock app's part and samples of the Apollo's checked
in the disassembly): the battery message's field 7 is a charge-fault
value the Apollo builds (its routine at 0x77820): 0x01 the side on the
skin at 42 C or more twice in a row, 0x02 the battery at 50 to 55 C on
the charger, 0x04 at 0 C or less, 0x08 at 55 C or more, 0x10 the skin
side at 60 C or more, 0x20 a fault the charger chip reports for its
input (register 9; the meaning from the chip's sheet), 0x40 the
battery at 4.5 V or more on the charger. The stock app acts on 0x20
and 0x40 only (`0x0805CC00`, `0x0805CFC4`), with a reminder, a
vibration and a sound. The stock app warns of a low battery at 10 %
and again under 6 % (`0x0805CE34`) and switches the watch off at the
first reading of 0 % with a voltage and no charger (`0x0805CC3A`): a
notice, then kind 102 with the value 4 where the wearer's switch-off
sends 3. The Apollo reports 0 % only under 3.65 V (it raises 0 to 1
above that, 0x4E634). In the Apollo both values end in the same
switch-off routine (0x54164), with two differences: after 4 the pin
that wakes it after 3 (pin 7; by that, the button) is not armed, so
only the charger brings the watch back (pin 9), and then it starts
only once the battery is above 0 % and at 3.74 V or more; without a
charger it switches off again. Decided by the user: the watch switches
off at 0 % as the stock app does, with a notice and a vibration first;
every one of the seven faults is an alert that names its cause, with
the alerts' vibration, once until it clears, silent in the quiet
hours, and a mark on the status page while it lasts. Built: the
notice is an alert BATTERY EMPTY / SWITCHING OFF that comes up at
once with one vibration of 0.4 s (in the quiet hours too); 5 s later
the Apollo gets the value 4 and the STM32 follows as after the
wearer's switch-off; the charger put on within those 5 s calls it
off. The faults are alerts CHARGE FAULT with the cause; the BAT row
of the status page says FAULT in red in place of the run time or USB.
Decided by the user after the first run: the low-battery warning
moves from 15 % to the stock app's two, LOW BATTERY at 10 % or less
and BATTERY CRITICAL at 5 % or less, each once until the charger was
on or the percent is back at 15 (built and tested on the PC, not seen
on the watch).

**For later: a full volume (noted 2026-11-29, put off by the user).**
The filesystem crate in use, embedded-sdmmc 0.10.0, can allocate
clusters past the end of a nearly full volume and so overwrite what
follows it on the eMMC; that is corrected on the crate's development
branch and not yet released. Music is the first thing here that could
fill a volume. To do: have the watch refuse a music file when there
is not clearly room for it (or limit what the music folder may hold),
after reading how large the volume is and how full. The same branch
makes deleting give a file's clusters back, which would replace the
emptying before a delete here. Writing long file names is still not
in the crate (its issue 12), so the short names and the list of
titles stay unless the entries are written by code of our own.

**Deleting music (2026-11-29; measured on the watch).**
Decided by the user: on the watch and from the PC; on the watch by a
long press on a file's name, which asks first; the file that came
with the watch like any other. Built: a long press on a name of the
music page puts up the confirmation screen with the name (`KEEP`,
`DELETE`); a yes has `system::bluetooth::music` stop music that plays, delete
the file, take its lines out of the list of titles and read the
folders again. `tools/ota.sh music-ls` lists the files for the PC
(`AT^W301MUSIC?` after a yes to an offer of a file from the watch:
a line a file, name, tab, size, then `OK`), and `tools/ota.sh
music-rm NAME` deletes one by the name the list shows
(`AT^W301OFFER=MUSICRM`, the wearer's yes, `AT^W301MUSICRM=<name>`).
The copy of the stock firmware's file in the music folder can be
deleted; the file on the image volume, which the list then shows
again, cannot: that volume is not written. The filesystem code's
delete only strikes a file's entry out and leaves its clusters taken,
so the file is emptied first, which gives back all but its first
cluster; that one stays taken. A title in the list of titles counts
only while it is the last line for its file, so a number used again
does not lead an old title to the new file.

Measured: the list of three files went to the PC; a long press on a
name and `KEEP` left the list as it was; a long press and `DELETE`
took the file off (45 ms); `music-rm` after a yes on the watch took
the other one off (80 ms); the list then had the stock firmware's
file alone. A file sent after that was stored under the first number
again (918,674 bytes in 14 s), was listed and played. Not seen:
deleting while music plays, and deleting the stock firmware's copy.

Found on the way: `factory::bluetooth_address` could be called once
only (its buffer was a one-time one), so setting the chip up again
after switching it off and on would have failed at the address. It
reads into a buffer of its own now.

**Transfers are shown and need a yes (2026-11-26; built, not yet tried
on the watch).** Nothing goes over Bluetooth behind the wearer's back
any more. A firmware package has to be offered first (`AT^W301OFFER`,
sent by `tools/send.py`): the display lights with a page asking for it
to be accepted or denied; a tap, or the upper button for a yes (which
needs neither touch nor display nor the task that draws: the main
task takes it), answers within 30 s, no
answer is a no. Only within 60 s of a yes is the package's start
command taken. While a package arrives, and while a file is sent to
the PC (a log pull), the page shows what it is, how far it is, and a
button that ends it: a package's rest is then refused ("311", at which
the sender gives up), a file's sending stops. A file to the PC
and a small file from it need the same yes (`AT^W301OFFER=GET` and
`=PUT`, sent by `tools/offer.py` before a pull or a put); a yes is good
for one transfer of its kind. The display task is no
longer held while a package arrives; the Apollo and the sensors still
are. A package ended half way leaves the image file overwritten, so a
restart then leads to the stock firmware until a whole package has
gone through, as with a transfer that broke off. `AT^W301STOCK` was
taken without a yes at first, as the way out of an image whose display
task does not run; it asks now too (below), and the upper button's
yes, which the main task takes, is that way out. The charger put on or
taken off lights the display (a general wake event, with the reason in
the log).

**What a yes covers, and what else asks (the user's decisions of
2026-12-02; built, not yet tried on the watch).** Before, one yes to
"a file from this watch" was good for any one file on any volume, the
two with the keys of the paired devices included, and the return to
stock, the provoked panic and hang and the setting of the clock asked
nothing. Now:
- A file to the PC is named in the offer (`AT^W301OFFER=GET,<volume>:<path>`,
  36 printable characters at most; without a name the offer is
  denied). The question shows the name, and after a yes only a request
  by exactly that name is served.
- The stock firmware's pairing file and its second copy are asked
  about by a question of their own, HAND OUT KEYS?, in the warning
  colour with the yes drawn as a warning. They are told by how the
  file's own name begins (`blueth`, `pairs.`), whatever the folder and
  the case, so that the short name `BLUETH~1.CFG` is no way round.
  `tools/ota.sh pairings` works as before, through that question.
- The list of music has an offer of its own (`=LIST`; it went under
  the file's before).
- `AT^W301STOCK` (`=STOCK`), `AT^W301PANIC` and `AT^W301HANG` (both
  `=TEST`) and `AT^W301TIME=` (`=TIME`) are refused with `ERROR`
  unless accepted on the watch within the minute before. Reading the
  clock (`AT^W301TIME?`) and the handshake ask nothing.
  `tools/ota.sh stock`, `panic`, `hang` and `time` ask by themselves.
Not known: whether a device that is not paired can open the serial
port at all; all of this is about devices that can. Measured the same
day: the log's file asked for by name and sent after the yes (twice),
the clock set after its question, and the pairing file asked about as
keys and sent (1575 bytes). Not tried: a denial, a request by another
name than the one accepted, and the return to stock, the panic and
the hang through their questions.

Asked for by the user the same day (built, not yet tried): every
question that comes up over Bluetooth, a pairing's included, is felt
as two pulses of the motor (200 ms, 150 ms apart, as for an alert),
once for each question and in the quiet hours too. The pages that
follow a yes (waiting, receiving, sending) do not pulse. In the log
of the same day the motor's message went out with each of the four
questions asked.

On the watch the same evening: offers were accepted by a tap and by
the upper button, one left alone was denied after 30 s, a package was
ended by a tap at 623,948 of 681,760 bytes and the next one went
through; three log pulls after a yes; the charger put on and taken off
lit the display within 1 ms of the Apollo's report. A package of
680 KB takes 6 to 11 s with the display task running. After that: a
yes is followed at once by a state of its own, "accepted, waiting for
the PC to begin" (20 s at most, with the button that ends it), where
the face showed in between. Tried on the watch and found good by the user. An offer denied
by a tap is in the log once, from the build before the questions for
files were added.

### 3.9 GPS (items 12, 23) - M

The receiver is an Airoha AG3335, and only the Apollo talks to it
(UART 0 at 460800 baud, its pad 17 the chip's power); the STM32 has no
pin on it. Read 2026-11-26 in the Apollo's image 0704 and the stock app
B.70 (notes and listings outside the repository):

- **Switch:** kind 120 with sensor 4, on or off, and a gap of 1000
  (stock: 0x08070518 on, 0x08070B30 off). The Apollo counts a user,
  powers the chip, sets it up with a row of `$PAIR` commands and then
  says kind 60 with field 1 = 1. Off: `$PAIR511`, 200 ms, UART and
  power off. The sub-commands in field 4 are the factory's and are
  never sent from here: cold starts that drop what the chip has learnt
  (5, 8), test modes (4, 7), the chip's own on and off behind the
  Apollo's back (11, 12), the raw power pin (14), log modes (1, 2, 9,
  10), an unknown command at the next off (15).
- **After kind 60** the stock app sends kind 133 with no fields: the
  Apollo gives the chip the time of day from its own clock
  (`$PAIR590`). With field 1 = 1 and a place (2 longitude, 3 latitude
  as doubles, 4 height as a float) it gives a place to start from
  (`$PAIR600`). Field 1 = 2 sends `$PAIR472`, taken to erase the stored
  orbit data: never sent.
- **Report:** kind 46, about one a second, with or without a position:
  1 time of the position (seconds since 1970), 2 longitude and 3
  latitude in degrees (doubles), 4 satellites used, 5 in view, 6 their
  numbers and 7 their signals (40 bytes each), 10 the time to the first
  position in ms, 12 the quality (0 none), 13 the numbers of those
  used, 14 speed in km/h (double). Height, heading and the accuracy
  figures are not in it; the Apollo has them and does not pass them on.
- **Orbit data (EPO):** comes from the phone app into `2:agps/`, good
  for 15 days (6 hours for the short kind), pushed to the chip through
  the Apollo with kind 134. There is none on this watch, so a first
  position is a cold start: minutes under open sky. Kind 53 is the
  chip's wish for it.
- **Never sent:** kind 101 (starts the Apollo's download of new
  firmware into the chip, with a format of its flash), kind 134 outside
  a real transfer of orbit data (its bytes go raw to the chip).

Built 2026-11-26: a "GPS" app in the launcher. The receiver is on from
the opening of its page until the page is left, through a dark display
too, for 15 minutes at most (the display stays lit there for 15 minutes
without a touch); when the Apollo says the chip is up, the time of day
is given. The page shows starting, searching or position, the
satellites in view and used, the twelve strongest signals as bars, and
with a position latitude, longitude, speed and how long the first one
took. The log has a line every five seconds with the satellites and
their signals, and on purpose not the position.

Measured 2026-11-27, outdoors on the wrist, with the receiver still
tied to a lit display: the switch is acknowledged, kind 60 comes about
0.9 s later, kind 133 is acknowledged, reports of 150 to 154 bytes come
whole about once a second. The chip asks for aiding (kind 53) at once
(time, place) and for orbit data of four systems about every minute.
Satellites show after 10 to 15 s, 10 to 16 in view after two to three
minutes, signals mostly 20 to 35 dB-Hz, a few up to 42. No position:
the two tries ran 3.5 and 4.25 minutes, the first ended by the wrist
going down (which switched the receiver off and began the search
anew). A third try the same day, same image, 241 s on the page
without a break: position after 211 s (the report's own field 10 says
213,488 ms), 5 to 8 satellites used of 13 to 15 in view, the strongest
at 35 to 40 dB-Hz then; the report grows from 154 to 171 bytes with a
position. So fields 4, 10 and 12 are read rightly, and a first
position without orbit data takes about three and a half minutes
under open sky.

Measured 2026-11-27 with the receiver no longer tied to a lit display,
37 minutes after that position: a position 19.6 s after switching on
(field 10: 19,594 ms), so the chip keeps what it learnt while switched
off. Field 12 is absent without a position and 1 with one; the first
report with a position still says 0 satellites used, then 5 to 6.
Field 1 is the time in UTC: in the second report, 6 s after switching
on, it equals the watch's own clock to the second (so it is the time
that was given), and from the next report on it runs 5 to 6 s ahead of
the watch's clock, before any position. Whether the watch's clock is
that much behind or the chip counts leap seconds wrongly without
orbit data is not known. The very first report after switching on
carries a meaningless value there, and one report in 140 s was short
(160 bytes) with a wrong time, so a clock set from it needs a check
against neighbours. Measured the same day at a desk: the page opened with the display lit
by the button, the wrist lowered (display dark at once), 15 s dark,
wrist raised: the reports went on through the dark, the page's count
of seconds had run on (23 s), and leaving the page switched the
receiver off. The switching off after 15 minutes has not been seen.

Left: a place to start from (the last position, kept), orbit data
(needs the phone side or another source), the receiver running without
its page (for a workout), setting the clock from it.

### 3.10 eMMC (item 1) - done; card power-down belongs to low power

The HAL has no driver for this chip's card controller (also not in the
pinned upstream commit: its chip data lists SDMMC1 without registers), so
`hal::sdmmc` works on the registers.

Done and measured (2026-11-22), each step as the stock app does it (B.70)
and each checked at start by reading the same sectors before and after:

| Step | Stock | 1 MB read in |
|---|---|---|
| as before: 12 MHz, one data line, one sector per command | | 1049 ms |
| 48 MHz: CMD6 `0x03B90100`, clock undivided, high-speed bit | `0x0804D93A` | 443 ms |
| four data lines: CMD6 `0x03B70100`, 4-bit bus | `0x0804D9D2` | 312 ms |
| 64 sectors per command: CMD23 + CMD18 | `0x080864D6` | 64 ms |

A step that fails is taken back by restarting the card; if the card cannot
be restarted the image gives up and the watch returns to stock.

The card about itself (its extended settings, CMD8): 7,405,568 sectors
(3616 MB), settings revision 7, supported speeds 0x07; read back after the
steps above: timing 1 (high speed), bus width 1 (four lines), power notice
0. The capacity is handed to the filesystem crate.

The filesystem crate (embedded-sdmmc 0.10) reads and writes exactly one
sector per call. `system::storage` therefore:

- reads ahead: a request for the sector after the previous one fetches a
  run of 64 with one command. Measured on a 1.97 MB file: 944 ms sector by
  sector, 335 ms reading ahead.
- collects writes: consecutive sector writes (the crate writes file data
  in runs of one cluster, 64 sectors) go out with one command, CMD23 +
  CMD25 as in the stock app (`0x080865C6`). Everything collected is on the
  card before a writing function returns. Measured on a 256 KB file:
  397 ms one sector per command, 100 ms collected, read back identical.

Tried and dropped: keeping the last allocation-table sector in memory. It
made no measurable difference (386 ms against 335 ms, one run each); the
table is only read once per cluster.

Remaining, with low power (section 4):
1. Switching the card off and on around the processor's stop mode. The
   stock app's card shutdown routine (`0x0804DB62` in B.70: CMD6
   `0x03220200` "about to be switched off", controller off, supply cut
   through pins on port G) has one caller, `0x080245CA`, in the routine
   that prepares the low-power state; its start-up gives the matching
   "powered on" notice (CMD6 `0x03220100`, `0x0804D8AA`). So the notice
   is not something to send before a reset: this firmware resets with
   the card powered, and the bootloader starts the card again itself.

### 3.11 PSRAM, remaining work (item 5) - S

1. A simple allocator or fixed map for the 16 MB (stock map: resources,
   animation storage, framebuffer).
2. Bus clock: done. It is the system clock / 2 = 60 MHz, as in the stock
   app, with the stock timing values. Measured: all 16 MB written and read
   back correctly in 3.2 s.

### 3.12 Real-time clock (item 13) - done

**Measured:** the STM32's clock runs from the 32.768 kHz crystal with the
stock app's set-up (24-hour format, prescalers 127 / 255) and keeps the time
through resets and firmware changes. It holds local time: the stock app
adds the phone's time zone before setting it (`0x0802DEC0`), and keeps the
last time and time zone (in minutes) in `0:rtcData.txt`.

`hal::rtc` reads and sets the clock at register level without touching its
set-up; the HAL's driver would stop the clock briefly on every boot.
`system::clock` shows the time on the status screen, stamps files with it
and sets it from `AT^W301TIME=YYYY-MM-DD HH:MM:SS`, which `tools/ota.sh
time` sends with the PC's local time. Set and read back across a restart
on the watch.

The time zone is kept in backup register 3 as signed minutes, as the
stock app keeps it; `AT^W301TIME` takes an optional zone (`+0100`).

**The clock loses time at every start, through the stock bootloader**
(found 2026-11-23). Measured with `tools/ota.sh clock`, which compares
the watch's clock with the PC's to a few milliseconds: no drift while
the watch runs (5 ms in 61 minutes), and 0.73 s and 0.44 s lost at two
restarts. Read in the bootloader: at every start it calls its
`HAL_RTC_Init` (`0x0800C034`, `0x0800AB28`), which enters the clock's
initialisation mode and rewrites the prescalers whether or not the clock
is running; the part of the current second that has passed is dropped.
The clock's calibration register holds 0x000081E8 from the stock
firmware (512 pulses added, 488 dropped in 2^20: about 23 ppm faster);
it is left alone. Our own resets are therefore timed
(`hal::rtc::reset_on_the_second`): made at the start of a second, four
restarts each cost 0.261 to 0.271 s, the bootloader's time to its clock
set-up, so they are now made 756 ms into the second. Measured: four
restarts cost 15 to 23 ms each; two more, between two readings, cost
151 ms together, so one of those lost more than the rest, for a reason
not found. Resets after a
fault and a start by the Apollo cannot be timed and lose up to a second.

**After a loss of power** (found 2026-12-04). Seen on the watch: the
lower button held for 10 to 15 s cut the power (reset cause with
"brown-out", the clock lost; what cuts it was not looked up), and the
start after it ended in a panic in the HAL's start-up
(`embassy-stm32/src/rtc/mod.rs:251`, no frequency for the clock). The
note that a reset comes back to this image is kept in RAM for a start's
first two seconds and was lost with the power, so the panic's reset led
to the stock firmware. Read in the stock firmware: with the backup
domain empty the bootloader only selects the crystal as the clock's
source (`0x0800C932`; neither the crystal nor the clock is switched
on), and the app switches the crystal on as an oscillator at the lowest
drive, waits up to 5 s for it (`0x0804DF4A`, `0x0806B184`) and switches
the clock on (`0x0804C33E`). `hal::clock_tree::adopt_low_speed_clocks`
described what it found to the HAL, which was "no clock".

First try, on the watch twice: the HAL asked for the stock app's
set-up. No panic any more, but the start hung in the HAL's start-up
and the watchdog reset it after 20 s, which again led to stock (the
bootloader's lines in `3:log/ota.log`: our image installed, then
`part=0,err=128`, so nothing after the first booking was reached, and
`System_Startup ... reset=1,count=1` and `count=2`, its counter of
watchdog resets). The HAL waits without a limit for the crystal and
for the clock's part of a second to move; which of the two it was is
not known. The bootloader's clock stood still while it installed our
image and counted while it installed stock afterwards.

Built now: before the HAL starts, a start that finds no running clock
switches the crystal on and chooses it as the stock app does
(`clocks::start_low_speed_clock`), then sets the clock up as the stock
firmware's `HAL_RTC_Init` does, through its set-up mode
(`rtc::start`; the HAL leaves that mode out when the prescalers
already read right, as they do after a loss of power). Each step is
noted in the bootloader's record, the only thing that can be written
that early: `err=` 129 begun, 130 the crystal runs, 131 it does not,
132 the clock counts, 133 it does not. The HAL then finds a running
clock, as on every other start. The `clocks:` line of the log shows
the backup domain's control register. Measured: after the power was
cut with the lower button the watch came back in this firmware (reset
cause "brown-out pin", BDCR 0x00008103, "clock: not set", the build
found as reached and booked again at 2.2 s). The clock and the time
zone are unset after such a start.

**The time is saved and restored** (the user's decisions of
2026-12-04: our own file, every ten minutes, a restored time marked).
`system::clock::save` writes the local time and the time zone to
`3:log/rust.clk` (one line with a check sum, `system::clock_file`):
every ten minutes while the watch runs, awake or with the Bluetooth
link asleep, though not while a package streams in; when the time is
set; and wherever the firmware is left in an orderly way (restart,
power off, an update's install). A start that finds the clock unset
sets it from the file (`clock::restore`) and marks the time as
restored in backup register 8, where the mark outlasts a reset and
goes with the power as the time does. Such a time is behind by up to
ten minutes and by however long the watch was off. The status page
then shows `RESTORED MM-DD  HH:MM:SS` in yellow in place of the
weekday and the year; setting the clock over Bluetooth takes the mark
away. A file cut short by a loss of power fails its check and the
clock stays unset. The stock firmware's `0:rtcData.txt` is not
touched. Measured: the time set at 09:17:52, the power cut with the
lower button, and the next start (reset cause "brown-out pin", "clock:
not set") logged "restored to the time last saved, Fri 2026-12-04
09:17:52, zone 60 min" and gave the Apollo that time; the status page
showed the RESTORED line (seen by the user). Not seen: the mark taken
away by setting the clock; the save after ten minutes.

Remaining:
1. Daylight saving changes: nothing switches the zone by itself.
2. Alarm and wake-up timer, when low power is done.
3. `0:rtcData.txt` is not written; the stock app, when it runs after a
   loss of power, restores a stale time from it.

### 3.13 Log UART (item 14) - S, optional

LPUART1 on PG7 / PG8. Only useful if those pins are reachable on the board.
Would give a live log without Bluetooth.

## 4. Things that are not chips but block real use

| Topic | Why it matters | Effort |
|---|---|---|
| Low power (sleep, stop) | Done: display switch-off timer, touch chip sleep, panel power-down (3.1, 3.3). The processor still only idles between loop passes, at 120 MHz. The stock app goes into Stop 2 whenever its tasks are idle (FreeRTOS tickless idle, `0x080237C8` in B.70: before stopping it checks that no frame is travelling, switches off eight DMA channels and their interrupts and, under conditions, the eMMC; its modules can forbid Stop through two masks it logs as "PM Sin" and "PM Din"). The HAL's Stop-mode support does not restore a PLL clock on this chip family, so ours is to be our own. Stages: (1) baseline drain from the log's battery line: measured 2026-11-23 over 2.13 h off the charger, off the wrist, display dark (panel powered down, touch chip asleep), Bluetooth not connected: 79 % to 71 %, 4186 to 4104 mV, 4.06 % an hour by a line through the 128 one-minute readings, which is about 25 h for a full battery; (2) the wake lines as interrupts and both loops waiting for events while dark (`hal::wake`; done and measured: dark and quiet, the main loop makes 150 passes in 30 s and the display task 75, against about 1000 to 1500 and 11,000 to 21,000 lit; upper button, lower button and wrist gesture wake the display as before. The line counts: the button gives 2 changes a click; the Apollo's request line none in a quiet dark 30 s and 5 to 15 otherwise; the Bluetooth chip's line PC7 none while nothing is connected and 472 during one log pull, so it moves with the chip's traffic); (3) Stop 2 while dark with clock restore. For this the embassy pin moved from the commit of 2026-09-04 to that of 2026-11-18 (Rust 1.95 to 1.100): upstream's LPTIM time base did not build for this chip family before 2026-11-17, and since then upstream also restores an L4+ clock set-up above 80 MHz after a stop, which makes its own Stop-mode support usable here after all. The jump is 1713 upstream commits, with rewrites of the DMA ring buffers, the UART and the I2C driver, so it is tested on its own first (built, not yet tried on the watch; two calls had to follow changed interfaces: the Bluetooth UART's pin order and the ADC constructor). Tried and dropped (2026-11-23): upstream's time base on LPTIM1 from the 32 kHz crystal (`time-driver-lptim1`). It builds, but on the watch waits were missed and only ended when the timer wrapped: the log shows 29 gaps of 2 s and multiples (the 16-bit counter wraps every 2 s), 3004 display-task passes in 30 s where about 15,000 are normal, and normal pass counts only while dark, where the waits are 200 ms and more. Read in that driver: it writes the compare value and switches the compare interrupt on and off while the timer runs, and takes an alarm as armed if the target is at least one tick ahead; this chip family's timer version needs longer for a compare write to take effect, and its manual allows changes to the interrupt enables only while the timer is off (the second from memory of RM0432, not re-read). Which of the two it is was not measured. Taken instead: upstream's usual Stop-mode path (features `low-power` and `executor-thread`): a general timer as time base, the HAL's own executor, and the real-time clock keeping time across a stop. Read in that code: its RTC driver leaves a clock alone whose prescalers and hour format already match (ours do: 127 / 255, 24 h), but sets RTC_CR.BYPSHAD, which stays in the backup domain; `hal::rtc::hand_back` clears it again before a deliberate reset and before Shutdown. The HAL stops the processor whenever no peripheral it manages is busy, and it does not know the register-level drivers here, so `hal::stop` forbids Stop mode from the start. First image: all of this wired in with stopping forbidden throughout (built, not yet tried on the watch). That first image was measured: the clock lost nothing beyond a timed restart, everything else as before. Second image, to measure what stopping saves (built, not yet tried on the watch): after 10 s of dark and quiet with nobody connected the Bluetooth link is closed, because the HAL's UART receiver forbids Stop mode for as long as it exists, and the processor may stop between the main loop's passes (5 s apart, ended at once by a button, the Apollo or a lit display). Closed, our transmit line is held at its idle level and RTS says "not ready", so the chip keeps what it has to say; the chip's wake line is set to "sleep". The link opens again when the quiet ends or the chip's line PC7 moves. The HAL counts every enabled peripheral it manages (I2C, UART, the blitter) against Stop 2, so what it enters here is Stop 1; the log says which. Tried on the watch and failed for Bluetooth: after the first closing the chip sent nothing more to us, not after the link was opened again either (no chip event and no data in ten minutes, although the PC's connection was accepted by the chip; the chip's line PC7 moved once in that time, against 90 times during one log pull before). The rest worked: the HAL reported Stop 1, the link was closed and opened eight times, the upper button lit the display at once each time, the Apollo's messages came through. Why the chip fell silent is not known; the one thing it had never seen before from this firmware is its wake line PB9 going high, which was set on the strength of a function name in the stock app and not on a reading of what that line does. The closing is switched off (`STOP_WHILE_DARK`). The stock app's own way of sleeping with the Bluetooth chip, read afterwards (B.70): its Bluetooth task waits for three events (`0x0805B33C`): one wakes the link, one tries to let it sleep, one handles messages. To let it sleep (`0x080969B6`) three things must hold: the time the link was asked to stay awake has run out (6 or 24 ms after each use, `0x08096946`), nothing is being sent, and the chip's line PC7 reads low. Then PB14, our RTS, which the stock app drives as a plain output, goes high, the wake line PB9 goes high, and the task withdraws its two objections to Stop mode. To wake (`0x08096A58`) it objects to Stop mode again, sets PB14 low and PB9 low; if the link slept for 5 s or more it first restarts the UART's DMA reception with PB14 held high meanwhile (`0x08096B52`). Before it sends anything it does the same and waits 1 ms (`0x08096AA4`). The two routines named `BSP_Cypress_sleep_by_ST` and `BSP_Cypress_wake_by_ST` are factory test commands that only set PB9. So the pin levels of the failed attempt were the stock app's; what differed: the UART was taken down and built again, with its lines floating for a moment each time, where the stock app keeps it and only restarts the reception, and PC7 was not looked at before sleeping. The "wake" event is set by PC7's interrupt, which the stock app takes on the rising edge only (pin set-up at `0x0805D736`: mode 0x10110000, no pull; callback at `0x0805DD22`, which also objects to Stop mode at once). So PC7 high is the chip saying "host, be awake", and low is what the stock app waits for before it lets the link sleep. In the same set-up PB14 is a plain push-pull output, PB9 an output that starts low, PC6 (reset) an output that starts high; To find which part of the failed attempt the chip does not survive, the firmware now runs a trial by itself, once, after five seconds of dark and quiet (`system::bluetooth::Trial`): each case followed by a question the chip always answers; a chip that does not answer is switched off and on and set up as at start (`cypress::Link::power_cycle`, `bluetooth::set_up`). First run, measured: six cases (nothing; wake line alone; UART down alone; both for 2 s; both for 12 s; both for 12 s with the processor allowed to stop), woken in the stock app's order and asked at once: the chip answered after every one, its line PC7 low throughout, and a log pull worked afterwards. So neither taking the UART down nor the wake line nor a stop of 12 s is what lost the chip. Second run, measured: what else the lost image did, namely a sleep of 75 s, waking with the wake line first, and saying nothing for 20 s after waking, singly and all together, the processor allowed to stop throughout: the chip answered after all five cases, PC7 low throughout. What no case covers is the chip waking the link: in the lost image's log the one change of PC7 (at 274.969 s) is followed by the link being opened and by nothing arriving, and every attempt from the PC after it failed. Inferred, not measured: with the chip waiting to send, our "ready to receive" line stops saying "not ready" the moment the parked pin is given up, before the UART is built and its reception running, so the start of what the chip sends is lost. The stock app cannot have this: it drives that line itself and sets it to "ready" only once reception runs (`0x08096B52`). Done the same way now, and measured: PB14 is an output of ours, high until the UART is built and its reception started, low from then on, and high again before the UART is taken down. The HAL builds a transmitter and a receiver separately only by resetting the UART each time, and has no constructor with the chip's CTS line alone, so the UART is built without flow control lines and CTS is added by hand (PB13 to alternate function 7, USART_CR3.CTSE). With that the UART's own RTS, which the firmware used until now, is gone in normal operation too, as in the stock app; Measured with it: a log pull and the transfer of a whole image work as before; the five trial cases all end with the chip answering; and, by accident of the test, the PC connected twice while the link was asleep in a trial case (for 12 s and for 75 s): PC7 read high before waking both times, and after waking everything the chip had kept came in whole (connection events, the PC's `AT^BLUETOOTH`, then six data packets of 962 bytes), with the chip answering afterwards. So with the line driven by hand the chip holds what it has for a sleeping host and delivers it intact, which is the case the lost image failed in. (Those packets were read by the trial's own question and so never reached the update server, which is why the PC got no answer; the trial is not how the link is to be woken.); Put together, and measured once (the link asleep at 27.1 s; 47 s later the PC connected, the chip called, the link was awake in the same millisecond, the connection events and the PC's `AT^BLUETOOTH` arrived and were answered, and the log was pulled; the HAL reports Stop 1; the trial code is removed again): after 10 s of dark and quiet with nobody connected, and only while PC7 reads low, the link is put to sleep (PB14 high, UART down, PB9 high) and the processor may stop between the main loop's passes; PC7 high or the end of the quiet wakes the link (UART up and receiving, PB14 low, PB9 low) and what arrives goes to the update server as always. If the chip called and is still calling 5 s later with nothing received, it is switched off and on and set up again. Drain with this, measured in the night of 2026-11-23 over 8.36 h, same conditions as the baseline: the link slept once for 29,930 s (99.5 % of the time) and woke when the PC connected for the log; the battery line read 41 % from 21:56, 40 % from 03:17 (5.25 h into the run) and still 40 % at the end, 3.1 h later. One step of the gauge in about 5.3 h is about 0.19 % an hour, and the second step not having come puts it under 0.32; against 4.06 before, about a twentieth, or roughly three weeks for a full battery lying dark. The gauge counts whole percent, so this is one step and a bound, not a fitted line. Seen in the same log: while dark the Apollo sends a battery value only when the percent changes and no temperatures or pressure (the line repeated the values of the first minute all night), so the readings on the status page are old right after waking. Drain while worn, measured 2026-11-24 over a working day (11.46 h on the wrist, raise to wake on, nobody connected, with the settings build): from 86 % at 0.68 h (after the gauge had settled from the charger) to 71 % at 11.43 h, 1.40 % an hour, about three days for a full battery. In that stretch the display was lit for 0.98 h (9 %; lit 690 times by a raised wrist, 7 times by a button; blanked 538 times by the wrist going down and 159 times by the timer), the processor awake in the dark for 1.40 h (13 %; mostly the 10 s of quiet waited for after each of those blankings before the link sleeps) and asleep for 8.37 h (78 %, in 426 sleeps, all but 3 ended by the display coming on). Split by the two rates already measured (asleep 0.19, awake and dark 4.06 % an hour), the sleep took about 1.6 of the 15 %, the dark waiting about 5.7, and the lit hour the remaining 7.7, so about 8 % an hour lit; a fit over the fifteen one-percent steps cannot tell lit from awake-dark apart, the two rise and fall together. The settings worked on the watch in the same run: no file at first start (start values), nine changes by tap, each stored in about 40 ms, the brightness followed; reading the file back at a start has not been seen yet. Following from the split, the quiet waited for before the link sleeps is 2 s instead of 10 (`STOP_AFTER`; nothing else about the sleeping changed, the chip's line must still read low). Measured with it the same evening: asleep 2.1 s after the display went dark, twice; woken by the upper button after 63 s and by the PC connecting after 89 s (the chip called, the log was pulled); and the settings file was read back at that start. What it saves, measured 2026-11-25 over a working day on the wrist (11.5 h from 05:59, raise to wake on, nobody connected): 40 % to 30 %, 0.87 % an hour against 1.40 the day before, about five days for a full battery. Lit 0.83 h (7 %; 531 times by a raised wrist), awake in the dark 0.34 h (3 %, down from 1.40 h), asleep 10.46 h (90 %, 484 sleeps). By the two known rates the sleep took 2.0 of the 10 %, the dark waiting 1.3 and the lit display 6.7, again about 8 % an hour lit, so the split of the day before holds. The reminder to move was on that day and fired five times, about an hour apart while sitting (10:36, 11:36, 12:37, 15:11, 17:08): each was listed, vibrated and brought the alerts page up. No error in the log; stack 14,936 of 65,536 bytes. The same run carried on through the night on the wrist, 23.94 h in all without a restart: 40 % to 26 %, 0.58 % an hour, about a week for a full battery. Day and evening (05:59 to 23:00, 17 h): 40 to 28 %, 0.71 % an hour, 608 lightings. Quiet hours (23:00 to 05:30, worn): the Apollo reported no raised wrist at all, the display never lit, the processor slept the whole time, 28 to 26 % with steps of the gauge at 02:32 and 05:21, about 0.3 % an hour; from 05:30 the raises came again at once (14 in 25 minutes). So do-not-disturb does in the Apollo what was read. The step count went to 0 at midnight. The night before is missing: an image sent at 21:08 was not followed by PC contact, and the 30-minute net took the watch to stock, where it went from 68 % to 40 % in 8.3 h on the wrist (about 3.4 % an hour; no log of what the stock app did); With a phone connected (2026-11-30, measured in a log with the display dark, 198 s): the chip woke the link 39 times, 56 packets 0x0603 came (3 bytes, `02 01 00`, one every 3.5 s on average; data on the connection the phone keeps to the watch as an input device, which the stock app uses for its camera remote and whose handler `0x08067C44` takes only 0x0601 and 0x0604, so it ignores these), and with `STOP_AFTER` after each the link slept for about half of the time (98 of 198 s by the whole seconds in the log's lines, so somewhat more), against 99.5 % with nobody connected. By the two rates measured above that would be about 2 % an hour in the dark, a tenfold of the 0.19 (inferred, not measured). Built: when the chip woke the link and nothing has come but such packets, the link sleeps again 24 ms after the last of them (`NAP_AFTER`, the stock app's own time), without a line in the log and without saving it; anything else that arrives, and the end of the quiet, go the way they went. The log counts these packets instead of listing them (a new kind of content is listed once) and says once a minute how many short wakes there were and how long the link was asleep and awake around them. Measured with it the same day, 25.7 min on the desk, display dark, phone connected: 330 short wakes, one every 4.7 s, each 35 ms awake on average (11.6 s in all, 0.75 % of the time); the link asleep for 97.6 % of the time, against about half before. A call dialled on the phone at the end found the link asleep: 0x0318 came with the waking, the call page was up with 0x0311, and HANG UP ended the call 0.7 s after the tap. The drain with a phone connected, measured 2026-12-05 to 12-06 over 24.5 h on the wrist without a restart (the build of commit df77827, which asks the phone for its connection at start; the phone connected from the first seconds to the end): 100 % to 61 %, 1.6 % an hour. Quiet hours (23:00 to 05:30, the display never lit): 83 % to 74 %, 1.39 % an hour, against about 0.3 with nobody connected (2026-11-25). The display was lit 0.57 h in all; the chip woke the link 10,592 times in the 19.7 h the once-a-minute lines cover, one every 6.7 s, 37 ms awake each (under 7 minutes in all), so the processor slept as before. The extra, about 1.1 % an hour, is therefore not the processor's; inferred, not measured: the Bluetooth chip's radio holding the connection. Not known: whether the connection is in sniff mode (this firmware never asks for it), and what the stock firmware does about it. To be read in the stock firmware before anything is changed; put off by the user until the restructuring is done; (4) sleeping until the next thing is due; (5) Bluetooth across a stop; (6) eMMC, PSRAM, PLLSAI2, touch interrupt pin | L |
| 120 MHz system clock | **done and measured (2026-11-22):** 120 MHz with all bus dividers 1, as in the stock app; flash latency 5 and boost mode read back in the log. The embassy crates are pinned to upstream commit e1b23ae for this (see `Cargo.toml`): the 0.6.0 release sets at most latency 4 | done |
| Resource files `stm32_res1.bin` (279 MB), `stm32_res2.bin` | Stock fonts and images; format unknown | M |
| Robust update path | Today a broken image falls back to stock; a second slot (`packetB`) could hold a known-good Rust image | M |
| Factory data file | Address and serial are in `0:flash_device.txt`; never write to volume 0 | S |

### How the firmware is put together (2026-11-22)

Two tasks on one executor. The display task owns the panel, the blitter,
the touch controller and the gestures; the main task has the Apollo,
Bluetooth, the buttons, the light sensor and the log file. They exchange
values and a short queue of events through `app::shared`.

A task that is working is not interrupted by the other, so a short wait
in one can last as long as the other works in one stretch (over 100 ms
for a whole page). Two things follow from that:

- What has to happen within a fraction of a millisecond belongs in an
  interrupt handler (the frame start, see 3.3).
- A block exchange with the Apollo and a stretch of drawing did not begin
  while the other was under way (a lock, `services::turn`). Replaced:
  the lines that end an exchange are dropped in the interrupts that say
  the block has moved (`drivers::apollo::blocks`), and the lock is gone.
  Built, not yet tried on the watch.

**The stack** is the 64 KB at the bottom of the RAM, so running out of it
stops the processor instead of overwriting data. It did run out once:
`Screen` held about 13 KB of tables and is handed over by value while the
firmware starts, and the function doing that reserved 54 KB. Rules since
then:

- Bulky state lives in statics, not in objects that are moved.
- `boot::stack` fills the unused stack with a pattern at start; the log
  shows the most ever used twice a minute. Measured with two tasks:
  21,184 of 65,536 bytes.
- Before an image that adds sizeable data goes to the watch, the stack
  reserved by each function of the build is listed and looked at
  (`tools/stackframes.py`).

**Checks without the watch:** `tools/check.sh` runs the tests of the
firmware's pure logic on the PC and lists the build's largest stack
frames. The tests live in `tools/host`, a small crate of its own that
uses the firmware's source files as they are; so far it covers the
gesture recogniser. It also holds a program that draws the watch face
into a picture file (`cargo run --bin preview`). Not covered by tests
yet: change tracking, and the read-ahead and write collecting of the
storage layer.

### When a chip is lost while the firmware runs

Built 2026-11-30, none of it seen on the watch: these paths run only
when something fails, and nothing here makes a chip fail on purpose.
What can be seen is that the watch works as before.

- **Apollo.** Measured in a log of six starts: at each the Apollo
  sends its heartbeat request (kind 20, its sequence number 1) and a
  second later its announcement (kind 52), each once, and neither
  again while running. Both a second time are taken as the Apollo
  having started by itself: the time, the setup status and every
  setting are sent again, its two switches (compass, receiver) count
  as off, and a heart measurement by hand is over. An announcement
  without the heartbeat request before it is only logged. Whether the
  Apollo can start again without resetting this processor is not
  known. The setup status is no longer given up after ten tries: from
  then on it is tried every 30 s. A frame the Apollo wants acknowledged
  and sends again (every 2 s until our acknowledgement reaches it) is
  acknowledged again and not acted on twice (`messages::Taken`: the
  last 16 by sequence number and kind, emptied by its heartbeat
  request); this rests on its sequence numbers counting up frame by
  frame, which the numbers in the log fit and which was not read in
  its code. A setting the Apollo did not acknowledge is sent again
  (built 2026-12-01, not seen on the watch: it needs a message lost on
  the way). Measured at eight starts, by sequence number: it
  acknowledges the setup status (140), wrist-raise detection (121, in
  an acknowledgement that names kind 123), do-not-disturb (122) and
  the heart-rate monitoring (123), each within 40 ms; never the time,
  the screen state (130), the day's goal (137), the body (128) or the
  sedentary reminder (125). So only those three settings can be told
  from lost: one not acknowledged within 3 s is sent again, three
  times at most, then left until it changes. For the others a block
  the Apollo took is all there is to go by, as before. Not sent again:
  the start and the end of a measurement by hand, although the same
  kind 123 carries them, because the Apollo counts every "on" and
  waits for as many "off"; and the monitoring is not sent into a
  measurement that runs. Our frames ask for no acknowledgement (flags
  0); which of the stock app's frames ask was not read.
- **Touch controller.** Five reports in a row that cannot be read, a
  wake command refused three times, or no answer at start: the chip
  counts as lost and its start-up (reset, description, firmware out of
  the bootloader) is gone through again while the display is lit, at
  once, then every 10 s, after five tries in vain every 60 s. A touch
  under way when the chip is lost or put to sleep is dropped: the
  recogniser starts afresh and a page or list under the finger is let
  go. The rule for when to reset is this firmware's own; the stock
  app's (too few reports during a long press) is not built.
- **Panel.** Its start-up is gone through up to three times, with
  everything off in between as when the display goes dark, at start
  and at every lighting. A panel that still does not come up is tried
  again every 5 s while the display is wanted, after five rounds in
  vain every 60 s. The display task now starts whether the panel came
  up at start or not.
- **Light sensor.** Its state register is read back right after it is
  switched on. After 5 s of readings of nothing (no answer, or zero in
  both channels, which is also what the dark gives) the register is
  read again; if it reads otherwise, or not at all, the sensor is
  reset and set up again. What the register reads when on is taken
  from the chip at start, not assumed. A sensor not found at start is
  not looked for again.
- **Storage chip.** A run of sectors that fails is followed by the
  stop command, for reads as it was for writes, and costs that one
  run: reading ahead and collecting writes are given up for the rest
  of a start only after three failed runs each (it was the first). A
  single sector that fails is read or written once more after the stop
  command. The counts go to the log when they change. A sector that
  fails that second time too has the card started again (built
  2026-12-01, not seen on the watch): the controller reset and the
  whole start-up from "go idle" on, as at boot, then the speed and the
  four data lines it ran with (`sdmmc::restart`), and the sector a
  third time. Not more often than every 10 s, after five restarts in a
  row that did not bring it back every 60 s. The card's supply is not
  switched: which pin feeds it alone is not known.
- **Bluetooth chip.** Its "started" packet (0x0005) while the firmware
  runs (in the log of six starts it came at start only): the PC's
  connection counts as gone, and the chip gets its address, keys, name
  and visibility again, as the stock app does on that packet. A chip
  that could not be set up again, here or after being switched off and
  on for calling without saying anything, is switched off and on and
  set up every 30 s, after five tries in vain every 5 min. A chip that
  hangs without a word is found by asking (built 2026-12-01; the
  answered question measured, the unanswered one not): when it has sent nothing at all for 5 minutes it
  is asked for its address (0x000F, the question of its set-up, whose
  answer 0x000D is measured at every start), a sleeping link being
  woken for it as when the quiet ends and put to sleep again when the
  answer is in. Any packet counts as an answer. Without one in 3 s it
  is asked once more, and after the second question in vain it is
  switched off and on and set up. The question is only sent; its
  answer is taken by the server like any packet, so nothing else is
  dropped meanwhile, and the address does not go to the log. The
  stock app's own way differs and is not used: its question 0x0013
  every 30 minutes, the chip switched off and on after four unanswered;
  what 0x0013 means to the chip is not known and this firmware has
  never sent it.
  Measured: lying dark with nobody connected, the chip was asked
  after 302 s of silence and a packet came 17 ms later; the link slept
  again at once (279 s asleep when the PC woke it 279.5 s after the
  question).
- **This processor** (the user's decisions, 2026-11-30; measured on
  the watch the same day, but for the token of the first moments,
  which is built and not yet tried). Where a reset leads: every start still
  books the stock firmware first. A build a PC has shaken hands with
  is marked as reached (`3:log/RUST.OK`: the build's number, which
  `build.rs` renews with every change of the sources, and a count),
  and from its next start on it books itself again as soon as the
  storage and the update server are up, without a PC; the 30 minutes
  after which an unreached image returns to stock do not apply to it.
  A fault's handler leaves what is booked as it is, where it used to
  book the stock firmware. So a panic, a hard fault, the watchdog or
  any other reset of a reached build comes back to it, by the
  bootloader installing its file again. The first two seconds of a
  start, before the storage chip is up and the mark can be read, are
  covered by a token in memory that a reset leaves alone
  (`boot::kept`, `stay::early`): set when the image books itself
  again, it has the next start book this image from its first moment
  in place of the stock firmware. It counts starts as the mark does,
  so three starts in a row that fail early are followed by one that
  books stock again; it is taken away wherever the stock firmware is
  booked on purpose, and a loss of power wipes it, after which the
  first two seconds of one start lead to stock as before. The guard: the mark counts the
  starts in a row that did not settle, a start being settled after ten
  minutes or when the firmware is left in an orderly way (restart by
  button or page, switching off); at the start after three such, the
  mark is deleted and the watch returns to stock (`services::stay`).
  The ten minutes are also looked at while the Bluetooth link sleeps
  (at first they were not, and a watch lying dark settled only when
  something woke it: measured at 669 s; with the check in the
  sleeping loop, at 600.4 s, lying dark after a provoked panic).
  What is kept of a fault (`services::fault`, `boot::faults`): the
  panic's file and line, a hard fault's instruction and caller, an
  unexpected interrupt's number, in the last 256 bytes of the memory,
  which the linker leaves out; the next start writes a line "last run:
  ended in ..." to the log. The report byte in the return ticket says
  the kind of fault either way. For trying both: `tools/ota.sh panic`
  (`AT^W301PANIC`). Measured with it: the build marked as reached at
  the first handshake; at its next start the booking made 2.2 s after
  the start, before any PC; after the panic the watch came back to
  this firmware, the log said "last run: ended in a panic at
  src/services/update/server.rs:936", which is the line of that panic
  (so the record outlasts the bootloader's installing), and the start
  was counted as the second in a row. The most stack used rose from
  19 to 26 KB of 64 with it. A hang (built and measured 2026-12-01):
  the watchdog resets without a word, so the processor's system tick,
  every 1.1 s, looks whether the watchdog was fed since (`boot::hang`).
  Unfed for 15 s (the watchdog resets at 20, its task feeds every 2),
  the tick's handler notes the instruction the processor stood at and
  the caller's address, in the same corner of the memory; fed again
  after all, the note is wiped. The next start writes "last run:
  stopped feeding the watchdog; ... stood at ..., called from ...",
  and `tools/ota.sh where ADDR` names function and line from the
  image built last. Not seen by it: a hang with interrupts held off
  or inside an interrupt handler. For trying it: `tools/ota.sh hang`
  (`AT^W301HANG`, a loop without end). Measured with it: 0.3 s after
  the command the loop began; the next start was this firmware again
  (the token was this build's, start 2 in a row), its reset cause
  named the watchdog (RCC_CSR 0x24000613, so the flag outlasts the
  bootloader), and the log said "stopped feeding the watchdog; 15 s
  after the last time the processor stood at 0x0802c874", which
  `tools/ota.sh where` names as the `loop` of that command
  (src/services/update/server.rs:971). The caller's address named a
  place in the storage code: in a loop that calls nothing it is what
  the last call left behind (the log's flush), not a caller.

### Battery: what is spent where, and what was done about it

Measured on a worn day (see the row on low power): of 10 % of the
battery 6.7 went on the lit display (about 8 % an hour), 2.0 asleep
(0.19 % an hour) and 1.3 awake in the dark. Decided by the user on
2026-12-02 and built the same day:

- **Light sensor at rest while the display is dark.** Its state
  register goes back to 0, what it holds after the reset and before
  "ALS on", and to 2 again when the display is lit; the settings stay.
  The sister part's sheet gives 0.2 mA measuring against 0.003 mA at
  rest; what it is on this watch was not measured. The first value
  after lighting takes 400 ms as after a start, so the display lights
  at the brightness of the light it last saw and follows from there
  (before, the sensor was read in the dark too, every 5 s). Measured:
  the sensor took both commands each time the display went dark and
  was lit again.
- **Storage chip's sleep command: not built.** Its sheet gives the
  standby it enters by itself, 0.13 mA with the clock idle, and for
  sleep only upper limits in its settings register (`S_C_VCC` and
  `S_C_VCCQ` 0x08: 256 uA on each supply), which are above that
  standby. Sleep is there so that the host can switch off the
  memory's supply, and which pin does that here is not known. So
  nothing on paper says the command saves anything, and the log, the
  settings and the image live on that chip. Not looked at: stopping
  the card clock while the bus is idle (`PWRSAV`; our set-up leaves
  it running, and whether a card busy with a write needs it is not
  known). While the processor is stopped the clock stands anyway.
- **The log's diagnostics thinned.** The compass writes a line every
  10 s while it is on (it was every 500 ms); a heart report is written
  in full for the first 20 of a start or of a measurement by hand, and
  after that only when what it says of itself changes (it was the
  first 300); a message to the Apollo is written with its kind,
  sequence number and length, without its bytes.
- **What the lit display costs, measured with a test that is no
  longer in the firmware.** A command from the PC kept the display
  lit at one brightness (110 of 255) for a set time, and the
  battery's line in the log gave the drain. An hour each, lying
  still, off the wrist, nobody connected: a black picture 7.2 % an
  hour; the same with the display task going round 10 times a second
  where it goes round 1000 times, 5.9; the watch face 5.7; the face
  redrawn once a second only, 6.8. The voltage fell in the same
  order. The order makes no sense as a cost, so with a gauge of
  whole percent the cases cannot be told apart; together they are
  24 % in 4 h, about 6 % an hour lit, about 2 above the watch awake
  and dark (4.06). So neither going round less often nor sending
  less of a picture saves anything that shows by itself. Then, over
  two hours, the display dark and the Bluetooth link asleep but the
  processor not allowed to stop: 4.2 % an hour, the rate of the
  dark watch with the link awake. So the awake link costs nothing
  that shows; two thirds of the lit drain is the processor idling
  at 120 MHz without ever stopping, while the panel keeps its
  picture by itself.
- **Stopping with the display lit: tried, and taken out again.**
  What the trial found, for when it is built properly:
  - The stock app does it. Its routine before a stop (`0x080243FA`
    in B.70, called from the idle hook `0x080237C8`) looks whether
    the display controller and the DSI host have their clocks and
    whether the host's WISR says "busy" (bit 2); if so it logs
    "LTDC Transfering" and does not stop. Otherwise it switches the
    host's two interrupts off (WIER bits 0 and 1), suspends the
    blitter (`0x0804D402`), switches eight DMA channels and their
    interrupts off, and stops (Stop 2, PWR_CR1 LPMS = 2).
    Afterwards (`0x080245E0`): the whole clock set-up again
    (`0x0804DF18`), the interrupts and channels back, the blitter
    resumed. It does nothing to the host's PLL.
  - Our driver hands a picture over and `refresh_layers` returns
    while the frame is still on its way, for about 10 ms. A stop in
    that time damages the picture on the panel (shifted sideways
    and wrapped, or in place with wrong colours; filmed), without
    any flag raised. With the frame waited for and "busy" clear
    before each stop, three minutes ran without a damaged picture.
  - The HAL restores the system clock and the pixel clock (PLLSAI2)
    after a stop. The DSI host's own PLL loses its lock in a stop
    and had it again 1 to 2 ms after waking, each time. In the run
    without damage 2 ms were waited before and after that lock;
    whether those waits are needed was not tried.
  - The HAL stops only when nothing is due for 250 ms
    (`min_stop_pause`), so a task that looks every 66 ms, or a
    light sensor read every 250 ms, keeps the processor awake.
  - The touch controller's line PA0 as an interrupt ended a wait as
    the buttons' lines do.
  - Why it was taken out: it was built as a case of that test with
    a rhythm of its own (a look at the face every half second, then
    at each second of the clock), which is not how the watch runs,
    showed faults of its own (seconds of uneven length) and would
    have given a number that says nothing about use. The watch
    itself can only stop while lit once a page says when it needs
    its picture looked at again; today the display task looks at
    everything on every pass. That is a restructuring of the
    display side, to be laid down before anything is built.
- **A question over Bluetooth lit the display late** (seen by the
  user; in the log 2.3 to 6.9 s after the motor's pulses). The
  display task looks up a transfer by itself, and while dark it
  looks only every 10 s. The main task now ends that wait when a
  transfer or question begins or ends (`shared::nudge`). Seen by the
  user with it: the display lights with the pulses. An incoming
  call on a dark display has the same flaw and is not told yet.

## 5. Suggested order

Done so far: buttons (3.2), display pipeline and brightness (3.3), light
sensor and automatic brightness (3.4), touch positions and the first
gestures (3.1), real-time
clock with time zone (3.12), Bluetooth address from factory data (3.8),
Apollo start-up through time, name, setup status, screen status and
raise-to-wake, wear detection, single heart-rate measurement, vibration
pulses (3.5).

Decided 2026-11-22: bring what works up to the stock firmware's level
before adding new chips.

1. **Full speed underneath:** 120 MHz system clock (section 4), PSRAM
   timing (3.11), eMMC at 48 MHz on four data lines with multi-sector
   reads and writes (3.10): done.
2. **Display pipeline** (3.3): frames in step with the panel, two frame
   buffers, change tracking, blitter, text, a watch face, page changes
   under the finger: done. Left: the limit on drawing while a frame
   travels, and the shared page loop.
3. **Finish the half-done STM32 pieces:** the rest of touch (3.1: the
   gestures not covered, sleep, settings, underwater mode), upper button
   long press (3.2), clock backup file (3.12).
4. **Low power** (section 4): after that the watch can be worn.
5. Alongside: the remaining Apollo settings (3.5).
6. Then: audio (3.6), GPS, pairing, BLE, NFC.

## 6. Open questions

- What PF4 feeds (switched together with the touch reset).
- Why drawing while a frame travels disturbs the picture, and how the
  stock app avoids or lives with it (3.3).
- Whether the Apollo image that was read for the button logic is the
  version running in the watch (3.2).
- What SPI2 and the outputs PA4 and PB3 are used for (PB1 is the audio
  codec's supply enable on board revisions 1 and 3).
- Whether the device at 0x36 on I2C2 is the speaker amplifier, and which
  pins power or enable it and the NFC controller (neither answers on the
  bus as things are).
- The panel's driver IC (the commands fit several 454 x 454 AMOLED drivers).
- Whether OCTOSPI2 is really used: one reference exists in the stock app,
  but no clock selection for it and no flash chip strings.
- Format of the 279 MB resource file: worked out 2026-11-26 (notes,
  an extractor and contact sheets of all pictures are kept outside the
  repository). The stock user interface is TouchGFX. `stm32_res1.bin` is
  nothing but uncompressed pixels, 2768 pictures one after the other:
  1954 in RGB565 (two bytes a pixel, low byte first) and 814 in ARGB8888
  (blue, green, red, alpha; alpha not multiplied in). Its index is the
  TouchGFX bitmap table at the end of `stm32_res2.bin`: 20 bytes a
  picture (address 0x70000000 + offset in res1, width, height, the
  opaque rectangle, and the format in the top bits of two of its
  fields), found from the file's end by the count at offset 8.
  `stm32_res2.bin` starts with a magic word that must match the stock
  app's build, a CRC-32 over everything from 0x1000 on, and the count;
  the stock app copies it whole to PSRAM 0x60180000, and it also holds
  its compiled-in fonts, all its texts and its AT command table, with
  pointers into the app, so it belongs to one build of the stock app.
  A picture is found by its number, a constant in the stock code;
  there are no names. An animation is a run of consecutive pictures of
  one size (126 such runs) that the stock code steps through; no frame
  times are stored. The fonts with all of CJK are separate files
  (`packetA/font/OPPOSans_*_4bpp.bin`, TouchGFX binary fonts, 2 bits a
  pixel despite the name). Not worked out: frame times, which number
  belongs to which screen beyond the boot and charging animations.

## 7. Datasheet check (2026-11-23)

Each chip's feature list from its datasheet, set against what this
firmware uses. Sources: **sheet** = the manufacturer's datasheet from the
user's collection (ten sheets, kept outside the repository), read for
its feature pages and the sections named here, not cover to cover;
**research** = a web research pass over a sister part's datasheet or a
public driver, not read by me; **none** = no document.

Part names checked against the firmware texts: the Apollo's image names
BQ25618, LSM6DSO, AW8695, CW2015, SX932x, MMC5603, ICP101xx and MT6670;
the stock app names only "CS47L".

### On the STM32

| Chip | Source | What the sheet settles | Not used yet |
|---|---|---|---|
| STM32L4R9 | sheet (for the L4R5: same family without DSI) | Stop 2 with RTC 2.8 uA, Standby 125 nA, Shutdown 33 nA, 5 wake-up pins, 5 us wake from Stop | Sleep and Stop modes; RTC alarm and wake-up timer; internal temperature and battery-voltage ADC channels; GFXMMU (round-display frame storage: one frame could live in internal RAM; an idea, untested); random number generator; USB (not known whether the charging contacts carry data) |
| eMMC Kingston EMMC04G-M657-K03U | sheet | the part: its sector count 7,405,568 is the one measured. The sheet gives settings revision 8, measured is 7, so the fitted card is an earlier revision of it. Write cache 512 KB, off by default (`CACHE_CTRL` 0): no flush needed as long as nobody switches it on. Standby 0.13 mA; goes to low power by itself 50 ms after idle | sleep (CMD5), power-off notification (3.10); health report; background operations; TRIM. HS200 / HS400 need 1.8 V signalling and 8 lines |
| Bluetooth CYW20721 | sheet; host protocol from research (vendor header) | Bluetooth 5.1, classic and LE, LE 2M. DEV_WAKE and HOST_WAKE lines let chip and host sleep (our PB9 and PC7 fit these; not confirmed). One I2S / PCM port, shared: A2DP audio or call voice, not both at once. PDM microphone input. Lowest mode 0.4 uA, wake by pin | pairing, visibility, name; BLE advertising, connections, GATT; notifications (ANCS), media control; hands-free and audio streaming; battery level to the phone; sleep through the wake lines. Which protocol groups the chip's firmware implements is not known |
| Audio codec CS47L15 | sheet | the user's sheet is the CS47L15; the stock app says only "CS47L". Device ID 0x6370 in register 0 settles it on the watch. One DSP (150 MIPS) with always-on voice trigger and speaker protection; up to four microphones; headphone / earpiece and speaker outputs; three audio interfaces; SPI control; sleep mode 25 uW (DSP memory is lost in it) | everything |
| Speaker amplifier AW8896 | sheet (a scan; pages 1, 2, 18 to 26 read) | replaces the earlier guess of an NXP part. I2C 0x34 to 0x37 by two pins, 8-bit register address, 16-bit data: fits the unknown device at 0x36 on I2C2. I2S input (8 to 48 kHz), own boost converter, volume 0 to -96 dB, four programmable filters, clip control, receiver mode, reset pin, interrupt pin. Software reset: 0x55AA to the ID register | everything |
| Touch controller (TrueTouch) | research (drivers) | | power command on / sleep / standby and deep sleep; easy-wake gestures (double tap, tap, slides, palm); glove, stylus, proximity modes; more than one finger, pressure, contact size; self tests and recalibration; noise report; configuration read and write. Parameter numbers for water mode are not public |
| Light sensor STK31800 | Sensortek's product table (from the user) for the family STK318x0; registers from research on the sister part STK31862 | type "ALS + Flicker": 16-bit light value, no proximity, an interrupt output, supply 1.7 to 2.0 V, 6 pins. So flicker detection is a function of this part, which fits the sister part's FIFO and its integration times down to 192 us | flicker detection (FIFO, short integration); standby (3 uA against 200 uA measuring on the sister part); window interrupt with thresholds; saturation flag; wait time. Whether the interrupt pin is wired to the STM32 is not known (PG2, an unexplained interrupt input, is a candidate) |
| PSRAM | research (smaller Micron part) | | deep power-down, partial array refresh; synchronous burst; device ID register |
| Panel | research (RM69330 and SH8601 as candidates) | our start-up uses the page-select command 0xFE, which RM69330 has; reading 0x04 / 0xA1 would settle the driver IC | sleep in, deep standby; idle mode and partial mode (always-on face); high-brightness mode; read-back of ID, power state, self-diagnosis |
| NFC SN100T | none | | everything |

### Behind the Apollo

"Not used" here means: not reported to us by the Apollo, or not decoded.
What the Apollo itself does with each chip is mostly not read.

| Chip | Source | What the sheet settles | Not used yet |
|---|---|---|---|
| Apollo3 Blue | sheet | modes Sleep, Deep Sleep, Shutdown. It has a Bluetooth LE radio of its own; whether the watch uses it is not known. It has a reset pin (RSTN); measured here, the pulse on PG12 does not wake it from its sleep, so PG12 is probably not that pin | nothing for the host to use directly |
| Charger BQ25618 | sheet (one sheet for BQ25618 and BQ25619; they differ in switch resistance) | Ship mode: the battery switch opens, at once or after 10 to 15 s (`BATFET_DLY`); the charger plugged in or the QON input pulled low closes it again. QON held low for 8 to 12 s cuts the battery for at least 250 ms: a full power cycle without any firmware (can be switched off by `BATFET_RST_EN`). Whether a button is wired to QON is not known. No ADC: voltages come from the fuel gauge | charge state (pre-charge, fast, done), fault bits (watchdog, input, thermal, timer, battery, NTC), input and charge limits |
| Fuel gauge CW2015 | sheet | percent, cell voltage, remaining run time in minutes (13 bits, updated every second), low-battery alert at 0 to 31 % (default 3 %) with an interrupt pin, sleep mode under 1 uA (it restarts its estimate on waking) | remaining run time, alert threshold, sleep |
| Haptic driver AW8695 | sheet | 8 KB waveform memory, 4 KB FIFO for streaming, playback by memory, stream, three trigger pins or continuous drive; resonance (F0) detection and tracking; coil fault check by resistance; standby 8 uA, shutdown 0.2 uA | stored effects and sequencer, streaming, resonance calibration, diagnostics; we send plain pulses |
| LSM6DSO | sheet (for the LSM6DSOX; the X adds a machine-learning core) | step detector and counter, significant motion, tilt, free fall, wake-up, 6D / 4D orientation, tap and double tap, state machine, 9 KB FIFO, temperature | all of these; only the Apollo's raise-to-wake gesture is used. Which the Apollo uses or forwards is not read |
| MediaTek MT6670 | none public | the name is the Apollo's own (driver functions `MT6670_*`, "MTK library version", MediaTek heart-rate and stress algorithms in its image). Green, red and infrared LEDs and three ambient readings by its log texts | SpO2 (red and infrared), stress, continuous monitoring, raw data |
| MMC5603 | research (vendor sheet) | | all: field (compass), temperature, self test |
| ICP-101xx | research (vendor sheet) | | the choice among its four accuracy modes (the Apollo's choice is not read); it also gives temperature |
| SX932x | research (driver) | | proximity data per phase, body / table detection, doze and sleep modes; only the Apollo's worn / not worn is used |
| GPS AG3335 | research (related module's spec) | | everything: start modes, power modes, assistance data, rates |

Sheets still missing: touch controller, light sensor STK31800, panel or
its driver IC, PSRAM, NFC SN100T, MMC5603, ICP-101xx, SX932x, AG3335,
MT6670.

### Narrowing down the parts without a sheet

Three ways, none of which needs a datasheet:

1. **What the chip says about itself** (already in our log).
   - Touch controller, system information (decoded with the field
     layout of the public cyttsp5 driver, from memory): protocol version
     1.6, firmware 1.10, configuration version 0x24, bootloader 2.0,
     silicon ID 0x0B20229B, 8 x 8 electrodes over 35.6 mm, 454 x 454.
     Its description gives vendor 0x04B4 (Cypress). Protocol 1.x means
     the older command set (PIP1), not the file-based PIP2. The silicon
     ID has not been matched to a part number.
   - Light sensor: product ID 0x82.
2. **How the stock app uses it.**
   - Light sensor: the stock settings table writes registers 0x02,
     0x04, 0x05, 0x10, 0x4E, 0x6F, 0xA1, 0xA5 and 0x60 to 0x63. Those
     are the sister part STK31862's ALSCTRL1, INTCTRL1, WAIT, FLAG,
     GAINCTRL, ALSCTRL2, PDCTRL1, INTCTRL2 and its four FIFO registers,
     so that sheet's register map applies to our part. Read with it:
     both interrupts off (0x04 = 0, 0xA5 = 0), wait 0x40 (about 100 ms
     between measurements), no short integration (0x6F = 0), FIFO
     control 2. Registers 0xDB and 0xF6 are not in that sheet.
   - Panel: the start-up switches register pages with 0xFE (pages 1
     and 5), the scheme of Raydium's RM69xxx drivers.
   - NFC: the stock app names `sn100t_i2c_write` and also a firmware
     library `libpn548ad_fw.so`; the second name belongs to an older NXP
     family, so the part number wants checking on the chip itself.
3. **Asking.** The stock app answers factory queries over the same
   Bluetooth serial port we use; its answer texts include `^LCDID:`,
   `^TPVER:`, `^GETEMMC:`, `^GETRAM:`, `^PSRAM_STATUS_GET:`,
   `^APOLLOID:`, `^GPSVER:`, `^BATID:`, `^R_SUPPLIER:` and a device
   check (`AT^DEVCHECK=all`). Not tried: the exact query for each has
   to be read first, and the same list holds commands that write or
   reset (`^FTYRESET`, `^RESET_ALL`, `^SHIPMODE`, `^W_...`, `^SET_...`),
   which must not be sent. From our own firmware the panel's ID
   registers (0x04, 0xA1) and the PSRAM's ID register could be read
   directly.
