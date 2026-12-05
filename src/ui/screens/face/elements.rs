//! The watch face's elements: where each is, what it shows right now as
//! a number (`key`), and how it is drawn.

use core::fmt::Write;

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle, Triangle};

use crate::logic::font::Paint;
use crate::logic::font_data::{
    NW_HEART, NW_HERO, NW_HERO_GLOW, NW_HERO_GLOW_PAD, NW_LABEL, NW_MESSAGE, NW_MONO, NW_RIM_BOTTOM, NW_RIM_BOTTOM_AT, NW_RIM_TOP, NW_RIM_TOP_AT,
};

use super::rings::{direction, ring_segment, segment_box};
use super::State;
use crate::ui::theme::{self, rgb, whole, BONE, C, CHROME, CYAN, GREEN, INK, SIGNAL, SIGNAL_HOT, STEEL, STEEL_2};

/// The minutes' soft white glow: the design's 25 % of the text colour.
const BONE_GLOW: Rgb565 = rgb(0x3A3B3C);

/// Sixty ticks, one per second: those up to the current second are lit.
const FIRST_TICK: usize = 0;
/// The dot that goes round the rim with the seconds.
const SECOND_DOT: usize = FIRST_TICK + 60;
/// The red triangle at twelve o'clock.
const MARKER: usize = SECOND_DOT + 1;
const RIM_TOP: usize = MARKER + 1;
const RIM_BOTTOM: usize = RIM_TOP + 1;
const BATTERY_ARC: usize = RIM_BOTTOM + 1;
const STEP_ARC: usize = BATTERY_ARC + 1;
const BATTERY_TEXT: usize = STEP_ARC + 1;
const STEP_TEXT: usize = BATTERY_TEXT + 1;
/// The glows of the four big digits, before everything they shine under.
const FIRST_GLOW: usize = STEP_TEXT + 1;
const DATE: usize = FIRST_GLOW + 4;
/// The big digits: hours' tens and ones, minutes' tens and ones.
const FIRST_DIGIT: usize = DATE + 1;
const HEART_PILL: usize = FIRST_DIGIT + 4;
const MESSAGE_PILL: usize = HEART_PILL + 1;
/// The row under the pills that says who is connected over Bluetooth.
const LINK_ROW: usize = MESSAGE_PILL + 1;
/// How many elements the face has.
pub const ELEMENTS: usize = LINK_ROW + 1;

// Where things are. Angles are tenths of a degree, clockwise from twelve.
/// Ticks: outer radius, inner radius of every fifth and of the others,
/// and half their widths as angles.
const TICK_OUTER: i32 = 217;
const TICK_INNER: (i32, i32) = (207, 210);
const TICK_HALF: (i32, i32) = (4, 2);
/// The second dot's distance from the middle and its radius.
const DOT: (i32, i32) = (221, 4);
/// The two arcs: inner and outer radius; the battery's from bottom left
/// up to top left, the steps' from top right down to bottom right.
const ARC: (i32, i32) = (176, 184);
const BATTERY_SPAN: (i32, i32) = (2150, 3250);
const STEP_SPAN: (i32, i32) = (350, 1450);
/// A dash of an arc and the gap after it (the design's 4 and 2 pixels).
const DASH: (i32, i32) = (13, 6);
/// The two small blocks of text beside the time: left edge of the left
/// one, right edge of the right one, top of the label, top of the value.
const SIDE_X: (i32, i32) = (60, 394);
const SIDE_Y: (i32, i32) = (201, 227);
const SIDE_WIDTH: i32 = 50;
/// The top of the date tag.
const TAG_Y: i32 = 95;
/// The big digits: left edges, and the tops of the hours and the minutes.
const DIGIT_X: [i32; 2] = [C - NW_HERO.width as i32 + 1, C - 1];
const DIGIT_Y: [i32; 2] = [133, 220];
/// The pills: left edges, top, width, height, and the cut of their corners.
const PILL_X: [i32; 2] = [149, 231];
const PILL: (i32, i32, i32, i32) = (309, 74, 30, 7);
/// The row under them, as wide as both: its top and its height. Its
/// lower corners stay inside the two arcs' ends.
const LINKS: (i32, i32) = (345, 26);
/// How far its words stay from its left and right edges.
const LINK_PAD: i32 = 9;

