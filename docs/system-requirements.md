# System requirements (draft)

A draft for the user to correct. It says what the firmware has to do
and what it has to achieve; it says nothing about how. The design
comes after this is agreed, and is measured against it.

How to read it:

- Every line has a number, so it can be struck, changed or referred to.
- **Source** says where a line comes from: *user* (said in a session
  or kept as a standing rule), *plan* (`docs/hardware-plan.md`),
  *measured* (a number from the watch), *stock* (what the stock
  firmware does), *proposed* (my suggestion, not agreed).
- Where a target is the user's to set, the column says **to set** and
  no value is assumed. A suggestion, where there is one, is marked as
  such.
- "Today" describes the firmware as it runs now, for orientation. It
  is not a requirement.

## 1. What this is

1.1 An own firmware for the OnePlus Watch W301, written in Rust. Not a
rebuild of the stock firmware: the stock firmware is read where the
hardware needs it, and better ways are taken where there are any.
*(user)*

1.2 Every feature of every chip in the watch is to be covered, not a
subset. Leaving something out is the user's decision, each time.
*(user)*

1.3 The user develops it and wears it. It has to be a watch that can
be worn every day while it is being worked on. *(user, plan)*

1.4 The only way into the watch is Bluetooth: flashing, logs, files.
The debug port is not usable. *(user, measured)*

## 2. Functions

Status: **works**, **partly**, **not built**, as the plan and the code
have it today.

### 2.1 Time

| No | Function | Status | Source |
|---|---|---|---|
| F1 | Time and date, kept through restarts and firmware changes | works | plan |
| F2 | Time zone; clock set from a PC over Bluetooth | works | plan |
| F3 | Clock set from the phone | not built | proposed |
| F4 | Alarm clock, timer, stopwatch (the stock app has an alarm sound) | not built | stock; to decide |

### 2.2 Display and input

| No | Function | Status | Source |
|---|---|---|---|
| F10 | Watch face with time, date, battery, steps, heart rate | works | plan |
| F11 | Apps opened from a launcher; pages beside and over the face | works | plan |
| F12 | Touch: tap, long press, swipes in four directions, lists and wheels that run on | works | plan |
| F13 | Touch: the remaining gestures, underwater mode, the controller's settings | not built | plan |
| F14 | Two buttons with click, double click, long and very long press | works | plan |
| F15 | Display lit by a raised wrist, dark by a lowered one, a covering hand or a timer | works | plan |
| F16 | Brightness by hand in steps or following the room's light | works | plan |
| F17 | A face that stays visible, dimmed (the panel has modes for it) | not built | plan; to decide |
| F18 | More than one face to choose from; pages to arrange | not built | stock; to decide |

### 2.3 Body and movement

| No | Function | Status | Source |
|---|---|---|---|
| F20 | Steps, distance, energy, floors, active time of the day; the last seven days | works | plan |
| F21 | A daily goal in steps, with an alert when reached | works | plan |
| F22 | A reminder to move, within set hours | works | plan |
| F23 | Heart rate: measured by hand, monitored in the background, alert when high at rest | works | plan |
| F24 | Blood oxygen | not built | plan |
| F25 | Sleep, workouts, stress (whatever else the Apollo offers) | not built | plan; to find out |
| F26 | Worn or not worn | works | plan |
| F27 | Compass | works | plan |
| F28 | Air pressure, altitude, temperatures | works (shown as values) | plan |
| F29 | Position from the satellite receiver | works, without orbit data | plan |
| F30 | The wearer's body data given to the Apollo for distance and energy | works | plan |

### 2.4 Sound and vibration

| No | Function | Status | Source |
|---|---|---|---|
| F40 | Sounds from the speaker at set volumes; sounds for events | works | plan |
| F41 | Microphone: recording | works (2 s trial) | plan |
| F42 | Vibration pulses for presses, alerts, calls, questions | works | plan |
| F43 | Vibration effects beyond pulses | not built | plan |
| F44 | Quiet hours, in which alerts stay silent | works | plan |

### 2.5 Bluetooth

| No | Function | Status | Source |
|---|---|---|---|
| F50 | Pairing new devices; list of paired devices; removing one | works | plan |
| F51 | Phone calls: ring, answer, hang up, the call's sound on the watch | works | plan |
| F52 | Headphones: search, connect, let go | works | plan |
| F53 | Music stored on the watch, played to headphones; list, delete | works | plan |
| F54 | Messages and notifications from the phone | not built | plan |
| F55 | Bluetooth Low Energy, and with it a phone app | not built | plan |
| F56 | What the stock app does with the phone besides (camera remote, find phone, weather) | not built | stock; to decide |

### 2.6 PC link and service

