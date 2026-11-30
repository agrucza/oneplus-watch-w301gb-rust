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

use core::cell::RefCell;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::Instant;

use crate::drivers::cypress::Link;
use crate::services::call::{self, Call, Seen, Stage, NUMBER_MAX};
use crate::services::log::Log;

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

static STAGE: AtomicU8 = AtomicU8::new(0);
static SOUND_HERE: AtomicBool = AtomicBool::new(false);
/// When the call came on, in seconds since the start.
static SINCE: AtomicU32 = AtomicU32::new(0);
static NUMBER: Mutex<CriticalSectionRawMutex, RefCell<([u8; NUMBER_MAX], u8)>> = Mutex::new(RefCell::new(([0; NUMBER_MAX], 0)));
static SOUND: AtomicU8 = AtomicU8::new(0);
/// What the wearer asked for on the call's page.
static ANSWER: AtomicBool = AtomicBool::new(false);
static HANG_UP: AtomicBool = AtomicBool::new(false);
/// The chip was set up afresh: it has no connection and no call.
static CHIP_FRESH: AtomicBool = AtomicBool::new(false);

/// The call there is, if any (the display task).
pub fn now() -> Option<Now> {
    let stage = match STAGE.load(Ordering::Relaxed) {
        1 => Stage::Incoming,
        2 => Stage::Active,
        _ => return None,
    };
    let (number, number_len) = NUMBER.lock(|number| *number.borrow());
    let seconds = if stage == Stage::Active { (Instant::now().as_secs() as u32).saturating_sub(SINCE.load(Ordering::Relaxed)) } else { 0 };
    let sound = match SOUND.load(Ordering::Relaxed) {
        1 => Sound::On,
        2 => Sound::Failed,
        _ => Sound::Off,
    };
    Some(Now { stage, seconds, number, number_len, sound_here: SOUND_HERE.load(Ordering::Relaxed), sound })
}

/// Say what became of the call's sound on the watch (the main loop).
pub fn set_sound(sound: Sound) {
    if SOUND.swap(sound as u8, Ordering::Relaxed) != sound as u8 {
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
        if self.call.stage != before.stage && self.call.stage == Stage::Active {
            SINCE.store(Instant::now().as_secs() as u32, Ordering::Relaxed);
        }
        NUMBER.lock(|number| *number.borrow_mut() = (self.call.number, self.call.number_len));
        SOUND_HERE.store(self.call.sound_here, Ordering::Relaxed);
        STAGE.store(self.call.stage as u8, Ordering::Relaxed);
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

    /// Send what is owed to the chip. Called by the main loop every pass.
    pub async fn poll(&mut self, link: &mut Link, log: &mut Log) {
        if CHIP_FRESH.swap(false, Ordering::Relaxed) {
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
            return;
        }
        let Some(handle) = self.call.handle else {
            let _ = writeln!(log.stamp(), "calls: nothing sent, there is no hands-free connection");
            return;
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
    }
}
