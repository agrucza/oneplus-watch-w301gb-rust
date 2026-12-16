//! The chip coming to rest after a pause or a stop, and what is asked
//! for meanwhile.
//!
//! Told to stop, the chip takes about 0.65 s until it says that the
//! stream has stopped (0x050B), and 0.3 to 0.9 s more until it asks
//! whether to drop what it holds (0x050D). Started 0.2 and 0.3 s after
//! a pause it took the file to its end, but never said that it had
//! started, and nothing was heard; started after its question it has
//! always said so. So a start that is asked for meanwhile waits.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::{say, set_state, Command, Music, State};
use crate::drivers::cypress::{self, Link};
use crate::log::Log;

/// How long to wait at most until the chip says that the stream has
/// stopped, and after that for its question, which does not always come.
const STOPS_WITHIN: Duration = Duration::from_millis(3000);
const ASKS_WITHIN: Duration = Duration::from_millis(1000);

/// How far the chip is.
#[derive(Clone, Copy)]
pub(super) struct Settling {
    /// It said that the stream has stopped.
    stopped: bool,
    /// It is taken to be at rest from then on.
    until: Instant,
}

impl Music {
    /// Tell the chip to stop what it plays, and mark the file as paused:
    /// not before this is called, as a paused one has nothing to stop.
    /// Called before the file is closed.
    pub(super) async fn halt(&mut self, link: &mut Link) -> bool {
        if self.pending.is_some() || self.playing.as_ref().is_some_and(|p| !p.paused) || self.settling.is_some_and(|s| !s.stopped) {
            self.settling = Some(Settling { stopped: false, until: Instant::now() + STOPS_WITHIN });
        }
        if let Some(playing) = self.playing.as_mut() {
            playing.paused = true;
            playing.ended = false;
        }
        self.send_stop(link).await
    }

    /// What a packet from the chip says about its coming to rest.
    pub(super) fn settle(&mut self, opcode: u16) {
        match (opcode, self.settling) {
            (cypress::EVT_AUDIO_ENDED, Some(_)) => self.settling = Some(Settling { stopped: true, until: Instant::now() + ASKS_WITHIN }),
            (cypress::EVT_AUDIO_DROP_ASKED, Some(Settling { stopped: true, .. })) => self.settling = None,
            _ => {}
        }
    }

    /// Whether the chip can be told to start.
    pub(super) fn at_rest(&self, log: &mut Log) -> bool {
        let Some(settling) = self.settling else {
            return true;
        };
        let over = Instant::now() >= settling.until;
        if over && !settling.stopped {
            let _ = writeln!(log.stamp(), "music: the chip did not say that the stream has stopped");
        }
        over
    }

    /// Play or pause was asked for. If a start waits, the page offers
    /// "pause": the start is taken back.
    pub(super) fn toggle_asked(&mut self) {
        if self.settling.is_some() && self.command.take().is_some() {
            set_state(if self.playing.is_some() { State::Paused } else { State::Stopped });
        } else {
            self.command = Some(Command::Toggle);
        }
    }

    /// The chip is coming to rest: a stop has nothing more to stop, and
    /// anything else that was asked for starts a file, and waits.
    pub(super) fn hold(&mut self, log: &mut Log) {
        let Some(command) = self.command.filter(|_| self.count() != 0) else {
            return;
        };
        if command == Command::Stop {
            self.command = None;
            self.close();
            say(|now| now.percent = 0);
            set_state(State::Stopped);
            return;
        }
        if let Some(n) = self.named(command) {
            // Another file: the paused one is done with, and one more
            // "next" counts from the new one.
            self.close();
            self.command = Some(Command::Play(n));
            say(|now| {
                now.current = n as u8;
                now.percent = 0;
            });
        }
        if super::state() != State::Starting {
            let _ = writeln!(log.stamp(), "music: {:?} asked for, waits until the chip is at rest", command);
            set_state(State::Starting);
        }
    }
}
