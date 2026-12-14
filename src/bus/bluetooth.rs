//! What is said about Bluetooth on the bus: the states its units in
//! `system::bluetooth` write for the screens, and the requests the
//! display task hands them.
//!
//! The units are being moved here one at a time; those not moved yet
//! are still asked directly by the display task.

use crate::bus::{wake_main, Commands, State};
use crate::logic::bluetooth::call::{Stage, NUMBER_MAX};
use crate::logic::bluetooth::inquiry::{Found, List};
use crate::logic::bluetooth::pair_table;
use crate::logic::transfer::Progress;

/// How far a sound sent to headphones is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Idle,
    Playing,
    /// The chip said it has played everything.
    Played,
    /// The file could not be used, the chip could not be told, or it
    /// stopped asking.
    Failed,
}

/// Written by `system::bluetooth::tone`: how far the sound is, and a
/// count of how often that has changed. A sound's end stays here until
/// the next sound begins; by the count a reader can tell an end it has
/// seen from a new one.
pub static TONE: State<(Tone, u32), 1> = State::new((Tone::Idle, 0));

/// Requests to the unit that plays a sound to headphones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToneRequest {
    /// Play the test sound.
    Play,
}

static TONE_REQUESTS: Commands<ToneRequest, 1> = Commands::new();

/// Hand a request to the tone unit (the display task). One that finds
/// no room is let go: the same was asked a moment ago and not taken yet.
pub fn ask_tone(request: ToneRequest) {
    let _ = TONE_REQUESTS.send(request);
    wake_main();
}

/// The next request for the tone unit, if one waits (the main task).
pub fn take_tone_request() -> Option<ToneRequest> {
    TONE_REQUESTS.take()
}

/// What the watch does with a phone call's sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallSound {
    /// Codec and amplifier are not up (yet).
    Off,
    /// The call is heard on the watch.
    On,
    /// They could not be brought up.
    Failed,
}

/// The phone call there is, if `stage` says there is one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CallState {
    pub stage: Stage,
    /// When the call came on, in seconds since the start.
    pub since: u32,
    pub number: [u8; NUMBER_MAX],
    pub number_len: u8,
    /// The phone sends the call's sound to the watch.
    pub sound_here: bool,
    /// What became of that sound on the watch.
    pub sound: CallSound,
}

/// Written by `system::bluetooth::calls`, and its field `sound` by the
/// audio unit. The display task waits for its changes, so a call
/// lights a dark display.
pub static CALL: State<CallState, 1> = State::new(CallState { stage: Stage::None, since: 0, number: [0; NUMBER_MAX], number_len: 0, sound_here: false, sound: CallSound::Off });

/// What the wearer asks for on the call's page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallRequest {
    /// Answer the call that comes in.
    Answer,
    /// End the call, or turn down the one that comes in.
    HangUp,
}

static CALL_REQUESTS: Commands<CallRequest, 4> = Commands::new();

/// Hand a request to the calls unit (the display task).
pub fn ask_call(request: CallRequest) {
    let _ = CALL_REQUESTS.send(request);
    wake_main();
}

/// The next request for the calls unit, if one waits (the main task).
pub fn take_call_request() -> Option<CallRequest> {
    CALL_REQUESTS.take()
}

/// What goes over Bluetooth right now or is asked of the wearer, and
/// what the wearer has said to it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TransferState {
    /// The transfer or question there is, if any.
    pub now: Option<Progress>,
    /// The wearer's answer to the question since it began: accepted or
    /// denied.
    pub answer: Option<bool>,
    /// The wearer asked for it to be ended since it began.
    pub end_asked: bool,
}

/// Written by `system::bluetooth::pc::progress`. The display task
/// waits for its changes, so a transfer or a question lights a dark
/// display.
pub static TRANSFER: State<TransferState, 1> = State::new(TransferState { now: None, answer: None, end_asked: false });

/// What the wearer says to a transfer or a question.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TransferRequest {
    /// The answer to a question: accept it or deny it.
    Answer(bool),
    /// End the transfer under way.
    End,
}

static TRANSFER_REQUESTS: Commands<TransferRequest, 4> = Commands::new();

/// Hand a request to the unit that keeps the transfer's progress (the
/// display task; the main task for the button). The main task is not
/// woken: the PC's server looks on its next step.
pub fn ask_transfer(request: TransferRequest) {
    let _ = TRANSFER_REQUESTS.send(request);
}

/// The next request about the transfer, if one waits (the main task).
pub fn take_transfer_request() -> Option<TransferRequest> {
    TRANSFER_REQUESTS.take()
}