/// True if two rectangles share at least one pixel. Asked thousands of
/// times a picture, so it is spelt out instead of built from the
/// library's `intersection`.
pub fn overlap(a: &Rectangle, b: &Rectangle) -> bool {
    a.top_left.x < b.top_left.x + b.size.width as i32
        && b.top_left.x < a.top_left.x + a.size.width as i32
        && a.top_left.y < b.top_left.y + b.size.height as i32
        && b.top_left.y < a.top_left.y + a.size.height as i32
}

/// The smallest rectangle that holds both `a` and `b`.
pub fn around(a: &Rectangle, b: &Rectangle) -> Rectangle {
    let left = a.top_left.x.min(b.top_left.x);
    let top = a.top_left.y.min(b.top_left.y);
    let right = (a.top_left.x + a.size.width as i32).max(b.top_left.x + b.size.width as i32);
    let bottom = (a.top_left.y + a.size.height as i32).max(b.top_left.y + b.size.height as i32);
    Rectangle::new(Point::new(left, top), Size::new((right - left) as u32, (bottom - top) as u32))
}

/// A tick's inner radius and half width.
fn tick(k: i32) -> (i32, i32) {
    if k % 5 == 0 { (TICK_INNER.0, TICK_HALF.0) } else { (TICK_INNER.1, TICK_HALF.1) }
}

/// The middle of the second dot.
fn dot_at(s: &State) -> Point {
    let second = s.time.map_or(0, |t| t.second as i32);
    let (dx, dy) = direction(second * 60);
    Point::new(C + dx * DOT.0 / 16384, C + dy * DOT.0 / 16384)
}

/// Which of the four big digits `n` (0 to 3) shows, if the time is known.
fn digit(n: usize, s: &State) -> Option<u8> {
    let t = s.time?;
    let value = if n < 2 { t.hour } else { t.minute };
    Some(if n % 2 == 0 { value / 10 } else { value % 10 })
}

/// The top left corner of big digit `n` (0 to 3).
fn digit_at(n: usize) -> Point {
    Point::new(DIGIT_X[n % 2], DIGIT_Y[n / 2])
}

/// The date as the tag shows it, e.g. "TUE 24 NOV".
fn date_text(s: &State) -> Label {
    const DAYS: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
    const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    let mut label = Label::new();
    match s.time {
        Some(t) => {
            let day = DAYS[(t.weekday as usize + 6) % 7];
            let month = MONTHS[(t.month as usize + 11) % 12];
            let _ = write!(label, "{} {:02} {}", day, t.day, month);
        }
        None => {
            let _ = write!(label, "NO CLOCK");
        }
    }
    label
}

