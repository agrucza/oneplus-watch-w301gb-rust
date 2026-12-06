//! The watch face, after the "Nightwatch OS" design (round kit, screen 01):
//! sixty ticks around the rim that light up with the seconds and a dot
//! that goes round with them, the hours in red over the minutes in white,
//! a date tag above them, an arc for the battery on the left and one for
//! the steps on the right, two pills below the time, and a line of text
//! bent along the top and the bottom.
//!
//! The design's small text is 9 to 12 pixels, which is under a millimetre
//! on this panel; labels and values are about 18 pixels here. Its scan
//! lines and vignette over the whole picture are left out. What the
//! firmware has no data for yet (steps, unread messages) is shown as
//! dashes, dimmed.
//!
//! `Face` is the screen (`ui::screen`): it is told the time and what the
//! watch knows of its wearer, says which parts of its picture changed by
//! that, and draws them.
//!
//! The face is a list of elements. Each has a rectangle (`rect`), a number
//! that stands for what it shows right now (`key`) and a routine that
//! draws it (`draw`). The screen compares the keys with those it last
//! handed over and names only the rectangles of the elements whose key
//! changed (see `ui::display::changes`). The second dot moves; for it the
//! rectangle depends on the state, and both the old and the new place
//! have to be repainted. Elements are drawn in the order of their
//! numbers, so the glow of a digit lies under every digit.
//!
//! Nothing in here depends on the watch: it draws into any
//! `embedded-graphics` target, which is how the preview pictures on the PC
//! are made from the same code.

mod elements;
mod rings;

use embedded_graphics::primitives::Rectangle;

use crate::ui::screen::{Links, Message, Screen, Told, Wish};
use crate::ui::theme;
pub use crate::ui::theme::{whole, SIZE};
use crate::logic::font::Paint;
pub use elements::{around, draw, key, overlap, rect, ELEMENTS};
pub(super) use rings::{direction, ring_segment};

/// What the face shows.
#[derive(Clone, Copy)]
pub struct State {
    /// Local time; `None` if the clock is not set.
    pub time: Option<Time>,
    /// Battery charge in percent and whether power is connected.
    pub battery: Option<(u8, bool)>,
    /// Heart rate in beats a minute, if a measurement has one.
    pub heart: Option<u16>,
    /// Steps today, as far as known.
    pub steps: Option<u32>,
    /// The steps a day at which the steps' arc is full.
    pub step_goal: u32,
    /// Who is connected over Bluetooth.
    pub links: Links,
}

#[derive(Clone, Copy)]
pub struct Time {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// 1 = Monday ... 7 = Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}


/// The screen itself.
pub struct Face {
    /// What the face shows now.
    state: State,
    /// What every element showed, and where it was, when the changed
    /// parts were last handed over (`changed`).
    keys: [Option<u32>; ELEMENTS],
    rects: [Rectangle; ELEMENTS],
}

impl Face {
    pub const fn new() -> Self {
        Self { state: State { time: None, battery: None, heart: None, steps: None, step_goal: 0, links: Links::NONE }, keys: [None; ELEMENTS], rects: [Rectangle::zero(); ELEMENTS] }
    }
}

impl Screen for Face {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Told(Told::Clock(time)) => self.state.time = time,
            Message::Told(Told::Body(body)) => {
                self.state.battery = body.battery;
                self.state.heart = body.heart;
                self.state.steps = body.steps;
            }
            Message::Told(Told::StepGoal(goal)) => self.state.step_goal = goal,
            Message::Told(Told::Links(links)) => self.state.links = links,
            // The face has nothing to tap, and its picture keeps while
            // it is away.
            _ => {}
        }
        None
    }

    /// The rectangles of the elements that show something else than
    /// when this was last asked; of one that moved, where it was too.
    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        for n in 0..ELEMENTS {
            let key = Some(key(n, &self.state));
            if self.keys[n] != key {
                let now = rect(n, &self.state);
                let before = self.rects[n];
                if self.keys[n].is_some() && overlap(&before, &now) {
                    // Moved a little: one rectangle round both places
                    // is cheaper to repaint than two that overlap.
                    into(around(&before, &now));
                } else {
                    if self.keys[n].is_some() {
                        into(before);
                    }
                    into(now);
                }
                self.keys[n] = key;
                self.rects[n] = now;
            }
        }
    }

    /// The background, then every element that reaches into `clip`, cut
    /// off at its edge.
    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        theme::clear(target, clip);
        for n in 0..ELEMENTS {
            if overlap(&self.rects[n], clip) {
                draw(target, clip, n, &self.state);
            }
        }
    }
}
