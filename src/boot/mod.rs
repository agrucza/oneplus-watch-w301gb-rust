//! What keeps the watch recoverable: the return ticket to the stock
//! firmware, the internal-flash writes it needs, and the watchdog. Depends
//! on nothing else in the firmware but the rules in `logic` and, for
//! writing out a fault's record, the log: on purpose.

pub mod fault_record;
pub mod faults;
pub mod flash;
pub mod hang;
pub mod kept;
pub mod ticket;
pub mod watchdog;
pub mod stack;

/// This build's number (`build.rs`): new whenever the sources change.
pub const BUILD: u32 = {
    let digits = env!("W301_BUILD").as_bytes();
    let (mut n, mut i) = (0u32, 0);
    while i < digits.len() {
        n = n.wrapping_mul(10).wrapping_add((digits[i] - b'0') as u32);
        i += 1;
    }
    n
};
