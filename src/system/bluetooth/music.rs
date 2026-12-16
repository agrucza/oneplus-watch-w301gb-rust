//! Music played to connected headphones.
//!
//! The Bluetooth chip decodes: it is given the file as it is, MP3 or
//! AAC, in pieces over the serial line, as the stock firmware does
//! (B.70: start 0x08063CF8, the answer to a request 0x080642D6, pause
//! 0x08063C9E):
//!
//! - Start: 0x050C with 1, the player's state "playing" (0x0706: 1 and
//!   eight zeros), 0x0503 with the codec (0 MP3, 1 AAC), the audio
//!   connection's handle, 2 and 1. The chip answers with "started"
//!   (event 0x0507), at which the volume is sent (0x051B, 0 to 15):
//!   always the full one. How loud it is in the ears is the headphones'
//!   own volume, which they are asked to set (0x1113, in hundredths).
//! - The chip asks for data (event 0x050A; bytes 2..3 the piece it
//!   wants). A piece is 0x1400 bytes of the file, so piece n begins at
//!   n times that; it is sent with 0x0508, its number first.
//! - After the last piece of an MP3 file 0x0509 with 01 00; of an AAC
//!   file "not playing" (0x0706 with zeros) and 0x0504 with 01 00.
//! - Pause and stop: "not playing" and 0x0504 with the handle. The
//!   chip goes on through the file for 0.65 s after that (measured by
//!   the pieces it takes), which the wearer does not hear, and would
//!   go on from there, as with the stock firmware. So to go on after a
//!   pause it is told to drop what it holds (0x051A) and started anew,
//!   as for a file that begins at the frame that was heard last
//!   (`going_on`). Nothing is started before the chip is at rest after
//!   a pause or a stop (`settling`).
//! - The chip says when it has played everything it was given (event
//!   0x0512 with 1), that the stream has stopped (0x050B, after a
//!   pause too), that it cannot play the file (0x050C),
//!   and passes on the headphones' buttons (0x0703 play, 0x0705 pause,
//!   0x0706 next, 0x0707 previous).

mod chip_events;
mod frames;
mod going_on;
mod library;
mod settling;

pub use library::read_index;
use settling::Settling;

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::bus::bluetooth::{take_music_request, MusicRequest, MusicState, MusicStage as State, MUSIC, MUSIC_NAME_MAX, MUSIC_TRACKS};
use crate::drivers::cypress::{self, Link};
use crate::log::Log;
use crate::system::bluetooth::playlist::{self, List};
use crate::system::storage::{FileReader, Partition};

/// Without a request for this long while playing, the music is given
/// up; the stock firmware's watchdog allows about as much.
const QUIET: Duration = Duration::from_millis(3000);
/// How long the chip has to say that it has played out what it was
/// given before the next file is started regardless.
const SWITCH_WITHIN: Duration = Duration::from_millis(3000);
/// The folder of music on the log volume (the stock firmware's), and
/// the folder on the image volume with the file that came with the watch.
const FOLDER: &str = "music";
const BUILT_IN: &str = "packetA/tone";

// What is said on the bus has room for the whole list.
const _: () = assert!(playlist::MOST <= MUSIC_TRACKS && playlist::NAME_MAX <= MUSIC_NAME_MAX);

/// What the wearer asks of the player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Command {
    /// Play track `n` of the list from its start.
    Play(usize),
    /// Pause what plays, go on with what is paused, start what is chosen.
    Toggle,
    Next,
    Previous,
    Stop,
}

fn state() -> State {
    MUSIC.get().stage
}

/// Change what is said of the player (`bus::bluetooth::MUSIC`).
fn say(change: impl FnOnce(&mut MusicState)) {
    let mut now = MUSIC.get();
    change(&mut now);
    MUSIC.set(now);
}

fn set_state(state: State) {
    say(|now| now.stage = state);
    crate::hal::wake::nudge();
}

fn current() -> usize {
    MUSIC.get().current as usize
}

