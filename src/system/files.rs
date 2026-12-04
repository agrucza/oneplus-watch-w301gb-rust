//! The firmware's own small files and their formats: the settings and
//! the days' totals.

use core::fmt::Write;

use embassy_time::Duration;

use crate::log::Log;
use crate::services::storage;
use crate::logic::settings::Settings;
use crate::logic::settings;

/// The settings file, beside the log.
const SETTINGS_DIR: &str = "LOG";
const SETTINGS_FILE: &str = "RUST.CFG";

/// Read the settings from their file. A watch without the file, or with
/// one that cannot be read, has the start values.
pub(crate) fn settings_load(partition: storage::Partition, log: &mut Log) -> Settings {
    let mut text = [0u8; settings::FILE_SIZE];
    match storage::read_tail(partition, SETTINGS_DIR, SETTINGS_FILE, &mut text) {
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
pub(crate) fn settings_save(partition: storage::Partition, settings: &Settings, log: &mut Log) -> bool {
    let mut text = [0u8; settings::FILE_SIZE];
    let n = settings.text(&mut text);
    let written = (|| {
        // The file has to exist before it can be rewritten.
        storage::append(partition, SETTINGS_DIR, SETTINGS_FILE, &[]).map_err(|_| 1u8)?;
        let mut writer = storage::FileWriter::rewrite(partition, &[SETTINGS_DIR], SETTINGS_FILE).map_err(|_| 2u8)?;
        writer.write(&text[..n]).map_err(|()| 3u8)?;
        writer.finish().map_err(|()| 4u8)
    })();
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

/// The file with the totals of the past days, beside the settings.
const DAYS_FILE: &str = "RUST.DAY";
/// Today's total is written at most this often while it changes.
pub(crate) const DAYS_SAVE_EVERY: Duration = Duration::from_secs(30 * 60);

/// Read the past days from their file; none if there is no file.
#[inline(never)]
pub(crate) fn days_load(partition: storage::Partition, log: &mut Log) -> crate::logic::days::History {
    let mut text = [0u8; crate::logic::days::FILE_SIZE];
    match storage::read_tail(partition, SETTINGS_DIR, DAYS_FILE, &mut text) {
        Ok((_, n)) => {
            let history = crate::logic::days::History::parse(&text[..n]);
            let _ = writeln!(log.stamp(), "days: read from the file ({} bytes)", n);
            history
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "days: no file to read (step {})", step);
            crate::logic::days::History::new()
        }
    }
}

/// Write the past days to their file. True if they are stored.
#[inline(never)]
pub(crate) fn days_save(partition: storage::Partition, history: &crate::logic::days::History, log: &mut Log) -> bool {
    let mut text = [0u8; crate::logic::days::FILE_SIZE];
    let n = history.text(&mut text);
    let written = (|| {
        storage::append(partition, SETTINGS_DIR, DAYS_FILE, &[]).map_err(|_| 1u8)?;
        let mut writer = storage::FileWriter::rewrite(partition, &[SETTINGS_DIR], DAYS_FILE).map_err(|_| 2u8)?;
        writer.write(&text[..n]).map_err(|()| 3u8)?;
        writer.finish().map_err(|()| 4u8)
    })();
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
