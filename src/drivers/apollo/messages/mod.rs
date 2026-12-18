//! What the Apollo's messages mean, as far as it is known.
//!
//! The wire format is protobuf. The stock app holds the full schema as
//! nanopb field descriptors (top level at 0x081AC324: field 1 = sequence
//! number, then one sub-message out of 79 kinds) and a handler per kind
//! (table at 0x081B67D8). Names below come from the log texts in those
//! handlers and from values captured on the watch:
//!
//! |  kind | meaning                         | fields                                        |
//! |------:|---------------------------------|-----------------------------------------------|
//! |     3 | acknowledgement                 | 1 sequence, 2 kind                            |
//! |     4 | 200-byte data block (dump?)     | 1, 2 counters, 4 bytes                        |
//! |     7 | not known                       | 1..4 numbers                                  |
//! |    20 | heartbeat                       | 2 = 0xA5A5A5A5 from the Apollo                |
//! |    40 | reminder to move                | 1 time, 2 = 1; see `sedentary`                |
//! |    41 | wrist gesture (raise to wake)   | see `WristGesture`                            |
//! |    42 | compass                         | see `Compass`                                 |
//! |    43 | barometer ("BAR")               | 1 time ms, 2 pressure Pa, 3 altitude m        |
//! |    44 | heart rate, SpO2, stress        | 1 time ms, 2 bpm, 5 SpO2, 7 stress, 8 type, 25 status |
//! |    11 | off-wrist timeout and notification | see `off_wrist_timeout`                    |
//! |    45 | wear detection                  | see `Wear`                                    |
//! |    47 | battery ("Bat Receive")         | 1 time ms, 2 usb, 3 percent, 5 millivolts     |
//! |    50 | temperatures ("NTC msg")        | 1 time ms, 2..4 degrees Celsius               |
//! |    51 | lower button                    | 2 event (see `KeyEvent`), 3 Apollo uptime ms  |
//! |    52 | sensor chip names               | 21..29 strings                                |
//! |    54 | users of each sensor            | 1 time ms, 2..8 compass, barometer, accelerometer, gyroscope, GPS, capacitive, optical |
//! |    59 | Apollo's own reset info         | 1 shutdown type, 2 reset reason               |
//! |    80 | 180-byte record, type 19        | 1 time s, 2 type, 3 bytes                     |
//! |    84 | vibration motor (to the Apollo) | see `motor_pulses`                            |
//! |   102 | system state (to the Apollo)    | see `power_off`                               |
//! |   120 | sensor switch (to the Apollo)   | see `compass`                                 |
//! |   121 | raise to wake on/off (to the Apollo) | see `raise_to_wake`                      |
//! |   122 | do-not-disturb (to the Apollo)  | see `do_not_disturb`                          |
//! |   125 | sedentary reminder (to the Apollo) | see `sedentary`                            |
//! |   123 | heart rate on/off (to the Apollo)| see `heart_rate`                              |
//! |   130 | screen status (to the Apollo)   | see `screen_status`                           |
//! |   140 | setup status (to the Apollo)    | see `setup_finished`                          |
//! |    80 | one minute's activity          | 1 time s, 2 = 19, 3 bytes: minute of the day, distance, steps, calories, floors, heart rate, stress, SpO2 (not decoded here) |
//! |    81 | the day's activity so far      | 1 time s, 2 = 42, 3 bytes; see `Day`          |
//!
//! Times are the watch's real-time clock as Unix time. What the reports
//! are taken apart into (`Wear`, `Compass`, `Day` and the others) is in
//! `logic::readings`.

mod compass;
mod daily_windows;
mod day;
mod gps;
mod heart;
mod lower_button;
mod motor;
mod power;
mod protobuf;
mod readings;
mod start_up;
mod wrist;

