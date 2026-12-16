# System design (draft)

A draft for the user to correct. Nothing of it is built. It answers
`docs/system-requirements.md`; numbers like Q54 or F90 point there.
What the firmware looks like today is in section 12, from three
surveys of the source; the design is not derived from that state, it
is measured against the requirements, and section 12 says what has to
move.

Each choice that is the user's is marked **Decision Dn** and listed
again in section 14. Where something is not known, it says so.

## 1. The idea in one page

The firmware is a set of **units**. A unit has one subject, its own
state, and is the only owner of whatever it owns: a chip, a file, a
list. Units do not call each other and do not look into each other.
They talk through one **bus**, in three kinds of message:

- a **state**: the latest value of something, which anyone may read
  and be woken for when it changes ("the battery is at 43 %");
- an **event**: something that happened, for whoever cares ("the
  upper button was clicked");
- a **command**: a request to the one unit that owns the thing ("play
  this sound").

Nothing runs "once per pass". A unit waits for a message, an
interrupt of its own chip, or a time it has set itself. When every
unit is waiting, the processor stops; that is the whole power model,
and it needs no special mode for a lit or a dark display.

Units come in two halves of the tree: `system` (everything that is
not on the display) and `ui` (everything that is). Below them are
the drivers, one per chip, and pure logic that runs on the PC as well.

## 2. Layers

```
ui        system          what the watch does
   \      /
    bus                   the messages: the only thing ui and system share
     |
  drivers                 one chip each, as an object somebody owns
     |
    hal                   the STM32's own peripherals
     |
   boot                   start, faults, watchdog, the way back to stock

logic                     rules and formats that several layers use.
                          It uses nothing, so every layer above may
                          use it.
log                       the log's buffer: written from every layer
```

Rules, checked by a tool (section 11):

- A layer uses only layers below it. `ui` and `system` never use
  each other.
- A driver is an object. It has no global variables, and exactly one
  unit holds it. The same for the clock, the storage chip, the
  display link and the external memory, which have no owner today.
- `logic` uses nothing but the core library: no chip, no task, no
  global. Only what several layers use is there; a rule or format
  with one user lives beside that user, under its topic, and is
  tested on the PC from there (`tools/host`).
- The log's *buffer* is at the bottom, so that every layer can write
  a line. Getting the buffer to the storage chip is a unit's job.

**Decision D1.** Today's `services` holds three different things:
pure logic, stateful parts that own files or talk over Bluetooth, and
tools for drawing. Proposed: the pure ones become `logic`, the others
move into `system` and `ui`, and the name `services` goes. The
alternative is to keep the name for the pure half.

Done: `services` is gone. Its units are under `system` under the
names of this design where it had one (`bluetooth/`, `clock.rs`) and
in a folder of their own where there are several files to a topic
(`storage/`, `bluetooth/pc/`). What they still keep in globals, and
what the display task takes from them directly, is on the list of
`tools/structure.py`.

## 3. The bus

One module, `src/bus/`, defines every message. It is the vocabulary
of the firmware: to see what the watch can say to itself, read that
folder.

| Kind | Meaning | Delivery | Built on |
|---|---|---|---|
| State | The latest value of one thing. One unit writes it; any may read it and wait for a change | a reader always gets the newest; intermediate values may be skipped | the library's `Watch` |
| Event | Something happened | every subscriber gets every one, in order; a subscriber that falls behind is told how many it missed | the library's publish-and-subscribe channel |
| Command | A request to the unit that owns the thing, with an answer where one is needed | queued for that one unit | the library's channel |

Both library types exist in the version the firmware is pinned to
(checked).

Rules:

- **No other way.** No flag in a global that another task looks up,
  no function of one unit called by another. Today there are about
  thirty such flags and four styles of request.
- **A state has one writer.** Who writes which state is said where
  the state is declared.
- **A message names what happened or what is wanted, not who should
  react.** "The call ended", not "tell the display to go back".
- **Telling wakes.** Sending any message wakes whoever waits for it.
  A reader never has to look again to find out.

What goes over it, as a first list (the full one is written when the
units are):

- States: sensor readings; battery and charging; the clock's setting;
  settings; display lit or dark; which screen is shown and what it
  needs; Bluetooth: chip up or down, connected devices, pairing
  stage, search results, call, player; the sound that plays; the
  transfer in progress; the open notifications; each chip's health.
- Events: button presses; wrist gestures; the second; a chip
  restarted; an alert condition (goal reached, sitting long); the
  wearer's answer to a question.
- Commands: to the Apollo unit (vibrate, measure, switch a sensor);
  to Bluetooth (pair, connect, answer, play); to audio; to storage
  (read, write, append); to notifications (post, change, take back);
  to the display (open a screen); to power (off, restart).

## 4. Tasks

One processor, one thread. A task is a unit, or a group of units,
that waits by itself. Proposed:

| Task | Owns | Waits for |
|---|---|---|
| `apollo` | the Apollo link | its request line, commands, its own timers |
| `bluetooth` | the Bluetooth chip's line, and the protocols that share it: the PC's commands, pairing, search, the link to the phone, calls, music, tones | bytes from the chip, the chip's wake line, commands, deadlines |
| `storage` | the storage chip and the file system | commands |
| `audio` | codec, amplifier, the sound port | commands, the port |
| `display` | panel, display link, touch controller | touch, messages for the shown screen, the second if wanted, frame times |
| `system` | nothing of hardware; runs the units that only decide: input, power, notifications, health, settings, clock, recovery, log | messages, their deadlines |
| `light` | the light sensor | display lit, its interval |
| `watchdog` | the watchdog | its interval |

A unit that only reacts to messages is a plain value with a function
"here is a message, what do you do": no task of its own, no hardware,
and therefore testable on the PC by feeding it messages (Q50). The
tasks that own a chip are kept thin: they turn the chip's doings into
messages and commands into the chip's doings.

**The long stretch.** Tasks take turns; one that is working is not
interrupted. Today drawing a whole page takes over 100 ms in one
stretch, and a lock (`turn`) keeps that and an exchange with the
Apollo apart, which also makes the Apollo wait for a panel coming up.
Two ways out:

- *(a)* a rule: no stretch of work longer than a set time without
  waiting; drawing a page is done in pieces. The longest stretch is
  measured and logged.
- *(b)* a second, higher level of execution for the links to the
  Apollo and the Bluetooth chip, which then interrupt drawing. The
  library offers it.

Found while building (it changes this decision): the reason for the
lock is written in the code. The Apollo's exchange ends with a line
that must drop as soon as the last byte has moved; left up for
milliseconds, the Apollo takes it for the next block. No piece of
drawing is that short, so (a) cannot replace the lock, and (b) is
more than is needed. What fits is a third way: the line is dropped
in the interrupt that ends the transfer, as the frame's start already
is. Built in two steps (the interrupts, then the lock taken out);
not yet tried on the watch.

**Decision D2.** Proposed before that finding: (a), because with one level nothing ever
runs in the middle of anything else, which keeps every unit simple;
(b) stays as the way out if a link turns out to need answers faster
than (a) can promise. How fast the Apollo's exchange has to be
answered is not known to me and has to be measured before this is
final.

**Storage blocks.** Every access to the storage chip waits with the
processor spinning: nothing else runs, for up to seconds by the
code's own limits. With storage as a unit of its own the callers no
longer block each other's logic, but the processor is still held.
For Q10 and Q14 that has to end: the driver has to wait the way the
other drivers do. That is a change to one driver, late in the order
of work, and until then long writes are done when the display is
dark.

## 5. Time

- There is no pass. A unit that needs to act at a time sets that time
  and waits for it.
- **The second** comes from the clock's alarm as an event, and only
  while somebody has asked for it (the face, a running call). It
  also ends a stop of the processor.
- A time-out is a timer beside the wait it guards, not a counter that
  is looked at.
- Looking again and again is allowed only where a chip offers no
  signal, and then the unit says how often and why.
- Every waiting time has a name and stands at the top of its unit.

## 6. Power

- **The processor** stops whenever all tasks wait. A unit whose
  hardware cannot stand a stop at the moment holds a "stay awake"
  for exactly that time: a frame on its way to the panel (the stock
  app's rule), an exchange with the Apollo, the Bluetooth line while
  open, sound running, a write to storage. No unit decides for
  another; there is no central list of conditions.
- **Each chip** is switched by its owner, on demand. Demand is a
  state on the bus: the shown screen needs the compass; the display
  is lit, so the light sensor measures; nobody is connected and
  nothing is wanted, so the Bluetooth line sleeps. The owner reads
  the demand; nobody reaches into a chip.
- The states of the whole watch (asleep, awake and dark, lit) are
  what results, not something that is set.
- Q1 to Q5 are measured with the watch in use (Q57).

## 7. When something fails

- A driver answers with what went wrong, not with yes or no.
- The owner of a chip brings it back. How often it tries and how long
  it waits in between is one shared rule, used by all owners; today
  six chips have six sets of rules in three layers.
- Each chip's health is a state on the bus. One unit writes it to the
  log, and raises a notification where the wearer should know.
- A write to storage that fails is reported to whoever asked (Q31).
- Faults, hangs, the watchdog and the way back to stock stay as they
  are in `boot`; they work and were tried.
- **Never stranded (Q20):** the path "Bluetooth chip, PC's commands,
  storage, install" is the part that must work in every image. It is
  kept free of everything else: no unit outside it can hold it up
  for longer than the rule of D2 allows, and the watchdog covers the
  rest.

## 8. Storage and data

- One unit owns the storage chip. Everything else asks it; requests
  are served one after the other, so two users can no longer have
  different pictures of the file system.
- Every file has one owner among the units, which alone knows its
  format: settings, day totals, pairings, the log, music, the update
  package, the mark that an image was reached.
- A unit that keeps data says when it is written (on change, at an
  interval, before a restart) and gets told if that failed.
- The factory volume is refused by the storage unit itself (Q24).

## 9. The log and diagnostics

- A log line can be written from anywhere and costs no waiting. One
  unit carries the buffer to the file: when things are quiet, before
  a restart, on request.
- **Diagnostics are a unit, not lines inside the others** (Q56). It
  listens on the bus and reads counters that units offer, and writes
  its summaries. Switching it off changes nothing in what the watch
  does. No unit carries fields that exist only to be measured.
- Nothing is built into the firmware to test it in a way the wearer's
  use does not take (Q57).

## 10. The display side

Agreed with the user so far: `mod.rs` as a screen's main file,
sub-screens in their parent's folder, three kinds of shared things.

- **A screen** is a unit with one interface: it is given a message,
  says what it wants next, and draws. What it may want: the second,
  frames while it moves by itself, the Bluetooth line awake, a
  longer time lit, and which states on the bus concern it.
- **The display task** knows that interface and no screen by name.
  It waits for touch, for the messages the shown screen asked for,
  and for the times it asked for; hands them over; presents what was
  drawn. It also owns what belongs to no screen: moves between
  screens, brightness, the switch-off time.
- **Widgets:** parts of a picture. **Dialogs:** a screen another
  screen opens to get an answer (yes or no, a time, a snooze).
  **Overlays:** a screen the system puts up over whatever is shown
  (a call, a question from a PC, a new notification).
- A screen never touches a chip or another screen. What it wants
  from the system it sends as a command.

**Notifications (F90 to F104).** The list of open notifications is a
unit in `system`: senders post, change and take back by command; the
list is a state on the bus. Room for 256; the oldest goes. In `ui`
there are three things: the list as a screen, the arrival as an
overlay, the snooze times (5 minutes, 15 minutes, 1 hour) as a
dialog. Senders are one list in `bus`; a sender says per
notification whether a newer one replaces it, and which of dismiss,
snooze and open it offers. A call or a PC's question is an overlay
of its own; a missed call becomes a notification.

## 11. The tree, and the rules that keep it

```
src/
  main.rs               start: bring the board up, hand each chip to
                        its owner, start the tasks
  bus/                  states, events, commands; the list of senders
  boot/  hal/           as today, with an owner for every peripheral
  drivers/              one chip each, an object, no globals
  logic/                formats and rules that several layers use
  system/
    apollo.rs           the co-processor: readings in, commands out
    bluetooth/
      mod.rs            the chip's line and its sleep
      pc.rs             the PC's commands: update, files, time
      pairing.rs  search.rs  calls.rs  music.rs  tones.rs
      reconnect.rs      which device is the phone, and asking it back
    storage.rs
    audio.rs
    light.rs
    input.rs            buttons and what they mean
    power.rs            off, restart, battery warnings, empty
    health.rs           heart, day totals, goals, reminders
    notifications.rs
    settings.rs
    clock.rs
    update.rs           installing, the way back to stock
    recovery.rs         the shared rule for bringing a chip back
    log.rs
    diagnostics.rs
  ui/
    display/            the display task: the loop, input, wishes, picture, light
    screen.rs           the interface
    widgets/  dialogs/  overlays/
    screens/
      face/  status/  settings/  launcher.rs  quick.rs
      notifications.rs  activity.rs  compass.rs  gps.rs
      music.rs  sounds.rs  power.rs
```

The units under `system` are a first cut from what the main loop
does today (29 jobs by the survey); their exact borders are settled
when each is written.

**Where the tree stands (2026-12-06).** Read against the tree above,
file by file:

```
src/system/
  main_loop.rs              still the one loop; the Apollo's part has
                            no file of its own yet
  bluetooth/
    mod.rs                  the chip's set-up
    link_care.rs            the chip's line, its sleep, its recovery
    pc/                     the PC's commands: server.rs, serial.rs,
                            files.rs, package.rs, progress.rs
    reconnect/              the phone's link: mod.rs, rule.rs,
                            phone_file.rs
    pairing.rs  search.rs  calls.rs  music.rs  playlist.rs  tone.rs
  storage/
    mod.rs                  the filesystem
    own_files.rs            the firmware's small files, read and written
    settings_file.rs  days_file.rs  factory_file.rs  log_file.rs
    emmc_speed.rs
  audio.rs                  what may be heard, and when
  audio/                    chain.rs (codec, amplifier and port as one),
                            player.rs (the task at the port), files.rs
  light.rs  i2c2_parts.rs
  input.rs                  the buttons, with input/presses.rs (click, long)
                            and input/bindings.rs (which does what)
  power.rs  battery.rs  battery_life.rs
  heart.rs  days.rs         "health" above, in two
  alert.rs                  "notifications" above; the list itself is
                            still the alerts screen's
  clock.rs  clock_file.rs  stay.rs  leave.rs  housekeeping.rs
src/boot/
  fault_record.rs           what is kept of a fault, beside faults.rs
                            and hang.rs that write it
src/logic/                  only what several layers use:
  settings.rs  apps.rs  page.rs  action.rs  readings.rs  days.rs
  date_time.rs  heart.rs  alert.rs  touch.rs  transfer.rs
  stay.rs  text.rs  checksum.rs  font.rs  font_data.rs
  audio/  bluetooth/        sounds and wav; call, inquiry, pair_table
src/ui/
  display/                  with changes.rs (what to repaint) and
                            auto_brightness.rs
  screen.rs  widgets/  dialogs/  overlays/
  gestures.rs  motion.rs  pages.rs  theme.rs
  screens/
    face/  bluetooth/  status.rs  settings.rs  launcher.rs  quick.rs
    alerts.rs  activity.rs  compass.rs  gps.rs  music.rs  sounds.rs
    power.rs  placeholders.rs
```

Not there yet, of the tree above: `apollo.rs`, `settings.rs`,
`update.rs`, `recovery.rs`, `log.rs`, `diagnostics.rs` as units of
their own. Restart and the way back to stock are `system/leave.rs`,
which the display is handed at the start (`ui::display::Calls`), as it
is the clock: the power page has to lead out even if the main task
hangs, so it does not ask over the bus. `src/start.rs` stands above all
layers and hands every chip to its owner. No layer uses one it may
not any more; two single files may use more than their layer, with the
reason beside them in `tools/structure.py`: `bus/mod.rs` the signal
that wakes the main task (`hal::wake`), and `ui/display/mod.rs` the
panel and the touch controller, which the display task owns.
Names that were found wanting and are left for a decision: 
`logic/transfer.rs` (most of what it names are questions to the
wearer, not transfers), `system/bluetooth/playlist.rs` (also the arithmetic of
sending a file in pieces), `bluetooth/search.rs` (also the audio
connection), `bluetooth/tone.rs` (a sound sent to headphones),
`drivers/canvas.rs` and `drivers/touch_report.rs` (no chips), and
the folder name `logic` itself, which says "no hardware" where the
reason a file is there is "several layers use it".

Rules a tool checks before an image is built (an extension of
`tools/check.sh`):

1. The layer rule of section 2, from each file's imports.
2. No global variable outside `bus`, `boot` and the few places a
   driver needs one for an interrupt; each of those is listed.
3. A limit on the length of a file (Q55). **Decision D3:** the
   number. Proposed: 500 lines, with generated data and tables
   excepted by name.
4. Every screen and every unit appears in exactly one list.
5. No test or measuring switch in a unit other than `diagnostics`.

A rule that is only written down was what the old tree had too
(`main.rs` states a layering the code does not keep). So: a rule
without a check does not count as a rule.

## 12. Today, and what has to move

From three surveys of the source. They were made by helpers and are
not verified line by line.

| Today | In this design |
|---|---|
| Three tasks. The main one has 29 jobs in one function that share dozens of variables | section 4: a task per owner of a chip, the rest as units |
| About 30 flags set by one task and looked up by the other; three ways from main to display, four from display to main; two different "wake up" signals, of which services use only the one that wakes the main task | section 3: one bus |
| Storage, clock, display link and external memory are free functions with globals, callable from anywhere; the app calls the hardware layer in about 35 places | section 2: every peripheral has an owner |
| Five parts of Bluetooth are half an object in the main task, half globals for the display | units in `system/bluetooth`, their state on the bus |
| Everything "once per pass"; the pass is as long as the Bluetooth receive wait (20, 30 or 200 ms) | section 5 |
| The processor may stop in one place, under one long condition | section 6 |
| Storage has no lock; it works because every call blocks the processor | sections 4 and 8 |
| Six chips, six sets of recovery rules, in three layers | section 7 |
| Drivers import the log service; boot uses two services; the panel driver and the canvas depend on each other | section 2 |
| Diagnostics inside both loops and inside the screen's state | section 9 |
| A screen spread over four places | section 10 |
| 160 tests; both loops, storage, Bluetooth and the log out of reach | units that only take messages are tested on the PC |
| About 570 constants, time-outs spread over ten files | section 5: named, at the top of their unit |

What stays as it is: how each chip is brought up and talked to; boot,
faults, watchdog and the way back to stock; the pure logic and its
tests; the screens' drawing.

## 13. Order of work

Each step leaves a watch that works and can be flashed. The old and
the new run side by side while a step is under way; what a step
replaces is deleted in that step, not later.

1. The checks of section 11, switched on rule by rule as the tree
   comes to keep them.
2. The bus, empty; and the bottom put right: drivers without
   services, an owner for clock, storage, display link and memory.
3. One unit taken out of the main loop, complete, for the user to
   judge the shape on real code. Proposed: the Apollo, since most
   others depend on what it says.
4. The other owners of chips: Bluetooth with its protocols, storage,
   audio, light.
5. The deciding units, out of what is left of the main loop, until
   the loop is gone.
6. The display side: the interface, two screens to judge, the rest,
   the old screen struct deleted.
7. Notifications.
8. Storage that does not hold the processor.
9. The second from the clock, and the processor stopping whenever
   nothing is to be done. The battery targets are measured here.

**Decision D4.** This order puts the system before the display. The
other way round gives something to look at sooner but builds the
screens against flags that are about to go.

## 14. Decisions for the user

| No | Question | Proposed |
|---|---|---|
| D1 | What becomes of `services` | the pure parts become `logic`; the rest moves into `system` and `ui`; the name goes |
| D2 | Long stretches of work: a rule with pieces, or a second level of execution | the rule; the second level only if a link needs it |
| D3 | The limit on a file's length | 500 lines |
| D4 | System first, or display first | system first |
| D5 | The list of tasks in section 4 | as listed |
| D6 | Is one bus with three kinds of message the "one way" Q54 asks for | yes |

## 15. What I do not know

- How fast the Apollo and the Bluetooth chip need their answers. It
  decides D2.
- How much memory eight tasks need. Each keeps what it has in hand
  while it waits; today's three use 26,728 of 65,536 bytes of stack
  at most, but that number says nothing about more tasks. To be
  measured with the first units.
- Whether the storage driver can wait without holding the processor
  with reasonable effort. Not looked at.
- Whether every place that looks again and again today can be given
  a signal. The survey lists the display link and the Apollo's
  exchange as places that look every 100 to 200 microseconds.
- The units' exact borders. Section 11 is a first cut.
