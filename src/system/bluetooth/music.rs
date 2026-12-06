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
//! - Pause and stop: "not playing" and 0x0504 with the handle. To go on
//!   after a pause the start is sent again; the chip then asks for
//!   piece 0 (measured), and is given the piece the file had come to.
//! - The chip says when it has played everything it was given (event
//!   0x0512 with 1), that the stream has stopped (0x050B, after a
//!   pause too), that it cannot play the file (0x050C),
//!   and passes on the headphones' buttons (0x0703 play, 0x0705 pause,
//!   0x0706 next, 0x0707 previous).

use core::cell::RefCell;
use core::fmt::Write;
use core::sync::atomic::{AtomicU8, Ordering};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Duration, Instant};

use crate::drivers::cypress::{self, Link};
use crate::log::Log;
use crate::system::bluetooth::playlist::{self, List, PIECE};
use crate::system::storage::{self, FileReader, Partition};

/// Without a request for this long while playing, the music is given
/// up; the stock firmware's watchdog allows about as much.
const QUIET: Duration = Duration::from_millis(3000);
/// How long the chip has to say that it has played out what it was
/// given before the next file is started regardless.
const SWITCH_WITHIN: Duration = Duration::from_millis(3000);
/// The folder of music on the log volume (the stock firmware's), and
/// the folder on the image volume with the file that came with the watch.
/// How many pieces the chip holds ahead of what it plays (measured: it
/// asks for five in quick succession before it says it has started).
const AHEAD: u32 = 5;
const FOLDER: &str = "music";
const BUILT_IN: &str = "packetA/tone";

/// How far the player is, for the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Stopped,
    /// The chip was told to start and has not asked for data yet.
    Starting,
    Playing,
    Paused,
    /// The file could not be read, the chip could not be told, it
    /// stopped asking, or it said it cannot play the file.
    Failed,
    /// Asked to play with no headphones connected.
    NoHeadphones,
}

/// What the wearer asks of the player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    /// Play track `n` of the list from its start.
    Play(usize),
    /// Pause what plays, go on with what is paused, start what is chosen.
    Toggle,
    Next,
    Previous,
    Stop,
}

static STATE: AtomicU8 = AtomicU8::new(0);
/// The track chosen: the one that plays, or would.
static CURRENT: AtomicU8 = AtomicU8::new(0);
/// How far through its file the playing track is, in hundredths.
static PERCENT: AtomicU8 = AtomicU8::new(0);
/// A command not yet taken: 0 none, 1 toggle, 2 next, 3 previous,
/// 4 stop, 0x80 + n play track n.
static COMMAND: AtomicU8 = AtomicU8::new(0);
/// Counts up whenever the list changes.
static CHANGES: AtomicU8 = AtomicU8::new(0);
/// The list is to be read from the folders again.
static RESCAN: AtomicU8 = AtomicU8::new(1);
static LIST: Mutex<CriticalSectionRawMutex, RefCell<List>> = Mutex::new(RefCell::new(List::new()));

pub fn state() -> State {
    match STATE.load(Ordering::Relaxed) {
        1 => State::Starting,
        2 => State::Playing,
        3 => State::Paused,
        4 => State::Failed,
        5 => State::NoHeadphones,
        _ => State::Stopped,
    }
}

fn set_state(state: State) {
    STATE.store(state as u8, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

pub fn current() -> usize {
    CURRENT.load(Ordering::Relaxed) as usize
}

pub fn percent() -> u8 {
    PERCENT.load(Ordering::Relaxed)
}

pub fn changes() -> u8 {
    CHANGES.load(Ordering::Relaxed)
}

/// How many tracks the list has.
pub fn count() -> usize {
    LIST.lock(|list| list.borrow().len as usize)
}

/// Track `n` of the list.
pub fn track(n: usize) -> Option<playlist::Track> {
    LIST.lock(|list| list.borrow().tracks().get(n).copied())
}

/// The list of titles as read from the music folder at the last scan;
/// main task only.
fn index() -> &'static mut ([u8; playlist::INDEX_MAX], usize) {
    static mut INDEX: ([u8; playlist::INDEX_MAX], usize) = ([0; playlist::INDEX_MAX], 0);
    // Safety: only the main task runs this, one use at a time.
    unsafe { &mut *(&raw mut INDEX) }
}

/// Read the list of titles from the music folder; empty if there is none.
pub fn read_index(files: Partition) -> &'static [u8] {
    let index = index();
    index.1 = 0;
    if let Ok(mut file) = FileReader::open(files, "music/NAMES.TXT") {
        index.1 = file.read(&mut index.0).unwrap_or(0);
        file.close();
    }
    &index.0[..index.1]
}

