//! The log file turned over at a start, before anything is written to
//! it. What is logged while the firmware runs goes through `keep_log`.

use crate::boot::watchdog;
use crate::system::storage;

/// The log file is started afresh at a start that finds it larger than
/// this; what was in it is kept as `log/rust.old` (one generation).
const LOG_LIMIT: u32 = 256 * 1024;

/// Start the log file afresh if it has grown past `LOG_LIMIT`. Returns
/// the size of the file that was moved aside, for the first log line.
pub(crate) fn rotate(partition: storage::Partition) -> Option<Result<u32, u8>> {
    static mut PIECE: [u8; 16384] = [0; 16384];
    let mut probe = [0u8; 1];
    let (len, _) = storage::read_tail(partition, "LOG", "RUST.LOG", &mut probe).ok()?;
    if len <= LOG_LIMIT {
        return None;
    }
    // Safety: used only here, once, before anything else runs.
    let piece = unsafe { &mut *core::ptr::addr_of_mut!(PIECE) };
    let copied = (|| {
        storage::append(partition, "LOG", "RUST.OLD", &[]).map_err(|_| 1u8)?; // make sure it exists
        let mut reader = storage::FileReader::open(partition, "log/RUST.LOG").map_err(|_| 2u8)?;
        let mut writer = storage::FileWriter::rewrite(partition, &["LOG"], "RUST.OLD").map_err(|_| 3u8)?;
        loop {
            let n = reader.read(piece).map_err(|()| 4u8)?;
            if n == 0 {
                break;
            }
            writer.write(&piece[..n]).map_err(|()| 5u8)?;
            watchdog::feed();
        }
        reader.close();
        writer.finish().map_err(|()| 6u8)
    })();
    // Only once the copy is safely there is the log emptied.
    Some(copied.and_then(|()| {
        storage::FileWriter::rewrite(partition, &["LOG"], "RUST.LOG").map_err(|_| 7u8)?.finish().map_err(|()| 8u8)?;
        Ok(len)
    }))
}