| No | Function | Status | Source |
|---|---|---|---|
| F60 | A new firmware image sent over Bluetooth and installed | works | plan |
| F61 | The log pulled from the watch | works | plan |
| F62 | Files taken from and put on the watch | works | plan |
| F63 | Return to the stock firmware, from the watch and from the PC | works | plan |
| F64 | Every such request confirmed on the watch; key files warned about | works | user |

### 2.7 Power

| No | Function | Status | Source |
|---|---|---|---|
| F70 | Switch off, restart, from the watch | works | plan |
| F71 | Charging shown; battery percent; an estimate of the time left | works | plan |
| F72 | Warning when low; switching off by itself when empty | works | plan |
| F73 | Chips not in use switched off or asleep | partly | plan |

### 2.8 Hardware not served at all yet

| No | Function | Status | Source |
|---|---|---|---|
| F80 | NFC and its secure element | not built; chip does not answer | plan |
| F81 | The stock resource files (fonts, images) | not built; format unknown | plan |
| F82 | A second firmware slot holding a known-good image | not built | plan |
| F83 | The log UART | not used | plan |

### 2.9 Notifications

Today: seven kinds of alert (move, goal reached, high heart rate, two
battery warnings, empty, charging fault), kept in memory only, in a
list pulled up over the face. A new one opens that list. An alert
has a kind and a time; it cannot be dismissed, it belongs to nobody
and nothing can change it afterwards.

| No | Function | Status | Source |
|---|---|---|---|
| F90 | Every notification belongs to the app or part of the system that sent it | not built | user |
| F91 | The wearer can dismiss a notification | not built | user |
| F92 | The wearer can snooze a notification: it goes away and comes back later | not built | user |
| F93 | A tap on a notification opens the app that sent it | not built | user |
| F94 | The sender can change a notification it has sent | not built | user |
| F95 | The sender can take a notification back when its reason is gone | not built | user |
| F96 | A new notification shows itself over whatever is on the display, and vibrates or sounds unless quiet hours forbid it | works for today's alerts | plan |
| F97 | All notifications that are still open can be looked at in one list | works for today's alerts | plan |
| F98 | Notifications from the phone arrive in the same system, the phone's app as their sender | not built | user |

Decided by the user:

| No | Decision |
|---|---|
| F99 | Snooze: the wearer chooses the time from a short list of fixed times: 5 minutes, 15 minutes, 1 hour; no time to the minute. A button on the notification, or a swipe, opens a small screen to pick it |
| F100 | Notifications are lost at a restart. A sender whose reason still holds raises its notification again |
| F101 | Every notification that has not been dealt with is kept; the list scrolls. There is room for 256; when a 257th comes, the oldest goes |
| F102 | The sender says for each notification whether a newer one of the same subject replaces it (the reminder to move) or stands beside it (messages) |
| F103 | Every notification has a sender. A sender need not have a screen: such a notification (low battery) opens nothing and can only be dismissed. Which of dismiss, snooze and open a notification offers is the sender's to say |
| F104 | What needs an answer at once (a phone call, a question from a PC) is not a notification but a thing of its own, over whatever is shown. A call that was missed becomes a notification |

## 3. What it has to achieve

### 3.1 Battery

| No | Requirement | Today | Target | Source |
|---|---|---|---|---|
| Q1 | Drain while asleep (dark, nobody connected) | 0.19 % an hour | to set | measured |
| Q2 | Drain while awake and dark | 4.06 % an hour | to set | measured |
| Q3 | Drain while the display is lit | about 6 % an hour lying, about 8 on the wrist | to set | measured |
| Q4 | A worn day and night | 0.58 % an hour over 24 h, about a week | to set | measured |
| Q5 | With a phone connected | not measured | to set | plan |
| Q6 | For comparison: the stock firmware on the wrist | 3.4 % an hour | none | measured |

Suggestion for Q3: the processor stops whenever nothing is to be
done, lit or not, as the stock app does. By the measurements that
would take the lit drain from about 6 to about 2; not measured.

### 3.2 Reaction

| No | Requirement | Today | Target | Source |
|---|---|---|---|---|
| Q10 | A touch to the picture that answers it | not measured | to set | proposed |
| Q11 | A raised wrist or a button to a lit face | panel up in about 190 ms; the whole not measured | to set | measured |
| Q12 | A call, a question, an alert to the page and the vibration | question: at once; call on a dark display: up to 10 s | to set | measured, read |
| Q13 | The second on the face to the clock's second | within 66 ms | to set | read |
| Q14 | A moving picture (page slide, list) | in step with the panel; rate not measured | to set | plan |
| Q15 | No picture ever reaches the panel damaged | holds as long as the processor does not stop while lit | always | measured |

