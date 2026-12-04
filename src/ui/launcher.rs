//! The launcher: the page beside the watch face from which every other
//! page is opened.
//!
//! The apps are the rows of a list, in the order of the alphabet, that
//! follows the finger. The row in the middle of the display is the
//! largest; towards the top and the bottom the rows get smaller and
//! darker and move in with the round edge. A tap on any row opens its
//! app. A list let go comes to rest with a row in the middle.
//!
//! Above the first app stands a shelf with the apps opened last, up to
//! three, side by side as tiles. An app that is among them keeps its
//! place when it is opened again; only another app pushes the oldest
//! out. The shelf is kept in the settings file.
//!
//! A row's tile, its place and the size of its name change evenly as
//! it moves: the name is the title font made smaller. The icons keep
//! their size.

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use super::menu::Scroll;
use super::screen::{Message, Screen, Wish};
use super::theme::{self, BLACK, BONE, C, CYAN, GREEN, INK_3, SIGNAL, SIZE, STEEL, STEEL_2, YELLOW};
use crate::logic::font::{Art, Paint};
use crate::logic::font_data::{NW_ICON_BELL, NW_ICON_COMPASS, NW_ICON_GEAR, NW_ICON_NOTE, NW_ICON_PIN, NW_ICON_PLAY, NW_ICON_POWER, NW_ICON_PULSE, NW_ICON_SIGNAL, NW_TITLE};

/// What the launcher opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    /// The day's steps and what goes with them.
    Activity,
    Alerts,
    Compass,
    /// The satellite receiver.
    Gps,
    /// Music for the headphones.
    Music,
    Power,
    /// The quick settings (the panel that is also pulled down over the
    /// watch face).
    Settings,
    /// The watch's sounds, to play.
    Sound,
    Status,
}

/// The apps in the order of the list: by name.
pub const APPS: [App; 9] = [App::Activity, App::Alerts, App::Compass, App::Gps, App::Music, App::Power, App::Settings, App::Sound, App::Status];

/// How many apps the shelf holds.
pub const SHELF: usize = 3;

/// The apps opened last, the latest first.
pub type Recent = [Option<App>; SHELF];

impl App {
    /// The app's name, in the list and in the settings file.
    pub fn name(self) -> &'static str {
        self.look().0
    }

    /// The app with this name.
    pub fn named(name: &str) -> Option<App> {
        APPS.into_iter().find(|app| app.name() == name)
    }

    /// An app's name, icon and colour.
    fn look(self) -> (&'static str, &'static Art, Rgb565) {
        match self {
            App::Activity => ("ACTIVITY", &NW_ICON_PULSE, GREEN),
            App::Alerts => ("ALERTS", &NW_ICON_BELL, YELLOW),
            App::Compass => ("COMPASS", &NW_ICON_COMPASS, CYAN),
            App::Gps => ("GPS", &NW_ICON_PIN, CYAN),
            App::Music => ("MUSIC", &NW_ICON_NOTE, GREEN),
            App::Power => ("POWER", &NW_ICON_POWER, SIGNAL),
            App::Settings => ("SETTINGS", &NW_ICON_GEAR, SIGNAL),
            App::Sound => ("SOUNDS", &NW_ICON_PLAY, GREEN),
            App::Status => ("STATUS", &NW_ICON_SIGNAL, CYAN),
        }
    }
}

/// From one row to the next, in the pixels the list is moved by.
pub const UNIT: i32 = 64;
/// What a row is like at 0, 1, 2, 3 and 4 rows from the middle, with
/// everything between taken evenly: how far from the middle of the
/// display it stands, the side of its tile, and how bright it is in
/// percent.
const FALL: [i32; 5] = [0, 99, 167, 215, 250];
const TILE: [i32; 5] = [62, 44, 34, 30, 30];
/// The size of its name, in 256ths of the title font's.
const NAME: [i32; 5] = [256, 176, 136, 120, 120];
const SHADE: [i32; 5] = [100, 75, 40, -280, -280];
/// A row further from the middle than this is out of sight; the
/// brightness has fallen to nothing there.
const SIGHT: i32 = 2 * UNIT + 8;
/// The rows keep inside a circle of this radius, this far from it.
const EDGE: i32 = 205;
const PAD: i32 = 14;
/// The band behind the row in the middle: its left edge and half its
/// height.
const BAND: (i32, i32) = (20, 44);
/// The mark at the right that says how far down the list is: where it
/// is and how long its track.
const MARK: (i32, i32) = (438, 80);

/// The value of `table` for a row `u` list pixels from the middle.
fn at(table: &[i32; 5], u: i32) -> i32 {
    let u = u.abs().min(4 * UNIT);
    let step = (u / UNIT) as usize;
    if step >= 4 {
        return table[4];
    }
    table[step] + (table[step + 1] - table[step]) * (u % UNIT) / UNIT
}