/// A file on its way.
struct Playing {
    file: FileReader,
    codec: u8,
    size: u32,
    /// Where the next read of the file begins.
    position: u32,
    /// The end of the file was told to the chip.
    ended: bool,
    paused: bool,
    /// The place in the file the chip was last started at: 0, or after
    /// a pause a frame's beginning.
    from: u32,
    /// The place of the chip's piece 0: `from`, unless the chip does not
    /// begin with 0.
    origin: i64,
    /// Started, and nothing asked for yet.
    fresh: bool,
    last_request: Instant,
    started: Instant,
    requests: u32,
    /// Pieces the chip asked for that did not follow the one before.
    jumps: u16,
    slowest_ms: u32,
}

pub struct Music {
    playing: Option<Playing>,
    /// A track to start once the chip has played out what it has, or
    /// at this time at the latest.
    pending: Option<(usize, Instant)>,
    /// The audio connection's handle.
    handle: [u8; 2],
    /// The headphones' own volume to ask for, in hundredths, and the
    /// handle of the connection it is asked over.
    headphones: u8,
    remote: [u8; 2],
    /// Files in a row the chip could not play.
    refused: u8,
    /// The music files, as the folders were last read.
    list: List,
    /// The folders are to be read again; at a start they are.
    rescan: bool,
    /// A track to be deleted: its number in the list plus 1; 0 for none.
    delete: usize,
    /// A command not yet taken.
    command: Option<Command>,
    /// The chip was told to stop and is not at rest yet.
    settling: Option<Settling>,
}

impl Music {
    pub const fn new() -> Self {
        Self { playing: None, pending: None, handle: [1, 0], headphones: 0, remote: [0, 0], refused: 0, list: List::new(), rescan: true, delete: 0, command: None, settling: None }
    }

    /// How many tracks the list has.
    pub fn count(&self) -> usize {
        self.list.len as usize
    }

    /// Track `n` of the list.
    pub fn track(&self, n: usize) -> Option<playlist::Track> {
        self.list.tracks().get(n).copied()
    }

    /// True while the chip's requests for data are the music's.
    pub fn active(&self) -> bool {
        self.playing.is_some() || self.pending.is_some()
    }

    /// True while the chip asks for music every fraction of a second: a
    /// title plays or is about to, and is not paused; or the chip is
    /// coming to rest.
    pub fn streaming(&self) -> bool {
        self.pending.is_some() || self.settling.is_some() || self.playing.as_ref().is_some_and(|p| !p.paused)
    }

    fn close(&mut self) {
        if let Some(playing) = self.playing.take() {
            playing.file.close();
        }
    }

    /// Ask the headphones to set their own volume.
    async fn ask_headphones(&mut self, link: &mut Link, log: &mut Log) {
        let sent = link.send(cypress::CMD_HEADPHONE_VOLUME, &[self.remote[0], self.remote[1], self.headphones]).await;
        let _ = writeln!(log.stamp(), "music: the headphones are asked for volume {} of 100: {}", self.headphones, if sent { "sent" } else { "NOT sent" });
    }

    async fn send_start(&mut self, link: &mut Link, codec: u8) -> bool {
        let mut status = [0u8; 9];
        status[0] = 1;
        link.send(cypress::CMD_AUDIO_OUTPUT, &[1]).await && link.send(cypress::CMD_PLAYER_STATUS, &status).await && link.send(cypress::CMD_AUDIO_START, &[codec, self.handle[0], self.handle[1], 2, 1]).await
    }

    /// Only the commands; a pause and a stop go through `halt`.
    async fn send_stop(&mut self, link: &mut Link) -> bool {
        link.send(cypress::CMD_PLAYER_STATUS, &[0; 9]).await && link.send(cypress::CMD_AUDIO_STOP, &self.handle).await
    }

    /// The track a command names, or the one before or after.
    fn named(&self, command: Command) -> Option<usize> {
        let tracks = self.count();
        match command {
            Command::Play(n) => Some(n.min(tracks - 1)),
            Command::Next => Some((current() + 1) % tracks),
            Command::Previous => Some((current() + tracks - 1) % tracks),
            Command::Toggle | Command::Stop => None,
        }
    }

