//! The vibration motor.

use super::Encoder;

/// Motor command "custom vibration": `count` pulses of `on_ms`, `off_ms`
/// apart.
///
/// From the stock app's `service_LinearMotor_Control` (0x08091BD4), which
/// sends kind 84 for every vibration. Its table of effects at 0x081C54C0
/// gives the type and the numbers; for type 2 the sender at 0x08091B1A
/// fills field 1 = 1 (on), 2 = number of pulses, 3 = pause in ms, 5 = 2
/// (the type) and 9 = pulse length in ms. Examples from the table: one
/// pulse of 200 ms, one of 1000 ms, two of 200 ms with 100 ms between.
pub fn motor_pulses(on_ms: u16, off_ms: u16, count: u8) -> Encoder {
    Encoder::new().number(1, 1).number(2, count as u32).number(3, off_ms as u32).number(5, 2).number(9, on_ms as u32)
}

/// Motor command "stop" (stock: 0x08091D18): field 1 = 0, field 5 = 6.
pub fn motor_stop() -> Encoder {
    Encoder::new().number(5, 6)
}
