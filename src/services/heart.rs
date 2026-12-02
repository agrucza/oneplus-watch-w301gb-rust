//! A heart-rate measurement started by hand: when it ends by itself.
//!
//! The Apollo ends none (it counts every "on" and waits for its "off"),
//! so the firmware does: when the Apollo's report says the watch is not
//! worn, and after two minutes at the latest (the user's decisions).

/// The longest a measurement by hand runs, in seconds.
pub const LONGEST_S: u32 = 120;

/// What the Apollo's heart report says of itself (its field 25).
pub const VALID: u32 = 1;
pub const FAILED: u32 = 2;
pub const NOT_WORN: u32 = 3;

/// Why a measurement ended by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    NotWorn,
    TimeUp,
}

/// Whether a measurement that has run for `running_s` seconds is to be
/// ended, `status` being that of the latest report since it began.
pub fn stop_due(running_s: u32, status: Option<u32>) -> Option<Stop> {
    if status == Some(NOT_WORN) {
        Some(Stop::NotWorn)
    } else if running_s >= LONGEST_S {
        Some(Stop::TimeUp)
    } else {
        None
    }
}

/// "Failed" is shown only once this many reports in a row have said
/// so (the user's decision): the Apollo sends a single one a few
/// seconds into a measurement that then goes well.
pub const FAILED_SHOWN_AFTER: u32 = 3;

/// What the status page is to make of the latest report's `status`,
/// `failed_in_a_row` reports up to it having said "failed": a failure
/// that has not lasted yet counts as no word at all.
pub fn shown(status: Option<u32>, failed_in_a_row: u32) -> Option<u32> {
    status.filter(|&s| s != FAILED || failed_in_a_row >= FAILED_SHOWN_AFTER)
}
