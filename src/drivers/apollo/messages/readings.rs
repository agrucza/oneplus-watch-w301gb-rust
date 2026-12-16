//! The latest of what the Apollo has reported, taken out of its messages.

use super::{Fields, Value, BAROMETER, BATTERY, COMPASS, DAILY, GPS_REPORT, HEART, OFF_WRIST, RESET_INFO, TEMPERATURES, WEAR};
use crate::logic::readings::{Compass, Day, Gps, Readings, Wear, WearReason};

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
