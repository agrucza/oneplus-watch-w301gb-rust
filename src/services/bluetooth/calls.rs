//! Phone calls: the call the phone reports over the hands-free
//! connection is followed (`call`) and shown, and can be answered,
//! turned down and ended from the watch.
//!
//! The phone opens the hands-free connection by itself when it
//! connects (measured). Nothing is sent for a call but the wearer's
//! answer (0x0322) or hang-up (0x0327), as in the stock firmware
//! (0x080A96F6, 0x080A973C in B.70).
//!
//! The call's sound does not pass the processor. When the phone hands
//! it to the watch, the main loop has the audio driver set codec and
//! amplifier up for it (`voice`, `set_sound`); here the phone is told,
//! as the stock firmware does at that moment (0x08065722, 0x08064F30):
//! 0x032B, and the volume step (0x0320).
//!
//! Numbers stay out of the log.

use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_time::Instant;

use crate::bus;
use crate::drivers::cypress::Link;
use crate::logic::bluetooth::call::{self, Call, Seen, Stage, NUMBER_MAX};
use crate::log::Log;

/// The call, for the display task.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Now {
    pub stage: Stage,
    /// How long it has been on, in seconds.
    pub seconds: u32,
    pub number: [u8; NUMBER_MAX],
    pub number_len: u8,
    pub sound_here: bool,
    /// What became of that sound on the watch.
    pub sound: Sound,
}

/// What the watch does with a call's sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    /// Codec and amplifier are not up (yet).
    Off,
    /// The call is heard on the watch.
    On,
    /// They could not be brought up.
    Failed,
}

/// What is told about the call: a state on the bus, so the display
/// task is woken when a call comes in, changes or ends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Told {
    stage: Stage,
    /// When the call came on, in seconds since the start.
    since: u32,
    number: [u8; NUMBER_MAX],
    number_len: u8,
    sound_here: bool,
    sound: Sound,
}

static TOLD: bus::State<Told, 1> = bus::State::new(Told { stage: Stage::None, since: 0, number: [0; NUMBER_MAX], number_len: 0, sound_here: false, sound: Sound::Off });
/// What the wearer asked for on the call's page.
static ANSWER: AtomicBool = AtomicBool::new(false);
static HANG_UP: AtomicBool = AtomicBool::new(false);
/// The chip was set up afresh: it has no connection and no call.
static CHIP_FRESH: AtomicBool = AtomicBool::new(false);

/// The call there is, if any (the display task).
pub fn now() -> Option<Now> {
    let told = TOLD.get();
    if told.stage == Stage::None {
        return None;
    }
    let seconds = if told.stage == Stage::Active { (Instant::now().as_secs() as u32).saturating_sub(told.since) } else { 0 };
    Some(Now { stage: told.stage, seconds, number: told.number, number_len: told.number_len, sound_here: told.sound_here, sound: told.sound })
}

/// For the task that shows the call: a reader that is woken when what
/// is told about it changes.
pub fn watch() -> Option<bus::Watcher<Told, 1>> {
    TOLD.watch()
}

/// Say what became of the call's sound on the watch (the main loop).
pub fn set_sound(sound: Sound) {
    let told = TOLD.get();
    if told.sound != sound {
        TOLD.set(Told { sound, ..told });
        crate::hal::wake::nudge();
    }
}

