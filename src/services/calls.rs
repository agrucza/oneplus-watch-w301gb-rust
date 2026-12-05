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
//! The phone does not come back by itself after the watch has started
//! again or the connection was lost (seen by the user), and the stock
//! firmware leaves the way back to the phone's companion app, which
//! this firmware has no use of. So the phone is asked for the
//! hands-free connection from here (0x0301, which the stock firmware
//! sends once that app has connected): once when the chip has been set
//! up, and again and again, at growing distances (`ASK_AFTER`), after
//! the chip has said that the link to the phone was lost by a timeout
//! (0x0011 with reason 0x08: the phone out of reach, measured), after
//! Bluetooth was switched off on the phone, or after the question at
//! the set-up; while that goes on, also when the display comes on, at
//! most once in `ASK_LIT_APART`. A connection ended in the phone's
//! settings stays ended until the phone connects or the watch starts
//! again (the user's decisions). The last two both give reason 0x13;
//! what tells them apart is the packet 0x0604 after the hands-free
//! connection's close (measured, seven of seven): `00` within 16 ms
//! for an ending in the settings, `13` about 2 s later for Bluetooth
//! switched off. The phone is the device whose
//! hands-free connection last came up; its address is kept in a file
//! (`phone_file`), since the table of paired devices does not say
//! which of them is a phone.
//!
//! Numbers and addresses stay out of the log.

use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_time::{Duration, Instant};

use crate::bus;
use crate::drivers::cypress::Link;
use crate::logic::call::{self, Call, Seen, Stage, NUMBER_MAX};
use crate::logic::{pair_table, phone_file};
use crate::log::Log;
use crate::services::{pairing, storage};

/// The file that says which paired device is the phone, beside the
/// settings.
const PHONE_DIR: &str = "LOG";
const PHONE_FILE: &str = "RUST.PHN";

/// The chip says that a link to a device has come or gone: the
/// device's address first byte first, 1 for come, and a reason.
const EVT_LINK: u16 = 0x0011;
/// The reason of a link that was lost by a timeout.
const REASON_TIMEOUT: u8 = 0x08;
/// Comes after the hands-free connection's close with one byte: by
/// the WICED names the end of the input-device connection, and why.
const EVT_INPUT_CLOSED: u16 = 0x0604;
/// That byte when Bluetooth was switched off on the phone.
const CLOSED_BY_SWITCH: u8 = 0x13;
/// Only within this long of the close of the phone's connection is
/// that packet taken to be about the phone: it names no device.
const CLOSED_WITHIN: Duration = Duration::from_secs(5);

/// After a loss the phone is asked for its connection again after
/// these many seconds, each counted from the question before; the
/// last one holds for as long as the phone stays away. A question to
/// a phone that is not there keeps the chip trying for about 10 s
/// (measured).
const ASK_AFTER: [u64; 5] = [30, 60, 120, 300, 900];
/// While that goes on, a display that comes on asks too, but not
/// within this long of the question before.
const ASK_LIT_APART: Duration = Duration::from_secs(60);

/// The phone is being asked for its connection again and again.
#[derive(Clone, Copy)]
struct Asking {
    /// How many questions have gone out since the loss.
    asked: usize,
    last: Instant,
}

impl Asking {
    fn due(&self) -> bool {
        self.last.elapsed().as_secs() >= ASK_AFTER[self.asked.min(ASK_AFTER.len() - 1)]
    }
}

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
    /// The device a hands-free connection is being opened to, as the
    /// chip names it (last byte first).
    opening: Option<[u8; 6]>,
    /// The phone: the device whose hands-free connection last came up,
    /// the same way round. Read from its file at the first set-up.
    phone: Option<[u8; 6]>,
    phone_read: bool,
    /// The phone is another one than the file says.
    keep: bool,
    /// The chip has been set up: the phone is to be asked for the
    /// hands-free connection.
    ask: bool,
    /// The phone is asked again and again, since a loss or since the
    /// question at the set-up.
    asking: Option<Asking>,
    /// The display was lit at the last pass.
    lit: bool,
    /// When the phone's hands-free connection closed.
    closed_at: Option<Instant>,
}

