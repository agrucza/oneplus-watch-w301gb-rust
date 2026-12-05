//! The page that searches for headphones, opened from the pairing
//! page. The search runs while the page is shown; the audio devices it
//! finds are listed by name, the strongest signal first. A tap on one
//! connects to it.

use core::fmt::Write as _;

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::screen::{Message, Screen, SearchWish, Told, Wish};
use crate::ui::theme::{self, BLACK, BONE, CHROME, CYAN, GREEN, SIGNAL, STEEL, YELLOW};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_LABEL, NW_MONO, NW_TITLE};
use crate::logic::bluetooth::inquiry::{Found, List};

/// How far the search is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Starting,
    Searching,
    Ended,
    Failed,
    Connecting,
    Connected,
    NotConnected,
    Full,
}

/// Whether the device connected to is kept as a paired one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kept {
    /// Nothing was said about it: it was paired before, or is not yet.
    Unknown,
    Yes,
    No,
}

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    pub state: State,
    pub list: List,
    /// The device last tapped, or the one that is connected.
    pub chosen: Found,
    pub kept: Kept,
    /// How the sound played to the device from here is doing.
    pub sound: Sound,
}

/// A sound played to the connected device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    None,
    Playing,
    Played,
    Failed,
}

impl View {
    /// True while the list of found devices is what the page shows.
    fn lists(&self) -> bool {
        matches!(self.state, State::Starting | State::Searching | State::Ended | State::Failed)
    }
}

/// The search as the system has it (`ui::screen::Told::Search`).
pub struct Now<'a> {
    pub state: State,
    pub kept: Kept,
    pub sound: Sound,
    /// A number that changes whenever the list or the chosen device
    /// does.
    pub changes: u8,
    pub list: &'a dyn Fn() -> List,
    pub chosen: &'a dyn Fn() -> Found,
}

/// The screen itself (`ui::screen`).
pub struct Search {
    view: View,
    /// The search's number the list was taken at.
    changes: u8,
    changed: bool,
}

impl Search {
    pub const fn new() -> Self {
        Self { view: View { state: State::Starting, list: List::new(), chosen: Found::NONE, kept: Kept::Unknown, sound: Sound::None }, changes: 0, changed: false }
    }
}

impl Screen for Search {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Told(Told::Search(now)) => {
                // The list is fetched only when something about it changed.
                if self.view.state != now.state || self.view.kept != now.kept || self.view.sound != now.sound || self.changes != now.changes {
                    self.view = View { state: now.state, list: (now.list)(), chosen: (now.chosen)(), kept: now.kept, sound: now.sound };
                    self.changes = now.changes;
                    self.changed = true;
                }
                None
            }
            Message::Tap { x, y } if play_at(x, y, &self.view) => Some(Wish::Search(SearchWish::Sound)),
            Message::Tap { x, y } if again_at(x, y, &self.view) => Some(Wish::Search(SearchWish::Again)),
            Message::Tap { x, y } => device_at(x, y, &self.view).map(|n| Wish::Search(SearchWish::Connect(n))),
            _ => None,
        }
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, &self.view);
    }
}

/// The button that searches once more, there after a search has ended.
pub fn again_rect() -> Rectangle {
    Rectangle::new(Point::new(127, 340), Size::new(200, 50))
}

pub fn again_at(x: i32, y: i32, view: &View) -> bool {
    !matches!(view.state, State::Starting | State::Searching | State::Connecting) && again_rect().contains(Point::new(x, y))
}

/// The button that plays a sound to the connected device.
pub fn play_rect() -> Rectangle {
    Rectangle::new(Point::new(127, 268), Size::new(200, 56))
}

pub fn play_at(x: i32, y: i32, view: &View) -> bool {
    view.state == State::Connected && view.sound != Sound::Playing && play_rect().contains(Point::new(x, y))
}

const ROWS_TOP: i32 = 116;
const ROW_STEP: i32 = 44;

/// The place in the list a tap at (x, y) is on, if it holds a device.
pub fn device_at(x: i32, y: i32, view: &View) -> Option<usize> {
    if !matches!(view.state, State::Searching | State::Ended) || !(50..404).contains(&x) || y < ROWS_TOP {
        return None;
    }
    let n = ((y - ROWS_TOP) / ROW_STEP) as usize;
    (n < view.list.found().len()).then_some(n)
}

/// A device's name as the page shows it: as much as there is room for.
fn shown(device: &Found) -> &str {
    let mut name = if device.name_len == 0 { "(NO NAME)" } else { device.name() };
    while NW_MONO.measure(name) > 330 && !name.is_empty() {
        name = &name[..name.len() - 1];
    }
    name
}

