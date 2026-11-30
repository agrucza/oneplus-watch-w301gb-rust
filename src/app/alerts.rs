//! What the watch has to tell its wearer, newest first, and the page
//! that lists it: the panel pulled up over the watch face, the design's
//! "alerts".
//!
//! The list is kept in memory only and starts empty.

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use super::theme::{self, BONE, CHROME, GREEN, SIGNAL, SIZE, YELLOW};
use crate::services::font::Paint;
use crate::services::font_data::{NW_LABEL, NW_MONO};

/// What an alert is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The Apollo's sedentary reminder: sitting for long.
    Move,
    /// The day's goal in steps is reached, says the Apollo.
    GoalReached,
    /// The heart rate stays high at rest, says the Apollo.
    HighHeart,
    /// The battery has got low.
    LowBattery,
    /// It has got lower still: the second warning.
    CriticalBattery,
    /// The battery is empty and the watch switches itself off.
    Empty,
    /// The Apollo finds something wrong with charging.
    ChargeFault(Fault),
}

/// What the Apollo can find wrong with charging: the bits of its
/// charge-fault value, as its firmware sets them (its routine at
/// 0x77820). The stock app acts on `Charger` and `Voltage` only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    /// The side on the skin at 42 C or more, twice in a row.
    SkinWarm,
    /// The battery at 50 to 55 C on the charger.
    BatteryWarm,
    /// The battery at 0 C or less on the charger.
    BatteryCold,
    /// The battery at 55 C or more on the charger.
    BatteryHot,
    /// The side on the skin at 60 C or more.
    SkinHot,
    /// The charger chip reports a fault of its input.
    Charger,
    /// The battery at 4.5 V or more on the charger.
    Voltage,
}

impl Fault {
    /// Each fault with its bit.
    pub const ALL: [(u8, Fault); 7] = [
        (0x01, Fault::SkinWarm),
        (0x02, Fault::BatteryWarm),
        (0x04, Fault::BatteryCold),
        (0x08, Fault::BatteryHot),
        (0x10, Fault::SkinHot),
        (0x20, Fault::Charger),
        (0x40, Fault::Voltage),
    ];

    /// The faults whose bits are set in `mask`.
    pub fn of(mask: u8) -> impl Iterator<Item = Fault> {
        Self::ALL.into_iter().filter(move |(bit, _)| mask & bit != 0).map(|(_, fault)| fault)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Alert {
    pub kind: Kind,
    /// When it came, as hour and minute; `None` without a clock.
    pub at: Option<(u8, u8)>,
}

/// How many alerts the page has room for.
pub const SHOWN: usize = 3;

/// The latest alerts, newest first.
#[derive(Clone, Copy)]
pub struct Alerts {
    list: [Option<Alert>; SHOWN],
}

impl Alerts {
    pub const fn new() -> Self {
        Self { list: [None; SHOWN] }
    }

    /// Put `alert` at the top; the oldest drops out.
    pub fn add(&mut self, alert: Alert) {
        self.list.rotate_right(1);
        self.list[0] = Some(alert);
    }

    pub fn count(&self) -> usize {
        self.list.iter().flatten().count()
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
                Fault::SkinWarm => "SKIN SIDE OVER 42 C",
                Fault::BatteryWarm => "BATTERY OVER 50 C",
                Fault::BatteryCold => "BATTERY AT FREEZING",
                Fault::BatteryHot => "BATTERY OVER 55 C",
                Fault::SkinHot => "SKIN SIDE OVER 60 C",
                Fault::Charger => "CHARGER INPUT FAULT",
                Fault::Voltage => "VOLTAGE OVER 4.5 V",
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