/// The phone the file names, if there is a whole one.
#[inline(never)]
fn phone_kept(log: &mut Log) -> Option<[u8; 6]> {
    let files = storage::files()?;
    let mut text = [0u8; phone_file::FILE_SIZE];
    let (_, n) = storage::read_tail(files, PHONE_DIR, PHONE_FILE, &mut text).ok()?;
    let phone = phone_file::parse(&text[..n]);
    if phone.is_none() {
        let _ = writeln!(log.stamp(), "calls: the file that names the phone is not whole");
    }
    // The file writes the address first byte first.
    phone.map(|mut address| {
        address.reverse();
        address
    })
}

/// Write the phone's file. False if that could not be done.
#[inline(never)]
fn keep_phone(mut address: [u8; 6], log: &mut Log) -> bool {
    let Some(files) = storage::files() else {
        return false;
    };
    address.reverse();
    let text = phone_file::text(address);
    let written = (|| {
        // The file has to exist before it can be rewritten.
        storage::append(files, PHONE_DIR, PHONE_FILE, &[]).map_err(|_| 1u8)?;
        let mut writer = storage::FileWriter::rewrite(files, &[PHONE_DIR], PHONE_FILE).map_err(|_| 2u8)?;
        writer.write(&text).map_err(|()| 3u8)?;
        writer.finish().map_err(|()| 4u8)
    })();
    let _ = match written {
        Ok(()) => writeln!(log.stamp(), "calls: which device is the phone is written to its file"),
        Err(step) => writeln!(log.stamp(), "calls: which device is the phone could NOT be written (step {})", step),
    };
    written.is_ok()
}

/// The slot of the table of paired devices that holds `address` (last
/// byte first), if one does.
fn paired_slot(address: [u8; 6]) -> Option<usize> {
    (0..pair_table::SLOTS).find(|&slot| pairing::shown(slot).is_some_and(|(_, paired)| paired.iter().rev().eq(address.iter())))
}

impl Calls {
    pub const fn new() -> Self {
        Self { call: Call::new(), tell: false, opening: None, phone: None, phone_read: false, keep: false, ask: false, asking: None, lit: false, closed_at: None }
    }

    /// True while the phone's hands-free connection is there.
    pub fn connected(&self) -> bool {
        self.call.handle.is_some()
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
        if opcode == EVT_LINK {
            self.link_gone(payload, log);
            // Not taken: the packet is logged as it is, as before.
            return false;
        }
        if opcode == EVT_INPUT_CLOSED {
            if payload == [CLOSED_BY_SWITCH] && self.closed_at.take().is_some_and(|at| at.elapsed() <= CLOSED_WITHIN) && self.asking.is_none() {
                self.asking = Some(Asking { asked: 0, last: Instant::now() });
                let _ = writeln!(log.stamp(), "calls: Bluetooth was switched off on the phone; the phone is asked for its connection again, first in 30 s");
            }
            return false;
        }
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
        match (opcode, seen) {
            (call::EVT_OPEN, _) => self.opening = call::opened_to(payload),
            (call::EVT_CONNECTED, Seen::Connection(_)) => {
                if self.asking.take().is_some() {
                    let _ = writeln!(log.stamp(), "calls: the phone is back; it is no longer asked for its connection");
                }
                if self.opening.is_some() && self.opening != self.phone {
                    self.phone = self.opening;
                    self.keep = true;
                }
            }
            (_, Seen::Closed) => {
                self.opening = None;
                self.closed_at = Some(Instant::now());
            }
            _ => {}
        }
        self.publish(&before);
        true
    }

