//! The file the settings are kept in (`logic::settings` has its
//! format).

use core::fmt::Write;

use super::{own_files, Partition};
use crate::log::Log;
use crate::logic::settings::{self, Settings};

const FILE: &str = "RUST.CFG";

/// Read the settings from their file. A watch without the file, or with
/// one that cannot be read, has the start values.
pub(crate) fn load(partition: Partition, log: &mut Log) -> Settings {
    let mut text = [0u8; settings::FILE_SIZE];
    match own_files::read(partition, FILE, &mut text) {
        Ok((_, n)) => {
            let settings = Settings::parse(&text[..n]);
            let _ = writeln!(log.stamp(), "settings: read from the file ({} bytes): {:?}", n, settings);
            settings
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "settings: no file to read (step {}), start values", step);
            Settings::START
        }
    }
}

/// Write the settings to their file. True if they are stored. Not
/// folded into the main loop, whose stack frame it would enlarge for good.
#[inline(never)]
pub(crate) fn save(partition: Partition, settings: &Settings, log: &mut Log) -> bool {
    let mut text = [0u8; settings::FILE_SIZE];
    let n = settings.text(&mut text);
    let written = own_files::replace(partition, FILE, &text[..n]);
    match written {
        Ok(()) => {
            let _ = writeln!(log.stamp(), "settings: stored: {:?}", settings);
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "settings: could NOT be stored (step {})", step);
        }
    }
    written.is_ok()
}