    /// Start track `n` from its beginning.
    async fn begin(&mut self, n: usize, link: &mut Link, image: Partition, files: Partition, log: &mut Log) {
        self.close();
        self.pending = None;
        let Some(track) = self.track(n) else {
            set_state(State::Stopped);
            return;
        };
        say(|now| {
            now.current = n as u8;
            now.percent = 0;
        });
        let mut path = [0u8; 16 + playlist::NAME_MAX];
        let folder = if track.built_in { BUILT_IN } else { FOLDER };
        let len = folder.len() + 1 + track.name_len as usize;
        path[..folder.len()].copy_from_slice(folder.as_bytes());
        path[folder.len()] = b'/';
        path[folder.len() + 1..len].copy_from_slice(&track.name[..track.name_len as usize]);
        let path = core::str::from_utf8(&path[..len]).unwrap_or("");
        let opened = FileReader::open(if track.built_in { image } else { files }, path);
        let (Ok(file), Some(codec)) = (opened, playlist::codec(track.name())) else {
            let _ = writeln!(log.stamp(), "music: track {} could not be opened", n + 1);
            set_state(State::Failed);
            return;
        };
        let size = file.len();
        // What the chip still holds of another file is not wanted.
        let sent = link.send(cypress::CMD_AUDIO_DROP, &[]).await && self.send_start(link, codec).await;
        // The name stays out of the log: it is the wearer's music.
        let _ = writeln!(log.stamp(), "music: track {} of {}, codec {}, {} bytes, {} pieces: start {}", n + 1, self.count(), codec, size, track.pieces(), if sent { "sent" } else { "NOT sent" });
        if !sent {
            file.close();
            set_state(State::Failed);
            return;
        }
        let now = Instant::now();
        self.playing = Some(Playing { file, codec, size, position: 0, ended: false, paused: false, from: 0, origin: 0, fresh: true, last_request: now, started: now, requests: 0, jumps: 0, slowest_ms: 0 });
        set_state(State::Starting);
        let _ = log.flush();
    }

    /// The file is through, or the chip gave it up: the next one, or
    /// the one waited for, or nothing after the last.
    async fn finished(&mut self, link: &mut Link, image: Partition, files: Partition, log: &mut Log) {
        if let Some(playing) = self.playing.as_ref() {
            let _ = writeln!(log.stamp(), "music: track {} is over: {} requests, {} out of order, slowest {} ms apart, {} s", current() + 1, playing.requests, playing.jumps, playing.slowest_ms, playing.started.elapsed().as_secs());
        }
        self.close();
        let next = match self.pending.take() {
            Some((n, _)) => Some(n),
            None => Some(current() + 1).filter(|&n| n < self.count()),
        };
        match next {
            Some(n) => self.begin(n, link, image, files, log).await,
            None => {
                let _ = self.send_stop(link).await;
                say(|now| now.percent = 0);
                set_state(State::Stopped);
            }
        }
    }

