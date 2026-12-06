//! The sounds app: the watch's own sound files, to be played by a tap.
//!
//! The files are the stock firmware's, on the storage chip. A tap on a
//! row plays it; a tap while something plays ends that.

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::screen::{Message, Screen, Told, Wish};
use crate::ui::theme::{self, BLACK, BONE, CHROME, GREEN, SIZE, STEEL};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_ICON_PLAY, NW_LABEL, NW_MONO};
use crate::logic::audio::sounds::SOUNDS;

const ROWS: usize = SOUNDS.len() + 1;

/// The screen itself (`ui::screen`).
pub struct Sounds {
    /// The sound on its way, if one is.
    playing: Option<usize>,
    changed: bool,
}

impl Sounds {
    pub const fn new() -> Self {
        Self { playing: None, changed: false }
    }
}

impl Screen for Sounds {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Told(Told::Playing(playing)) => {
                self.changed |= playing != self.playing;
                self.playing = playing;
                None
            }
            // The system plays it, or ends what plays.
            Message::Tap { x, y } => tap_at(x, y).map(Wish::Sound),
            _ => None,
        }
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, self.playing);
    }
}

const LEFT: i32 = 72;
const WIDTH: i32 = SIZE - 2 * LEFT;
const TOP: i32 = 72;
const ROW: i32 = 42;

/// The rectangle of row `n`.
pub fn row_rect(n: usize) -> Rectangle {
    Rectangle::new(Point::new(LEFT, TOP + n as i32 * ROW), Size::new(WIDTH as u32, ROW as u32 - 6))
}

/// The sound a tap at (x, y) lands on, if any.
pub fn tap_at(x: i32, y: i32) -> Option<usize> {
    (0..ROWS).find(|&n| row_rect(n).contains(Point::new(x, y)))
}

/// Draw the part of the page that lies in `clip`; `playing` is the sound
/// on its way, if one is.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, playing: Option<usize>) {
    theme::clear(target, clip);
    theme::title(target, clip, "SOUNDS", GREEN);
    for (n, label) in SOUNDS.iter().map(|(label, _)| *label).chain(["RECORD 2 S"]).enumerate() {
        let row = row_rect(n);
        // What plays is a plate in green with black on it.
        let ink = if playing == Some(n) {
            theme::plate(target, clip, &row, 8, GREEN);
            BLACK
        } else {
            theme::frame(target, clip, &row, 8, STEEL);
            BONE
        };
        let (x, y) = (row.top_left.x, row.top_left.y);
        let height = row.size.height as i32;
        target.art(clip, x + 12, y + (height - NW_ICON_PLAY.height as i32) / 2, &NW_ICON_PLAY, if playing == Some(n) { BLACK } else { GREEN });
        target.text(clip, x + 52, y + (height - NW_LABEL.height as i32) / 2, &NW_LABEL, label, ink);
    }
    let hint = if playing.is_some() { "TAP TO STOP" } else { "TAP TO PLAY" };
    theme::centred(target, clip, TOP + ROWS as i32 * ROW + 6, &NW_MONO, hint, CHROME);
}