/// A line of text put together on the spot.
struct Line {
    bytes: [u8; 24],
    len: usize,
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let n = text.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, view: &View) {
    theme::clear(target, clip);
    theme::title(target, clip, "HEADPHONES", CYAN);
    let found = view.list.found();
    let mut line = Line { bytes: [0; 24], len: 0 };
    let color = match view.state {
        State::Starting => {
            let _ = line.write_str("STARTING");
            CHROME
        }
        State::Searching => {
            let _ = line.write_str("SEARCHING");
            YELLOW
        }
        State::Ended => {
            let _ = write!(line, "{} FOUND", found.len());
            BONE
        }
        State::Failed | State::NotConnected => {
            let _ = line.write_str("FAILED");
            SIGNAL
        }
        State::Connecting => {
            let _ = line.write_str("CONNECTING");
            YELLOW
        }
        State::Connected => {
            let _ = line.write_str("CONNECTED");
            GREEN
        }
        State::Full => {
            let _ = line.write_str("FULL");
            SIGNAL
        }
    };
    theme::centred(target, clip, 78, &NW_TITLE, core::str::from_utf8(&line.bytes[..line.len]).unwrap_or(""), color);
    if !view.lists() {
        // What became of the device that was tapped.
        theme::centred(target, clip, 150, &NW_MONO, shown(&view.chosen), BONE);
        let lines = match (view.state, view.kept) {
            (State::Connecting, _) => ["THIS CAN TAKE", "HALF A MINUTE"],
            (State::Connected, Kept::Yes) => ["PAIRED, AND KEPT", "FOR NEXT TIME"],
            (State::Connected, Kept::No) => ["PAIRED, BUT NOT STORED:", "GONE AFTER A RESTART"],
            (State::Connected, Kept::Unknown) => ["", ""],
            (State::Full, _) => ["NO PLACE IS FREE:", "REMOVE A DEVICE FIRST"],
            _ => ["THE DEVICE DID", "NOT CONNECT"],
        };
        let (lines, color) = match (view.state, view.sound) {
            (State::Connected, Sound::Playing) => (["PLAYING A SOUND", ""], YELLOW),
            (State::Connected, Sound::Played) => (["THE SOUND WAS PLAYED", ""], GREEN),
            (State::Connected, Sound::Failed) => (["THE SOUND COULD", "NOT BE PLAYED"], SIGNAL),
            _ => (lines, CHROME),
        };
        theme::centred(target, clip, 196, &NW_MONO, lines[0], color);
        theme::centred(target, clip, 222, &NW_MONO, lines[1], color);
        if view.state == State::Connected {
            let button = play_rect();
            if view.sound == Sound::Playing {
                theme::frame(target, clip, &button, 10, STEEL);
            } else {
                theme::plate(target, clip, &button, 10, GREEN);
            }
            let y = button.top_left.y + (button.size.height as i32 - NW_TITLE.height as i32) / 2;
            theme::centred(target, clip, y, &NW_TITLE, "PLAY", if view.sound == Sound::Playing { STEEL } else { BLACK });
        }
    } else if found.is_empty() {
        let lines = match view.state {
            State::Failed => ["BLUETOOTH DID NOT", "TAKE THE COMMAND"],
            State::Ended => ["NO AUDIO DEVICE", "COULD BE FOUND"],
            _ => ["PUT THE HEADPHONES", "INTO PAIRING MODE"],
        };
        theme::centred(target, clip, 170, &NW_MONO, lines[0], CHROME);
        theme::centred(target, clip, 196, &NW_MONO, lines[1], CHROME);
    } else {
        for (n, device) in found.iter().enumerate() {
            let top = ROWS_TOP + n as i32 * ROW_STEP;
            theme::rule(target, clip, 80, top, 294, STEEL);
            theme::centred(target, clip, top + (ROW_STEP - NW_MONO.height as i32) / 2, &NW_MONO, shown(device), BONE);
        }
        theme::rule(target, clip, 80, ROWS_TOP + found.len() as i32 * ROW_STEP, 294, STEEL);
    }
    if !matches!(view.state, State::Starting | State::Searching | State::Connecting) {
        let button = again_rect();
        theme::plate(target, clip, &button, 10, CYAN);
        let y = button.top_left.y + (button.size.height as i32 - NW_LABEL.height as i32) / 2;
        theme::centred(target, clip, y, &NW_LABEL, "SEARCH AGAIN", BLACK);
    }
}
