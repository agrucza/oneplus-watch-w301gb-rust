//! What the Apollo does, or leaves, between two times of the day: do not
//! disturb, and the reminder to move.

use super::Encoder;

/// A time of day in minutes since midnight.
pub type Minutes = u16;

/// Do-not-disturb: switched on or off, with up to two daily time windows.
///
/// Stock sender 0x0806D822 (B.70), called from 0x0803394A. With nothing
/// set the stock app sends off, a first window of the whole day and an
/// unused second one (0xFFFF); with a schedule, on and its window.
///
/// In the Apollo (image 0704): `lcSensorDisturbSet` (0x146FC) stores the
/// fields, logs them as "onOff, 0: start~end, 1: start~end" and
/// acknowledges. `lcAlgoCheckDNDMode` (0x371C0) works out from them and
/// the Apollo's clock whether do-not-disturb holds right now: on, and
/// the minute of the day inside either window (from before to: both
/// minutes included; otherwise over midnight; equal: all day). The one
/// thing that looks at the result is the wrist gesture (0x12B8C): while
/// it holds, "raised" is not reported, except during sport. Nothing
/// comes back to the STM32, and the sedentary reminder is not held back
/// by it: what else is to be quiet is the STM32's business. Start
/// value: off.
pub fn do_not_disturb(on: bool, first: (Minutes, Minutes), second: Option<(Minutes, Minutes)>) -> Encoder {
    let second = second.unwrap_or((0xFFFF, 0xFFFF));
    Encoder::new()
        .number(1, on as u32)
        .number(2, first.0 as u32)
        .number(3, first.1 as u32)
        .number(4, second.0 as u32)
        .number(5, second.1 as u32)
}

/// Sedentary reminder: the daily time window in which the Apollo reminds
/// the wearer to move, `None` for off; with `lunch_break` not between
/// 12:00 and 14:00.
///
/// Stock sender 0x0806D994 (B.70), called from 0x08033C16 with the stock
/// setting 0xA8, whose start values are on, 09:00 to 21:00, no lunch
/// break. Field 1 = on, 2 and 3 = the window, 4 = the lunch break, 5 and
/// 6 = its times, which the stock app sends as 720 and 840 and the
/// Apollo never reads: the two hours are fixed in its code.
///
/// In the Apollo (image 0704): the handler (0x1544E) stores the fields
/// and switches its algorithm 7 by field 1; it sends no acknowledgement.
/// `lcAlgoSedentaryProcess` (0x377A8) keeps the algorithm on inside the
/// window and off while the watch is off the wrist for a minute or more,
/// during sport, and after ten minutes of what looks like its sleep
/// state. The detection itself is the motion library's, set up for 60
/// minutes without movement (`CWM_AP_Init`, 0x2040C). When it fires,
/// `lcAlgo_send_sedentary_reminder` (0x379C4) sends kind
/// `MOVE_REMINDER` (field 1 the Apollo's time, field 2 = 1) and nothing
/// else: the vibration and whether the wearer is to be left alone are
/// the STM32's business (the stock app's handler 0x0806CB8C plays its
/// motor effect 6 unless its own do-not-disturb holds or the wearer
/// sleeps).
pub fn sedentary(window: Option<(Minutes, Minutes)>, lunch_break: bool) -> Encoder {
    let (from, to) = window.unwrap_or((0, 0));
    Encoder::new()
        .number(1, window.is_some() as u32)
        .number(2, from as u32)
        .number(3, to as u32)
        .number(4, lunch_break as u32)
        .number(5, 720)
        .number(6, 840)
}
