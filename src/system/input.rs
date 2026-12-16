//! The two buttons, as presses: the upper one is read here, the lower one
//! comes through the Apollo. Which kind of press it was is told apart in
//! `presses`, what it does is the table in `bindings`.

pub(crate) mod bindings;
pub(crate) mod presses;

use embassy_time::Instant;

use crate::drivers::apollo::messages::KeyEvent;
use crate::drivers::apollo::Apollo;
use crate::drivers::buttons::Buttons;
use crate::log::Log;
use crate::logic::action::Action;
use bindings::Bindings;
use presses::{Button, Hold, Press, Taps};

pub(crate) struct Input {
    bindings: Bindings,
    /// How long the upper button has been held.
    hold: Hold,
    /// The lower button's short presses, told apart as click and double
    /// click.
    taps: Taps,
}

impl Input {
    pub(crate) fn new() -> Self {
        Self { bindings: Bindings::new(), hold: Hold::new(), taps: Taps::new() }
    }

    /// Read the upper button, and return the press that has just become
    /// one.
    pub(crate) fn upper(&mut self, buttons: &mut Buttons, now: Instant, log: &mut Log) -> Option<(Button, Press)> {
        let _ = buttons.poll(log);
        self.hold.feed(buttons.upper_pressed(), now.as_millis()).map(|press| (Button::Upper, press))
    }

    /// The lower button's presses since the last call: a click or
    /// double click, and a long press. One short pulse of the motor
    /// answers each pass that brought short presses.
    pub(crate) async fn lower(&mut self, mut apollo: Option<&mut Apollo>, now: Instant, log: &mut Log) -> [Option<(Button, Press)>; 2] {
        let now_ms = now.as_millis();
        let key = apollo.as_mut().and_then(|a| a.take_key());
        // Short presses are counted from the press and release reports;
        // the Apollo's own "clicked" comes 300 ms late and not for every
        // press (see `messages::KeyEvent`).
        let short_presses = apollo.as_mut().map_or(0, |a| a.take_short_presses());
        // Short presses are told apart as click and double click here;
        // long ones the Apollo reports.
        let mut short = None;
        for _ in 0..short_presses {
            if let Some(press) = self.taps.pressed(now_ms, self.bindings.waits_for_double(Button::Lower)) {
                short = Some((Button::Lower, press));
            }
        }
        if let (None, Some(press)) = (short, self.taps.tick(now_ms)) {
            short = Some((Button::Lower, press));
        }
        let long = match key {
            Some(KeyEvent::LongPressed) => Some((Button::Lower, Press::Long)),
            Some(KeyEvent::VeryLongPressed) => Some((Button::Lower, Press::VeryLong)),
            _ => None,
        };
        if let (Some(apollo), true) = (apollo.as_mut(), short_presses > 0) {
            apollo.vibrate(200, 0, 1, log).await;
        }
        [short, long]
    }

    /// What `press` of `button` does.
    pub(crate) fn action(&self, button: Button, press: Press) -> Action {
        self.bindings.action(button, press)
    }

    /// A click of the lower button is being waited on, to see whether a
    /// second follows.
    pub(crate) fn waiting(&self) -> bool {
        self.taps.waiting()
    }
}
