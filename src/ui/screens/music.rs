//! The music player's screen: the files on the watch, the one that
//! plays, and the buttons for it. Music goes to connected headphones.
//!
//! The first screen in the new shape (`ui::screen`): `Music` holds what
//! the screen shows and what it is in the middle of, takes messages,
//! and draws. The functions below it are its picture and where its
//! buttons lie.

use core::fmt::Write as _;

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::dialogs::confirm::{self, Question};
use crate::ui::screen::{Message, Player, PlayerWish, Screen, Told, Wish};
use crate::logic::settings;
use crate::ui::theme::{self, BLACK, BONE, CHROME, CYAN, GREEN, SIGNAL, STEEL, YELLOW};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_LABEL, NW_MONO};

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
pub const ROWS: usize = 3;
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
    /// The step of the watch's volume setting, from 0, and how many
    /// steps there are.
    pub volume: u8,
    pub volumes: u8,
}

/// The screen itself.
pub struct Music {
    view: View,
    /// The player's list number the rows were made from.
    changes: u8,
    /// Which of the rows shown may be deleted (not those that came with
    /// the watch).
    deletable: [bool; ROWS],
    /// The track the question whether to delete it is about.
    asking: Option<usize>,
    /// The picture differs from what was last drawn.
    changed: bool,
}

impl Music {
    pub const fn new() -> Self {
        Self {
            view: View { state: State::Stopped, count: 0, current: 0, percent: 0, first: 0, rows: [Row::NONE; ROWS], asking: None, volume: 0, volumes: settings::VOLUMES },
            changes: 0,
            deletable: [false; ROWS],
            asking: None,
            changed: false,
        }
    }

    /// What is shown, for the tests on the PC.
    #[cfg(test)]
    pub fn view(&self) -> &View {
        &self.view
    }

    /// Take in the player as it is now.
    fn told(&mut self, player: &Player) {
        // The file asked about may be gone.
        let asking = self.asking.and_then(player.track).map(|track| track.name);
        if asking.is_none() {
            self.asking = None;
        }
        let view = &mut self.view;
        if view.state == player.state && view.current == player.current && view.percent == player.percent && self.changes == player.changes && view.asking == asking {
            return;
        }
        view.asking = asking;
        // The names only when the list or the place in it changed.
        if self.changes != player.changes || view.current != player.current {
            let first = first_shown(player.count as usize, player.current as usize);
            view.rows = [Row::NONE; ROWS];
            self.deletable = [false; ROWS];
            for n in 0..ROWS {
                if let Some(track) = (player.track)(first + n) {
                    view.rows[n] = track.name;
                    self.deletable[n] = !track.built_in;
                }
            }
            view.count = player.count;
            view.first = first as u8;
            self.changes = player.changes;
        }
        view.state = player.state;
        view.current = player.current;
        view.percent = player.percent;
        self.changed = true;
    }

    fn tap(&mut self, x: i32, y: i32) -> Option<Wish> {
        let view = &self.view;
        match tap_at(x, y, view)? {
            Tap::Answer(delete) => {
                let asked = self.asking.take();
                asked.filter(|_| delete).map(|n| Wish::Player(PlayerWish::Delete(n)))
            }
            // A tap on the track that plays stops it.
            Tap::Track(n) if n == view.current as usize && matches!(view.state, State::Starting | State::Playing | State::Paused) => Some(Wish::Player(PlayerWish::Stop)),
            Tap::Track(n) => Some(Wish::Player(PlayerWish::Play(n))),
            Tap::Previous => Some(Wish::Player(PlayerWish::Previous)),
            Tap::Toggle => Some(Wish::Player(PlayerWish::Toggle)),
            Tap::Next => Some(Wish::Player(PlayerWish::Next)),
            Tap::Quieter if view.volume > 0 => Some(Wish::Volume(view.volume - 1)),
            Tap::Louder if view.volume + 1 < settings::VOLUMES => Some(Wish::Volume(view.volume + 1)),
            Tap::Quieter | Tap::Louder => None,
        }
    }

    /// A finger resting on a file's name: ask whether to delete it. Not
    /// one that came with the watch, which stays.
    fn long_press(&mut self, x: i32, y: i32) {
        if self.asking.is_some() {
            return;
        }
        if let Some(Tap::Track(n)) = tap_at(x, y, &self.view) {
            if n.checked_sub(self.view.first as usize).and_then(|row| self.deletable.get(row)) == Some(&true) {
                self.asking = Some(n);
            }
        }
    }
}

impl Screen for Music {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            // The question does not wait for the wearer to come back.
            Message::Hidden => {
                self.asking = None;
                None
            }
            Message::Tap { x, y } => self.tap(x, y),
            Message::LongPress { x, y } => {
                self.long_press(x, y);
                None
            }
            Message::Told(Told::Player(player)) => {
                self.told(player);
                None
            }
            Message::Told(Told::Volume(step)) => {
                self.changed |= self.view.volume != step;
                self.view.volume = step;
                None
            }
            _ => None,
        }
    }

    /// The screen is drawn as a whole.
    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, &self.view);
    }
}

/// The question before a file is deleted.
pub fn question() -> Question {
    Question { title: "MUSIC", color: SIGNAL, question: "DELETE FILE?", detail: ["IT IS TAKEN OFF", "THE WATCH"], no: "KEEP", yes: "DELETE", hint: "", number: None, name: ([0; crate::ui::dialogs::confirm::NAME_MAX], 0), danger: true }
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

/// The volume line under the list: quieter on its left, louder on its
/// right.
pub fn volume_rect(louder: bool) -> Rectangle {
    Rectangle::new(Point::new(if louder { 318 } else { 62 }, TOP + ROWS as i32 * ROW + 4), Size::new(74, 38))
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
    /// The volume setting a step down or up.
    Quieter,
    Louder,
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
    if volume_rect(false).contains(at) {
        return Some(Tap::Quieter);
    }
    if volume_rect(true).contains(at) {
        return Some(Tap::Louder);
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

    // The volume: a button either side, the steps as blocks between.
    for (louder, word) in [(false, "-"), (true, "+")] {
        let rect = volume_rect(louder);
        let at_end = if louder { view.volume + 1 >= view.volumes } else { view.volume == 0 };
        theme::frame(target, clip, &rect, 8, if at_end { STEEL } else { BONE });
        let y = rect.top_left.y + (rect.size.height as i32 - NW_LABEL.height as i32) / 2;
        let x = rect.top_left.x + (rect.size.width as i32 - NW_LABEL.measure(word)) / 2;
        target.text(clip, x, y, &NW_LABEL, word, if at_end { STEEL } else { BONE });
    }
    let steps = view.volumes.max(1) as i32;
    let (from, to) = (volume_rect(false).top_left.x + 74 + 14, volume_rect(true).top_left.x - 14);
    let block = (to - from - (steps - 1) * 6) / steps;
    for n in 0..steps {
        let rect = Rectangle::new(Point::new(from + n * (block + 6), volume_rect(false).top_left.y + 12), Size::new(block as u32, 14));
        let _ = target.fill_solid(&rect.intersection(clip), if n <= view.volume as i32 { GREEN } else { STEEL });
    }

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
