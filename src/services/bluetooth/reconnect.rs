//! The link to the phone: which paired device is the phone, and
//! asking it for its hands-free connection again after the watch has
//! started or the connection was lost. When to ask is the rule in
//! `logic::bluetooth::reconnect`; here the chip's packets are handed to it, the question is
//! sent (0x0301 with the phone's address last byte first, which the
//! stock firmware sends once the phone's companion app has connected,
//! 0x08064D10) and the phone is remembered.
//!
//! The phone is the device whose hands-free connection last came up;
//! its address is kept in a file (`phone_file`), since the table of
//! paired devices does not say which of them is a phone. A device kept
//! there that is no longer paired is not asked.
//!
//! What a call is and what is sent for one is `calls`' business. The
//! phone's address stays out of the log.

use core::fmt::Write;

use embassy_time::Instant;

use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::logic::bluetooth::reconnect::{self as rule, Gone, PhoneLink, Why};
use crate::logic::bluetooth::{call, pair_table, phone_file};
use crate::services::bluetooth::pairing;
use crate::services::storage;

/// The file that says which paired device is the phone, beside the
/// settings.
const PHONE_DIR: &str = "LOG";
const PHONE_FILE: &str = "RUST.PHN";

pub struct Reconnect {
    link: PhoneLink,
    /// The device a hands-free connection is being opened to, as the
    /// chip names it (last byte first).
    opening: Option<[u8; 6]>,
    /// The phone, the same way round. Read from its file at the first
    /// pass that finds the storage there.
    phone: Option<[u8; 6]>,
    phone_read: bool,
    /// The phone is another one than the file says.
    keep: bool,
    /// The chip has been set up: the phone is to be asked.
    ask: bool,
}

/// The phone the file names, if there is a whole one.
#[inline(never)]
fn phone_kept(log: &mut Log) -> Option<[u8; 6]> {
    let files = storage::files()?;
    let mut text = [0u8; phone_file::FILE_SIZE];
    let (_, n) = storage::read_tail(files, PHONE_DIR, PHONE_FILE, &mut text).ok()?;
    let phone = phone_file::parse(&text[..n]);
    if phone.is_none() {
        let _ = writeln!(log.stamp(), "phone: the file that names the phone is not whole");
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
        Ok(()) => writeln!(log.stamp(), "phone: which device is the phone is written to its file"),
        Err(step) => writeln!(log.stamp(), "phone: which device is the phone could NOT be written (step {})", step),
    };
    written.is_ok()
}

/// The slot of the table of paired devices that holds `address` (last
/// byte first), if one does.
fn paired_slot(address: [u8; 6]) -> Option<usize> {
    (0..pair_table::SLOTS).find(|&slot| pairing::shown(slot).is_some_and(|(_, paired)| paired.iter().rev().eq(address.iter())))
}

impl Reconnect {
    pub const fn new() -> Self {
        Self { link: PhoneLink::new(), opening: None, phone: None, phone_read: false, keep: false, ask: false }
    }

    /// True while the phone's hands-free connection is there.
    pub fn connected(&self) -> bool {
        self.link.connected()
    }

    /// True when the time has come to ask the phone again: the main
    /// loop wakes the Bluetooth link for it.
    pub fn due(&self) -> bool {
        self.link.due(Instant::now().as_millis())
    }

