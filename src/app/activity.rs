//! The activity page: what the Apollo has counted of the day so far.
//!
//! The steps against the goal, then distance, energy, floors and the
//! minutes of exercise, and a strip of today's 24 hours, from midnight
//! to midnight, in which the hours with activity stand tall. All of it comes ready made in the
//! Apollo's summary of the day (`messages::Day`), which arrives while
//! the display is on and something has changed.

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use super::theme::{self, BONE, C, CHROME, GREEN, STEEL, STEEL_2};
use crate::services::font::Paint;
use crate::services::font_data::{NW_LABEL, NW_MONO, NW_NUMBER};

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    /// The day so far; `None` until the Apollo's summary has come.
    pub day: Option<Day>,
    /// The steps a day the wearer aims for.
    pub step_goal: u32,
}

/// The day so far.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Day {
    pub steps: u32,
    pub distance_m: u32,
    /// Kilocalories.
    pub energy: u16,
    pub floors: u16,
    /// Minutes with more than 100 steps.
    pub exercise_minutes: u16,
    /// Bit h is set if hour h of the day had activity.
    pub active_hours: u32,
}

/// A short text put together from numbers.
struct Line {
    text: [u8; 24],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self { text: [0; 24], len: 0 }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.text[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.text.len() - self.len);
        self.text[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// The steps: the number, the line under it and the bar of the goal.
const STEPS_Y: i32 = 82;
const GOAL_Y: i32 = 122;
const BAR: (i32, i32, i32) = (154, 240, 6);
/// The rows of values: the first one's top, from one to the next, and
/// their left and right ends.
const ROWS_Y: i32 = 176;
const ROW: i32 = 30;
const ROW_ENDS: (i32, i32) = (92, 362);
/// The strip of hours: its top, the height of an hour with activity
/// and of one without, an hour's width and the gap to the next.
const HOURS_Y: i32 = 306;
const HOUR: (i32, i32, i32, i32) = (24, 6, 8, 2);
/// Under it: the hours of the day it runs over, and the count.
const HOURS_MARKS_Y: i32 = 334;
const HOURS_TEXT_Y: i32 = 362;

/// The rectangle of hour `h` in the strip.
pub fn hour_rect(h: usize, active: bool) -> Rectangle {
    let (tall, low, width, gap) = HOUR;
    let left = C - (24 * (width + gap) - gap) / 2;
    let height = if active { tall } else { low };
    Rectangle::new(Point::new(left + h as i32 * (width + gap), HOURS_Y + tall - height), Size::new(width as u32, height as u32))
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, view: &View) {
    use core::fmt::Write;
    theme::clear(target, clip);
    theme::title(target, clip, "ACTIVITY", GREEN);
    let Some(day) = view.day else {
        theme::centred(target, clip, C - 30, &NW_LABEL, "NO DATA YET", BONE);
        theme::centred(target, clip, C + 8, &NW_MONO, "THE DAY'S COUNT COMES", CHROME);
        theme::centred(target, clip, C + 32, &NW_MONO, "WHILE THE DISPLAY IS ON", CHROME);
        return;
    };

    let mut line = Line::new();
    let _ = write!(line, "{}", day.steps.min(999_999));
    theme::centred(target, clip, STEPS_Y, &NW_NUMBER, line.as_str(), GREEN);
    let mut line = Line::new();
    let _ = write!(line, "OF {} STEPS", view.step_goal);
    theme::centred(target, clip, GOAL_Y, &NW_MONO, line.as_str(), CHROME);
    // How much of the goal is done.
    let (y, width, height) = BAR;
    let done = (day.steps.min(view.step_goal) as u64 * width as u64 / view.step_goal.max(1) as u64) as i32;
    let track = Rectangle::new(Point::new(C - width / 2, y), Size::new(width as u32, height as u32));
    let _ = target.fill_solid(&track.intersection(clip), STEEL);
    let _ = target.fill_solid(&Rectangle::new(track.top_left, Size::new(done as u32, height as u32)).intersection(clip), GREEN);

    let mut rows = [("DISTANCE", Line::new()), ("ENERGY", Line::new()), ("FLOORS", Line::new()), ("EXERCISE", Line::new())];
    let _ = write!(rows[0].1, "{}.{:02} KM", day.distance_m / 1000, day.distance_m % 1000 / 10);
    let _ = write!(rows[1].1, "{} KCAL", day.energy);
    let _ = write!(rows[2].1, "{}", day.floors);
    let _ = write!(rows[3].1, "{} MIN", day.exercise_minutes);
    for (n, (name, value)) in rows.iter().enumerate() {
        let y = ROWS_Y + n as i32 * ROW;
        target.text(clip, ROW_ENDS.0, y + 1, &NW_MONO, name, CHROME);
        target.text(clip, ROW_ENDS.1 - NW_LABEL.measure(value.as_str()), y, &NW_LABEL, value.as_str(), BONE);
    }

    for h in 0..24 {
        let active = day.active_hours & (1 << h) != 0;
        let _ = target.fill_solid(&hour_rect(h, active).intersection(clip), if active { GREEN } else { STEEL_2 });
    }
    // The strip is today from midnight to midnight: the hour under
    // every sixth bar.
    for (h, mark) in [(0, "0"), (6, "6"), (12, "12"), (18, "18")] {
        target.text(clip, hour_rect(h, true).top_left.x, HOURS_MARKS_Y, &NW_MONO, mark, STEEL_2);
    }
    let mut line = Line::new();
    let hours = (day.active_hours & 0x00FF_FFFF).count_ones();
    let _ = write!(line, "ACTIVE IN {} HOUR{} TODAY", hours, if hours == 1 { "" } else { "S" });
    theme::centred(target, clip, HOURS_TEXT_Y, &NW_MONO, line.as_str(), CHROME);
}
