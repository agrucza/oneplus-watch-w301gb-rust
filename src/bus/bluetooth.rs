//! What is said about Bluetooth on the bus: the states its units in
//! `system::bluetooth` write for the screens, and the requests the
//! display task hands them.
//!
//! The units are being moved here one at a time; those not moved yet
//! are still asked directly by the display task.

use crate::bus::{wake_main, Commands, State};
use crate::logic::bluetooth::call::{Stage, NUMBER_MAX};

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
