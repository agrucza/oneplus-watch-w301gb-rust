//! What is said about Bluetooth on the bus: the states its units in
//! `system::bluetooth` write for the screens, and the requests the
//! display task hands them.
//!
//! The units are being moved here one at a time; those not moved yet
//! are still asked directly by the display task.

use crate::bus::{wake_main, Commands, State};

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