/// The rectangle element `n` covers while it shows `s`.
pub fn rect(n: usize, s: &State) -> Rectangle {
    match n {
        FIRST_TICK..SECOND_DOT => {
            let k = (n - FIRST_TICK) as i32;
            let (inner, half) = tick(k);
            segment_box(C, C, inner, TICK_OUTER, k * 60 - half, k * 60 + half)
        }
        SECOND_DOT => Rectangle::with_center(dot_at(s), Size::new(2 * DOT.1 as u32 + 5, 2 * DOT.1 as u32 + 5)).intersection(&whole()),
        MARKER => Rectangle::new(Point::new(C - 8, 3), Size::new(17, 16)),
        RIM_TOP => NW_RIM_TOP.rect(NW_RIM_TOP_AT.0, NW_RIM_TOP_AT.1),
        RIM_BOTTOM => NW_RIM_BOTTOM.rect(NW_RIM_BOTTOM_AT.0, NW_RIM_BOTTOM_AT.1),
        BATTERY_ARC => segment_box(C, C, ARC.0, ARC.1, BATTERY_SPAN.0, BATTERY_SPAN.1),
        STEP_ARC => segment_box(C, C, ARC.0, ARC.1, STEP_SPAN.0, STEP_SPAN.1),
        BATTERY_TEXT => Rectangle::new(Point::new(SIDE_X.0, SIDE_Y.0), Size::new(SIDE_WIDTH as u32, (SIDE_Y.1 - SIDE_Y.0) as u32 + NW_MONO.height as u32)),
        STEP_TEXT => Rectangle::new(Point::new(SIDE_X.1 - SIDE_WIDTH, SIDE_Y.0), Size::new(SIDE_WIDTH as u32, (SIDE_Y.1 - SIDE_Y.0) as u32 + NW_MONO.height as u32)),
        FIRST_GLOW..DATE => NW_HERO_GLOW.rect(digit_at(n - FIRST_GLOW).x - NW_HERO_GLOW_PAD, digit_at(n - FIRST_GLOW).y - NW_HERO_GLOW_PAD, 1),
        // As wide as the widest date, so that a shorter one leaves nothing behind.
        DATE => theme::tag_rect(C, TAG_Y, "WED 00 MAY"),
        FIRST_DIGIT..HEART_PILL => NW_HERO.rect(digit_at(n - FIRST_DIGIT).x, digit_at(n - FIRST_DIGIT).y, 1),
        LINK_ROW => Rectangle::new(Point::new(PILL_X[0], LINKS.0), Size::new((PILL_X[1] + PILL.1 - PILL_X[0]) as u32, LINKS.1 as u32)),
        _ => Rectangle::new(Point::new(PILL_X[n - HEART_PILL], PILL.0), Size::new(PILL.1 as u32, PILL.2 as u32)),
    }
}

/// A number that changes exactly when what element `n` shows changes.
pub fn key(n: usize, s: &State) -> u32 {
    match n {
        FIRST_TICK..SECOND_DOT => s.time.is_some_and(|t| (n - FIRST_TICK) as u8 <= t.second) as u32,
        SECOND_DOT => s.time.map_or(60, |t| t.second as u32),
        BATTERY_ARC | BATTERY_TEXT => s.battery.map_or(u32::MAX, |(percent, _)| percent as u32),
        // The arc only changes with its share of the goal.
        STEP_ARC => s.steps.map_or(u32::MAX, |steps| step_share(steps, s.step_goal) as u32),
        STEP_TEXT => s.steps.unwrap_or(u32::MAX),
        FIRST_GLOW..DATE => digit(n - FIRST_GLOW, s).map_or(10, |d| d as u32),
        DATE => s.time.map_or(0, |t| (t.weekday as u32) << 16 | (t.month as u32) << 8 | t.day as u32),
        FIRST_DIGIT..HEART_PILL => digit(n - FIRST_DIGIT, s).map_or(10, |d| d as u32),
        HEART_PILL => s.heart.map_or(u32::MAX, |bpm| bpm as u32),
        // Who is connected, and the name if one is shown.
        LINK_ROW => (s.links.phone as u32 | (s.links.pc as u32) << 1 | (s.links.audio as u32) << 2) ^ s.links.name().map_or(0, |name| name.bytes().fold(0x811C_9DC5u32, |sum, b| (sum ^ b as u32).wrapping_mul(0x0100_0193)) << 3),
        // The marker, the rim texts, and what has no data yet.
        _ => 0,
    }
}