pub use compass::compass;
pub use daily_windows::{do_not_disturb, sedentary, Minutes};
pub use day::{body, daily_goals, goal_reached};
pub use gps::{gps, gps_time};
pub use heart::{heart_monitor, heart_rate, heart_warning};
pub use lower_button::{key_event, KeyEvent};
pub use motor::{motor_pulses, motor_stop};
pub use power::{power_off, power_off_empty};
pub use protobuf::{put_varint, varint, Encoder, Fields, Value};
pub use start_up::{asks_for_revision, log_setting, revision_answer, setup_finished, time, version};
pub use wrist::{off_wrist_timeout, raise_to_wake, screen_status, wrist_gesture};

pub const ACK: u32 = 3;
pub const HEARTBEAT: u32 = 20;
/// A 200-byte binary block (field 4) with three small numbers (fields 1
/// to 3), sent in pairs after the Apollo's start. Not its log text, which
/// travels in blocks starting with 0x7F (see `log_setting`). What it holds
/// has not been read.
pub const DATA_BLOCK: u32 = 4;
pub const TIME: u32 = 5;
pub const OFF_WRIST: u32 = 11;
pub const PIN: u32 = 7;
pub const VERSION: u32 = 6;
pub const SENSOR_NAMES: u32 = 52;
pub const MOVE_REMINDER: u32 = 40;
pub const DAILY: u32 = 81;
/// The heart rate is high at rest (`heart_warning`).
pub const HEART_WARNING: u32 = 55;
/// A goal of the day is reached (`goal_reached`).
pub const GOAL_REACHED: u32 = 96;
/// The goals of the day (`daily_goals`).
pub const DAILY_GOALS: u32 = 137;
/// The Apollo says that one of the optical sensor's lights went on or
/// off: field 1 = 4 green on, 5 green off, 6 red on, 7 red off.
pub const LIGHT: u32 = 58;
pub const WRIST_GESTURE: u32 = 41;
pub const COMPASS: u32 = 42;
/// The satellite receiver's report (see `Gps`), its word that the chip
/// is up (field 1 = 1), its wish for aiding data, and the kind that
/// gives it time and place (see `gps_time`).
pub const GPS_REPORT: u32 = 46;
pub const GPS_READY: u32 = 60;
pub const GPS_WANTS: u32 = 53;
pub const GPS_REFERENCE: u32 = 133;
pub const BAROMETER: u32 = 43;
pub const SENSOR_USERS: u32 = 54;
pub const SENSOR_SWITCH: u32 = 120;
pub const WEAR: u32 = 45;
pub const BATTERY: u32 = 47;
pub const TEMPERATURES: u32 = 50;
pub const KEY: u32 = 51;
pub const RESET_INFO: u32 = 59;
pub const MOTOR: u32 = 84;
pub const HEART: u32 = 44;
pub const HEART_RATE_SET: u32 = 123;
pub const SETUP_STATUS: u32 = 140;
pub const SCREEN: u32 = 130;
pub const RAISE_TO_WAKE: u32 = 121;
pub const DO_NOT_DISTURB: u32 = 122;
pub const LOG_SETTING: u32 = 100;
pub const SYSTEM: u32 = 102;
pub const SEDENTARY: u32 = 125;
/// The wearer's body (`body`).
pub const BODY: u32 = 128;

/// The frames last taken of those the Apollo wants acknowledged, by
/// sequence number and kind. The Apollo sends such a frame again every
/// two seconds until its acknowledgement reaches it; a frame that is
/// here already has been acted on and is only acknowledged again.
pub struct Taken {
    frames: [(u32, u32); 16],
    count: usize,
}

impl Taken {
    pub const fn new() -> Self {
        Self { frames: [(0, 0); 16], count: 0 }
    }

    /// True if this frame was taken before; if not, it is noted, the
    /// oldest giving way.
    pub fn repeated(&mut self, sequence: u32, kind: u32) -> bool {
        let held = self.count.min(self.frames.len());
        if self.frames[..held].contains(&(sequence, kind)) {
            return true;
        }
        self.frames[self.count % self.frames.len()] = (sequence, kind);
        self.count += 1;
        false
    }

    /// The Apollo has started again and counts from 1 once more.
    pub fn clear(&mut self) {
        self.count = 0;
    }
}
