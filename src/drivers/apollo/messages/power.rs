//! Switching the watch off.

use super::Encoder;

/// Switch the watch off: kind 102 with field 1 = 3.
///
/// Kind 102 carries one number, a system state. The stock app's "model
/// sys shutdown" (0x0807FAB2) sends 3 through 0x0805C6C6; its other call
/// sites send 2 (restart), 4 (the low-battery shutdown), 5, 6 and 7, none
/// of which is sent here. The Apollo's dispatcher (0x3EC88) logs "shut
/// down event!" for 3 and hands it to its main task; the routine that
/// then runs (0x54164) stops the sensors, switches supply pins and puts
/// the Apollo itself to sleep. Measured: the Apollo acknowledges, then
/// takes no more messages, and the STM32 keeps running; switching the
/// STM32 off is the STM32's own step (`hal::shutdown::enter`). On the
/// charger the STM32 was restarted within 10 s of the message.
pub fn power_off() -> Encoder {
    Encoder::new().number(1, POWER_OFF_BY_WEARER)
}

/// The system states of kind 102 that switch the watch off: 3 as the
/// wearer asked for it, 4 because the battery is empty (the stock app
/// at 0x0805C7CE, when the percent is 0 with no charger on).
pub const POWER_OFF_BY_WEARER: u32 = 3;
pub const POWER_OFF_EMPTY: u32 = 4;

/// Switch the watch off because the battery is empty.
pub fn power_off_empty() -> Encoder {
    Encoder::new().number(1, POWER_OFF_EMPTY)
}
