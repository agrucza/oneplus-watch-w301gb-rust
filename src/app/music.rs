//! The music player's page: the files on the watch, the one that
//! plays, and the buttons for it. Music goes to connected headphones.

use core::fmt::Write as _;

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use super::confirm::{self, Question};
use super::theme::{self, BLACK, BONE, CHROME, CYAN, GREEN, SIGNAL, STEEL, YELLOW};
use crate::services::font::Paint;
use crate::services::font_data::{NW_LABEL, NW_MONO};

/// How far the player is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Stopped,
    Starting,
    Playing,
    Paused,
    Failed,
    NoHeadphones,
}

/// How many tracks the page shows at once, and the most of a name.
pub const ROWS: usize = 4;
pub const NAME_SHOWN: usize = 30;

/// A track's name as far as a row has room for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row {
    pub name: [u8; NAME_SHOWN],
    pub len: u8,
}

impl Row {
    pub const NONE: Row = Row { name: [0; NAME_SHOWN], len: 0 };

    /// The start of `name`, without its ending; what the display has
    /// no character for becomes a question mark.
    pub fn new(name: &str) -> Row {
        let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let mut row = Row::NONE;
        for (to, from) in row.name.iter_mut().zip(name.bytes()) {
            *to = if (0x20..0x7F).contains(&from) { from } else { b'?' };
            row.len += 1;
        }
        row
    }
}

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    pub state: State,
    /// How many tracks there are, and which is chosen.
    pub count: u8,
    pub current: u8,
    /// How far through the playing track, in hundredths.
    pub percent: u8,
    /// The first track shown, and the names from there.
    pub first: u8,
    pub rows: [Row; ROWS],
    /// The question whether to delete a file is up: the file's name.
    pub asking: Option<Row>,
}

/// The question before a file is deleted.
pub fn question() -> Question {
    Question { title: "MUSIC", color: SIGNAL, question: "DELETE FILE?", detail: ["IT IS TAKEN OFF", "THE WATCH"], no: "KEEP", yes: "DELETE", hint: "", number: None, danger: true }
}

/// The first track to show so that the chosen one is in sight, with
/// one before it where there is one.
pub fn first_shown(count: usize, current: usize) -> usize {
    current.saturating_sub(1).min(count.saturating_sub(ROWS))
}

const LEFT: i32 = 62;
const WIDTH: i32 = 330;
const TOP: i32 = 74;
const ROW: i32 = 42;

fn row_rect(n: usize) -> Rectangle {
    Rectangle::new(Point::new(LEFT, TOP + n as i32 * ROW), Size::new(WIDTH as u32, ROW as u32))
}

/// The three buttons: previous, play or pause, next.
pub fn button_rect(n: usize) -> Rectangle {
    let (x, width) = [(62, 104), (174, 106), (288, 104)][n.min(2)];
    Rectangle::new(Point::new(x, 300), Size::new(width, 54))
}

/// What a tap asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tap {
    /// The track with this number in the list.
    Track(usize),
    /// The answer to the question whether to delete a file.
    Answer(bool),
    Previous,
    Toggle,
    Next,
}

/// What a tap at (x, y) asks for.
pub fn tap_at(x: i32, y: i32, view: &View) -> Option<Tap> {
    let at = Point::new(x, y);
    if view.asking.is_some() {
        return confirm::answer_at(x, y).map(Tap::Answer);
    }
    if view.count == 0 {
        return None;
    }
    for (n, tap) in [Tap::Previous, Tap::Toggle, Tap::Next].into_iter().enumerate() {
        if button_rect(n).contains(at) {
            return Some(tap);
        }
    }
    (0..ROWS).find(|&n| row_rect(n).contains(at)).map(|n| view.first as usize + n).filter(|&track| track < view.count as usize).map(Tap::Track)
}

/// A line of text put together on the spot.
struct Line {
    bytes: [u8; 32],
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
    if let Some(row) = view.asking {
        confirm::draw(target, clip, &question());
        // Which one: its name, where a number to compare would stand.
        theme::centred(target, clip, 204, &NW_MONO, core::str::from_utf8(&row.name[..row.len as usize]).unwrap_or(""), BONE);
        return;
    }
    theme::title(target, clip, "MUSIC", GREEN);
    if view.count == 0 {
        theme::centred(target, clip, 170, &NW_MONO, "NO MUSIC ON THE WATCH", CHROME);
        theme::centred(target, clip, 204, &NW_MONO, "SEND A FILE FROM THE PC WITH", CHROME);
        theme::centred(target, clip, 230, &NW_MONO, "tools/ota.sh music FILE", BONE);
        return;
    }
    let live = matches!(view.state, State::Starting | State::Playing | State::Paused);
    for (n, row) in view.rows.iter().enumerate() {
        let track = view.first as usize + n;
        if track >= view.count as usize {
            break;
        }
        let rect = row_rect(n);
        theme::rule(target, clip, LEFT, rect.top_left.y, WIDTH, STEEL);
        let color = if track != view.current as usize {
            BONE
        } else if live {
            GREEN
        } else {
            CYAN
        };
        let name = core::str::from_utf8(&row.name[..row.len as usize]).unwrap_or("");
        theme::centred(target, clip, rect.top_left.y + (ROW - NW_MONO.height as i32) / 2, &NW_MONO, name, color);
    }
    theme::rule(target, clip, LEFT, TOP + view.count.min(ROWS as u8) as i32 * ROW, WIDTH, STEEL);

    let mut line = Line { bytes: [0; 32], len: 0 };
    let (word, color) = match view.state {
        State::Stopped => ("STOPPED", CHROME),
        State::Starting => ("STARTING", YELLOW),
        State::Playing => ("PLAYING", GREEN),
        State::Paused => ("PAUSED", YELLOW),
        State::Failed => ("COULD NOT BE PLAYED", SIGNAL),
        State::NoHeadphones => ("CONNECT HEADPHONES FIRST", SIGNAL),
    };
    if matches!(view.state, State::Failed | State::NoHeadphones) {
        let _ = line.write_str(word);
    } else {
        let _ = write!(line, "{} {} OF {}", word, view.current + 1, view.count);
    }
    theme::centred(target, clip, 250, &NW_MONO, core::str::from_utf8(&line.bytes[..line.len]).unwrap_or(""), color);
    // How far through the track.
    theme::rule(target, clip, LEFT, 284, WIDTH, STEEL);
    if live {
        let done = Rectangle::new(Point::new(LEFT, 282), Size::new((WIDTH * view.percent.min(100) as i32 / 100) as u32, 5));
        let _ = target.fill_solid(&done.intersection(clip), GREEN);
    }

    let middle = if matches!(view.state, State::Starting | State::Playing) { "PAUSE" } else { "PLAY" };
    for (n, word) in ["PREV", middle, "NEXT"].into_iter().enumerate() {
        let rect = button_rect(n);
        let y = rect.top_left.y + (rect.size.height as i32 - NW_LABEL.height as i32) / 2;
        let x = rect.top_left.x + (rect.size.width as i32 - NW_LABEL.measure(word)) / 2;
        if n == 1 {
            theme::plate(target, clip, &rect, 10, GREEN);
        } else {
            theme::frame(target, clip, &rect, 10, STEEL);
        }
        target.text(clip, x, y, &NW_LABEL, word, if n == 1 { BLACK } else { BONE });
    }
}