/// Ask something of the player (the display task).
pub fn command(command: Command) {
    COMMAND.store(
        match command {
            Command::Toggle => 1,
            Command::Next => 2,
            Command::Previous => 3,
            Command::Stop => 4,
            Command::Play(n) => 0x80 | (n as u8 & 0x7F),
        },
        Ordering::Relaxed,
    );
    crate::hal::wake::nudge();
}

/// A track to be deleted: its number in the list plus 1; 0 for none.
static DELETE: AtomicU8 = AtomicU8::new(0);

/// Ask for track `n` to be taken off the watch (the display task).
pub fn delete(n: usize) {
    DELETE.store(n as u8 + 1, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// Have the folders read again (the display task, when the page opens).
pub fn rescan() {
    RESCAN.store(1, Ordering::Relaxed);
    crate::hal::wake::nudge();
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
    /// What is added to the number of the piece the chip asks for to
    /// get the piece of the file: 0 from a file's start. Measured: the
    /// chip counts from 0 again after a pause.
    base: i64,
    /// After a pause: the piece of the file to go on with, at the
    /// chip's next request.
    resume: Option<u32>,
    last_request: Instant,
    started: Instant,
    requests: u32,
    /// Pieces the chip asked for that did not follow the one before.
    jumps: u16,
    slowest_ms: u32,
}

/// The piece being sent: its number in two bytes, then the file's bytes.
fn piece() -> &'static mut [u8; 2 + PIECE as usize] {
    static mut BUFFER: [u8; 2 + PIECE as usize] = [0; 2 + PIECE as usize];
    // Safety: only the main task runs this, one use at a time.
    unsafe { &mut *(&raw mut BUFFER) }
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
}

impl Music {
    pub const fn new() -> Self {
        Self { playing: None, pending: None, handle: [1, 0], headphones: 0, remote: [0, 0], refused: 0 }
    }

    /// True while the chip's requests for data are the music's.
    pub fn active(&self) -> bool {
        self.playing.is_some() || self.pending.is_some()
    }

    /// True while the chip asks for music every fraction of a second: a
    /// title plays or is about to, and is not paused.
    pub fn streaming(&self) -> bool {
        self.pending.is_some() || self.playing.as_ref().is_some_and(|p| !p.paused)
    }

    fn close(&mut self) {
        if let Some(playing) = self.playing.take() {
            playing.file.close();
        }
    }

    /// Take track `n` off the watch: music that plays is stopped, the
    /// file deleted, its line taken out of the list of titles and the
    /// folders read again. The file that came with the watch stays: it
    /// is on a volume that is not written. True if the file is gone.
    pub async fn remove(&mut self, n: usize, link: &mut Link, image: Partition, files: Partition, log: &mut Log) -> bool {
        let Some(track) = track(n) else {
            return false;
        };
        if track.built_in {
            let _ = writeln!(log.stamp(), "music: track {} came with the watch and is not deleted", n + 1);
            return false;
        }
        if self.active() {
            self.close();
            self.pending = None;
            let _ = self.send_stop(link).await;
            PERCENT.store(0, Ordering::Relaxed);
            set_state(State::Stopped);
        }
        // The name stays out of the log: it is the wearer's music.
        let deleted = storage::delete(files, "MUSIC", track.name());
        let mut listed = true;
        if deleted.is_ok() && playlist::index_title(read_index(files), track.name()).is_some() {
            static mut REST: [u8; playlist::INDEX_MAX] = [0; playlist::INDEX_MAX];
            // Safety: only the main task runs this, one use at a time.
            let rest = unsafe { &mut *(&raw mut REST) };
            let (index, len) = index();
            let kept = playlist::index_without(&index[..*len], track.name(), rest);
            listed = storage::FileWriter::create(files, "MUSIC", playlist::INDEX).is_ok_and(|mut writer| {
                let written = kept == 0 || writer.write(&rest[..kept]).is_ok();
                writer.finish().is_ok() && written
            });
        }
        let _ = writeln!(log.stamp(), "music: track {} of {} deleted: {:?}{}", n + 1, count(), deleted, if listed { "" } else { "; the list of titles could NOT be written" });
        // The chosen track keeps its place where it can.
        if n < current() {
            CURRENT.store(current() as u8 - 1, Ordering::Relaxed);
        }
        Self::scan(image, files, log);
        let _ = log.flush();
        deleted.is_ok()
    }

    /// As `remove`, for the track the page calls `title`.
    pub async fn remove_title(&mut self, title: &str, link: &mut Link, image: Partition, files: Partition, log: &mut Log) -> bool {
        let found = (0..count()).find(|&n| track(n).is_some_and(|t| t.shown().eq_ignore_ascii_case(title) || t.name().eq_ignore_ascii_case(title)));
        match found {
            Some(n) => self.remove(n, link, image, files, log).await,
            None => {
                let _ = writeln!(log.stamp(), "music: no track of the name asked for");
                false
            }
        }
    }

    /// Read the list of files from the two folders.
    fn scan(image: Partition, files: Partition, log: &mut Log) {
        // Built in place: the list is too large to be passed around.
        static mut SCANNED: List = List::new();
        // Safety: only the main task runs this, one use at a time.
        let list = unsafe { &mut *(&raw mut SCANNED) };
        *list = List::new();
        let mut skipped = 0;
        let titles = read_index(files);
        let in_folder = storage::list_files(files, FOLDER, |name, size| {
            if !list.add_titled(name, size, false, playlist::index_title(titles, name)) && !name.eq_ignore_ascii_case(playlist::INDEX) {
                skipped += 1;
            }
        });
        let own = list.len;
        // The file that came with the watch, unless the music folder
        // holds one of the same name (the stock firmware put a copy
        // there).
        let built_in = storage::list_files(image, BUILT_IN, |name, size| {
            if playlist::codec(name).is_some() && !list.holds(name) && !list.add(name, size, true) {
                skipped += 1;
            }
        });
        let _ = writeln!(log.stamp(), "music: {} files in the music folder ({:?}), {} that came with the watch ({:?}); {} others passed over", own, in_folder, list.len - own, built_in, skipped);
        LIST.lock(|shared| *shared.borrow_mut() = *list);
        if current() >= list.len as usize {
            CURRENT.store(0, Ordering::Relaxed);
        }
        CHANGES.fetch_add(1, Ordering::Relaxed);
        crate::hal::wake::nudge();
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

    async fn send_stop(&mut self, link: &mut Link) -> bool {
        link.send(cypress::CMD_PLAYER_STATUS, &[0; 9]).await && link.send(cypress::CMD_AUDIO_STOP, &self.handle).await
    }

    /// Start track `n` from its beginning.
    async fn begin(&mut self, n: usize, link: &mut Link, image: Partition, files: Partition, log: &mut Log) {
        self.close();
        self.pending = None;
        let Some(track) = track(n) else {
            set_state(State::Stopped);
            return;
        };
        CURRENT.store(n as u8, Ordering::Relaxed);
        PERCENT.store(0, Ordering::Relaxed);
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
        let _ = writeln!(log.stamp(), "music: track {} of {}, codec {}, {} bytes, {} pieces: start {}", n + 1, count(), codec, size, track.pieces(), if sent { "sent" } else { "NOT sent" });
        if !sent {
            file.close();
            set_state(State::Failed);
            return;
        }
        let now = Instant::now();
        self.playing = Some(Playing { file, codec, size, position: 0, ended: false, paused: false, base: 0, resume: None, last_request: now, started: now, requests: 0, jumps: 0, slowest_ms: 0 });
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
            None => Some(current() + 1).filter(|&n| n < count()),
        };
        match next {
            Some(n) => self.begin(n, link, image, files, log).await,
            None => {
                let _ = self.send_stop(link).await;
                PERCENT.store(0, Ordering::Relaxed);
                set_state(State::Stopped);
            }
        }
    }

    /// Take a packet from the chip if it belongs to the music; `start`
    /// is the beginning of its payload. Requests are answered here.
    pub async fn event(&mut self, opcode: u16, start: &[u8], link: &mut Link, image: Partition, files: Partition, log: &mut Log) -> bool {
        match opcode {
            cypress::EVT_AUDIO_STATUS => self.playing.is_some() && start == [0],
            cypress::EVT_AUDIO_DATA_REQUEST => {
                let Some(playing) = self.playing.as_mut() else {
                    return self.pending.is_some();
                };
                if start.len() < 6 || playing.paused {
                    return true;
                }
                let want = u16::from_le_bytes([start[2], start[3]]) as u32;
                let waited = playing.last_request.elapsed().as_millis() as u32;
                playing.last_request = Instant::now();
                playing.requests += 1;
                if playing.requests > 1 {
                    playing.slowest_ms = playing.slowest_ms.max(waited);
                }
                if playing.requests <= 6 {
                    let _ = writeln!(log.stamp(), "music: request {}: wants piece {}, has {}, {} ms after the one before", playing.requests, want, u16::from_le_bytes([start[4], start[5]]), waited);
                }
                if state() == State::Starting {
                    set_state(State::Playing);
                }
                // Going on after a pause: whatever piece the chip asks
                // for first is the one the file goes on with.
                if let Some(piece) = playing.resume.take() {
                    playing.base = piece as i64 - want as i64;
                    let _ = writeln!(log.stamp(), "music: going on at piece {} of the file, which the chip calls {}", piece, want);
                }
                let mut sent = true;
                let mut last = true;
                let in_file = (want as i64 + playing.base).clamp(0, u32::MAX as i64) as u32;
                if let Some((at, len)) = playlist::piece(playing.size, in_file) {
                    if at != playing.position {
                        playing.jumps += 1;
                        if playing.jumps <= 6 {
                            let _ = writeln!(log.stamp(), "music: on to piece {} of the file (byte {}), from byte {}; the chip asked for {}", in_file, at, playing.position, want);
                        }
                        sent = playing.file.seek(at).is_ok();
                    }
                    let buffer = piece();
                    buffer[..2].copy_from_slice(&(want as u16).to_le_bytes());
                    let read = if sent { playing.file.read(&mut buffer[2..2 + len]).unwrap_or(0) } else { 0 };
                    playing.position = at + read as u32;
                    sent = read == len && link.send(cypress::CMD_AUDIO_DATA, &buffer[..2 + len]).await;
                    last = at + len as u32 >= playing.size;
                    let percent = (playing.position as u64 * 100 / playing.size.max(1) as u64) as u8;
                    if PERCENT.swap(percent, Ordering::Relaxed) != percent {
                        crate::hal::wake::nudge();
                    }
                }
                if sent && last && !playing.ended {
                    playing.ended = true;
                    sent = if playing.codec == 0 { link.send(cypress::CMD_AUDIO_NO_MORE, &[1, 0]).await } else { link.send(cypress::CMD_PLAYER_STATUS, &[0; 9]).await && link.send(cypress::CMD_AUDIO_STOP, &[1, 0]).await };
                    let _ = writeln!(log.stamp(), "music: the last piece is out, the chip is told; {} requests", playing.requests);
                }
                if !sent {
                    let _ = writeln!(log.stamp(), "music: a piece could NOT be read or sent");
                    self.close();
                    self.pending = None;
                    let _ = self.send_stop(link).await;
                    set_state(State::Failed);
                }
                true
            }
            cypress::EVT_AUDIO_STARTED if self.playing.is_some() => {
                let sent = link.send(cypress::CMD_AUDIO_VOLUME, &[crate::system::bluetooth::tone::FULL]).await;
                let _ = writeln!(log.stamp(), "music: the chip says it has started; its full level {}", if sent { "sent" } else { "NOT sent" });
                self.ask_headphones(link, log).await;
                true
            }
            cypress::EVT_AUDIO_PLAYED_OUT if self.active() => {
                let _ = writeln!(log.stamp(), "music: the chip says it has played out what it was given ({:?})", start.first());
                // A sound's own "played out" (2) is not the music's.
                if start.first() != Some(&2) {
                    self.refused = 0;
                    self.finished(link, image, files, log).await;
                }
                true
            }
            // The stream has stopped. Measured: this follows a pause
            // half a second later, so by itself it does not say that
            // the file is through.
            cypress::EVT_AUDIO_ENDED if self.active() => {
                let (paused, ended) = self.playing.as_ref().map_or((false, false), |p| (p.paused, p.ended));
                let _ = writeln!(log.stamp(), "music: the chip says the stream has stopped; paused {}, end told {}, a track waiting {}", paused, ended, self.pending.is_some());
                if self.pending.is_some() || ended {
                    // Stopped for the next file, or after the last piece.
                    self.refused = 0;
                    self.finished(link, image, files, log).await;
                } else if self.playing.as_ref().is_some_and(|p| p.started.elapsed() < Duration::from_millis(1500)) {
                    // About the file stopped just before this one.
                } else if !paused {
                    // Not asked for from here: the chip gave up.
                    self.close();
                    PERCENT.store(0, Ordering::Relaxed);
                    set_state(State::Stopped);
                }
                true
            }
            cypress::EVT_AUDIO_FILE_ERROR if self.playing.is_some() => {
                self.refused += 1;
                let _ = writeln!(log.stamp(), "music: the chip cannot play track {} ({} in a row)", current() + 1, self.refused);
                let _ = link.send(cypress::CMD_AUDIO_DROP, &[]).await;
                if self.refused as usize >= count() {
                    self.close();
                    self.pending = None;
                    set_state(State::Failed);
                } else {
                    self.finished(link, image, files, log).await;
                }
                true
            }
            cypress::EVT_AUDIO_DROP_ASKED if self.playing.is_some() => {
                let _ = writeln!(log.stamp(), "music: event 0x050d, answered as the stock firmware does");
                let _ = link.send(cypress::CMD_AUDIO_DROP, &[]).await;
                true
            }
            // The headphones' buttons.
            cypress::EVT_BUTTON_PLAY | cypress::EVT_BUTTON_PAUSE | cypress::EVT_BUTTON_NEXT | cypress::EVT_BUTTON_PREVIOUS => {
                let _ = writeln!(log.stamp(), "music: a button on the headphones ({:#06x}, {} bytes)", opcode, start.len());
                command(match opcode {
                    cypress::EVT_BUTTON_NEXT => Command::Next,
                    cypress::EVT_BUTTON_PREVIOUS => Command::Previous,
                    _ => Command::Toggle,
                });
                true
            }
            _ => false,
        }
    }

    /// Do what was asked of the player, and look after one that plays.
    /// Called by the main loop every pass. `handle` is the audio
    /// connection's; `headphones` is the volume to ask the headphones
    /// for, in hundredths, and the handle to ask over.
    #[allow(clippy::too_many_arguments)]
    pub async fn poll(&mut self, link: &mut Link, image: Partition, files: Partition, connected: bool, handle: [u8; 2], headphones: (u8, [u8; 2]), log: &mut Log) {
        if RESCAN.swap(0, Ordering::Relaxed) != 0 && self.playing.is_none() {
            Self::scan(image, files, log);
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
        let delete = DELETE.swap(0, Ordering::Relaxed) as usize;
        if delete != 0 {
            let _ = self.remove(delete - 1, link, image, files, log).await;
        }
        let command = match COMMAND.swap(0, Ordering::Relaxed) {
            0 => return,
            1 => Command::Toggle,
            2 => Command::Next,
            3 => Command::Previous,
            4 => Command::Stop,
            n => Command::Play((n & 0x7F) as usize),
        };
        let tracks = count();
        if tracks == 0 {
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
            Command::Play(n) => Some(n.min(tracks - 1)),
            Command::Next => Some((current() + 1) % tracks),
            Command::Previous => Some((current() + tracks - 1) % tracks),
            Command::Toggle => match self.playing.as_mut() {
                Some(playing) if !playing.paused => {
                    playing.paused = true;
                    // The chip is given pieces ahead of what it plays,
                    // about five (it takes that many before it starts),
                    // and drops them at a pause: the file goes on from
                    // five before the next one, which repeats a moment
                    // rather than leaving one out.
                    playing.resume = Some((playing.position / PIECE).saturating_sub(AHEAD));
                    playing.ended = false;
                    let sent = self.send_stop(link).await;
                    let _ = writeln!(log.stamp(), "music: paused: {}", if sent { "sent" } else { "NOT sent" });
                    set_state(State::Paused);
                    None
                }
                Some(playing) => {
                    playing.paused = false;
                    playing.last_request = Instant::now();
                    let codec = playing.codec;
                    let sent = self.send_start(link, codec).await;
                    let _ = writeln!(log.stamp(), "music: going on: {}", if sent { "sent" } else { "NOT sent" });
                    set_state(State::Starting);
                    None
                }
                None => Some(current()),
            },
            Command::Stop => {
                if self.active() {
                    self.close();
                    self.pending = None;
                    let sent = self.send_stop(link).await;
                    let _ = writeln!(log.stamp(), "music: stopped: {}", if sent { "sent" } else { "NOT sent" });
                }
                PERCENT.store(0, Ordering::Relaxed);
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
                CURRENT.store(n as u8, Ordering::Relaxed);
                PERCENT.store(0, Ordering::Relaxed);
                self.pending = Some((n, Instant::now() + SWITCH_WITHIN));
                set_state(State::Starting);
            }
            _ => self.begin(n, link, image, files, log).await,
        }
        let _ = log.flush();
    }
}