/// How far the search for headphones is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchStage {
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

/// Written by `system::bluetooth::search`: how far the search is, and
/// a number that counts up whenever `SEARCH_FOUND` or `SEARCH_CHOSEN`
/// changes.
pub static SEARCH: State<(SearchStage, u8), 0> = State::new((SearchStage::Starting, 0));

/// Written by `system::bluetooth::search`: the devices found so far.
pub static SEARCH_FOUND: State<List, 0> = State::new(List::new());

/// Written by `system::bluetooth::search`: the device last tapped, or
/// the one that is connected.
pub static SEARCH_CHOSEN: State<Found, 0> = State::new(Found::NONE);

/// The audio device that is connected, if one is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AudioDevice {
    /// An audio device is connected, whoever began it.
    pub connected: bool,
    /// Its address, as the chip's event gave it.
    pub address: [u8; 6],
}

impl AudioDevice {
    /// Whether `address` (as the pairing table writes it) is the audio
    /// device that is connected.
    pub fn is(&self, address: [u8; 6]) -> bool {
        self.connected && address != [0; 6] && (self.address == address || self.address.iter().rev().eq(address.iter()))
    }
}

/// Written by `system::bluetooth::search`.
pub static AUDIO_DEVICE: State<AudioDevice, 0> = State::new(AudioDevice { connected: false, address: [0; 6] });

/// Written by the display task: the search page is shown, so a search
/// is wanted.
pub static SEARCH_WANTED: State<bool, 0> = State::new(false);

/// Say whether a search is wanted (the display task, from whether the
/// search page is shown).
pub fn want_search(on: bool) {
    if SEARCH_WANTED.get() != on {
        SEARCH_WANTED.set(on);
        wake_main();
    }
}

/// What the wearer asks of the search unit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchRequest {
    /// Search once more after a search has ended.
    Again,
    /// Connect to the device at this place of the list.
    Connect(u8),
    /// Connect to the paired device in this slot of the pairing table
    /// as an audio device (from the page of devices).
    ConnectPaired(u8),
    /// End the audio connection.
    Disconnect,
}

static SEARCH_REQUESTS: Commands<SearchRequest, 4> = Commands::new();

/// Hand a request to the search unit (the display task).
pub fn ask_search(request: SearchRequest) {
    let _ = SEARCH_REQUESTS.send(request);
    wake_main();
}

/// The next request for the search unit, if one waits (the main task).
pub fn take_search_request() -> Option<SearchRequest> {
    SEARCH_REQUESTS.take()
}

/// How far a pairing is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PairingStage {
    Starting,
    Ready,
    Accepted,
    Denied,
    Paired,
    Failed,
    /// No slot is free: a device has to be removed first.
    Full,
    /// Paired, but the table could not be written: gone after a restart.
    NotKept,
}

/// Written by `system::bluetooth::pairing`: how far a pairing is, and
/// the last four characters of the watch's name (zeros while the name
/// has not been built).
pub static PAIRING: State<(PairingStage, [u8; 4]), 0> = State::new((PairingStage::Starting, [0; 4]));

/// What the table of paired devices holds, for the page of devices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PairedDevices {
    /// For each slot that is in use: the device's type and address.
    pub devices: [Option<(u8, [u8; 6])>; pair_table::SLOTS],
    /// The name the table keeps for each slot's device, and its length.
    pub names: [([u8; pair_table::NAME_MAX], u8); pair_table::SLOTS],
    /// The table in memory is not what the file holds: a write failed.
    pub unsaved: bool,
    /// The device that last opened the serial port, as the chip gave
    /// it: the PC that flashes.
    pub serial: [u8; 6],
}

impl PairedDevices {
    /// The device in slot `slot`: its type and its address.
    pub fn device(&self, slot: usize) -> Option<(u8, [u8; 6])> {
        *self.devices.get(slot)?
    }

    /// The name kept for the device in slot `slot`, and its length.
    pub fn name(&self, slot: usize) -> ([u8; pair_table::NAME_MAX], u8) {
        self.names.get(slot).copied().unwrap_or(([0; pair_table::NAME_MAX], 0))
    }

    /// Whether `address` is the device that last opened the serial port.
    pub fn is_serial(&self, address: [u8; 6]) -> bool {
        // Either byte order: which one that event uses has not been seen.
        let mut reversed = self.serial;
        reversed.reverse();
        address != [0; 6] && (self.serial == address || reversed == address)
    }
}

