//! The search for headphones: the chip is told to look for devices
//! that can be found (0x0007) while the search page is shown, and
//! those that say they are audio devices are listed.
//!
//! The stock firmware sends the same one byte and has no time limit of
//! its own: the search ends when the chip says so (event 0x0007) or the
//! page is left. Here a dark display ends it too.
//!
//! A device the wearer taps is connected to (0x0501), which is all the
//! stock firmware does to pair a headset too. The tap is the wearer's
//! yes: `pairing` accepts that device's question without asking and
//! keeps its record.

use core::cell::RefCell;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Duration, Instant};

use crate::drivers::cypress::{self, Link};
use crate::logic::bluetooth::inquiry::{self, Found, List};
use crate::logic::bluetooth::pair_table;
use crate::services::bluetooth::pairing;
use crate::log::Log;

/// How far a search is, for the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// The chip has not been told yet.
    Starting,
    Searching,
    /// The chip said the search is over.
    Ended,
    /// The chip could not be told.
    Failed,
    /// The device the wearer tapped is being connected to.
    Connecting,
    Connected,
    /// The chip said the connection failed, or said nothing in time.
    NotConnected,
    /// No place is free to keep another device.
    Full,
}

/// How long the chip has to say how a connection went.
const CONNECT_WITHIN: Duration = Duration::from_secs(30);

static WANTED: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(0);
/// Counts up whenever the list changes.
static CHANGES: AtomicU8 = AtomicU8::new(0);
/// The chip was set up afresh: no search runs in it.
static CHIP_FRESH: AtomicBool = AtomicBool::new(false);
/// The place in the list the wearer tapped, plus 1; 0 for none.
static TAPPED: AtomicU8 = AtomicU8::new(0);
/// A slot of the pairing table whose device is to be connected to,
/// plus 1; 0 for none. And a wish to end the audio connection.
static CONNECT_SLOT: AtomicU8 = AtomicU8::new(0);
static DISCONNECT: AtomicBool = AtomicBool::new(false);
/// The address of the audio device that is connected, as the chip's
/// event gave it.
static PEER: [AtomicU8; 6] = [const { AtomicU8::new(0) }; 6];
/// An audio device is connected, whoever began it.
static CONNECTED: AtomicBool = AtomicBool::new(false);
/// What the headphones last said of their own volume: the handle of
/// the remote-control connection it came over, and the volume in
/// hundredths; 255 while not known.
static REMOTE: [AtomicU8; 3] = [AtomicU8::new(0), AtomicU8::new(0), AtomicU8::new(255)];
/// The audio connection's handle, as the chip gave it.
static HANDLE: [AtomicU8; 2] = [AtomicU8::new(1), AtomicU8::new(0)];
static CHOSEN: Mutex<CriticalSectionRawMutex, RefCell<Found>> = Mutex::new(RefCell::new(Found::NONE));
static LIST: Mutex<CriticalSectionRawMutex, RefCell<List>> = Mutex::new(RefCell::new(List::new()));

/// Say whether a search is wanted (the display task, from whether the
/// search page is shown).
pub fn want(on: bool) {
    if WANTED.swap(on, Ordering::Relaxed) != on {
        crate::hal::wake::nudge();
    }
}

