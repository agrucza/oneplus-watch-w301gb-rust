//! The settings app: every setting there is as a row of a list that
//! scrolls. (The panel pulled down over the watch face holds the ones
//! wanted quickly, with a button each; see `screens::quick`.)
//!
//! A row shows a setting's name and what it is set to. A tap on it
//! switches it or takes the next of its choices; the rows with a daily
//! time lead to the page for setting one. The list follows the finger
//! and runs on a little when it is let go.

pub mod devices;
pub mod pair;
pub mod search;

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::logic::settings::{HeartMonitor, Settings, Tap};
use crate::ui::screen::{Message, Screen, Told, Wish};
use crate::ui::widgets::scroll::Scroll;
use crate::ui::theme::{self, BONE, C, CHROME, CYAN, SIGNAL, SIZE, STEEL, STEEL_2};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_ICON_NEXT, NW_LABEL, NW_MONO};

/// What a row is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    /// Opens the panel with the quick settings.
    Quick,
    Brightness,
    DisplayOff,
    RaiseToWake,
    Quiet,
    MoveAlert,
    StepGoal,
    /// The wearer's body: female or male, the year of birth, the
    /// weight and the height.
    Sex,
    Born,
    Weight,
    Height,
    HeartMonitor,
    /// The warning about a high heart rate at rest.
    HeartAlert,
    Volume,
    EventSounds,
    /// Opens the page for pairing a new device.
    Pair,
}

pub const ROWS: [Row; 16] = [Row::Quick, Row::Brightness, Row::DisplayOff, Row::Volume, Row::EventSounds, Row::RaiseToWake, Row::Quiet, Row::MoveAlert, Row::StepGoal, Row::Sex, Row::Born, Row::Weight, Row::Height, Row::HeartMonitor, Row::HeartAlert, Row::Pair];

/// The left edge and the width of the rows, and the height of one.
const LEFT: i32 = 66;
const WIDTH: i32 = SIZE - 2 * LEFT;
pub const ROW: i32 = 52;
/// The window the list shows through: its top and its height.
const TOP: i32 = 76;
const HEIGHT: i32 = 300;
/// The switch of a row that has one: width and height.
const SWITCH: (i32, i32) = (64, 30);
/// How far right of the rows the mark for the list's place stands.
const MARK_GAP: i32 = 14;

/// The window the list shows through.
pub fn window() -> Rectangle {
    Rectangle::new(Point::new(LEFT, TOP), Size::new(WIDTH as u32, HEIGHT as u32))
}

/// What has to be drawn again when the list moves: the window and the
/// mark beside it that says how far down the list it is.
pub fn moving_rect() -> Rectangle {
    Rectangle::new(Point::new(LEFT, TOP), Size::new((WIDTH + MARK_GAP + 3) as u32, HEIGHT as u32))
}

/// How far the list can be moved up at most.
pub fn longest() -> i32 {
    (ROWS.len() as i32 * ROW - HEIGHT).max(0)
}

/// What a tap on the list did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// Open the panel with the quick settings.
    Quick,
    /// Open the page for pairing a new device.
    Pair,
    /// Change a setting, or open the page for one of the two times.
    Setting(Tap),
}

