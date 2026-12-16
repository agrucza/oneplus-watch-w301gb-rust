//! The latest of what the Apollo has reported, taken out of its messages.

use super::{
    Compass, Day, Fields, Gps, Value, Wear, WearReason, BAROMETER, BATTERY, COMPASS, DAILY, GPS_REPORT, HEART, OFF_WRIST, RESET_INFO, TEMPERATURES, WEAR,
};

/// The latest sensor values the Apollo has reported.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Readings {
    /// Percent, millivolts, USB power present.
    pub battery: Option<(u32, f32, bool)>,
    /// What the Apollo finds wrong with charging, one bit a cause
    /// (field 7 of the battery message; the bits are named in
    /// `logic::alert::ChargeFault`). 0 while nothing is.
    pub charge_fault: u8,
    /// Three temperature sensors, degrees Celsius.
    pub temperatures: Option<[f32; 3]>,
    /// Pascal, metres.
    pub barometer: Option<(f32, f32)>,
    /// The latest wear report.
    pub wear: Option<Wear>,
    /// The Apollo's off-wrist notification (kind `OFF_WRIST`, field 2):
    /// true once the watch has been off the wrist for longer than the
    /// timeout set with `off_wrist_timeout`.
    pub off_wrist_long: Option<bool>,
    /// The Apollo's reported (shutdown type, reset reason).
    pub apollo_reset: Option<(u32, u32)>,
    /// Heart rate in beats per minute from the latest heart report (kind
    /// `HEART`, field 2; the stock app logs that field as "hr" at
    /// 0x0806CB8A). 0 while the Apollo has no result yet.
    pub heart_bpm: Option<u32>,
    /// What the latest heart report says of itself (field 25): 0
    /// nothing yet, 1 valid, 2 failed, 3 not worn (`logic::heart`).
    pub heart_status: Option<u32>,
    /// How many heart reports in a row, up to the latest, said "failed".
    pub heart_failed: u32,
    /// The compass's latest report, while it is switched on.
    pub compass: Option<Compass>,
    /// The satellite receiver's latest report, while it is switched on.
    pub gps: Option<Gps>,
    /// The latest heart rate the Apollo called valid (field 25 = 1) and
    /// of some quality (field 4 at least 3, the limit its own warning for
    /// a high heart rate takes), from a measurement by hand or from its
    /// monitoring. Measured (2026-11-26): the first valid value of a
    /// periodic measurement came with quality 1 and said 100, the next
    /// ones with quality 6 said 70 and 74.
    pub heart_last: Option<u32>,
    /// Steps today, from the latest summary of the day's activity (kind
    /// `DAILY`): the first four bytes of its field 3, which the stock
    /// app's decoder (B.70: 0x08053D56) logs as `rpt->step_number`.
    ///
    /// Read in the Apollo's image 0704: its daily-activity algorithm
    /// runs from start without being asked, counts in RAM and starts at
    /// zero when the day changes (`lcAlgoDaily_pre_cal`, 0x26058). By
    /// that reading a restart of the Apollo starts it at zero too, but
    /// measured (2026-11-24) the count was still there 11 s after a
    /// restart of this firmware: 7629 steps in the evening of a worn
    /// day. Either the Apollo is not restarted with the STM32 or it
    /// gets the count back; not looked into. The summary is sent
    /// (`lcAlgoDaily_send_report_internal`, 0x2847A) when something
    /// changed and only while the Apollo was told the screen is on;
    /// there is no message to ask for it. So this is the count as of
    /// the last time the display was lit.
    pub steps: Option<u32>,
    /// The whole of that summary (`Day`).
    pub day: Option<Day>,
}