/// Draw element `n` as it shows `s`. Only pixels inside `clip` are worked
/// out; the background there must already be black.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, n: usize, s: &State) {
    match n {
        FIRST_TICK..SECOND_DOT => {
            let k = (n - FIRST_TICK) as i32;
            let (inner, half) = tick(k);
            let color = match (key(n, s), k % 5) {
                (0, _) => STEEL,
                (_, 0) => SIGNAL_HOT,
                _ => SIGNAL,
            };
            ring_segment(target, clip, C, C, inner, TICK_OUTER, k * 60 - half, k * 60 + half, color);
        }
        SECOND_DOT => {
            if s.time.is_some() {
                let at = dot_at(s);
                ring_segment(target, clip, at.x, at.y, 0, DOT.1, 0, 3600, SIGNAL_HOT);
            }
        }
        MARKER => {
            let triangle = Triangle::new(Point::new(C, 4), Point::new(C + 8, 18), Point::new(C - 8, 18));
            let _ = triangle.into_styled(PrimitiveStyle::with_fill(SIGNAL)).draw(&mut target.clipped(clip));
        }
        RIM_TOP => target.art(clip, NW_RIM_TOP_AT.0, NW_RIM_TOP_AT.1, &NW_RIM_TOP, CYAN),
        RIM_BOTTOM => target.art(clip, NW_RIM_BOTTOM_AT.0, NW_RIM_BOTTOM_AT.1, &NW_RIM_BOTTOM, CHROME),
        BATTERY_ARC => {
            ring_segment(target, clip, C, C, ARC.0, ARC.1, BATTERY_SPAN.0, BATTERY_SPAN.1, INK);
            if let Some((percent, _)) = s.battery {
                let to = BATTERY_SPAN.0 + (BATTERY_SPAN.1 - BATTERY_SPAN.0) * percent.min(100) as i32 / 100;
                dashes(target, clip, BATTERY_SPAN.0, to, CYAN);
            }
        }
        STEP_ARC => {
            ring_segment(target, clip, C, C, ARC.0, ARC.1, STEP_SPAN.0, STEP_SPAN.1, INK);
            // Filled from the bottom end upwards, as far as the day's
            // goal is reached.
            if let Some(steps) = s.steps {
                let from = STEP_SPAN.1 - step_share(steps, s.step_goal);
                dashes(target, clip, from, STEP_SPAN.1, GREEN);
            }
        }
        BATTERY_TEXT => {
            target.text(clip, SIDE_X.0, SIDE_Y.0, &NW_LABEL, "BAT", CYAN);
            let mut value = Label::new();
            match s.battery {
                Some((percent, _)) => {
                    let _ = write!(value, "{}%", percent);
                }
                None => {
                    let _ = write!(value, "--%");
                }
            }
            target.text(clip, SIDE_X.0, SIDE_Y.1, &NW_MONO, value.as_str(), BONE);
        }
        STEP_TEXT => {
            // Right-aligned; the label's last letter carries its spacing.
            let label = "STEP";
            let mut value = Label::new();
            let (label_color, value_color) = match s.steps {
                Some(steps) => {
                    let _ = write!(value, "{}", steps.min(99_999));
                    (GREEN, BONE)
                }
                None => {
                    let _ = write!(value, "----");
                    (STEEL_2, STEEL_2)
                }
            };
            target.text(clip, SIDE_X.1 - NW_LABEL.measure(label) + 3, SIDE_Y.0, &NW_LABEL, label, label_color);
            target.text(clip, SIDE_X.1 - NW_MONO.measure(value.as_str()), SIDE_Y.1, &NW_MONO, value.as_str(), value_color);
        }
        FIRST_GLOW..DATE => {
            let i = n - FIRST_GLOW;
            if let Some(d) = digit(i, s) {
                let at = digit_at(i);
                let color = if i < 2 { SIGNAL } else { BONE_GLOW };
                target.glyph(clip, at.x - NW_HERO_GLOW_PAD, at.y - NW_HERO_GLOW_PAD, &NW_HERO_GLOW, b'0' + d, color);
            }
        }
        DATE => {
            theme::tag(target, clip, C, TAG_Y, date_text(s).as_str(), CYAN);
        }
        FIRST_DIGIT..HEART_PILL => {
            let i = n - FIRST_DIGIT;
            if let Some(d) = digit(i, s) {
                let at = digit_at(i);
                target.glyph(clip, at.x, at.y, &NW_HERO, b'0' + d, if i < 2 { SIGNAL } else { BONE });
            }
        }
        HEART_PILL => {
            let mut value = Label::new();
            match s.heart {
                Some(bpm) => {
                    let _ = write!(value, "{:03}", bpm.min(999));
                }
                None => {
                    let _ = write!(value, "---");
                }
            }
            pill(target, clip, PILL_X[0], &NW_HEART, value.as_str(), SIGNAL);
        }
        LINK_ROW => {
            let row = rect(n, s);
            let (left, width) = (row.top_left.x + LINK_PAD, row.size.width as i32 - 2 * LINK_PAD);
            let y = row.top_left.y + (row.size.height as i32 - NW_MONO.height as i32) / 2;
            // An audio device that alone is connected is shown by its
            // name, as far as the row has room for it.
            if let Some(name) = s.links.name() {
                let mut fits = name;
                while NW_MONO.measure(fits) > width {
                    // One character less; a name may hold some of more than a byte.
                    fits = &fits[..fits.char_indices().last().map_or(0, |(at, _)| at)];
                }
                theme::frame(target, clip, &row, PILL.3, CYAN);
                target.text(clip, left + (width - NW_MONO.measure(fits)) / 2, y, &NW_MONO, fits, CYAN);
                return;
            }
            // Three words, each lit while its device is connected: the
            // first at the left, the last at the right, the middle one
            // between them. The outline is lit while any is.
            let words = [("PHONE", s.links.phone), ("PC", s.links.pc), ("AUDIO", s.links.audio)];
            let any = words.iter().any(|&(_, on)| on);
            theme::frame(target, clip, &row, PILL.3, if any { CYAN } else { STEEL_2 });
            let between = left + NW_MONO.measure(words[0].0) + (width - words.iter().map(|&(word, _)| NW_MONO.measure(word)).sum::<i32>()) / 2;
            for (i, (word, on)) in words.into_iter().enumerate() {
                let x = match i {
                    0 => left,
                    1 => between,
                    _ => left + width - NW_MONO.measure(word),
                };
                target.text(clip, x, y, &NW_MONO, word, if on { CYAN } else { STEEL_2 });
            }
        }
        _ => {
            // No count of unread messages yet.
            pill(target, clip, PILL_X[1], &NW_MESSAGE, "x--", STEEL_2);
        }
    }
}