/// What a tap at (x, y) lands on, with the list moved up by `moved`.
pub fn tap_at(x: i32, y: i32, moved: i32) -> Option<Hit> {
    if !window().contains(Point::new(x, y)) {
        return None;
    }
    let row = *ROWS.get(((y - TOP + moved) / ROW) as usize)?;
    // In a row with a time, the switch switches and the rest of the row
    // leads to setting the time; in a row with a switch alone, only the
    // switch switches.
    let on_switch = x >= LEFT + WIDTH - SWITCH.0 - 12;
    Some(match (row, on_switch) {
        (Row::Quick, _) => Hit::Quick,
        (Row::Pair, _) => Hit::Pair,
        (Row::Brightness, _) => Hit::Setting(Tap::NextBrightness),
        (Row::DisplayOff, _) => Hit::Setting(Tap::NextDisplayOff),
        (Row::StepGoal, _) => Hit::Setting(Tap::NextStepGoal),
        (Row::Sex, _) => Hit::Setting(Tap::NextSex),
        (Row::Born, _) => Hit::Setting(Tap::PickBorn),
        (Row::Weight, _) => Hit::Setting(Tap::PickWeight),
        (Row::Height, _) => Hit::Setting(Tap::PickHeight),
        (Row::HeartMonitor, _) => Hit::Setting(Tap::NextHeartMonitor),
        (Row::HeartAlert, _) => Hit::Setting(Tap::NextHeartAlert),
        (Row::Volume, _) => Hit::Setting(Tap::NextVolume),
        (Row::RaiseToWake, true) => Hit::Setting(Tap::RaiseToWake),
        (Row::EventSounds, true) => Hit::Setting(Tap::EventSounds),
        (Row::Quiet, true) => Hit::Setting(Tap::Quiet),
        (Row::MoveAlert, true) => Hit::Setting(Tap::MoveReminder),
        (Row::Quiet, false) => Hit::Setting(Tap::PickQuietTime),
        (Row::MoveAlert, false) => Hit::Setting(Tap::PickMoveTime),
        (Row::RaiseToWake | Row::EventSounds, false) => return None,
    })
}

