//! Offers: a PC asks before it sends or fetches anything
//! ("AT^W301OFFER"), the wearer answers on the display, and a yes is
//! good for one transfer of that kind, shortly after (see the opening
//! comment of `server`).

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::{Server, State};
use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::logic::transfer::{holds_keys, Transfer, NAME_MAX};
use crate::system::bluetooth::pc::progress;
use crate::system::bluetooth::pc::serial::CMD_SPP_DATA;

/// How long an offer waits for the wearer, and how long after a yes the
/// package may begin.
const OFFER_FOR: Duration = Duration::from_secs(30);
const ACCEPTED_FOR: Duration = Duration::from_secs(60);
/// How long an accepted transfer is shown while the PC has not begun it.
const AWAITED_FOR: Duration = Duration::from_secs(20);

impl Server {
    /// Before a packet is waited for: the PC that offered gets its
    /// answer, and an accepted transfer that does not begin leaves the
    /// display.
    pub(super) async fn answer_offer(&mut self, link: &mut Link, log: &mut Log) {
        // An offer is answered once the wearer has decided, or with a no
        // when the time is up.
        if let State::Offered { handle, until, what } = self.state {
            let decision = progress::decision().or((Instant::now() > until).then_some(false));
            if let Some(accept) = decision {
                self.state = State::Commands;
                progress::end();
                self.accepted = accept.then(|| (what, Instant::now() + ACCEPTED_FOR));
                // After a yes the display says that the PC is waited
                // for, until it begins: a file is fetched over a new
                // connection, some seconds later.
                self.awaited = None;
                if accept && !matches!(what, Transfer::OfferedPut | Transfer::OfferedStock | Transfer::OfferedTest | Transfer::OfferedTime) {
                    progress::begin(Transfer::Waiting);
                    self.awaited = Some(Instant::now() + AWAITED_FOR);
                }
                let _ = writeln!(log.stamp(), "bluetooth: the offered transfer was {}", if accept { "accepted on the watch" } else if progress::decision().is_some() { "denied on the watch" } else { "not answered in time: denied" });
                let answer: &[u8] = if accept { b"OK\r\n" } else { b"ERROR DENIED\r\n" };
                let mut out = [0u8; 20];
                out[..2].copy_from_slice(&handle);
                out[2..2 + answer.len()].copy_from_slice(answer);
                if !link.send(CMD_SPP_DATA, &out[..2 + answer.len()]).await {
                    let _ = writeln!(log.stamp(), "bluetooth: answer could not be sent");
                }
                let _ = log.flush();
            }
        }
        // An accepted transfer the PC does not begin, or that is ended
        // on the watch before it began, is taken off the display again;
        // ended, it also loses its yes.
        if let Some(until) = self.awaited {
            if progress::cancelled() {
                let _ = writeln!(log.stamp(), "bluetooth: the accepted transfer was ended on the watch before it began");
                self.accepted = None;
            }
            if progress::cancelled() || Instant::now() > until {
                self.awaited = None;
                progress::end();
            }
        }
    }

    /// "AT^W301OFFER" in `text`, from the connection `handle`: the
    /// wearer is asked. The answer to send at once: none, as the
    /// PC is answered when the wearer has decided (`answer_offer`),
    /// but for a file whose name cannot be shown.
    pub(super) fn offer(&mut self, text: &str, handle: [u8; 2], log: &mut Log) -> &'static [u8] {
        // A file to the PC is named in the offer; the wearer is shown
        // the name.
        let name = text.split_once("OFFER=GET,").map(|(_, name)| name.trim_end());
        let what = if let Some(name) = name {
            if holds_keys(name) {
                Transfer::OfferedKeys
            } else {
                Transfer::OfferedGet
            }
        } else if text.contains("OFFER=LIST") {
            Transfer::OfferedList
        } else if text.contains("OFFER=STOCK") {
            Transfer::OfferedStock
        } else if text.contains("OFFER=TEST") {
            Transfer::OfferedTest
        } else if text.contains("OFFER=TIME") {
            Transfer::OfferedTime
        } else if text.contains("OFFER=PUT") {
            Transfer::OfferedPut
        } else if text.contains("OFFER=MUSICRM") {
            Transfer::OfferedMusicDelete
        } else if text.contains("OFFER=MUSIC") {
            Transfer::OfferedMusic
        } else {
            Transfer::Offered
        };
        // A file without a name, or with one too long or too odd to
        // show, is not asked about.
        let showable = |name: &str| !name.is_empty() && name.len() <= NAME_MAX && name.bytes().all(|b| (0x21..0x7F).contains(&b));
        if text.contains("OFFER=GET") && !name.is_some_and(showable) {
            let _ = writeln!(log.stamp(), "bluetooth: a file is asked for without a name that can be shown: denied");
            b"ERROR DENIED\r\n"
        } else {
            self.offered_name = ([0; NAME_MAX], 0);
            if let Some(name) = name {
                self.offered_name.0[..name.len()].copy_from_slice(name.as_bytes());
                self.offered_name.1 = name.len();
                progress::begin_named(what, name.as_bytes());
            } else {
                progress::begin(what);
            }
            self.state = State::Offered { handle, until: Instant::now() + OFFER_FOR, what };
            let _ = writeln!(log.stamp(), "bluetooth: a transfer is offered ({:?}); waiting for the wearer", what);
            b""
        }
    }

    /// Whether the wearer accepted an offer of `what` shortly before; a
    /// yes is good for one transfer.
    pub(super) fn take_accepted(&mut self, what: Transfer) -> bool {
        match self.accepted {
            Some((accepted, until)) if accepted == what => {
                self.accepted = None;
                self.awaited = None;
                Instant::now() < until
            }
            _ => false,
        }
    }

    /// Whether the wearer accepted shortly before that the file `what`
    /// goes to the PC: the yes was to a file by exactly this name.
    pub(super) fn take_accepted_file(&mut self, what: &str) -> bool {
        let kind = if holds_keys(what) { Transfer::OfferedKeys } else { Transfer::OfferedGet };
        let (name, length) = self.offered_name;
        self.take_accepted(kind) && name[..length] == *what.as_bytes()
    }
}
