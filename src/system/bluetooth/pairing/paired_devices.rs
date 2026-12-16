//! The table of paired devices: what it holds said on the bus, a
//! device's name kept in it, and its two files read and written (see
//! the opening comment of `pairing`).

use core::fmt::Write;

use crate::bus::bluetooth::{PairedDevices, PAIRED};
use crate::log::Log;
use crate::logic::bluetooth::pair_table::{self, Table, FILE_LEN, SLOTS};
use crate::system::storage::{self, FileReader, FileWriter};

/// The stock firmware's file on volume 2, and the second copy in the
/// log folder of the log volume, used at a start if the first is not
/// readable or not of its length.
const VOLUME: usize = 2;
const FILE: &str = "bluethooth_pair.cfg";
const COPY_VOLUME: usize = 3;
const COPY: &str = "PAIRS.BAK";
const COPY_PATH: &str = "LOG/PAIRS.BAK";

/// The table, and a second buffer to read a written file back into.
/// Only the main task touches them (`bluetooth::set_up`, `Pairing`).
pub(super) fn table() -> &'static mut Table {
    static mut TABLE: Table = [0; FILE_LEN];
    // Safety: only the main task runs this, one use at a time.
    unsafe { &mut *(&raw mut TABLE) }
}

fn check() -> &'static mut Table {
    static mut CHECK: Table = [0; FILE_LEN];
    // Safety: as `table`.
    unsafe { &mut *(&raw mut CHECK) }
}

/// The name kept for the device in slot `slot`, and its length.
pub fn shown_name(slot: usize) -> ([u8; pair_table::NAME_MAX], u8) {
    PAIRED.get().name(slot)
}

/// An audio device said what it is called (`search`, event 0x0514):
/// the name is kept with its entry, as the stock firmware does. Main
/// task only.
pub fn name_device(address: [u8; 6], name: &[u8], log: &mut Log) {
    let Some(slot) = pair_table::slot_of(table(), address) else {
        return;
    };
    if pair_table::set_name(table(), slot, name) {
        let kept = save(log);
        publish();
        let _ = writeln!(log.stamp(), "pairing: the name of the device in slot {} is kept, {} characters{}", slot, name.len().min(pair_table::NAME_MAX), if kept { "" } else { "; in memory only" });
    }
}

/// Say what the table holds (`bus::bluetooth::PAIRED`).
pub(super) fn publish() {
    let table = table();
    let mut paired = PAIRED.get();
    for n in 0..SLOTS {
        let name = pair_table::name(table, n);
        paired.names[n] = ([0; pair_table::NAME_MAX], name.len() as u8);
        paired.names[n].0[..name.len()].copy_from_slice(name);
        paired.devices[n] = pair_table::entry(table, n).map(|entry| (entry.kind, entry.address));
    }
    PAIRED.set(paired);
}

/// Say whether the table in memory differs from the file.
fn set_unsaved(unsaved: bool) {
    PAIRED.set(PairedDevices { unsaved, ..PAIRED.get() });
}

/// The device in slot `slot`: its type and its address.
pub fn shown(slot: usize) -> Option<(u8, [u8; 6])> {
    PAIRED.get().device(slot)
}

/// A device opened the serial port; `peer` as the chip gives it.
pub fn serial_peer(peer: &[u8]) {
    let mut paired = PAIRED.get();
    for (to, from) in paired.serial.iter_mut().zip(peer.iter()) {
        *to = *from;
    }
    PAIRED.set(paired);
}

/// Whether a device with this address could be kept: it is in the
/// table already, or a slot is free. Main task only.
pub fn room_for(address: [u8; 6]) -> bool {
    pair_table::holds(table(), address) || pair_table::free_slot(table()).is_some()
}

/// Read a file of the table's length into the checking buffer.
fn read_whole(partition: storage::Partition, path: &str) -> bool {
    let Ok(mut file) = FileReader::open(partition, path) else {
        return false;
    };
    let whole = file.len() as usize == FILE_LEN && file.read(check()) == Ok(FILE_LEN);
    file.close();
    whole
}

/// Read the table at a start of the chip: the stock firmware's file, or
/// the second copy if that one is not there in its length. The table
/// is returned for handing its records to the chip.
pub fn load(log: &mut Log) -> Option<&'static Table> {
    let table = table();
    let read = storage::inspect(VOLUME).map_err(|_| 1u8).and_then(|p| storage::read_root_file(p, FILE, table));
    match read {
        Ok(FILE_LEN) => {}
        other => {
            match other {
                Ok(len) => {
                    let _ = writeln!(log.stamp(), "pairing file has {} bytes, expected {}", len, FILE_LEN);
                }
                Err(step) => {
                    let _ = writeln!(log.stamp(), "pairing file could not be read (step {})", step);
                }
            }
            let copied = storage::inspect(COPY_VOLUME).is_ok_and(|p| read_whole(p, COPY_PATH));
            let _ = writeln!(log.stamp(), "pairing: the second copy is {}", if copied { "used instead" } else { "not there either" });
            if !copied {
                table.fill(0);
                publish();
                return None;
            }
            table.copy_from_slice(check());
            // The file itself is written again with the next change.
            set_unsaved(true);
        }
    }
    publish();
    Some(table)
}

/// Write the table: the second copy first, then the stock firmware's
/// file, each read back and compared. The file is cut to nothing before
/// it is written, so a write that is interrupted leaves it short; the
/// stock firmware and `load` then take it as not there, which is what
/// the second copy is for.
pub(super) fn save(log: &mut Log) -> bool {
    let table = table();
    let write = |partition: storage::Partition, dirs: &[&str], name: &str, path: &str| -> Result<(), u8> {
        let mut writer = FileWriter::rewrite(partition, dirs, name).map_err(|_| 2u8)?;
        writer.write(&table[..]).map_err(|()| 3u8)?;
        writer.finish().map_err(|()| 4u8)?;
        (read_whole(partition, path) && check()[..] == table[..]).then_some(()).ok_or(5u8)
    };
    let copy = storage::inspect(COPY_VOLUME).map_err(|_| 1u8).and_then(|p| {
        // The file has to exist before it can be rewritten.
        storage::append(p, "LOG", COPY, &[]).map_err(|_| 1u8)?;
        write(p, &["LOG"], COPY, COPY_PATH)
    });
    if let Err(step) = copy {
        let _ = writeln!(log.stamp(), "pairing: the second copy could NOT be written (step {}); the pairing file is left as it is", step);
        set_unsaved(true);
        return false;
    }
    let file = storage::inspect(VOLUME).map_err(|_| 1u8).and_then(|p| write(p, &[], FILE, FILE));
    let _ = match file {
        Ok(()) => writeln!(log.stamp(), "pairing: the table is written and read back, file and second copy"),
        Err(step) => writeln!(log.stamp(), "pairing: the pairing file could NOT be written (step {}); the second copy holds the table", step),
    };
    set_unsaved(file.is_err());
    let _ = log.flush();
    file.is_ok()
}