/// The whole square root.
fn root(n: i32) -> i32 {
    let mut r = 0;
    while (r + 1) * (r + 1) <= n {
        r += 1;
    }
    r
}

/// A colour at `percent` of its brightness.
fn dim(color: Rgb565, percent: i32) -> Rgb565 {
    let part = |channel: u8| (channel as i32 * percent.clamp(0, 100) / 100) as u8;
    Rgb565::new(part(color.r()), part(color.g()), part(color.b()))
}

/// What stands in a row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    Shelf,
    App(App),
}

/// Where a row is on the display.
#[derive(Clone, Copy)]
struct Place {
    /// How far from the middle it is, in list pixels.
    u: i32,
    /// The middle of its height.
    y: i32,
    /// The side of its tile.
    tile: i32,
}

impl Place {
    /// The row is the one in the middle.
    fn middle(&self) -> bool {
        self.u.abs() < UNIT / 2
    }

    /// The left edge the round display leaves the row.
    fn left(&self) -> i32 {
        let dy = (self.y - C).abs() + self.tile / 2;
        C - root((EDGE * EDGE - dy * dy).max(0)) + PAD
    }

    /// The tile of a row with an app.
    fn tile_rect(&self) -> Rectangle {
        Rectangle::new(Point::new(self.left(), self.y - self.tile / 2), Size::new(self.tile as u32, self.tile as u32))
    }

    /// The tile of the shelf's app `k` of `count`.
    fn shelf_rect(&self, k: usize, count: usize) -> Rectangle {
        let gap = self.tile * 2 / 5;
        let width = count as i32 * self.tile + (count as i32 - 1) * gap;
        let x = C - width / 2 + k as i32 * (self.tile + gap);
        Rectangle::new(Point::new(x, self.y - self.tile / 2), Size::new(self.tile as u32, self.tile as u32))
    }
}

pub struct Launcher {
    recent: Recent,
    scroll: Scroll,
    changed: bool,
}

impl Launcher {
    pub fn new(recent: Recent) -> Self {
        let mut launcher = Self { recent, scroll: Scroll::new(theme::whole(), 0, UNIT), changed: false };
        launcher.scroll.set_longest(launcher.longest());
        launcher
    }

    /// The apps opened last, the latest first.
    pub fn recent(&self) -> Recent {
        self.recent
    }

    /// How many apps stand on the shelf.
    const fn shelved(&self) -> usize {
        let mut count = 0;
        while count < SHELF && self.recent[count].is_some() {
            count += 1;
        }
        count
    }

    /// How many rows the list has: the shelf, if anything stands on it,
    /// and the apps.
    const fn rows(&self) -> usize {
        APPS.len() + if self.shelved() > 0 { 1 } else { 0 }
    }

    /// How far the list can be moved: until its last row is in the
    /// middle.
    const fn longest(&self) -> i32 {
        (self.rows() as i32 - 1) * UNIT
    }

    fn row(&self, n: usize) -> Row {
        match (self.shelved() > 0, n) {
            (true, 0) => Row::Shelf,
            (true, n) => Row::App(APPS[n - 1]),
            (false, n) => Row::App(APPS[n]),
        }
    }

    /// Where row `n` is, if it is in sight.
    fn place(&self, n: usize) -> Option<Place> {
        let u = n as i32 * UNIT - self.scroll.moved();
        (u.abs() <= SIGHT).then(|| Place { u, y: C + u.signum() * at(&FALL, u), tile: at(&TILE, u) })
    }

    /// The app has been opened: it comes onto the shelf unless it
    /// stands there already. True if the shelf changed.
    pub fn opened(&mut self, app: App) -> bool {
        if self.recent.contains(&Some(app)) {
            return false;
        }
        let had_shelf = self.shelved() > 0;
        self.recent.rotate_right(1);
        self.recent[0] = Some(app);
        self.scroll.set_longest(self.longest());
        if !had_shelf {
            // The shelf is a new row above all others: the list stays
            // where it was.
            self.scroll.shift(UNIT);
        }
        true
    }

    /// Where the finger is at `now_ms` (`None`: it lifted). True if the
    /// list has moved and is to be drawn again.
    pub fn touch(&mut self, at: Option<(i32, i32)>, now_ms: u64) -> bool {
        self.scroll.touch(at, now_ms)
    }

    /// The finger is pulling the page away, not the list. True if the
    /// list went back and is to be drawn again.
    pub fn let_go(&mut self) -> bool {
        self.scroll.let_go()
    }

