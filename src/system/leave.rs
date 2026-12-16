//! Leaving the firmware that runs: a restart, and the way back to the
//! stock firmware. Both end in a reset. They are called from wherever
//! they were asked for and wait for no other task, so that a task that
//! hangs does not close the way out.

use crate::boot::{kept, ticket};
use crate::log::Log;
use crate::system::stay::settle;

/// Restart the watch. Asked for, so this start does not count among
/// those that did not settle.
pub(crate) fn restart(log: &mut Log) -> ! {
    settle(log);
    let _ = log.flush();
    crate::hal::rtc::reset_on_the_second()
}

/// Have the bootloader install the stock firmware, and restart. Comes
/// back only if it could not be booked; this firmware then stays.
pub(crate) fn to_stock(log: &mut Log) {
    if ticket::request_install(ticket::Source::PacketA, 0x8C).is_err() {
        return;
    }
    kept::clear_token();
    let _ = log.flush();
    crate::hal::rtc::reset_on_the_second();
}
