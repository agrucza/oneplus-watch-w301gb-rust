//! The quick settings: the panel pulled down over the watch face, the
//! design's "quick access". What it sets is `logic::settings`.

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::screen::{Message, Screen, Told, Wish};
use crate::ui::theme::{self, BLACK, BONE, CHROME, CYAN, SIZE, STEEL, YELLOW};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_LABEL, NW_MONO};
use crate::logic::settings::{Settings, Tap, LEVELS, TIMEOUTS};

/// The left edge and the width of everything on the page.
const LEFT: i32 = 62;
const WIDTH: i32 = SIZE - 2 * LEFT;
/// Buttons in a row: their height and the gap between them.
const BUTTON: i32 = 40;
const GAP: i32 = 6;
/// The tops of the two labels with their rows of buttons under them, the
/// top of the first row with a switch and the height of such a row.
const BRIGHTNESS_Y: i32 = 76;
const DISPLAY_OFF_Y: i32 = 152;
const SWITCHES_Y: i32 = 232;
const ROW: i32 = 44;
const LABEL_TO_ROW: i32 = 26;
/// The switch: width and height.
const SWITCH: (i32, i32) = (64, 30);
/// The rows with a switch, from the top.
pub const SWITCHES: [Tap; 3] = [Tap::RaiseToWake, Tap::Quiet, Tap::MoveReminder];

/// The button for automatic brightness (0) or for fixed step `n - 1`.
pub fn brightness_rect(n: usize) -> Rectangle {
    // "AUTO" is wider than the digits.
    let narrow = (WIDTH - 90 - LEVELS as i32 * GAP) / LEVELS as i32;
    let (x, width) = if n == 0 { (LEFT, 90) } else { (LEFT + 90 + GAP + (n as i32 - 1) * (narrow + GAP), narrow) };
    Rectangle::new(Point::new(x, BRIGHTNESS_Y + LABEL_TO_ROW), Size::new(width as u32, BUTTON as u32))
}

/// The button for `TIMEOUTS[n]`.
pub fn display_off_rect(n: usize) -> Rectangle {
    let width = (WIDTH - (TIMEOUTS.len() as i32 - 1) * GAP) / TIMEOUTS.len() as i32;
    Rectangle::new(Point::new(LEFT + n as i32 * (width + GAP), DISPLAY_OFF_Y + LABEL_TO_ROW), Size::new(width as u32, BUTTON as u32))
}

/// Row `n` of those with a switch (`SWITCHES`).
pub fn switch_rect(n: usize) -> Rectangle {
    Rectangle::new(Point::new(LEFT, SWITCHES_Y + n as i32 * ROW), Size::new(WIDTH as u32, ROW as u32))
}

/// The quick settings as a screen (`ui::screen`): the panel pulled down
/// over the watch face.
pub struct Quick {
    settings: Settings,
    changed: bool,
}

impl Quick {
    pub const fn new(settings: Settings) -> Self {
        Self { settings, changed: false }
    }
}

impl Screen for Quick {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Told(Told::Settings(settings)) => {
                self.changed |= settings != self.settings;
                self.settings = settings;
                None
            }
            Message::Tap { x, y } => tap_at(x, y).map(Wish::Setting),
            _ => None,
        }
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, &self.settings);
    }
}

/// What a tap at (x, y) changes, if it lands on anything.
pub fn tap_at(x: i32, y: i32) -> Option<Tap> {
    let at = Point::new(x, y);
    // A finger is wider than a button's edge: half the gap counts too.
    let hit = |r: Rectangle| Rectangle::new(r.top_left - Point::new(GAP / 2, GAP / 2), r.size + Size::new(GAP as u32, GAP as u32)).contains(at);
    if let Some(n) = (0..=LEVELS as usize).find(|&n| hit(brightness_rect(n))) {
        return Some(Tap::Brightness(n.checked_sub(1).map(|step| step as u8)));
    }
    if let Some(n) = (0..TIMEOUTS.len()).find(|&n| hit(display_off_rect(n))) {
        return Some(Tap::DisplayOff(TIMEOUTS[n]));
    }
    // Only the switch switches: the rows lie close together, and a tap
    // meant for the row below has switched the one above (seen in the
    // log of 2026-11-24). In a row with a time the rest of the row leads
    // to setting the time; in the others it does nothing.
    let on_switch = x >= LEFT + WIDTH - SWITCH.0 - 12;
    let n = (0..SWITCHES.len()).find(|&n| switch_rect(n).contains(at))?;
    match (SWITCHES[n], on_switch) {
        (tap, true) => Some(tap),
        (Tap::Quiet, false) => Some(Tap::PickQuietTime),
        (Tap::MoveReminder, false) => Some(Tap::PickMoveTime),
        _ => None,
    }
}

