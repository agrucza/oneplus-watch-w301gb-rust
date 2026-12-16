//! The day's activity: the Apollo's summary, the wearer's body it is
//! reckoned with, and the goals.

use super::{Encoder, Fields, Value};

/// The day so far, as the Apollo's summary gives it (kind `DAILY`, the
/// first 42 bytes of field 3; the struct at 0x100337E8 in the Apollo's
/// image 0704, written out by its builder at 0x2847A and read by the
/// stock app's decoder B.70 0x08053D56; the names are those of the
/// Apollo's own log texts). Steps, distance, energy and floors come out
/// of the motion library, whose reckoning was not read; it works from a
/// body of 30 years, 70 kg and 175 cm unless told otherwise (message
/// 128, which this firmware does not send yet).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Day {
    pub steps: u32,
    /// Minutes with more than 100 steps.
    pub exercise_minutes: u16,
    /// Energy, by its size in kilocalories; whether with or without
    /// what a body burns at rest is not known.
    pub calories: u16,
    /// Bit h is set if hour h of the day had a minute of 31 steps or
    /// more; the stock app counts these as the hours stood.
    pub active_hours: u32,
    pub distance_m: u32,
    pub floors: u16,
    /// The day's stress values (1 to 100): average, lowest, highest;
    /// `None` while there are none.
    pub stress: Option<(u8, u8, u8)>,
    /// How long the heart rate was in each of five zones (50 to 60 %
    /// of the highest rate for the age, and so on in steps of ten), in
    /// counts that are about seconds.
    pub heart_zones: [u32; 5],
}

impl Day {
    /// Take the summary's bytes apart; `None` if there are too few.
    pub fn parse(bytes: &[u8]) -> Option<Day> {
        let bytes: &[u8; 42] = bytes.get(..42)?.try_into().ok()?;
        let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        Some(Day {
            steps: u32_at(0),
            exercise_minutes: u16_at(4),
            calories: u16_at(6),
            active_hours: u32_at(8) & 0x00FF_FFFF,
            distance_m: u32_at(12),
            floors: u16_at(16),
            stress: (bytes[18] != 0xFF).then_some((bytes[18], bytes[19], bytes[20])),
            // Byte 21 is the motion library's kind of activity, not decoded.
            heart_zones: [u32_at(22), u32_at(26), u32_at(30), u32_at(34), u32_at(38)],
        })
    }
}

/// The wearer's body, for the Apollo's reckoning of distance and
/// energy: kind 128.
///
/// Read in the stock app B.70 (sender 0x0806DA14, descriptor
/// 0x081E2180; its one caller 0x08093B40 runs when the phone sets a
/// profile and takes weight and height from whole numbers and the age
/// from the year of birth and the clock) and in the Apollo's image 0704
/// (0x102D0, 0x14AA8, `CWM_AP_set_userInfo` 0x209A4): field 1 is a
/// byte, 0 or not, 2 the age in years, 3 the weight in kg and 4 the
/// height in cm, both as numbers with a fraction. The Apollo takes 30
/// for an age of 0 or of 150 and more, 70 for a weight not between 0
/// and 1000 and 175 for a height not between 0 and 300, keeps the
/// message in its flash (its stored item 0x19) and hands it to the
/// motion library. There field 1 = 1 picks the constants of the usual
/// formulas for a man (stride 0.415 of the height at 0xAA36C, resting
/// energy from 88.362 at 0xA153A) and 0 those for a woman (0.413,
/// 447.593). So a field left out here, being zero, gets the Apollo's
/// own value: a woman of 30 years, 70 kg and 175 cm.
///
/// Measured with the Apollo's own log (modules 0x40800): it prints the
/// four values as they were sent, in its receiver and in
/// `CWM_AP_set_userInfo`, and at its start those it had kept.
///
/// A step's length is not the height times that constant alone (the
/// library's routine at 0xAA1BC): the product is multiplied by 0.95 at
/// a body-mass index of 25 to 30 or under 18, by 0.85 from 30 and by
/// 0.75 from 40, and 1.5 mm are taken off for every year of age over
/// 20 (2.5 mm from 66 years on).
pub fn body(male: bool, age: u8, weight_kg: u16, height_cm: u16) -> Encoder {
    Encoder::new().number(1, male as u32).number(2, age as u32).float(3, weight_kg as f32).float(4, height_cm as f32)
}

/// The day's goal in steps, at which the Apollo sends `GOAL_REACHED`:
/// kind 137.
///
/// Read in the Apollo's image 0704 (dispatcher 0x1014C,
/// `lcAlgoDaily_set_daily_goal_set` 0x297D4) and the stock app B.70
/// (sender 0x0806DBA6, descriptor 0x081E08F8): five numbers, the goals
/// for 1 steps, 2 energy, 3 distance, 4 minutes of exercise, 5 active
/// hours. A goal of 0 is off. The Apollo keeps them (its stored item
/// 0x1D) and has none of its own. This watch's still held the stock
/// app's: its own log said "step=8000, calorie=300, activity=12" at
/// its start, before this message was ever sent from here. About once a second it compares the day's count with each
/// goal (0x271D0 for the steps) and sends the reminder once, noting
/// that it did; a new day and every kind 137 clear those notes, so a
/// goal sent while the count is already past it brings the reminder at
/// once. By a side agent's reading, not checked here: the comparing
/// runs only once the setup status is 3 and does not look at the
/// screen status, the quiet hours or whether the watch is worn; and
/// the stock app sends the goals only when the phone sets them, with
/// 300 kcal, 30 minutes and 12 hours beside the steps. Here only the
/// steps have a goal.
pub fn daily_goals(steps: u32) -> Encoder {
    Encoder::new().number(1, steps)
}

/// Which goal a `GOAL_REACHED` message is about, and the count it
/// carries: field 3 holds a byte (1 steps, 2 energy, 3 distance, 4
/// minutes of exercise, 5 active hours) and a number with a fraction
/// after it (the sender at 0x285AC in the Apollo's image, by a side
/// agent's reading). Measured: with a goal of 2000 and 3148 steps
/// counted, the message read as goal 1 at 3148.
pub fn goal_reached(payload: &[u8]) -> Option<(u8, f32)> {
    match Fields(payload).find(|&(tag, _)| tag == 3)?.1 {
        Value::Bytes([goal, a, b, c, d, ..]) => Some((*goal, f32::from_le_bytes([*a, *b, *c, *d]))),
        _ => None,
    }
}
