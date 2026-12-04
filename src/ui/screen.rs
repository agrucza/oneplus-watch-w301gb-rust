//! What every screen is to be (`docs/system-design.md`, section 10): a
//! unit with its own state that is told things, says what it asks of
//! the system, and draws itself. It touches no chip, no service and no
//! other screen; so it builds and is tested on the PC as it is.
//!
//! This is the interface on trial. One screen fulfils it so far (the
//! music player's, `ui::music`), and it holds only what that screen
//! needs: a message, a wish or a piece of data is added here when the
//! screen that needs it moves. Not here yet: what a screen wants next
//! with nothing happening (the second, frames, the Bluetooth link), which
//! comes when the display task waits by it.

use embedded_graphics::primitives::Rectangle;

use super::music;
use crate::logic::font::Paint;

/// Everything a screen can be told.
pub enum Message<'a> {
    /// The screen is not the one shown (any more).
    Hidden,
    /// A tap, and a finger resting, at a place.
    Tap { x: i32, y: i32 },
    LongPress { x: i32, y: i32 },
    /// What the system knows that a screen may show, as it is now.
    Data(&'a Data<'a>),
}

/// What the system knows that a screen may show.
pub struct Data<'a> {
    pub player: Player<'a>,
    /// The step of the watch's volume setting, from 0.
    pub volume: u8,
}

/// The music player as the system has it.
pub struct Player<'a> {
    pub state: music::State,
    /// The track that is chosen, and how far through it in hundredths.
    pub current: u8,
    pub percent: u8,
    /// How many tracks there are, and a number that changes whenever
    /// the list does.
    pub count: u8,
    pub changes: u8,
    /// Track `n` of the list, if there is one.
    pub track: &'a dyn Fn(usize) -> Option<Track>,
}

/// A track of the player's list.
#[derive(Clone, Copy)]
pub struct Track {
    pub name: music::Row,
    /// It came with the watch and is not to be deleted.
    pub built_in: bool,
}

/// What a screen asks of the system.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wish {
    Player(PlayerWish),
    /// The watch's volume setting to this step.
    Volume(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayerWish {
    /// Play track `n` of the list from its start.
    Play(usize),
    Stop,
    Previous,
    /// Play, or pause what plays.
    Toggle,
    Next,
    /// Take track `n` off the watch.
    Delete(usize),
}

pub trait Screen {
    /// Something happened. The answer is what the screen asks of the
    /// system for it, if anything.
    fn on(&mut self, message: Message) -> Option<Wish>;

    /// True once after the picture has come to differ from what was
    /// last drawn.
    fn take_changed(&mut self) -> bool;

    /// Draw the picture as it is now. Only pixels inside `clip` are
    /// worked out.
    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle);
}
