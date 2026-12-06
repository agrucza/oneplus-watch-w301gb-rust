//! Whether this firmware stays: the mark that a PC has reached this
//! build, in its file, and the moment a start counts as settled. The
//! rule is `logic::stay`; the token for the first two seconds of a
//! start and the booking with the bootloader are `boot`'s (`kept`,
//! `ticket`); the PC's handshake that sets the mark is the PC server's.

use core::fmt::Write;

use crate::boot::{kept, BUILD};
use crate::log::Log;
use crate::logic::stay::{self, Mark};
use crate::system::clock;
use crate::system::storage::{self, own_files, Partition};

/// The file with the mark that a PC has reached a build
/// (`logic::stay`), beside the settings.
pub(crate) const MARK_FILE: &str = "RUST.OK";

pub(crate) fn mark_read(files: Partition) -> Option<Mark> {
    let mut text = [0u8; stay::FILE_SIZE];
    let (_, n) = own_files::read(files, MARK_FILE, &mut text).ok()?;
    Mark::parse(&text[..n])
}

/// Write the mark and read it back. True if the file holds it.
pub(crate) fn mark_write(files: Partition, mark: Mark) -> bool {
    let mut text = [0u8; stay::FILE_SIZE];
    let n = mark.text(&mut text);
    let written = own_files::replace(files, MARK_FILE, &text[..n]);
    written.is_ok() && mark_read(files) == Some(mark)
}

/// This start has settled, or the firmware is left in an orderly way:
/// it no longer counts among the starts in a row that did not
/// (`logic::stay`). The clock's time is saved at the same moments.
pub(crate) fn settle(log: &mut Log) {
    kept::settle_token();
    clock::save(log);
    let Some(files) = storage::files() else {
        return;
    };
    if let Some(mark) = mark_read(files).filter(|mark| mark.build == BUILD && mark.unsettled != 0) {
        let written = mark_write(files, Mark { unsettled: 0, ..mark });
        let _ = writeln!(log.stamp(), "ota: this start counts as settled: {}", if written { "written" } else { "NOT written" });
    }
}