/// A short text put together in place.
struct Text {
    bytes: [u8; 12],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Self { bytes: [0; 12], len: 0 }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Draw the part of the page that lies in `clip`, with the list moved up
/// by `moved`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, settings: &Settings, moved: i32) {
    use core::fmt::Write;
    theme::clear(target, clip);
    theme::title(target, clip, "SETTINGS", SIGNAL);
    // Only what shows through the window.
    let window = window().intersection(clip);
    if window.is_zero_sized() {
        return;
    }
    for (n, &row) in ROWS.iter().enumerate() {
        let y = TOP + n as i32 * ROW - moved;
        if y + ROW <= TOP || y >= TOP + HEIGHT {
            continue;
        }
        let mut value = Text::new();
        let time = |value: &mut Text, (from, to): (u16, u16)| {
            let _ = write!(value, "{:02}:{:02}-{:02}:{:02}", from / 60, from % 60, to / 60, to % 60);
        };
        let (label, switch) = match row {
            Row::Quick => ("QUICK SETTINGS", None),
            Row::Pair => ("PAIR DEVICE", None),
            Row::Brightness => {
                match settings.brightness {
                    None => {
                        let _ = write!(value, "AUTO");
                    }
                    Some(step) => {
                        let _ = write!(value, "{} OF 4", step + 1);
                    }
                }
                ("BRIGHTNESS", None)
            }
            Row::DisplayOff => {
                let _ = write!(value, "{} S", settings.display_off_s);
                ("DISPLAY OFF", None)
            }
            Row::RaiseToWake => ("RAISE TO WAKE", Some(settings.raise_to_wake)),
            Row::EventSounds => ("EVENT SOUNDS", Some(settings.event_sounds)),
            Row::Quiet => {
                time(&mut value, settings.quiet_time);
                ("QUIET", Some(settings.quiet))
            }
            Row::MoveAlert => {
                time(&mut value, settings.move_time);
                ("MOVE ALERT", Some(settings.move_reminder))
            }
            Row::StepGoal => {
                let _ = write!(value, "{}", settings.step_goal);
                ("STEP GOAL", None)
            }
            Row::Sex => {
                let _ = write!(value, "{}", match settings.body.male {
                    None => "NOT SET",
                    Some(true) => "MALE",
                    Some(false) => "FEMALE",
                });
                ("BODY", None)
            }
            Row::Born | Row::Weight | Row::Height => {
                let (label, set, unit) = match row {
                    Row::Born => ("BORN", settings.body.born, ""),
                    Row::Weight => ("WEIGHT", settings.body.weight_kg, " KG"),
                    _ => ("HEIGHT", settings.body.height_cm, " CM"),
                };
                match set {
                    Some(set) => {
                        let _ = write!(value, "{}{}", set, unit);
                    }
                    None => {
                        let _ = write!(value, "NOT SET");
                    }
                }
                (label, None)
            }
            Row::Volume => {
                let _ = write!(value, "{}", ["QUIET", "LOW", "MEDIUM", "LOUD"][settings.volume as usize % 4]);
                ("VOLUME", None)
            }
            Row::HeartMonitor => {
                let _ = write!(value, "{}", match settings.heart_monitor {
                    HeartMonitor::Off => "OFF",
                    HeartMonitor::Periodic => "10 MIN",
                    HeartMonitor::Always => "ALWAYS",
                });
                ("HEART RATE", None)
            }
            Row::HeartAlert => {
                match settings.heart_alert {
                    None => {
                        let _ = write!(value, "OFF");
                    }
                    Some(limit) => {
                        let _ = write!(value, "{} BPM", limit);
                    }
                }
                ("HEART ALERT", None)
            }
        };
        target.text(&window, LEFT, y + (ROW - NW_LABEL.height as i32) / 2, &NW_LABEL, label, BONE);
        let mut right = LEFT + WIDTH;
        match (row, switch) {
            (_, Some(on)) => {
                right -= SWITCH.0;
                theme::switch(target, &window, right, y + (ROW - SWITCH.1) / 2, SWITCH, on);
                right -= 12;
            }
            (Row::Quick | Row::Pair, _) => {
                right -= NW_ICON_NEXT.width as i32;
                target.art(&window, right, y + (ROW - NW_ICON_NEXT.height as i32) / 2, &NW_ICON_NEXT, CYAN);
            }
            _ => {}
        }
        let color = if switch.is_some() { CHROME } else { CYAN };
        target.text(&window, right - NW_MONO.measure(value.as_str()), y + (ROW - NW_MONO.height as i32) / 2, &NW_MONO, value.as_str(), color);
        let line = Rectangle::new(Point::new(LEFT, y + ROW - 1), Size::new(WIDTH as u32, 1));
        let _ = target.fill_solid(&line.intersection(&window), STEEL);
    }
    // How far down the list the window is: a mark at the right, only
    // when there is more than fits.
    if longest() > 0 {
        let all = ROWS.len() as i32 * ROW;
        let (track_top, track) = (C - 60, 120);
        let (mark, at) = (track * HEIGHT / all, track * moved / all);
        let x = LEFT + WIDTH + MARK_GAP;
        let _ = target.fill_solid(&Rectangle::new(Point::new(x, track_top), Size::new(3, track as u32)).intersection(clip), STEEL);
        let _ = target.fill_solid(&Rectangle::new(Point::new(x, track_top + at), Size::new(3, mark as u32)).intersection(clip), STEEL_2);
    }
}

/// The settings list as a screen (`ui::screen`): it follows the finger
/// and runs on, shows the settings it is told, and answers a tap with
/// what the row leads to.
pub struct List {
    settings: Settings,
    scroll: Scroll,
    /// The list has moved; a setting it shows has changed.
    moved: bool,
    reset: bool,
}

impl List {
    pub fn new(settings: Settings) -> Self {
        Self { settings, scroll: Scroll::new(window(), longest(), 0), moved: false, reset: false }
    }
}

impl Screen for List {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Finger { at, now_ms } => self.moved |= self.scroll.touch(at, now_ms),
            Message::Tick { now_ms } => self.moved |= self.scroll.tick(now_ms),
            Message::Told(Told::Settings(settings)) => {
                self.reset |= settings != self.settings;
                self.settings = settings;
            }
            Message::Tap { x, y } => return tap_at(x, y, self.scroll.moved()).map(Wish::Menu),
            _ => {}
        }
        None
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.moved) {
            into(moving_rect());
        }
        if core::mem::take(&mut self.reset) {
            into(window());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, &self.settings, self.scroll.moved());
    }
}
