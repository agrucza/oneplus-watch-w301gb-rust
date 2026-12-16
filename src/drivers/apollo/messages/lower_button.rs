//! The lower side button.

use super::Fields;

/// What the lower side button did. It is wired to the Apollo, which reports
/// it in messages of kind `KEY`.
///
/// How the Apollo arrives at these (read in its firmware: the edge handler
/// at 0x40FAC, the timer callback at 0x40F00, the sender at 0x40CF8):
///
/// - `Pressed` and `Released` are sent on the edges.
/// - `Clicked` comes 300 ms after a release, from a timer, if the button
///   was held for less than 800 ms and is not pressed again in that time.
/// - Pressed again within those 300 ms, and let go within 300 ms of that
///   press: `DoubleClicked` is sent in place of the second release, and no
///   `Clicked` for either press. Held longer the second time: one
///   `Clicked` after its release, and the first press counts for nothing.
/// - Held: nothing at 800 ms (an inner step that is not sent), then
///   `LongPressed` at 1.5 s and `VeryLongPressed` at 5 s. A release after
///   800 ms gives `Released` and no `Clicked`.
/// - A second release report while none is expected (the button bounces;
///   seen on the watch as two with the same Apollo time) stops the timer,
///   and the `Clicked` that was due never comes.
///
/// Because of the last three points, short presses are counted here from
/// `Pressed` and `Released` (`Apollo::take_short_presses`) wherever every
/// press matters.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Released,
    Pressed,
    Clicked,
    DoubleClicked,
    LongPressed,
    VeryLongPressed,
    /// A value the Apollo's code does not send.
    Other(u32),
}

impl KeyEvent {
    pub fn name(self) -> &'static str {
        match self {
            KeyEvent::Released => "released",
            KeyEvent::Pressed => "pressed",
            KeyEvent::Clicked => "clicked",
            KeyEvent::DoubleClicked => "double click",
            KeyEvent::LongPressed => "long press",
            KeyEvent::VeryLongPressed => "very long press",
            KeyEvent::Other(_) => "unknown event",
        }
    }
}

/// Decode a `KEY` sub-message: the event and the Apollo's uptime in ms.
pub fn key_event(payload: &[u8]) -> (KeyEvent, u32) {
    let field = |n: u32| Fields(payload).find(|&(tag, _)| tag == n).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
    let event = match field(2) {
        0 => KeyEvent::Released,
        1 => KeyEvent::Pressed,
        2 => KeyEvent::Clicked,
        3 => KeyEvent::DoubleClicked,
        4 => KeyEvent::LongPressed,
        5 => KeyEvent::VeryLongPressed,
        other => KeyEvent::Other(other),
    };
    (event, field(3))
}
