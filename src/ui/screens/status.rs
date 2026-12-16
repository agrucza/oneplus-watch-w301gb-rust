//! The status page: what the watch knows about itself, as a list of
//! labels and values in the look of `crate::ui::theme`.
//!
//! Under the title stands a line with date and time, then one row for
//! each thing: its label on the left, its value beside it. Every value is
//! padded to a fixed width, so a row always covers the same rectangle
//! (`line_rect`).
//!
//! The page is put together in two steps, so that only what changed has
//! to be drawn: `compose` works out the text of every row, and
//! `draw_line` draws one of them. What never changes (title, labels'
//! dividers) belongs to the background.

use core::fmt::{self, Write};

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::primitives::Rectangle;

use crate::ui::screens::face::overlap;
use crate::ui::screen::{Message, Screen, Told, Wish};
use crate::ui::theme::{self, BONE, C, CHROME, CYAN, GREEN, SIGNAL, STEEL, YELLOW};
use crate::logic::date_time::DateTime;
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_LABEL, NW_MONO};

pub use crate::ui::theme::whole;

/// What the page shows.
pub struct Status {
    pub time: Option<DateTime>,
    /// The time was restored after a loss of power and not set since: it
    /// is behind by an unknown time.
    pub time_restored: bool,
    pub uptime_s: u64,
    /// Percent, millivolts, USB power present.
    pub battery: Option<(u32, f32, bool)>,
    /// The minutes the battery will last, where there is a figure
    /// (`system::battery_life`).
    pub minutes_left: Option<u32>,
    /// The Apollo finds something wrong with charging.
    pub charge_fault: bool,
    /// Three temperature sensors, degrees Celsius.
    pub temperatures: Option<[f32; 3]>,
    /// Pascal, metres.
    pub barometer: Option<(f32, f32)>,
    /// Beats per minute from a measurement that runs; 0 while there is
    /// no result yet.
    pub heart_bpm: Option<u32>,
    /// The latest rate the Apollo's own monitoring called valid; `None`
    /// with the monitoring off.
    pub heart_last: Option<u32>,
    /// Ambient light in lux.
    pub lux: Option<u32>,
    pub pc_connected: bool,
    /// The phone's hands-free connection is there.
    pub phone_connected: bool,
    /// Whether the watch is on the wrist, as it should be shown (see
    /// `display::WearView`).
    pub worn: Option<bool>,
    /// A heart-rate measurement is running.
    pub measuring_heart: bool,
    /// What the Apollo's latest heart report says of itself
    /// (`logic::heart`).
    pub heart_status: Option<u32>,
    /// The last measurement ended by itself a moment ago, and why.
    pub heart_stopped: Option<crate::logic::heart::Stop>,
    /// Fixed brightness step, 1-based, and the number of steps; `None`
    /// while the brightness follows the light.
    pub brightness_step: Option<(usize, usize)>,
    /// What the panel is set to, 0 to 255.
    pub brightness: u8,
}

/// The screen itself (`ui::screen`).
pub struct StatusScreen {
    /// The rows' values as they are now; `None` before it was first
    /// told anything.
    now: Option<[Line; LINES]>,
    /// The rows' values when the changed parts were last handed over.
    handed: Option<[Line; LINES]>,
}

impl StatusScreen {
    pub const fn new() -> Self {
        Self { now: None, handed: None }
    }
}

impl Screen for StatusScreen {
    fn on(&mut self, message: Message) -> Option<Wish> {
        if let Message::Told(Told::Status(status)) = message {
            self.now = Some(compose(status));
        }
        None
    }

    /// The rectangles of the rows whose value differs from when this
    /// was last asked.
    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        let Some(now) = self.now else {
            return;
        };
        for row in 0..LINES {
            if self.handed.map_or(true, |before| before[row] != now[row]) {
                into(line_rect(row));
            }
        }
        self.handed = Some(now);
    }

    /// The background, then whatever reaches into `clip`, in the order
    /// it lies on the screen, cut off at its edge.
    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        background(target, clip);
        for (row, line) in self.now.iter().flatten().enumerate() {
            if overlap(&line_rect(row), clip) {
                draw_line(target, clip, row, line);
            }
        }
    }
}

/// The value of a row, in capitals, padded with spaces to the row's width.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Line {
    text: [u8; 24],
    width: usize,
    color: Rgb565,
}