### 3.3 Never stranded

| No | Requirement | Today | Source |
|---|---|---|---|
| Q20 | Whatever image is on the watch, the watch can be reached over Bluetooth again or returns to the stock firmware by itself | return ticket booked at start; stock after 30 min without a PC; watchdog 20 s | user, measured |
| Q21 | A fault or a hang ends in a restart, never in a dead watch | yes, tried with a provoked panic and hang | measured |
| Q22 | An image under test must not put a chip into a state on a guess | rule | user |
| Q23 | An update that is interrupted or broken leaves a watch that starts | falls back to stock | plan |
| Q24 | Volume 0 (factory data) is never written | rule | plan |

### 3.4 Data

| No | Requirement | Today | Source |
|---|---|---|---|
| Q30 | Settings, pairings, day totals and the log survive a restart, a fault and an update | yes; pairings read back after writing | plan |
| Q31 | A write that fails is noticed and said | partly: failures are mostly logged and not acted on | read |
| Q32 | Nothing private in the log: no keys, no body data, addresses shortened | yes | user |
| Q33 | Nothing leaves the watch without a yes on the watch | yes | user |

### 3.5 Staying alive

| No | Requirement | Today | Source |
|---|---|---|---|
| Q40 | A chip that stops answering is brought back without a restart of the watch: Bluetooth, storage, touch, panel, light sensor, Apollo | built for all six; most paths never seen to run | plan |
| Q41 | What went wrong is in the log after the fact: fault, hang, reset cause, chip trouble | yes | measured |
| Q42 | The log can always be pulled, also after a fault | yes | measured |

### 3.6 The firmware itself

| No | Requirement | Today | Target | Source |
|---|---|---|---|---|
| Q50 | Logic that needs no hardware is tested on the PC | 160 tests; both task loops, storage, Bluetooth and the log are out of reach | to set | plan, read |
| Q51 | Every page can be drawn on the PC and looked at | most pages | all | user |
| Q52 | Stack use is known before an image goes on the watch | 26,728 of 65,536 bytes used at most | keep | measured |
| Q53 | Everything that belongs to one screen is in one file. A screen with sub-screens is a folder, and its sub-screens live in that folder. A screen reached from several places lives at the level they share. Adding a screen means adding that file or folder and one line in the list of screens; no other file changes. The same rule holds for every other kind of unit the design names | no | agreed | user |
| Q54 | One way for parts to tell each other things; one owner for each piece of hardware and of state | no | to set as rules | user |
| Q55 | No part grows without bound: a rule for the size of a file or unit | none; one file has 4,110 lines | to set | user |
| Q56 | Test and measurement code is never in the path the wearer uses | no: diagnostics are mixed into both loops | to set | user |
| Q57 | A measurement of the firmware measures the firmware in real use | rule | always | user |

## 4. What it is built on

These are given, not chosen.

| No | Fact | Source |
|---|---|---|
| C1 | One processor (STM32L4R9), one thread of execution; no memory allocated at run time | plan |
| C2 | The Apollo co-processor owns the motion sensors, heart sensor, wear detection, charger, gauge, vibration motor, satellite receiver, the lower button and switching off. All of it is reached through messages on one link | plan |
| C3 | The Bluetooth chip runs its own stack; it is told and asked over a serial line, which must sleep the way the chip expects | plan, measured |
| C4 | The panel keeps its picture in its own memory; a frame takes 10.4 ms to send and must not be cut short | measured |
| C5 | The processor may stop only when nothing is due for a quarter of a second (the library's limit, which can be set), and wakes on a line or the clock | read |
| C6 | Storage is one chip with four volumes; the stock bootloader and the stock firmware use the same volumes and files | plan |
| C7 | The stock bootloader starts first and cannot be changed; it sets the clock up afresh at each start and decides which image runs | plan, measured |
| C8 | The clock, a few backup registers and 256 bytes of memory survive a restart | plan |
| C9 | 64 KB of stack; frames live in the external memory | plan |
| C10 | Dependencies come from upstream, never copied into the repository; tools for reading the stock firmware stay outside it | user |

## 5. For the user to decide

1. Section 2: which of the lines marked "to decide" and "not built"
   belong to the watch, and in what order.
2. Section 3.1: the battery targets. A number of days for a worn
   watch is enough; the rest follows from it.
3. Section 3.2: the reaction targets, or "as fast as the stock
   firmware", which would have to be measured first.
4. Section 3.6: whether Q53 to Q57 say what is wanted, and the rule
   for Q55.
5. Anything missing. This list was put together from the plan and
   from what was said in the sessions; what was never said is not
   in it.