/// Written by `system::bluetooth::pairing`, and its field `serial` by
/// the PC's server through it.
pub static PAIRED: State<PairedDevices, 0> = State::new(PairedDevices { devices: [None; pair_table::SLOTS], names: [([0; pair_table::NAME_MAX], 0); pair_table::SLOTS], unsaved: false, serial: [0; 6] });

/// Written by the display task: the watch is to be found by new
/// devices (the pairing page is shown), and the chip may pair (the
/// pairing page or the search page is shown, or a pairing is asked
/// about). The pairing unit sets either back to false when the chip
/// could not be told.
pub static FIND_WANTED: State<bool, 0> = State::new(false);
pub static PAIR_ALLOWED: State<bool, 0> = State::new(false);

/// Say whether the watch is to be found by new devices (the display
/// task).
pub fn want_found(on: bool) {
    if FIND_WANTED.get() != on {
        FIND_WANTED.set(on);
        wake_main();
    }
}

/// Say whether the chip may pair (the display task).
pub fn allow_pairing(on: bool) {
    if PAIR_ALLOWED.get() != on {
        PAIR_ALLOWED.set(on);
        wake_main();
    }
}

static PAIRING_LEFT: Commands<(), 1> = Commands::new();

/// The pairing page and the search page were left (the display task):
/// the next opening starts afresh, and a device chosen on the search
/// page is no longer accepted without a question. Said again before
/// the unit has taken it, it is one.
pub fn leave_pairing() {
    let _ = PAIRING_LEFT.send(());
    wake_main();
}

/// Whether the pages were left since the last call (the main task).
pub fn take_pairing_left() -> bool {
    PAIRING_LEFT.take().is_some()
}

static PAIRED_REMOVALS: Commands<u8, 4> = Commands::new();

/// Ask for the paired device in `slot` to be removed (the display
/// task).
pub fn ask_remove_paired(slot: u8) {
    let _ = PAIRED_REMOVALS.send(slot);
    wake_main();
}

/// The next slot whose device is to be removed, if one waits (the main
/// task).
pub fn take_remove_paired() -> Option<u8> {
    PAIRED_REMOVALS.take()
}

/// How far the music player is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MusicStage {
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

/// The music player as it is now.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MusicState {
    pub stage: MusicStage,
    /// The track chosen: the one that plays, or would.
    pub current: u8,
    /// How far through its file the playing track is, in hundredths.
    pub percent: u8,
    /// How many tracks the list has.
    pub count: u8,
    /// Counts up whenever the list changes (`MUSIC_TITLES`).
    pub list_changes: u8,
}

/// Written by `system::bluetooth::music`.
pub static MUSIC: State<MusicState, 0> = State::new(MusicState { stage: MusicStage::Stopped, current: 0, percent: 0, count: 0, list_changes: 0 });

/// The most tracks the player's list holds, and the most bytes of a
/// track's name.
pub const MUSIC_TRACKS: usize = 24;
pub const MUSIC_NAME_MAX: usize = 64;

/// A track of the player's list, as the music page needs it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MusicTitle {
    /// What the page calls the file: its title, or its name.
    pub name: [u8; MUSIC_NAME_MAX],
    pub name_len: u8,
    /// It came with the watch and is not to be deleted.
    pub built_in: bool,
}

impl MusicTitle {
    pub const NONE: MusicTitle = MusicTitle { name: [0; MUSIC_NAME_MAX], name_len: 0, built_in: false };

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }
}

/// Written by `system::bluetooth::music` whenever it has read the
/// folders: the first `MUSIC.count` are the tracks, in their order.
pub static MUSIC_TITLES: State<[MusicTitle; MUSIC_TRACKS], 0> = State::new([MusicTitle::NONE; MUSIC_TRACKS]);

/// What is asked of the music player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MusicRequest {
    /// Play this track of the list from its start.
    Play(u8),
    /// Pause what plays, go on with what is paused, start what is chosen.
    Toggle,
    Next,
    Previous,
    Stop,
    /// Take this track off the watch.
    Delete(u8),
    /// Read the folders again: files may have come or gone.
    Rescan,
}

static MUSIC_REQUESTS: Commands<MusicRequest, 4> = Commands::new();

/// Hand a request to the music player (the display task; the main
/// task for a call that comes in and a file that has arrived).
pub fn ask_music(request: MusicRequest) {
    let _ = MUSIC_REQUESTS.send(request);
    wake_main();
}

/// The next request for the music player, if one waits (the main task).
pub fn take_music_request() -> Option<MusicRequest> {
    MUSIC_REQUESTS.take()
}