/// A button of a row: a plate in yellow with black text if it is the
/// one chosen, a frame otherwise.
fn button<D: Paint>(target: &mut D, clip: &Rectangle, rect: &Rectangle, text: &str, chosen: bool) {
    let ink = if chosen {
        theme::plate(target, clip, rect, 6, YELLOW);
        BLACK
    } else {
        theme::frame(target, clip, rect, 6, STEEL);
        BONE
    };
    // The label font's letters carry their spacing on the right.
    let x = rect.top_left.x + (rect.size.width as i32 - NW_LABEL.measure(text) + 3) / 2;
    target.text(clip, x, rect.top_left.y + (BUTTON - NW_LABEL.height as i32) / 2, &NW_LABEL, text, ink);
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, settings: &Settings) {
    theme::clear(target, clip);
    theme::title(target, clip, "QUICK.ACCESS", CYAN);

    target.text(clip, LEFT, BRIGHTNESS_Y, &NW_LABEL, "BRIGHTNESS", CYAN);
    const STEPS: [&str; 5] = ["AUTO", "1", "2", "3", "4"];
    for (n, text) in STEPS.iter().enumerate().take(LEVELS as usize + 1) {
        let chosen = settings.brightness.map_or(0, |step| step as usize + 1) == n;
        button(target, clip, &brightness_rect(n), text, chosen);
    }

    target.text(clip, LEFT, DISPLAY_OFF_Y, &NW_LABEL, "DISPLAY OFF AFTER", CYAN);
    const TIMES: [&str; 4] = ["10 S", "15 S", "30 S", "60 S"];
    for (n, text) in TIMES.iter().enumerate() {
        button(target, clip, &display_off_rect(n), text, settings.display_off_s == TIMEOUTS[n]);
    }

    theme::rule(target, clip, LEFT, SWITCHES_Y, WIDTH, STEEL);
    for (n, tap) in SWITCHES.iter().enumerate() {
        let row = switch_rect(n);
        let y = row.top_left.y;
        let (label, on, time) = match tap {
            Tap::Quiet => ("QUIET", settings.quiet, Some(settings.quiet_time)),
            Tap::MoveReminder => ("MOVE ALERT", settings.move_reminder, Some(settings.move_time)),
            _ => ("RAISE TO WAKE", settings.raise_to_wake, None),
        };
        target.text(clip, LEFT, y + 10, &NW_LABEL, label, BONE);
        let switch_x = LEFT + WIDTH - SWITCH.0;
        if let Some((from, to)) = time {
            // From when to when, e.g. "22:00-07:00".
            let mut text = [0u8; 11];
            for (i, value) in [from / 60, from % 60, to / 60, to % 60].into_iter().enumerate() {
                text[i * 3] = b'0' + (value / 10 % 10) as u8;
                text[i * 3 + 1] = b'0' + (value % 10) as u8;
            }
            (text[2], text[5], text[8]) = (b':', b'-', b':');
            let text = core::str::from_utf8(&text).unwrap_or("");
            target.text(clip, switch_x - 12 - NW_MONO.measure(text), y + 10, &NW_MONO, text, CHROME);
        }
        theme::switch(target, clip, switch_x, y + (ROW - SWITCH.1) / 2, SWITCH, on);
        theme::rule(target, clip, LEFT, y + ROW, WIDTH, STEEL);
    }

    // The bar the panel is held by, and a line along the edge it ends
    // at, which shows while it moves over the face.
    theme::handle(target, clip, SIZE - 34, CYAN);
    let edge = Rectangle::new(Point::new(0, SIZE - 2), Size::new(SIZE as u32, 2));
    let _ = target.fill_solid(&edge.intersection(clip), CYAN);
}
