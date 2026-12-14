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

use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_time::{Duration, Instant};

use crate::bus::bluetooth::{take_search_request, AudioDevice, SearchRequest, SearchStage as State, AUDIO_DEVICE, SEARCH, SEARCH_CHOSEN, SEARCH_FOUND, SEARCH_WANTED};
use crate::drivers::cypress::{self, Link};
use crate::logic::bluetooth::inquiry::{self, Found};
use crate::logic::bluetooth::pair_table;
use crate::system::bluetooth::pairing;
use crate::log::Log;

/// How long the chip has to say how a connection went.
const CONNECT_WITHIN: Duration = Duration::from_secs(30);

/// The chip was set up afresh: no search runs in it.
static CHIP_FRESH: AtomicBool = AtomicBool::new(false);

fn state() -> State {
    SEARCH.get().0
}

fn set_state(state: State) {
    SEARCH.set((state, SEARCH.get().1));
}

/// The list or the chosen device has changed: the page takes them anew.
fn changed() {
    let (state, changes) = SEARCH.get();
    SEARCH.set((state, changes.wrapping_add(1)));
}

/// Whether an audio device is connected.
fn connected() -> bool {
    AUDIO_DEVICE.get().connected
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
    /// Searching once more was asked for and has not begun.
    again: bool,
    /// What the headphones last said of their own volume: the handle
    /// of the remote-control connection it came over, and the volume
    /// in hundredths if they have said it.
    remote: ([u8; 2], Option<u8>),
    /// The audio connection's handle, as the chip gave it.
    handle: [u8; 2],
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
            .find(|&slot| pairing::shown(slot).is_some_and(|(_, address)| AUDIO_DEVICE.get().is(address)))
            .map_or(([0; inquiry::NAME_MAX], 0), pairing::shown_name)
    }

    pub const fn new() -> Self {
        Self { running: false, since: Instant::from_ticks(0), reports: 0, connecting: None, again: false, remote: ([0; 2], None), handle: [1, 0] }
    }

    /// The remote-control connection's handle, and the headphones' own
    /// volume in hundredths if they have said it.
    pub fn remote(&self) -> ([u8; 2], Option<u8>) {
        self.remote
    }

    /// The audio connection's handle.
    pub fn handle(&self) -> [u8; 2] {
        self.handle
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
                let mut list = SEARCH_FOUND.get();
                let listed = found.is_audio() && list.add(found);
                if listed {
                    SEARCH_FOUND.set(list);
                    changed();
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
                let mut address = AUDIO_DEVICE.get().address;
                for (to, from) in address.iter_mut().zip(payload.iter()) {
                    *to = *from;
                }
                AUDIO_DEVICE.set(AudioDevice { connected: true, address });
                if let Some(handle) = payload.get(6..8) {
                    self.handle = [handle[0], handle[1]];
                }
                // One that came by itself is shown as connected too,
                // unless a search is under way.
                if matches!(state(), State::Connecting | State::Starting) && !self.running {
                    if state() == State::Starting {
                        SEARCH_CHOSEN.set(Found::NONE);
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
                let mut chosen = SEARCH_CHOSEN.get();
                chosen.name = [0; inquiry::NAME_MAX];
                for (to, &from) in chosen.name.iter_mut().zip(&payload[7..7 + len]) {
                    *to = if (0x20..0x7F).contains(&from) { from } else { b'?' };
                }
                chosen.name_len = len as u8;
                SEARCH_CHOSEN.set(chosen);
                changed();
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
                // 255 stands for a volume that is not known.
                self.remote = ([payload[0], payload[1]], (payload[2] != 255).then_some(payload[2]));
                let _ = writeln!(log.stamp(), "audio: the headphones say their volume is {} of 100 (handle {:02x} {:02x})", payload[2], payload[0], payload[1]);
                true
            }
            cypress::EVT_AUDIO_DISCONNECTED => {
                let _ = writeln!(log.stamp(), "audio: the device is disconnected, {} bytes", payload.len());
                AUDIO_DEVICE.set(AudioDevice { connected: false, ..AUDIO_DEVICE.get() });
                self.remote.1 = None;
                if state() == State::Connected {
                    // The list again if the page is shown, else a new
                    // search at its next opening.
                    set_state(if SEARCH_WANTED.get() { State::Ended } else { State::Starting });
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
            AUDIO_DEVICE.set(AudioDevice { connected: false, ..AUDIO_DEVICE.get() });
            set_state(State::Starting);
        }
        if !link.is_open() {
            return;
        }
        // What was asked for since the last pass (`bus::bluetooth`). Of
        // each kind the last one counts; they are done in the order
        // below, whatever order they came in.
        let (mut slot, mut disconnect, mut tapped) = (0, false, 0);
        while let Some(request) = take_search_request() {
            match request {
                SearchRequest::Again => self.again = true,
                SearchRequest::Connect(place) => tapped = place as usize + 1,
                SearchRequest::ConnectPaired(paired) => slot = paired as usize + 1,
                SearchRequest::Disconnect => disconnect = true,
            }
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
        if slot != 0 && !connected() && state() != State::Connecting {
            if let Some((_, mut address)) = pairing::shown(slot - 1) {
                let (name, len) = pairing::shown_name(slot - 1);
                let mut chosen = Found::NONE;
                chosen.name[..len as usize].copy_from_slice(&name[..len as usize]);
                chosen.name_len = len;
                SEARCH_CHOSEN.set(chosen);
                changed();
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
        if disconnect && connected() {
            let sent = link.send(cypress::CMD_AUDIO_DISCONNECT, &self.handle).await;
            let _ = writeln!(log.stamp(), "audio: asked to end the connection: {}", if sent { "sent" } else { "NOT sent" });
            let _ = log.flush();
        }
        let wanted = SEARCH_WANTED.get();
        // A tap on a found device, while the list is shown.
        if tapped != 0 && wanted && matches!(state(), State::Searching | State::Ended) {
            if let Some(&device) = SEARCH_FOUND.get().found().get(tapped - 1) {
                SEARCH_CHOSEN.set(device);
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
            self.again = false;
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
            State::Ended | State::Failed | State::Connected | State::NotConnected | State::Full => core::mem::take(&mut self.again),
            State::Searching | State::Connecting => false,
        };
        if start {
            SEARCH_FOUND.set(inquiry::List::new());
            changed();
            self.reports = 0;
            self.since = Instant::now();
            self.running = link.send(cypress::CMD_INQUIRY, &[1]).await;
            let _ = writeln!(log.stamp(), "search: {}", if self.running { "started" } else { "the chip could NOT be told" });
            set_state(if self.running { State::Searching } else { State::Failed });
            let _ = log.flush();
        }
    }
}
