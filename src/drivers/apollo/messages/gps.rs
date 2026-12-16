//! The satellite receiver: switched on and off, and what it reports.

use super::{Encoder, Fields, Value};
use crate::logic::readings::Gps;

/// Switch the satellite receiver (Airoha AG3335, on the Apollo) on or
/// off: kind 120 with sensor 4 and a gap of 1000, the stock app's own
/// two messages (B.70: 0x08070518 on, 0x08070B30 off). The Apollo powers
/// the chip, sets it up and says so with kind `GPS_READY`; then its
/// reports come as kind `GPS_REPORT`, about one a second. "Off" powers
/// the chip down.
///
/// Fields 4 and 5, a sub-command and its value, are never sent from
/// here: the sub-commands are the factory's (cold starts that drop what
/// the chip has learnt, test modes, the raw power pin; read in the
/// Apollo's image 0704 at 0x1377E).
pub fn gps(on: bool) -> Encoder {
    Encoder::new().number(1, 4).number(2, on as u32).number(3, 1000)
}

/// Have the Apollo give the receiver the time of day from its own clock
/// (kind `GPS_REFERENCE` with no fields; the stock app sends it when the
/// chip is up, 0x08071A94). With field 1 = 1 and a position it would give
/// a place to start from; with 1 = 2 it sends a command taken to erase
/// the chip's stored orbit data, which is never sent from here.
pub fn gps_time() -> Encoder {
    Encoder::new()
}

impl Gps {
    /// Take a report apart.
    pub fn parse(payload: &[u8]) -> Gps {
        let field = |n: u32| Fields(payload).find(|&(tag, _)| tag == n).map(|(_, v)| v);
        let number = |n: u32| field(n).and_then(|v| v.as_u32()).unwrap_or(0);
        let double = |n: u32| match field(n) {
            Some(Value::Fixed64(bits)) => f64::from_bits(bits),
            _ => 0.0,
        };
        let bytes = |n: u32| match field(n) {
            Some(Value::Bytes(bytes)) => bytes,
            _ => &[][..],
        };
        let in_view = number(5).min(40) as u8;
        let (ids, signals) = (bytes(6), bytes(7));
        // The strongest twelve, by putting each in its place.
        let mut strongest = [[0u8; 2]; 12];
        for (&id, &signal) in ids.iter().zip(signals).take(in_view as usize) {
            let mut entry = [id, signal];
            for place in strongest.iter_mut() {
                if entry[1] > place[1] {
                    core::mem::swap(place, &mut entry);
                }
            }
        }
        let quality = match number(12) {
            0xFF => 0,
            quality => quality,
        };
        let ttff_ms = number(10);
        let degrees = |n: u32| {
            let value = double(n);
            if value.is_finite() && (-180.0..=180.0).contains(&value) { (value * 1e7) as i32 } else { 0 }
        };
        let speed = double(14);
        Gps {
            fix: quality != 0 && ttff_ms != 0,
            used: number(4).min(255) as u8,
            in_view,
            strongest,
            lat_e7: degrees(3),
            lon_e7: degrees(2),
            speed_dmh: if speed.is_finite() && (0.0..6000.0).contains(&speed) { (speed * 10.0) as u16 } else { 0 },
            utc: number(1),
            ttff_ms,
        }
    }
}