    /// Carry a list that was let go to where it is at `now_ms`. True if
    /// it has moved and is to be drawn again.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.scroll.tick(now_ms)
    }

    /// The app a tap at (x, y) opens, if it is on one.
    pub fn tap(&self, x: i32, y: i32) -> Option<App> {
        let point = Point::new(x, y);
        (0..self.rows()).find_map(|n| {
            let place = self.place(n)?;
            match self.row(n) {
                Row::Shelf => {
                    let count = self.shelved();
                    (0..count).find(|&k| grown(&place.shelf_rect(k, count), 8).contains(point)).and_then(|k| self.recent[k])
                }
                Row::App(app) => {
                    // The whole row, as far as the display goes.
                    let half = (place.tile / 2 + 6).max(20);
                    let row = Rectangle::new(Point::new(0, place.y - half), Size::new(SIZE as u32, 2 * half as u32));
                    row.contains(point).then_some(app)
                }
            }
        })
    }

    /// The rectangle of the row of `app`, if it is in sight.
    #[cfg(test)]
    pub fn row_rect(&self, app: App) -> Option<Rectangle> {
        let n = (0..self.rows()).find(|&n| self.row(n) == Row::App(app))?;
        self.place(n).map(|place| place.tile_rect())
    }

    /// The rectangle of the shelf's tile `k`, if it is in sight.
    #[cfg(test)]
    pub fn shelf_rect(&self, k: usize) -> Option<Rectangle> {
        let count = self.shelved();
        (k < count).then(|| self.place(0)).flatten().map(|place| place.shelf_rect(k, count))
    }
}

/// A rectangle with `by` pixels more on every side.
fn grown(rect: &Rectangle, by: i32) -> Rectangle {
    Rectangle::new(rect.top_left - Point::new(by, by), rect.size + Size::new(2 * by as u32, 2 * by as u32))
}

/// A tile: a plate with the icon in black for the row in the middle,
/// else a frame with the icon in the app's colour.
fn tile<D: Paint>(target: &mut D, clip: &Rectangle, rect: &Rectangle, app: App, filled: bool, shade: i32) {
    let (_, icon, color) = app.look();
    let side = rect.size.width as i32;
    let cut = side * 10 / 62;
    let ink = if filled {
        theme::plate(target, clip, rect, cut, color);
        BLACK
    } else {
        theme::frame(target, clip, rect, cut, dim(color, shade));
        dim(color, shade)
    };
    let at = rect.top_left + Point::new((side - icon.width as i32) / 2, (side - icon.height as i32) / 2);
    target.art(clip, at.x, at.y, icon, ink);
}

/// The launcher as a screen (`ui::screen`): its list follows the
/// finger and runs on, and a tap on a row asks for what it opens.
impl Screen for Launcher {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Finger { at, now_ms } => self.changed |= self.touch(at, now_ms),
            Message::LetGo => self.changed |= self.let_go(),
            Message::Tick { now_ms } => self.changed |= self.tick(now_ms),
            Message::Tap { x, y } => {
                let app = self.tap(x, y)?;
                // It comes onto the shelf.
                self.changed |= self.opened(app);
                return Some(Wish::Launch(app));
            }
            _ => {}
        }
        None
    }

    /// The list moves as a whole.
    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, self);
    }
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, launcher: &Launcher) {
    theme::clear(target, clip);
    let band = Rectangle::new(Point::new(BAND.0, C - BAND.1), Size::new((SIZE - 2 * BAND.0) as u32, 2 * BAND.1 as u32));
    let _ = target.fill_solid(&band.intersection(clip), INK_3);

    for n in 0..launcher.rows() {
        let Some(place) = launcher.place(n) else {
            continue;
        };
        let shade = at(&SHADE, place.u);
        match launcher.row(n) {
            Row::Shelf => {
                let count = launcher.shelved();
                for (k, app) in launcher.recent.iter().flatten().enumerate() {
                    tile(target, clip, &place.shelf_rect(k, count), *app, false, shade);
                }
            }
            Row::App(app) => {
                let rect = place.tile_rect();
                tile(target, clip, &rect, app, place.middle(), shade);
                let scale = at(&NAME, place.u);
                let x = rect.top_left.x + place.tile + 8 + place.tile / 6;
                let height = (NW_TITLE.height as i32 * scale + 255) / 256;
                target.text_scaled(clip, x, place.y - height / 2, &NW_TITLE, app.name(), dim(BONE, shade), scale);
            }
        }
    }

    // How far down the list is: a mark at the right.
    let (x, track) = MARK;
    let rows = launcher.rows() as i32;
    let mark = track / rows.max(1);
    let at = (track - mark) * launcher.scroll.moved() / launcher.longest().max(1);
    let _ = target.fill_solid(&Rectangle::new(Point::new(x, C - track / 2), Size::new(3, track as u32)).intersection(clip), STEEL);
    let _ = target.fill_solid(&Rectangle::new(Point::new(x, C - track / 2 + at), Size::new(3, mark.max(6) as u32)).intersection(clip), STEEL_2);
}