/// Answer the call that comes in (the display task).
pub fn answer() {
    ANSWER.store(true, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// End the call, or turn down the one that comes in (the display task).
pub fn hang_up() {
    HANG_UP.store(true, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// The chip has been set up afresh.
pub fn chip_set_up() {
    CHIP_FRESH.store(true, Ordering::Relaxed);
}

pub struct Calls {
    call: Call,
    /// The phone is still to be told that the sound has come here.
    tell: bool,
}

impl Calls {
    pub const fn new() -> Self {
        Self { call: Call::new(), tell: false }
    }

    /// True while a call comes in and is neither answered nor gone.
    pub fn incoming(&self) -> bool {
        self.call.stage == Stage::Incoming
    }

    /// The sound the phone sends to the watch, if it does: whether it
    /// is at 16 kHz, and the volume step.
    pub fn voice(&self) -> Option<(bool, u8)> {
        self.call.sound_here.then_some((self.call.wide, self.call.level))
    }

    /// Hand what changed to the display task.
    fn publish(&self, before: &Call) {
        let told = TOLD.get();
        let since = if self.call.stage != before.stage && self.call.stage == Stage::Active { Instant::now().as_secs() as u32 } else { told.since };
        TOLD.set(Told { stage: self.call.stage, since, number: self.call.number, number_len: self.call.number_len, sound_here: self.call.sound_here, sound: told.sound });
        if self.call != *before {
            crate::hal::wake::nudge();
        }
    }

    /// Take a packet from the chip if it belongs to the hands-free
    /// connection. Neither the phone's address nor a number is logged.
    pub fn event(&mut self, opcode: u16, payload: &[u8], log: &mut Log) -> bool {
        let before = self.call;
        let Some(seen) = self.call.event(opcode, payload) else {
            return false;
        };
        let line = log.stamp();
        let _ = match seen {
            Seen::Connection(handle) => writeln!(line, "calls: the phone's hands-free connection, handle {:02x} {:02x} (packet {:#06x})", handle[0], handle[1], opcode),
            Seen::NotOpened(status) => writeln!(line, "calls: the hands-free connection was not opened, status {}", status),
            Seen::Closed => writeln!(line, "calls: the hands-free connection is closed"),
            Seen::OtherClosed(handle) => writeln!(line, "calls: a close for handle {:02x} {:02x}, which is not the phone's connection; nothing changes", handle[0], handle[1]),
            Seen::SoundOpen => writeln!(line, "calls: the phone sends the call's sound to the watch"),
            Seen::Volume(level) => writeln!(line, "calls: the phone sets the call's volume step to {}", level),
            Seen::SoundClosed => writeln!(line, "calls: the phone no longer sends the call's sound to the watch"),
            Seen::WideBand(wide) => writeln!(line, "calls: sound would be {}", if wide == 1 { "wide-band (16 kHz)" } else { "narrow-band (8 kHz)" }),
            Seen::Dialled => writeln!(line, "calls: packet 0x0318 (seen when a call is dialled on the phone)"),
            Seen::Active => writeln!(line, "calls: a call is on{}", if before.stage == Stage::Active { " (said again)" } else if before.stage == Stage::Incoming { ", the one that came in" } else { "" }),
            Seen::NoCall => writeln!(line, "calls: no call (0x0310); it was {:?}", before.stage),
            Seen::Ended => writeln!(line, "calls: the call has ended; it was {:?}", before.stage),
            Seen::Waiting => writeln!(line, "calls: a second call waits; nothing is done about it"),
            Seen::Number(len) => writeln!(line, "calls: a call comes in, {} bytes, number of {} characters{}", payload.len(), len, if before.stage == Stage::None { "" } else { "; not new" }),
            Seen::Indicator(indicator, value) => writeln!(line, "calls: the phone's indicator {} is {}", indicator, value),
            Seen::Short => writeln!(line, "calls: packet {:#06x} of {} bytes, too short", opcode, payload.len()),
        };
        if self.call.sound_here && !before.sound_here {
            self.tell = true;
        }
        self.publish(&before);
        true
    }

    /// Send what is owed to the chip. Called by the main loop every
    /// pass. True if the chip has been set up afresh since the last
    /// call, for the unit that keeps the link to the phone
    /// (`services::bluetooth::reconnect`).
    pub async fn poll(&mut self, link: &mut Link, log: &mut Log) -> bool {
        let fresh = CHIP_FRESH.swap(false, Ordering::Relaxed);
        if fresh {
            let before = self.call;
            self.call = Call::new();
            self.tell = false;
            self.publish(&before);
        }
        if self.tell && link.is_open() {
            self.tell = false;
            if let (Some(handle), true) = (self.call.handle, self.call.sound_here) {
                let sent = link.send(call::CMD_SOUND_HERE, &[handle[0], handle[1], 1, 0]).await && link.send(call::CMD_VOLUME, &[handle[0], handle[1], self.call.level, 0]).await;
                let _ = writeln!(log.stamp(), "calls: the phone is told that the sound is here, and volume step {}: {}", self.call.level, if sent { "sent" } else { "NOT sent" });
            }
        }
        let answer = ANSWER.swap(false, Ordering::Relaxed);
        let hang_up = HANG_UP.swap(false, Ordering::Relaxed);
        if !(answer || hang_up) || !link.is_open() {
            return fresh;
        }
        let Some(handle) = self.call.handle else {
            let _ = writeln!(log.stamp(), "calls: nothing sent, there is no hands-free connection");
            return fresh;
        };
        let payload = [handle[0], handle[1], 0, 0];
        // A tap that came after the call was gone is dropped.
        if hang_up && self.call.stage != Stage::None {
            let sent = link.send(call::CMD_HANG_UP, &payload).await;
            let _ = writeln!(log.stamp(), "calls: {} from the watch: {}", if self.call.stage == Stage::Incoming { "turned down" } else { "hung up" }, if sent { "sent" } else { "NOT sent" });
        } else if answer && self.call.stage == Stage::Incoming {
            let sent = link.send(call::CMD_ANSWER, &payload).await;
            let _ = writeln!(log.stamp(), "calls: answered from the watch: {}", if sent { "sent" } else { "NOT sent" });
        }
        let _ = log.flush();
        fresh
    }
}