impl Line {
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.text[..self.width]).unwrap_or("")
    }
}

/// A row's value as text.
#[cfg(test)]
pub fn text_of(line: &Line) -> &str {
    line.as_str()
}

/// Collects the text of a row as it is written, in capitals.
struct Writer {
    text: [u8; 24],
    len: usize,
}

impl Writer {
    fn new() -> Self {
        Self { text: [b' '; 24], len: 0 }
    }

    /// The finished value for row `row` of the layout.
    fn line(self, row: usize, color: Rgb565) -> Line {
        Line { text: self.text, width: LAYOUT[row].1.min(self.text.len()), color }
    }
}

impl fmt::Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &b in s.as_bytes() {
            if self.len < self.text.len() && b.is_ascii() {
                self.text[self.len] = b.to_ascii_uppercase();
                self.len += 1;
            }
        }
        Ok(())
    }
}

/// Number of rows on the page, the line with date and time included.
pub const LINES: usize = 10;
/// Per row: its label and the width of its value in characters. The
/// first has no label and stands in the middle.
const LAYOUT: [(&str, usize); LINES] = [
    ("", 24),
    ("BAT", 20),
    ("TEMP", 20),
    ("BARO", 20),
    ("LIGHT", 20),
    ("WRIST", 20),
    ("LINK", 20),
    ("HEART", 20),
    ("UP", 20),
    ("PANEL", 20),
];
/// The top of the line with date and time, the top of the first row
/// under it and the distance from row to row.
const TIME_Y: i32 = 76;
const ROWS_Y: i32 = 108;
const PITCH: i32 = 29;
/// The left edge of the labels and of the values.
const LABEL_X: i32 = 88;
const VALUE_X: i32 = 176;

fn top(row: usize) -> i32 {
    if row == 0 { TIME_Y } else { ROWS_Y + (row as i32 - 1) * PITCH }
}

/// The rectangle the value of `row` covers, whatever its text.
pub fn line_rect(row: usize) -> Rectangle {
    let width = LAYOUT[row].1;
    let x = if row == 0 { C - NW_MONO.width as i32 * width as i32 / 2 } else { VALUE_X };
    NW_MONO.rect(x, top(row), width)
}

/// Paint inside `area` what the page shows whatever the values are:
/// black, the title, the labels and the dividers between the rows.
pub fn background<D: Paint>(target: &mut D, area: &Rectangle) {
    let _ = target.fill_solid(area, theme::BLACK);
    theme::title(target, area, "SYS.STATUS", SIGNAL);
    for row in 1..LINES {
        let y = top(row);
        target.text(area, LABEL_X, y, &NW_LABEL, LAYOUT[row].0, CYAN);
        if row + 1 < LINES {
            theme::rule(target, area, LABEL_X, y + PITCH - 3, 2 * (C - LABEL_X), STEEL);
        }
    }
}

/// Draw the value of `row`, inside `clip` only, over a background that
/// is already painted.
pub fn draw_line<D: Paint>(target: &mut D, clip: &Rectangle, row: usize, line: &Line) {
    let at = line_rect(row).top_left;
    target.text(clip, at.x, at.y, &NW_MONO, line.as_str(), line.color);
}

