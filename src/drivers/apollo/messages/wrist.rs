//! The watch on the wrist: worn or not, the wrist raised and lowered,
//! and the screen, on which both depend.

use super::{Encoder, Fields, Minutes};
use crate::logic::readings::WristGesture;

/// Set after how many minutes off the wrist the Apollo sends its off-wrist
/// notification; 0 switches the notification off.
///
/// Kind 11 goes both ways. From the STM32 with field 1 = 0 it sets the
/// timeout (field 2, minutes; the Apollo's dispatcher at 0x10CF4 logs it
/// as "argOffWrist"). From the Apollo with field 1 = 1 it reports in field
/// 2 whether the watch has been off the wrist for that long (0x372B8,
/// 0x37310); see `Readings::off_wrist_long`.
///
/// Read in the Apollo's image 0704: it counts while the watch is not worn
/// and it has been told that the screen is off (kind 130); either ending
/// sets the count back (0x372B8). Once the time is up it switches its
/// wrist-raise detection off (algorithm 13, 0x12F5C), another one whose
/// meaning was not read (14, 0x12FD4) and, of its motion library,
/// whichever of four algorithms are on, among them the one for sitting
/// long (`CWM_AP_Switch`, 0x20558). The same routine (0x1302C),
/// which its sensor task goes through all the time, switches them on
/// again when the watch is worn or the screen is lit. Whether it is worn
/// is found out as before.
pub fn off_wrist_timeout(minutes: u8) -> Encoder {
    Encoder::new().number(2, minutes as u32)
}

/// Switch the Apollo's wrist-raise detection on or off, with the daily
/// time window in which it is active.
///
/// Stock sender 0x0806D6A0 (B.70: 0x0806D7F4), called from 0x08033C64:
/// field 1 = on, field 2 = start and field 3 = end of the window in
/// minutes of the day (the stock app always sends 0 and 1439), field 4 = a
/// byte from its settings that must be 0 for the Apollo to act.
///
/// In the Apollo (handler 0x146C8, then 0x12F5C, in its image) this
/// switches its algorithm 13, the wrist-raise algorithm, on while the
/// time of day is inside the window. Its start state is off. The
/// algorithm's two results are treated differently (0x23F7A): "lowered"
/// is always reported, "raised" only while algorithm 13 is on. Both
/// arrive as `WristGesture`.
///
/// "Off" is what the stock app sends when the user switches the feature
/// off (its settings writer 0x08080290 calls the sender after storing).
/// The Apollo then only clears the algorithm's bit (0x36E0C, 0x23DB4):
/// the detection keeps running, the report is dropped. Its detector
/// (0x488E8) looks for a raise only while it was told the screen is off,
/// so with the feature off and the screen off nothing is sent at all.
/// The detector has no setting for its sensitivity: every limit is a
/// constant in its code, and it reads nothing but the three acceleration
/// axes and the screen state.
pub fn raise_to_wake(on: bool, window: (Minutes, Minutes)) -> Encoder {
    Encoder::new().number(1, on as u32).number(2, window.0 as u32).number(3, window.1 as u32)
}

/// Decode a `WRIST_GESTURE` sub-message.
pub fn wrist_gesture(payload: &[u8]) -> WristGesture {
    match Fields(payload).find(|&(tag, _)| tag == 2).and_then(|(_, v)| v.as_u32()).unwrap_or(0) {
        1 => WristGesture::Raised,
        2 => WristGesture::Lowered,
        other => WristGesture::Other(other),
    }
}

/// Tell the Apollo whether the screen is on.
///
/// Stock sender 0x0806D92E: field 1 = 0, field 2 = 1 for on, 0 for off. It
/// is sent when the backlight is set (on, 0x08040AD2), when the screen
/// goes off (0x08040F76), and once with the current state after the
/// Apollo's start, as the last of the settings (0x08033D68).
///
/// What the Apollo does with it (`lcSensorScreenStatusSet`, 0x14D14 in its
/// image, and the readers of the stored value); its start value is "off":
///
///   - It holds its cached health data back while the screen is off and
///     sends it when the screen is on (`lcDataCachePop`).
///   - On "on" it makes the sport module send a fresh report.
///   - It hands the state to its wrist-raise algorithm with every motion
///     sample (`lcSensorAlgoInput`, which logs "raise"); when that
///     algorithm fires, the Apollo sends kind 41 (`WRIST_GESTURE`, field
///     2 = the algorithm's result) from 0x12908. The stock app turns the
///     screen on or off from it.
///   - When the screen goes off and no sport is running, it stretches the
///     barometer's sampling interval to ten minutes (0x14E06, 0x343DA).
///   - The off-wrist timeout only counts while the screen is off
///     (`off_wrist_timeout`).
pub fn screen_status(on: bool) -> Encoder {
    Encoder::new().number(2, on as u32)
}
