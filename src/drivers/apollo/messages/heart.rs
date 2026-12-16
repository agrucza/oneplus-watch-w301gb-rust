//! The heart rate: measured by hand, watched by the Apollo, and its
//! warning.

use super::{Encoder, Fields};

/// Start or stop a single heart-rate measurement.
///
/// The stock app sends kind 123 from `sendHeartRateSet` (B.70:
/// 0x0806D85E); the Apollo's `lcSensorHeartRateSet` (0x147DC in its image
/// 0704) stores the fields and acknowledges. What the Apollo does with
/// them (read there, 2026-11-24):
///
/// - 8, the mode (`lcAlgoHeartRateSetMonitorMode`, 0x30E54): 0 = no
///   monitoring; 1 = periodic, the green light on for 30 in every 630
///   seconds while worn, both numbers constants in the code
///   (`lcAlgoHeartRateMonitor`, 0x31AB0); 2 = continuous; 3 = one
///   measurement by hand, which is what this sends; 4 = sport, used by
///   the Apollo itself; 0xFF = factory test, which sets a flag that
///   stays, and is not to be sent. Modes 0 to 2 ignore field 1.
/// - 1: for mode 3, on or off. The Apollo counts these: two "on" need
///   two "off", and nothing in it ends a measurement by itself. For
///   every mode it also says whether results are reported at all (only
///   while worn).
/// - 7: seconds between two reports.
/// - 2 and 4: the warning for a high heart rate, switch and limit in
///   beats a minute (`lcAlgoHeartReteEarlyWarnning`, 0x322A8); the
///   warning comes as kind 55 (start time, lowest, highest). Zero here;
///   see `heart_monitor`.
/// - 3, 5, 6: never read by the Apollo. The stock app sends 40 in 3.
///
/// Results come back as kind `HEART`, field 8 = 3 for the heart rate:
/// 2 = beats a minute (0 until there is one), 3 = the day's resting
/// rate, 4 = the algorithm's quality, 25 = 0 nothing yet, 1 valid,
/// 2 failed, 3 not worn. The Apollo keeps none of this across its
/// restart. Not read here yet, all in docs/hardware-plan.md: stress
/// (kind 135), SpO2 (124), the resting rate handed back (142), the
/// light's own report (58).
///
/// Measured earlier: with mode 2 alone and field 1 = 0 the Apollo
/// acknowledged and no report came, which fits the above (field 1
/// decides about reports), though it was taken then for "measures
/// nothing".
pub fn heart_rate(on: bool) -> Encoder {
    Encoder::new().number(1, on as u32).number(3, 40).number(7, 1).number(8, 3)
}

/// Set the Apollo's own heart-rate monitoring: `mode` 0 for none, 1 for
/// periodic (30 s in every 630 s while worn), 2 for continuous; see
/// `heart_rate` for the fields. With monitoring on, results are asked
/// for (field 1) every `report_s` seconds while the light is on.
///
/// Mode 0 is, field for field, what the stock app sends at its start
/// (B.70: 0x08052E00): 1 = 0, 3 = 40, 4 = 100, 7 = 1, 8 = 0. From the
/// phone's setting the stock app sends modes 1 and 2 with field 1 = 0
/// and so gets no results while monitoring; asking for them is this
/// firmware's own, read in the Apollo (0x311E4, 0x37120: reports go out
/// while worn and field 1 is not 0) and not a path the stock app takes.
///
/// `alert` is the Apollo's warning for a high heart rate at rest: the
/// limit in beats a minute, or `None` for no warning (field 2 the
/// switch, field 4 the limit, which the stock app leaves at 100). Read
/// in the Apollo's image 0704 (`lcAlgoHeartReteEarlyWarnning`, 0x322A8,
/// run for every heart rate of 40 to 220 the algorithm puts out):
///
/// - It needs field 2 and one of the modes 1 and 2; a measurement by
///   hand alone does not count.
/// - A count begins with a rate at or above the limit while the arm is
///   still (its motion figures low, the rate's quality at least 3) and
///   takes every rate after it; a gap of 4 s between two rates, or
///   motion, ends it. After 30 rates, if their mean is at or above the
///   limit, the warning is due. With one rate a second that is half a
///   minute; mode 1 lights the sensor for 30 s at a time, so it is mode
///   2 that can get there (the rate of the rates is not read).
/// - The warning is sent by `lcAlgoNotifyHrReminder` (0x32190, run from
///   a periodic routine) only while the wear state is "on the wrist",
///   and only after the capacitive sensor, asked once more
///   (`lcAlgoOffbodySwitchMode`), has answered with its value 2; any
///   other answer drops the warning. That exchange was read as far as
///   these two routines, not into the sensor's driver.
/// - No further warning for 600 s, and for 1800 s, after two marks of
///   time this routine reads; where they are set was not read.
pub fn heart_monitor(mode: u8, report_s: u16, alert: Option<u8>) -> Encoder {
    let on = mode != 0;
    Encoder::new()
        .number(1, on as u32)
        .number(2, alert.is_some() as u32)
        .number(3, 40)
        .number(4, alert.unwrap_or(100) as u32)
        .number(7, if on { report_s as u32 } else { 1 })
        .number(8, mode as u32)
}

/// The Apollo's warning for a high heart rate at rest (kind
/// `HEART_WARNING`): the lowest and the highest rate of the half minute
/// it was counted over. Field 1 is when the count began, 2 the lowest,
/// 3 the highest (the stock app's descriptor at 0x081E4214 and the
/// Apollo's sender, 0x321C4).
pub fn heart_warning(payload: &[u8]) -> Option<(u8, u8)> {
    let number = |field| Fields(payload).find(|&(tag, _)| tag == field).and_then(|(_, value)| value.as_u32());
    Some((number(2)? as u8, number(3)? as u8))
}