/// Search once more after a search has ended (the display task).
pub fn again() {
    AGAIN.store(true, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

pub fn state() -> State {
    match STATE.load(Ordering::Relaxed) {
        1 => State::Searching,
        2 => State::Ended,
        3 => State::Failed,
        4 => State::Connecting,
        5 => State::Connected,
        6 => State::NotConnected,
        7 => State::Full,
        _ => State::Starting,
    }
}

fn set_state(state: State) {
    STATE.store(state as u8, Ordering::Relaxed);
}

/// A number that changes with the list.
pub fn changes() -> u8 {
    CHANGES.load(Ordering::Relaxed)
}

/// The devices found so far.
pub fn list() -> List {
    LIST.lock(|list| *list.borrow())
}

/// Connect to the device at place `n` of the list (the display task).
pub fn connect(n: usize) {
    TAPPED.store(n as u8 + 1, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// Connect to the paired device in slot `slot` of the pairing table
/// as an audio device (the display task, from the page of devices).
pub fn connect_paired(slot: usize) {
    CONNECT_SLOT.store(slot as u8 + 1, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// End the audio connection (the display task).
pub fn disconnect() {
    DISCONNECT.store(true, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// Whether `address` (as the pairing table writes it) is the audio
/// device that is connected.
pub fn connected_to(address: [u8; 6]) -> bool {
    let peer = [0, 1, 2, 3, 4, 5].map(|i| PEER[i].load(Ordering::Relaxed));
    connected() && address != [0; 6] && (peer == address || peer.iter().rev().eq(address.iter()))
}

/// Whether an audio device is connected.
pub fn connected() -> bool {
    CONNECTED.load(Ordering::Relaxed)
}

/// The remote-control connection's handle, and the headphones' own
/// volume in hundredths if they have said it.
pub fn remote() -> ([u8; 2], Option<u8>) {
    let volume = REMOTE[2].load(Ordering::Relaxed);
    ([REMOTE[0].load(Ordering::Relaxed), REMOTE[1].load(Ordering::Relaxed)], (volume != 255).then_some(volume))
}

/// The audio connection's handle.
pub fn handle() -> [u8; 2] {
    [HANDLE[0].load(Ordering::Relaxed), HANDLE[1].load(Ordering::Relaxed)]
}

/// The device last tapped, or the one that is connected.
pub fn chosen() -> Found {
    CHOSEN.lock(|chosen| *chosen.borrow())
}

/// The chip was set up from its start (`bluetooth::set_up`).
pub fn chip_set_up() {
    CHIP_FRESH.store(true, Ordering::Relaxed);
}

/// What the chip was told and what it reported.
pub struct Search {
    running: bool,
    since: Instant,
    reports: u16,
    /// Until when the chip may say how the connection went.
    connecting: Option<Instant>,
}

impl Search {
    /// Whether an audio device is connected.
    pub fn audio_connected(&self) -> bool {
        connected()
    }

    /// The name the table of paired devices keeps for the audio device
    /// that is connected, and its length; none while none is connected
    /// or it has not said its name.
    pub fn audio_name(&self) -> ([u8; inquiry::NAME_MAX], u8) {
        if !connected() {
            return ([0; inquiry::NAME_MAX], 0);
        }
        (0..pair_table::SLOTS)
            .find(|&slot| pairing::shown(slot).is_some_and(|(_, address)| connected_to(address)))
            .map_or(([0; inquiry::NAME_MAX], 0), pairing::shown_name)
    }

    pub const fn new() -> Self {
        Self { running: false, since: Instant::from_ticks(0), reports: 0, connecting: None }
    }

    /// Take a packet from the chip if it belongs to a search.
    pub fn event(&mut self, opcode: u16, payload: &[u8], log: &mut Log) -> bool {
        match opcode {
            cypress::EVT_INQUIRY_RESULT => {
                self.reports += 1;
                let Some(found) = inquiry::parse(payload) else {
                    let _ = writeln!(log.stamp(), "search: a report of {} bytes, too short", payload.len());
                    return true;
                };
                let listed = found.is_audio() && LIST.lock(|list| list.borrow_mut().add(found));
                if listed {
                    CHANGES.fetch_add(1, Ordering::Relaxed);
                    crate::hal::wake::nudge();
                }
                // Neither the address nor the name goes to the log:
                // they may be a neighbour's. Of the announcement only
                // which fields it has; and not every report of a long
                // search.
                if self.reports > 40 {
                    return true;
                }
                let line = log.stamp();
                let _ = write!(line, "search: a device, {} bytes, class {:02x} {:02x} {:02x}, {} dBm, name of {} characters, {}; fields", payload.len(), found.class[0], found.class[1], found.class[2], found.rssi, found.name_len, if listed { "listed" } else if found.is_audio() { "audio, known or list full" } else { "not audio" });
                let mut fields = &payload[10..];
                while let Some((&len, rest)) = fields.split_first() {
                    if len == 0 || len as usize > rest.len() {
                        break;
                    }
                    let _ = write!(line, " {:#04x}:{}", rest[0], len - 1);
                    fields = &rest[len as usize..];
                }
                let _ = writeln!(line);
                true
            }
            cypress::EVT_INQUIRY_COMPLETE => {
                let _ = writeln!(log.stamp(), "search: the chip says it is over, {} ms after its start, {} reports, {} bytes with it", self.since.elapsed().as_millis(), self.reports, payload.len());
                if self.running {
                    self.running = false;
                    set_state(State::Ended);
                    crate::hal::wake::nudge();
                }
                true
            }
            // Neither brings the address into the log.
            cypress::EVT_AUDIO_CONNECTED => {
                let _ = writeln!(log.stamp(), "audio: a device is connected, {} bytes, handle {:?}", payload.len(), payload.get(6..8));
                CONNECTED.store(true, Ordering::Relaxed);
                for (to, from) in PEER.iter().zip(payload.iter()) {
                    to.store(*from, Ordering::Relaxed);
                }
                if let Some(handle) = payload.get(6..8) {
                    HANDLE[0].store(handle[0], Ordering::Relaxed);
                    HANDLE[1].store(handle[1], Ordering::Relaxed);
                }
                // One that came by itself is shown as connected too,
                // unless a search is under way.
                if matches!(state(), State::Connecting | State::Starting) && !self.running {
                    if state() == State::Starting {
                        CHOSEN.lock(|chosen| *chosen.borrow_mut() = Found::NONE);
                    }
                    self.connecting = None;
                    set_state(State::Connected);
                    crate::hal::wake::nudge();
                }
                true
            }
            cypress::EVT_AUDIO_NAME if payload.len() >= 7 => {
                // The name of the device just connected; shown, not logged.
                let len = (payload[6] as usize).min(payload.len() - 7).min(inquiry::NAME_MAX);
                let _ = writeln!(log.stamp(), "audio: the connected device's name, {} characters", len);
                let mut address = [0u8; 6];
                address.copy_from_slice(&payload[..6]);
                pairing::name_device(address, &payload[7..7 + len], log);
                CHOSEN.lock(|chosen| {
                    let mut chosen = chosen.borrow_mut();
                    chosen.name = [0; inquiry::NAME_MAX];
                    for (to, &from) in chosen.name.iter_mut().zip(&payload[7..7 + len]) {
                        *to = if (0x20..0x7F).contains(&from) { from } else { b'?' };
                    }
                    chosen.name_len = len as u8;
                });
                CHANGES.fetch_add(1, Ordering::Relaxed);
                crate::hal::wake::nudge();
                true
            }
            cypress::EVT_AUDIO_CONNECT_FAILED => {
                let _ = writeln!(log.stamp(), "audio: the chip says the connection failed, {} bytes", payload.len());
                if state() == State::Connecting {
                    self.connecting = None;
                    set_state(State::NotConnected);
                    crate::hal::wake::nudge();
                }
                true
            }
            cypress::EVT_HEADPHONE_VOLUME if payload.len() >= 3 => {
                for (to, from) in REMOTE.iter().zip(payload.iter()) {
                    to.store(*from, Ordering::Relaxed);
                }
                let _ = writeln!(log.stamp(), "audio: the headphones say their volume is {} of 100 (handle {:02x} {:02x})", payload[2], payload[0], payload[1]);
                true
            }
            cypress::EVT_AUDIO_DISCONNECTED => {
                let _ = writeln!(log.stamp(), "audio: the device is disconnected, {} bytes", payload.len());
                CONNECTED.store(false, Ordering::Relaxed);
                REMOTE[2].store(255, Ordering::Relaxed);
                if state() == State::Connected {
                    // The list again if the page is shown, else a new
                    // search at its next opening.
                    set_state(if WANTED.load(Ordering::Relaxed) { State::Ended } else { State::Starting });
                    crate::hal::wake::nudge();
                }
                true
            }
            _ => false,
        }
    }

    /// Send what is owed to the chip. Called by the main loop every pass.
    pub async fn poll(&mut self, link: &mut Link, log: &mut Log) {
        if CHIP_FRESH.swap(false, Ordering::Relaxed) {
            self.running = false;
            self.connecting = None;
            CONNECTED.store(false, Ordering::Relaxed);
            set_state(State::Starting);
        }
        if !link.is_open() {
            return;
        }
        if self.connecting.is_some_and(|until| Instant::now() > until) {
            let _ = writeln!(log.stamp(), "audio: the chip said nothing about the connection in {} s", CONNECT_WITHIN.as_secs());
            self.connecting = None;
            set_state(State::NotConnected);
        }
        // From the page of devices: connect to a paired one. The address
        // goes out last byte first, as in the chip's other commands
        // (the table has it first byte first); the search hands it over
        // that way round too.
        let slot = CONNECT_SLOT.swap(0, Ordering::Relaxed) as usize;
        if slot != 0 && !connected() && state() != State::Connecting {
            if let Some((_, mut address)) = pairing::shown(slot - 1) {
                let (name, len) = pairing::shown_name(slot - 1);
                CHOSEN.lock(|chosen| {
                    let mut chosen = chosen.borrow_mut();
                    *chosen = Found::NONE;
                    chosen.name[..len as usize].copy_from_slice(&name[..len as usize]);
                    chosen.name_len = len;
                });
                CHANGES.fetch_add(1, Ordering::Relaxed);
                address.reverse();
                let mut sent = true;
                if self.running {
                    sent = link.send(cypress::CMD_INQUIRY, &[0]).await;
                    self.running = false;
                }
                let mut payload = [1u8; 7];
                payload[..6].copy_from_slice(&address);
                sent = sent && link.send(cypress::CMD_AUDIO_CONNECT, &payload).await;
                let _ = writeln!(log.stamp(), "audio: connecting to the paired device in slot {}: {}", slot - 1, if sent { "sent" } else { "NOT sent" });
                self.connecting = sent.then(|| Instant::now() + CONNECT_WITHIN);
                set_state(if sent { State::Connecting } else { State::NotConnected });
                let _ = log.flush();
            }
        }
        if DISCONNECT.swap(false, Ordering::Relaxed) && connected() {
            let sent = link.send(cypress::CMD_AUDIO_DISCONNECT, &handle()).await;
            let _ = writeln!(log.stamp(), "audio: asked to end the connection: {}", if sent { "sent" } else { "NOT sent" });
            let _ = log.flush();
        }
        let wanted = WANTED.load(Ordering::Relaxed);
        // A tap on a found device, while the list is shown.
        let tapped = TAPPED.swap(0, Ordering::Relaxed) as usize;
        if tapped != 0 && wanted && matches!(state(), State::Searching | State::Ended) {
            if let Some(&device) = list().found().get(tapped - 1) {
                CHOSEN.lock(|chosen| *chosen.borrow_mut() = device);
                if !pairing::room_for(device.address) {
                    let _ = writeln!(log.stamp(), "audio: no slot is free to keep another device, not connected to");
                    set_state(State::Full);
                } else {
                    // The stock firmware ends the search before it connects.
                    let mut sent = true;
                    if self.running {
                        sent = link.send(cypress::CMD_INQUIRY, &[0]).await;
                        self.running = false;
                    }
                    pairing::chosen(device.address);
                    let mut payload = [1u8; 7];
                    payload[..6].copy_from_slice(&device.address);
                    sent = sent && link.send(cypress::CMD_AUDIO_CONNECT, &payload).await;
                    let _ = writeln!(log.stamp(), "audio: connecting to place {} of the list, class {:02x} {:02x} {:02x}: {}", tapped, device.class[0], device.class[1], device.class[2], if sent { "sent" } else { "NOT sent" });
                    self.connecting = sent.then(|| Instant::now() + CONNECT_WITHIN);
                    set_state(if sent { State::Connecting } else { State::NotConnected });
                }
                let _ = log.flush();
            }
        }
        if !wanted {
            // What a connection came to stays until the chip has said it.
            if state() == State::Connecting {
                return;
            }
            AGAIN.store(false, Ordering::Relaxed);
            if self.running {
                let sent = link.send(cypress::CMD_INQUIRY, &[0]).await;
                let _ = writeln!(log.stamp(), "search: ended from here after {} ms, {} reports{}", self.since.elapsed().as_millis(), self.reports, if sent { "" } else { "; the chip could NOT be told" });
                self.running = false;
            }
            // The next opening of the page searches anew, unless a
            // device is connected: then it shows that one.
            let rest = if connected() { State::Connected } else { State::Starting };
            if state() != rest {
                set_state(rest);
            }
            return;
        }
        let start = match state() {
            State::Starting => !self.running,
            State::Ended | State::Failed | State::Connected | State::NotConnected | State::Full => AGAIN.swap(false, Ordering::Relaxed),
            State::Searching | State::Connecting => false,
        };
        if start {
            LIST.lock(|list| list.borrow_mut().clear());
            CHANGES.fetch_add(1, Ordering::Relaxed);
            self.reports = 0;
            self.since = Instant::now();
            self.running = link.send(cypress::CMD_INQUIRY, &[1]).await;
            let _ = writeln!(log.stamp(), "search: {}", if self.running { "started" } else { "the chip could NOT be told" });
            set_state(if self.running { State::Searching } else { State::Failed });
            let _ = log.flush();
        }
    }
}