/// Work out the text of every row.
pub fn compose(s: &Status) -> [Line; LINES] {
    const DAYS: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
    let mut time = Writer::new();
    match s.time {
        // A restored time says so in the weekday's and the year's place,
        // for which there is no other room on the line.
        Some(t) if s.time_restored => {
            let _ = write!(time, "RESTORED {:02}-{:02}  {:02}:{:02}:{:02}", t.month, t.day, t.hour, t.minute, t.second);
        }
        Some(t) => {
            let day = DAYS[(t.weekday as usize + 6) % 7];
            let _ = write!(time, "{} {:04}-{:02}-{:02}  {:02}:{:02}:{:02}", day, t.year, t.month, t.day, t.hour, t.minute, t.second);
        }
        None => {
            let _ = write!(time, "     CLOCK NOT SET");
        }
    }

    let mut battery = Writer::new();
    match s.battery {
        Some((percent, mv, usb)) => {
            let _ = write!(battery, "{}%  {:.2} V", percent, mv / 1000.0);
            // With the charger on there is no run time to tell.
            let _ = match (usb, s.minutes_left) {
                _ if s.charge_fault => write!(battery, "  FAULT"),
                (true, _) => write!(battery, "  USB"),
                (false, Some(minutes)) if minutes >= 24 * 60 => write!(battery, "  {}D {}H", minutes / (24 * 60), minutes / 60 % 24),
                (false, Some(minutes)) if minutes >= 60 => write!(battery, "  {}H", minutes / 60),
                (false, Some(_)) => write!(battery, "  <1H"),
                (false, None) => Ok(()),
            };
        }
        None => {
            let _ = write!(battery, "--");
        }
    }
    let battery_color = match s.battery {
        Some(_) if s.charge_fault => SIGNAL,
        Some((percent, _, _)) if percent < 20 => SIGNAL,
        Some(_) => GREEN,
        None => CHROME,
    };

    let mut temperatures = Writer::new();
    match s.temperatures {
        Some(t) => {
            let _ = write!(temperatures, "{:.1}  {:.1}  {:.1} C", t[0], t[1], t[2]);
        }
        None => {
            let _ = write!(temperatures, "--");
        }
    }

    let mut pressure = Writer::new();
    match s.barometer {
        Some((pascal, metres)) => {
            let _ = write!(pressure, "{:.1} hPa  {:.0} m", pascal / 100.0, metres);
        }
        None => {
            let _ = write!(pressure, "--");
        }
    }

    let mut light = Writer::new();
    match s.lux {
        Some(lux) => {
            let _ = write!(light, "{} lux", lux);
        }
        None => {
            let _ = write!(light, "--");
        }
    }

    let mut wear = Writer::new();
    let _ = write!(wear, "{}", match s.worn {
        Some(true) => "worn",
        Some(false) => "not worn",
        None => "--",
    });

    let mut link = Writer::new();
    // Who is connected: the phone (for calls), the PC (its serial
    // connection), both or nobody.
    let _ = write!(link, "{}", match (s.phone_connected, s.pc_connected) {
        (true, true) => "phone + pc",
        (true, false) => "phone",
        (false, true) => "pc",
        (false, false) => "idle",
    });

    // The heart rate: a measurement by hand while one runs (what it
    // says of itself, or its rate), why the last one ended by itself
    // for a moment after, and otherwise the monitoring's latest rate.
    let mut heart = Writer::new();
    let heart_color = if s.measuring_heart || s.heart_stopped.is_some() { YELLOW } else { BONE };
    {
        use crate::logic::heart::{Stop, FAILED, NOT_WORN};
        let _ = match (s.measuring_heart, s.heart_stopped) {
            (true, _) => match (s.heart_status, s.heart_bpm) {
                (Some(NOT_WORN), _) => write!(heart, "not worn"),
                (Some(FAILED), _) => write!(heart, "failed"),
                (_, Some(bpm)) if bpm != 0 => write!(heart, "{} bpm", bpm),
                _ => write!(heart, "measuring"),
            },
            (false, Some(Stop::NotWorn)) => write!(heart, "off: not worn"),
            (false, Some(Stop::TimeUp)) => write!(heart, "off after 2 min"),
            (false, None) => match s.heart_last {
                Some(bpm) => write!(heart, "{} bpm", bpm),
                None => write!(heart, "--"),
            },
        };
    }

    let mut up = Writer::new();
    let (h, m, sec) = (s.uptime_s / 3600, s.uptime_s / 60 % 60, s.uptime_s % 60);
    let _ = write!(up, "{:02}:{:02}:{:02}", h, m, sec);

    let mut brightness = Writer::new();
    match s.brightness_step {
        Some((step, of)) => {
            let _ = write!(brightness, "level {}/{}  {}", step, of, s.brightness);
        }
        None => {
            let _ = write!(brightness, "auto {}", s.brightness);
        }
    }

    [
        time.line(0, if s.time.is_some() && s.time_restored { YELLOW } else { CHROME }),
        battery.line(1, battery_color),
        temperatures.line(2, BONE),
        pressure.line(3, BONE),
        light.line(4, BONE),
        wear.line(5, BONE),
        link.line(6, if s.pc_connected || s.phone_connected { GREEN } else { CHROME }),
        heart.line(7, heart_color),
        up.line(8, BONE),
        brightness.line(9, CHROME),
    ]
}
