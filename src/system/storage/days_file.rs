//! The file the totals of the past days are kept in (`logic::days` has
//! its format).

use core::fmt::Write;

use embassy_time::Duration;

use super::{own_files, Partition};
use crate::log::Log;
use crate::logic::days::{self, History};

const FILE: &str = "RUST.DAY";
/// Today's total is written at most this often while it changes.
pub(crate) const SAVE_EVERY: Duration = Duration::from_secs(30 * 60);

/// Read the past days from their file; none if there is no file.
#[inline(never)]
pub(crate) fn load(partition: Partition, log: &mut Log) -> History {
    let mut text = [0u8; days::FILE_SIZE];
    match own_files::read(partition, FILE, &mut text) {
        Ok((_, n)) => {
            let history = History::parse(&text[..n]);
            let _ = writeln!(log.stamp(), "days: read from the file ({} bytes)", n);
            history
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "days: no file to read (step {})", step);
            History::new()
        }
    }
}

/// Write the past days to their file. True if they are stored.
#[inline(never)]
pub(crate) fn save(partition: Partition, history: &History, log: &mut Log) -> bool {
    let mut text = [0u8; days::FILE_SIZE];
    let n = history.text(&mut text);
    let written = own_files::replace(partition, FILE, &text[..n]);
    match written {
        Ok(()) => {
            let _ = writeln!(log.stamp(), "days: stored ({} bytes)", n);
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "days: could NOT be stored (step {})", step);
        }
    }
    written.is_ok()
}