impl Readings {
    /// Take the values out of a sub-message of the given kind. Kinds without
    /// sensor values are ignored.
    pub fn update(&mut self, kind: u32, payload: &[u8]) {
        let field = |n: u32| Fields(payload).find(|&(tag, _)| tag == n).map(|(_, v)| v);
        match kind {
            BATTERY => {
                if let (Some(percent), Some(mv)) =
                    (field(3).and_then(|v| v.as_u32()), field(5).and_then(|v| v.as_f32()))
                {
                    let usb = field(2).and_then(|v| v.as_u32()).unwrap_or(0) != 0;
                    self.battery = Some((percent, mv, usb));
                    self.charge_fault = field(7).and_then(|v| v.as_u32()).unwrap_or(0) as u8;
                }
            }
            TEMPERATURES => {
                let t = |n| field(n).and_then(|v| v.as_f32());
                if let (Some(a), Some(b), Some(c)) = (t(2), t(3), t(4)) {
                    self.temperatures = Some([a, b, c]);
                }
            }
            BAROMETER => {
                if let (Some(p), Some(h)) = (field(2).and_then(|v| v.as_f32()), field(3).and_then(|v| v.as_f32())) {
                    self.barometer = Some((p, h));
                }
            }
            WEAR => {
                let n = |i| field(i).and_then(|v| v.as_u32()).unwrap_or(0);
                self.wear = Some(Wear {
                    on_wrist: n(2) == 2,
                    reason: match n(3) {
                        0 => WearReason::Start,
                        1 => WearReason::InfraredFar,
                        2 => WearReason::CapacitiveFar,
                        4 => WearReason::PutOn,
                        other => WearReason::Other(other),
                    },
                    capacitive_status: n(4),
                });
            }
            OFF_WRIST => {
                // Only the Apollo's notification (field 1 = 1); the same
                // kind with field 1 = 0 is our own setting.
                if field(1).and_then(|v| v.as_u32()) == Some(1) {
                    self.off_wrist_long = Some(field(2).and_then(|v| v.as_u32()).unwrap_or(0) != 0);
                }
            }
            GPS_REPORT => self.gps = Some(Gps::parse(payload)),
            COMPASS => {
                let float = |n| field(n).and_then(|v| v.as_f32()).unwrap_or(0.0);
                // A report without a heading is none.
                if let Some(heading) = field(2).and_then(|v| v.as_f32()).filter(|h| h.is_finite()) {
                    self.compass = Some(Compass {
                        // Into 0 up to 360, without the float routines
                        // the firmware's build does not have.
                        heading: if (0.0..360.0).contains(&heading) { heading } else { heading - 360.0 * ((heading / 360.0) as i32 as f32) + if heading < 0.0 { 360.0 } else { 0.0 } },
                        accuracy: field(3).and_then(|v| v.as_u32()).unwrap_or(0),
                        other: [float(4), float(5), float(6)],
                    });
                }
            }
            DAILY => {
                if let Some(Value::Bytes(bytes)) = field(3) {
                    if let &[a, b, c, d, ..] = bytes {
                        self.steps = Some(u32::from_le_bytes([a, b, c, d]));
                    }
                    if let Some(day) = Day::parse(bytes) {
                        self.day = Some(day);
                    }
                }
            }
            HEART => {
                // Field 8 says what the report is about: 3 the heart
                // rate, 1 stress, 2 and 4 SpO2. A report without it is
                // taken for the heart rate, as before this was read.
                let n = |i| field(i).and_then(|v| v.as_u32());
                if n(8).is_none_or(|kind| kind == 3) {
                    let bpm = n(2).unwrap_or(0);
                    self.heart_bpm = Some(bpm);
                    self.heart_status = n(25);
                    self.heart_failed = if n(25) == Some(crate::logic::heart::FAILED) { self.heart_failed + 1 } else { 0 };
                    if n(25) == Some(crate::logic::heart::VALID) && n(4).unwrap_or(0) >= 3 && (40..=220).contains(&bpm) {
                        self.heart_last = Some(bpm);
                    }
                }
            }
            RESET_INFO => {
                let n = |i| field(i).and_then(|v| v.as_u32()).unwrap_or(0);
                self.apollo_reset = Some((n(1), n(2)));
            }
            _ => {}
        }
    }
}