/// How much of the steps' arc `steps` fill, as an angle: all of it at
/// `goal`.
fn step_share(steps: u32, goal: u32) -> i32 {
    let goal = goal.max(1);
    ((STEP_SPAN.1 - STEP_SPAN.0) as u32 * steps.min(goal) / goal) as i32
}

/// The lit part of an arc, from `from` to `to`, in dashes.
fn dashes<D: Paint>(target: &mut D, clip: &Rectangle, from: i32, to: i32, color: Rgb565) {
    let mut at = from;
    while at < to {
        ring_segment(target, clip, C, C, ARC.0, ARC.1, at, (at + DASH.0).min(to), color);
        at += DASH.0 + DASH.1;
    }
}

/// A pill: a thin outline with two corners cut, an icon and a value.
fn pill<D: Paint>(target: &mut D, clip: &Rectangle, x: i32, icon: &crate::logic::font::Art, value: &str, color: Rgb565) {
    let (y, w, h, cut) = PILL;
    theme::frame(target, clip, &Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32)), cut, color);
    let inner = icon.width as i32 + 6 + NW_MONO.measure(value);
    let left = x + (w - inner) / 2;
    target.art(clip, left, y + (h - icon.height as i32) / 2, icon, color);
    target.text(clip, left + icon.width as i32 + 6, y + (h - NW_MONO.height as i32) / 2, &NW_MONO, value, color);
}

/// A short piece of text put together with `write!`.
struct Label {
    text: [u8; 24],
    len: usize,
}

impl Label {
    fn new() -> Self {
        Self { text: [0; 24], len: 0 }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.text[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for Label {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.len < self.text.len() && b.is_ascii() {
                self.text[self.len] = b;
                self.len += 1;
            }
        }
        Ok(())
    }
}
