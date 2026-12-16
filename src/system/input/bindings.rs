//! What the two buttons do: which kind of press of which button leads to
//! which action. The table can be changed while the firmware runs; what
//! it holds at start is `Bindings::new`.

use crate::logic::action::Action;
use crate::logic::page::Page;
use crate::system::input::presses::{Button, Press};

/// The table: an action for every kind of press of each button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bindings {
    actions: [[Action; 4]; 2],
}

fn row(button: Button) -> usize {
    match button {
        Button::Upper => 0,
        Button::Lower => 1,
    }
}

fn column(press: Press) -> usize {
    match press {
        Press::Click => 0,
        Press::DoubleClick => 1,
        Press::Long => 2,
        Press::VeryLong => 3,
    }
}

impl Bindings {
    /// The table as it is at start.
    pub const fn new() -> Self {
        Self {
            actions: [
                // Upper: click, double click (not told apart from two
                // clicks, see `Hold`), long, very long.
                [Action::HomeOrSleep, Action::Nothing, Action::PowerMenu, Action::Restart],
                // Lower.
                [Action::Open(Page::Status), Action::StepBrightness, Action::ToggleHeartRate, Action::Nothing],
            ],
        }
    }

    pub fn action(&self, button: Button, press: Press) -> Action {
        self.actions[row(button)][column(press)]
    }

    /// Change what a press does. False, and nothing changed, for what is
    /// fixed: the upper button's very long press, and `Action::Restart`
    /// anywhere else.
    #[allow(dead_code)] // for the settings to come; tested on the PC
    pub fn set(&mut self, button: Button, press: Press, action: Action) -> bool {
        if (button, press) == (Button::Upper, Press::VeryLong) || action == Action::Restart {
            return false;
        }
        self.actions[row(button)][column(press)] = action;
        true
    }

    /// Whether short presses of `button` have to be watched for a second
    /// one: only if a double click does something.
    pub fn waits_for_double(&self, button: Button) -> bool {
        self.action(button, Press::DoubleClick) != Action::Nothing
    }
}
