//! The compass: switched on and off, and what it says.

use super::Encoder;

/// Switch the compass on or off.
///
/// Kind 120 switches a sensor (read in the Apollo's image 0704,
/// dispatcher 0x10174, and in the stock app B.70, sender 0x0806D7C6):
/// field 1 the sensor, 2 on or off, 3 the gap between samples in ms, 4 a
/// sub-command, 5 a value for it. Sensor 0, which as a zero field is
/// left out here, is the compass (`lcSensorCompassSet`, 0x13A2C). "On"
/// sets the gap to field 3 as it stands, so it must always be there,
/// and counts one user of the chip, which keeps it powered until "off"
/// takes the user away again. These are the stock compass page's own
/// two messages (0x0807E7DC): on with 20 ms when it is entered, off with
/// 20 when it is left.
///
/// Only the compass has an encoder here, on purpose: sensor 2 with
/// sub-command 1 or 3 puts the watch into ship mode or switches
/// charging off, and sensor 7 takes the heart-rate algorithms down.
///
/// The Apollo then sends kind `COMPASS` (see `Compass`), and kind
/// `SENSOR_USERS` when the number of users of a chip changes.
pub fn compass(on: bool) -> Encoder {
    Encoder::new().number(2, on as u32).number(3, 20)
}
