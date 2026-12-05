//! What the watch has to tell its wearer, newest first, and the page
//! that lists it: the panel pulled up over the watch face, the design's
//! "alerts".
//!
//! The list is kept in memory only and starts empty.

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::screen::{Message, Screen, Told, Wish};
use crate::ui::theme::{self, BONE, CHROME, GREEN, SIGNAL, SIZE, YELLOW};
use crate::logic::font::Paint;
pub use crate::logic::alert::{Alert, ChargeFault, Kind};
use crate::logic::font_data::{NW_LABEL, NW_MONO};

/// How many alerts the page has room for.
pub const SHOWN: usize = 3;

/// The screen (`ui::screen`): the latest alerts, newest first.
#[derive(Clone, Copy)]
pub struct Alerts {
    list: [Option<Alert>; SHOWN],
    changed: bool,
}

impl Alerts {
    pub const fn new() -> Self {
        Self { list: [None; SHOWN], changed: false }
    }

    /// Put `alert` at the top; the oldest drops out.
    pub fn add(&mut self, alert: Alert) {
        self.list.rotate_right(1);
        self.list[0] = Some(alert);
        self.changed = true;
    }

    pub fn count(&self) -> usize {
        self.list.iter().flatten().count()
    }
}

impl Screen for Alerts {
    fn on(&mut self, message: Message) -> Option<Wish> {
        if let Message::Told(Told::Alert(alert)) = message {
            self.add(alert);
        }
        None
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, self);
    }
}

/// An alert's colour, title and text.
fn look(kind: Kind) -> (Rgb565, &'static str, &'static str) {
    match kind {
        Kind::Move => (GREEN, "TIME TO MOVE", "SITTING FOR A WHILE"),
        Kind::GoalReached => (GREEN, "GOAL REACHED", "THE DAY'S STEPS ARE DONE"),
        Kind::HighHeart => (SIGNAL, "HIGH HEART RATE", "AT REST, OVER THE LIMIT"),
        Kind::LowBattery => (YELLOW, "LOW BATTERY", "CHARGE SOON"),
        Kind::CriticalBattery => (SIGNAL, "BATTERY CRITICAL", "CHARGE NOW"),
        Kind::Empty => (SIGNAL, "BATTERY EMPTY", "SWITCHING OFF"),
        Kind::ChargeFault(fault) => (
            SIGNAL,
            "CHARGE FAULT",
            match fault {
                ChargeFault::SkinWarm => "SKIN SIDE OVER 42 C",
                ChargeFault::BatteryWarm => "BATTERY OVER 50 C",
                ChargeFault::BatteryCold => "BATTERY AT FREEZING",
                ChargeFault::BatteryHot => "BATTERY OVER 55 C",
                ChargeFault::SkinHot => "SKIN SIDE OVER 60 C",
                ChargeFault::Charger => "CHARGER INPUT FAULT",
                ChargeFault::Voltage => "VOLTAGE OVER 4.5 V",
            },
        ),
    }
}

/// The card of alert `n`.
pub fn card_rect(n: usize) -> Rectangle {
    Rectangle::new(Point::new(62, 86 + n as i32 * 92), Size::new((SIZE - 124) as u32, 82))
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, alerts: &Alerts) {
    theme::clear(target, clip);
    theme::title(target, clip, "ALERTS", YELLOW);
    for (n, alert) in alerts.list.iter().flatten().enumerate() {
        let (color, title, text) = look(alert.kind);
        let card = card_rect(n);
        theme::frame(target, clip, &card, 10, color);
        let (x, y) = (card.top_left.x + 16, card.top_left.y);
        target.text(clip, x, y + 4, &NW_LABEL, title, color);
        target.text(clip, x, y + 28, &NW_MONO, text, BONE);
        let at = time_text(alert.at);
        target.text(clip, x, y + 52, &NW_MONO, core::str::from_utf8(&at).unwrap_or(""), CHROME);
    }
    if alerts.count() == 0 {
        theme::centred(target, clip, 200, &NW_MONO, "// NO ALERTS", BONE);
    }
    theme::centred(target, clip, 372, &NW_MONO, "PUSH DOWN TO CLOSE", CHROME);
    // The bar the panel is held by, and a line along the edge it ends
    // at, which shows while it moves over the face.
    theme::handle(target, clip, 14, YELLOW);
    let edge = Rectangle::new(Point::zero(), Size::new(SIZE as u32, 2));
    let _ = target.fill_solid(&edge.intersection(clip), YELLOW);
}

/// ">> 14:05", or ">> --:--" without a clock.
fn time_text(at: Option<(u8, u8)>) -> [u8; 8] {
    let mut text = *b">> --:--";
    if let Some((hour, minute)) = at {
        text[3] = b'0' + hour / 10 % 10;
        text[4] = b'0' + hour % 10;
        text[6] = b'0' + minute / 10 % 10;
        text[7] = b'0' + minute % 10;
    }
    text
}