    /// Look at a packet from the chip. Nothing is taken: the packets
    /// of the hands-free connection are `calls`', the others are
    /// logged as they are.
    pub fn event(&mut self, opcode: u16, payload: &[u8], log: &mut Log) {
        let now_ms = Instant::now().as_millis();
        match (opcode, payload) {
            (call::EVT_OPEN, &[low, high, ..]) => {
                self.opening = call::opened_to(payload);
                if self.opening.is_some() {
                    self.link.opened([low, high], now_ms);
                }
            }
            (call::EVT_CONNECTED, &[low, high, ..]) => {
                if self.link.up([low, high]) {
                    let _ = writeln!(log.stamp(), "phone: the phone is back; it is no longer asked for its connection");
                }
                if self.opening.is_some() && self.opening != self.phone {
                    self.phone = self.opening;
                    self.keep = true;
                }
            }
            (call::EVT_CLOSE, &[low, high, ..]) => {
                if self.link.closed([low, high], now_ms) {
                    self.opening = None;
                }
            }
            (rule::EVT_LINK, _) => {
                if let Some((_, reason)) = rule::gone(payload).filter(|&(address, _)| self.phone == Some(address)) {
                    let what = match self.link.link_gone(reason, now_ms) {
                        Gone::Lost => "lost; the phone is asked for its connection again, first in 30 s",
                        Gone::Asked => "the phone is being asked for its connection",
                        Gone::Ended => "not a loss; the phone is not asked",
                    };
                    let _ = writeln!(log.stamp(), "phone: the link to the phone has gone, reason {:#04x}: {}", reason, what);
                }
            }
            (rule::EVT_INPUT_CLOSED, _) => {
                if self.link.input_closed(payload, now_ms) {
                    let _ = writeln!(log.stamp(), "phone: Bluetooth was switched off on the phone; the phone is asked for its connection again, first in 30 s");
                }
            }
            _ => {}
        }
    }

    /// Ask the phone for the hands-free connection, if a device is
    /// known as the phone and still paired. True if the question went
    /// out.
    async fn ask_phone(&mut self, link: &mut Link, why: Why, log: &mut Log) -> bool {
        let why = match why {
            Why::SetUp => "the chip is set up",
            Why::Lost => "it was lost",
            Why::Lit => "the display came on",
        };
        let line = log.stamp();
        let mut asked = false;
        let _ = match (self.phone, self.phone.and_then(paired_slot)) {
            (None, _) => writeln!(line, "phone: the phone is not asked for the hands-free connection ({}): no device is known as the phone yet", why),
            (Some(_), None) => writeln!(line, "phone: the phone is not asked for the hands-free connection ({}): the device kept as the phone is no longer paired", why),
            (Some(phone), Some(slot)) => {
                asked = link.send(call::CMD_CONNECT, &phone).await;
                writeln!(line, "phone: the phone, the device in slot {}, is asked for the hands-free connection ({}): {}", slot, why, if asked { "sent" } else { "NOT sent" })
            }
        };
        let _ = log.flush();
        asked
    }

    /// Send what is owed to the chip. Called by the main loop every
    /// pass. `fresh` says that the chip has been set up since the
    /// last call; `transferring` that a file is going over Bluetooth,
    /// during which nothing else is written to the storage.
    pub async fn poll(&mut self, link: &mut Link, fresh: bool, transferring: bool, log: &mut Log) {
        let now_ms = Instant::now().as_millis();
        if fresh {
            self.link.chip_fresh();
            self.opening = None;
            self.ask = true;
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
        if !link.is_open() {
            return;
        }
        if self.ask && self.phone_read {
            self.ask = false;
            if self.link.connected() {
                let _ = writeln!(log.stamp(), "phone: the phone is not asked for the hands-free connection (the chip is set up): there is one");
            } else {
                // A phone that is not there now is asked again.
                let sent = self.ask_phone(link, Why::SetUp, log).await;
                self.link.asked(Why::SetUp, sent, now_ms);
            }
        }
        // A trial: a connection that was opened and has not come up is
        // closed. The stock firmware is never in this place, since it
        // asks only once the phone's app has connected.
        if let Some(handle) = self.link.stuck(now_ms) {
            let sent = link.send(call::CMD_DISCONNECT, &handle).await;
            let _ = writeln!(log.stamp(), "phone: the hands-free connection was opened and has not come up; it is closed, handle {:02x} {:02x}: {}", handle[0], handle[1], if sent { "sent" } else { "NOT sent" });
            let _ = log.flush();
        }
        if let Some(why) = self.link.question(crate::bus::shared::visible(), now_ms) {
            // A device that is no longer paired is not asked on.
            let paired = self.phone.and_then(paired_slot).is_some();
            self.ask_phone(link, why, log).await;
            self.link.asked(why, paired, now_ms);
        }
    }
}
