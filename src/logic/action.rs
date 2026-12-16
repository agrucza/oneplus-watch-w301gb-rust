//! What a press of a button can ask for: decided by the system
//! (`system::input`), carried out there or by the display.

use crate::logic::page::Page;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Nothing,
    /// A dark display is shown. A lit one goes back to the watch face
    /// from any other page, and dark from the watch face.
    HomeOrSleep,
    /// Open the page with restart, power off and the way back to the
    /// stock firmware.
    PowerMenu,
    /// Open a page; if it is the one shown, go back to the watch face.
    Open(Page),
    /// Brightness: automatic, then the fixed steps in turn.
    StepBrightness,
    /// Start or stop a heart-rate measurement.
    ToggleHeartRate,
    /// Restart the watch at once, without asking. Only the upper
    /// button's very long press does this, and that cannot be changed:
    /// it is the way out if the screen no longer answers.
    Restart,
}