    /// Do what was asked of the player, and look after one that plays.
    /// Called by the main loop every pass. `handle` is the audio
    /// connection's; `headphones` is the volume to ask the headphones
    /// for, in hundredths, and the handle to ask over.
    #[allow(clippy::too_many_arguments)]
    pub async fn poll(&mut self, link: &mut Link, image: Partition, files: Partition, connected: bool, handle: [u8; 2], headphones: (u8, [u8; 2]), log: &mut Log) {
        // What was asked for since the last pass (`bus::bluetooth`): of
        // commands and of deletions the last one counts.
        while let Some(request) = take_music_request() {
            match request {
                MusicRequest::Play(n) => self.command = Some(Command::Play(n as usize & 0x7F)),
                MusicRequest::Toggle => self.toggle_asked(),
                MusicRequest::Next => self.command = Some(Command::Next),
                MusicRequest::Previous => self.command = Some(Command::Previous),
                MusicRequest::Stop => self.command = Some(Command::Stop),
                MusicRequest::Delete(n) => self.delete = n as usize + 1,
                MusicRequest::Rescan => self.rescan = true,
            }
        }
        if core::mem::take(&mut self.rescan) && self.playing.is_none() {
            self.scan(image, files, log);
        }
        self.handle = handle;
        if !link.is_open() {
            return;
        }
        // The headphones went away.
        if !connected && self.active() {
            let _ = writeln!(log.stamp(), "music: the headphones are gone, stopped");
            self.close();
            self.pending = None;
            set_state(State::Stopped);
        }
        // The volume setting was changed while music plays.
        self.remote = headphones.1;
        if headphones.0 != self.headphones {
            self.headphones = headphones.0;
            if self.playing.as_ref().is_some_and(|p| !p.paused) {
                self.ask_headphones(link, log).await;
            }
        }
        if let Some(playing) = self.playing.as_ref() {
            if !playing.paused && playing.last_request.elapsed() > QUIET {
                let _ = writeln!(log.stamp(), "music: no request for {} ms, after {} requests, end told: {}", QUIET.as_millis(), playing.requests, playing.ended);
                if playing.ended {
                    // The chip took everything and did not say so.
                    self.finished(link, image, files, log).await;
                } else {
                    self.close();
                    self.pending = None;
                    let _ = self.send_stop(link).await;
                    set_state(State::Failed);
                }
            }
        }
        if let Some((n, until)) = self.pending {
            if Instant::now() > until {
                let _ = writeln!(log.stamp(), "music: the chip did not say it is through; the next track is started regardless");
                self.begin(n, link, image, files, log).await;
            }
        }
        let delete = core::mem::take(&mut self.delete);
        if delete != 0 {
            let _ = self.remove(delete - 1, link, image, files, log).await;
        }
        if !connected || self.at_rest(log) {
            self.settling = None;
        } else {
            self.hold(log);
            return;
        }
        let Some(command) = self.command.take() else {
            return;
        };
        if self.count() == 0 {
            return;
        }
        if !connected {
            if command != Command::Stop {
                let _ = writeln!(log.stamp(), "music: {:?} asked for with no headphones connected", command);
                set_state(State::NoHeadphones);
            }
            return;
        }
        let _ = writeln!(log.stamp(), "music: {:?} asked for, state {:?}", command, state());
        let target = match command {
            Command::Play(_) | Command::Next | Command::Previous => self.named(command),
            Command::Toggle => match self.playing.as_mut() {
                Some(playing) if !playing.paused => {
                    let sent = self.halt(link).await;
                    let _ = writeln!(log.stamp(), "music: paused: {}", if sent { "sent" } else { "NOT sent" });
                    set_state(State::Paused);
                    None
                }
                Some(playing) => {
                    playing.go_back_to_heard(log);
                    playing.paused = false;
                    playing.last_request = Instant::now();
                    let codec = playing.codec;
                    let sent = link.send(cypress::CMD_AUDIO_DROP, &[]).await && self.send_start(link, codec).await;
                    let _ = writeln!(log.stamp(), "music: going on: {}", if sent { "sent" } else { "NOT sent" });
                    set_state(State::Starting);
                    None
                }
                None => Some(current()),
            },
            Command::Stop => {
                if self.active() {
                    let sent = self.halt(link).await;
                    self.close();
                    self.pending = None;
                    let _ = writeln!(log.stamp(), "music: stopped: {}", if sent { "sent" } else { "NOT sent" });
                }
                say(|now| now.percent = 0);
                set_state(State::Stopped);
                None
            }
        };
        let Some(n) = target else {
            let _ = log.flush();
            return;
        };
        match self.playing.as_mut() {
            // While one plays: no more of it, and the new one once the
            // chip has played out what it holds (the stock firmware's
            // way: 0x0509 for MP3, a stop for AAC).
            Some(playing) if !playing.paused => {
                playing.paused = true;
                let sent = if playing.codec == 0 { link.send(cypress::CMD_AUDIO_NO_MORE, &[1, 0]).await } else { self.send_stop(link).await };
                let _ = writeln!(log.stamp(), "music: track {} is to follow; the one playing is ended: {}", n + 1, if sent { "sent" } else { "NOT sent" });
                say(|now| {
                    now.current = n as u8;
                    now.percent = 0;
                });
                self.pending = Some((n, Instant::now() + SWITCH_WITHIN));
                set_state(State::Starting);
            }
            _ => self.begin(n, link, image, files, log).await,
        }
        let _ = log.flush();
    }
}
