//! The firmware's own small files, each read and written as a whole:
//! the settings, the days' totals, the saved time, which device is the
//! phone, the mark that a PC has reached this build, and what the PC
//! puts there by name. They all lie in one folder, beside the log.

use super::{append, read_tail, FileWriter, Partition};

/// The folder of the firmware's own files.
pub const DIR: &str = "LOG";

/// Read the file `name` into `buf`: its end, if it is longer. Returns
/// the file's length and the bytes read; on failure the step
/// (`read_tail`).
pub fn read(partition: Partition, name: &str, buf: &mut [u8]) -> Result<(u32, usize), u8> {
    read_tail(partition, DIR, name, buf)
}

/// Make `data` the whole of the file `name`, which is made if it is
/// not there. On failure the step: 1 making it, 2 opening it, 3
/// writing, 4 closing. Not folded into its callers, whose stack frames
/// the open file would enlarge.
#[inline(never)]
pub fn replace(partition: Partition, name: &str, data: &[u8]) -> Result<(), u8> {
    // The file has to exist before it can be rewritten.
    append(partition, DIR, name, &[]).map_err(|_| 1u8)?;
    let mut writer = FileWriter::rewrite(partition, &[DIR], name).map_err(|_| 2u8)?;
    writer.write(data).map_err(|()| 3u8)?;
    writer.finish().map_err(|()| 4u8)
}