    /// The chip's word that a link has come or gone. If it is the
    /// phone's link that has gone, the reason says whether the phone
    /// is asked for its connection again.
    fn link_gone(&mut self, payload: &[u8], log: &mut Log) {
        let &[a, b, c, d, e, f, 0, reason, ..] = payload else {
            return;
        };
        if self.phone != Some([f, e, d, c, b, a]) {
            return;
        }
        let lost = reason == REASON_TIMEOUT;
        if lost && self.asking.is_none() {
            self.asking = Some(Asking { asked: 0, last: Instant::now() });
        }
        let _ = writeln!(log.stamp(), "calls: the link to the phone has gone, reason {:#04x}: {}", reason, if lost { "lost; the phone is asked for its connection again, first in 30 s" } else if self.asking.is_some() { "the phone is being asked for its connection" } else { "not a loss; the phone is not asked" });
    }

    /// True when the time has come to ask the phone for its
    /// connection again: the main loop wakes the Bluetooth link for it.
    pub fn due(&self) -> bool {
        self.call.handle.is_none() && self.asking.is_some_and(|asking| asking.due())
    }

    /// Ask the phone for the hands-free connection, if a device is
    /// known as the phone and still paired. True if the question went
    /// out.
    async fn ask_phone(&mut self, link: &mut Link, why: &str, log: &mut Log) -> bool {
        let line = log.stamp();
        let mut asked = false;
        let _ = match (self.phone, self.phone.and_then(paired_slot)) {
            (None, _) => writeln!(line, "calls: the phone is not asked for the hands-free connection ({}): no device is known as the phone yet", why),
            (Some(_), None) => writeln!(line, "calls: the phone is not asked for the hands-free connection ({}): the device kept as the phone is no longer paired", why),
            (Some(phone), Some(slot)) => {
                asked = link.send(call::CMD_CONNECT, &phone).await;
                writeln!(line, "calls: the phone, the device in slot {}, is asked for the hands-free connection ({}): {}", slot, why, if asked { "sent" } else { "NOT sent" })
            }
        };
        let _ = log.flush();
        asked
    }

    /// Send what is owed to the chip. Called by the main loop every
    /// pass; `transferring` says that a file is going over Bluetooth,
    /// during which nothing else is written to the storage.
    pub async fn poll(&mut self, link: &mut Link, transferring: bool, log: &mut Log) {
        if CHIP_FRESH.swap(false, Ordering::Relaxed) {
            let before = self.call;
            self.call = Call::new();
            self.tell = false;
            self.opening = None;
            self.ask = true;
            self.asking = None;
            self.publish(&before);
        }
        if !self.phone_read && storage::files().is_some() {
            self.phone_read = true;
            if self.phone.is_none() {
                self.phone = phone_kept(log);
            }
        }
        if self.keep && !transferring {
            self.keep = false;
            if let Some(phone) = self.phone {
                keep_phone(phone, log);
            }
        }
        if self.ask && self.phone_read && link.is_open() {
            self.ask = false;
            if self.call.handle.is_some() {
                let _ = writeln!(log.stamp(), "calls: the phone is not asked for the hands-free connection (the chip is set up): there is one");
            } else if self.ask_phone(link, "the chip is set up", log).await {
                // A phone that is not there now is asked again.
                self.asking = Some(Asking { asked: 0, last: Instant::now() });
            }
        }
        // The display has come on: a moment at which the wearer may be
        // back with the phone.
        let lit = crate::bus::shared::visible();
        let came_on = lit && !core::mem::replace(&mut self.lit, lit);
        if let (Some(asking), None, true) = (self.asking, self.call.handle, link.is_open()) {
            let by_display = came_on && asking.last.elapsed() >= ASK_LIT_APART;
            if asking.due() || by_display {
                // A device that is no longer paired is not asked on.
                let paired = self.phone.and_then(paired_slot).is_some();
                self.ask_phone(link, if by_display { "the display came on" } else { "it was lost" }, log).await;
                // Sent or not, the next question comes in its time; one
                // for the display does not move the row on.
                self.asking = paired.then(|| Asking { asked: asking.asked + if by_display { 0 } else { 1 }, last: Instant::now() });
            }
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
