//! FAT filesystem on the eMMC.
//!
//! The card carries an ordinary partition table with four FAT partitions,
//! which the stock firmware mounts as FatFs volumes `0:` to `3:`
//! (0 System, 1 User incl. `packetA`/`ota`, 2 data, 3 logs and music).
//! Here they are `VolumeIdx(0)` to `VolumeIdx(3)`.
//!
//! This file is the files: appending, reading, writing, listing and
//! deleting. Below it are `volume` (the partitions, and one of them as
//! the filesystem crate's device) and `card` (the card's sectors).

mod card;
pub mod days_file;
pub mod emmc_speed;
pub mod factory_file;
pub mod log_file;
pub mod own_files;
pub mod settings_file;
mod volume;

use core::ops::ControlFlow;

use embedded_sdmmc::{LfnBuffer, Mode, RawDirectory, RawFile, RawVolume, ShortFileName, VolumeIdx, VolumeManager};

pub use card::{card_restarts, card_runs, card_trouble, flush_writes};
pub use volume::{inspect, Partition};
use volume::{Emmc, FileClock};

/// The volume the firmware keeps its own files on (log, settings, day
/// totals, marks): set once at start, `None` before.
static FILES: embassy_sync::blocking_mutex::Mutex<embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex, core::cell::Cell<Option<Partition>>> =
    embassy_sync::blocking_mutex::Mutex::new(core::cell::Cell::new(None));

/// Say which volume the firmware's own files live on.
pub fn set_files(partition: Partition) {
    FILES.lock(|files| files.set(Some(partition)));
}

/// The volume the firmware's own files live on, once `set_files` has said.
pub fn files() -> Option<Partition> {
    FILES.lock(|files| files.get())
}

/// Where the log's text goes (`crate::log::Sink`): appended to
/// `/LOG/RUST.LOG` on the files volume. On failure the step of `append`;
/// 0 = no volume set.
pub fn keep_log(text: &[u8]) -> Result<(), u8> {
    append(files().ok_or(0)?, "LOG", "RUST.LOG", text)
}

/// Append `data` to `/dir/file` on `partition`, creating the file if needed.
/// On failure returns the step: 2 volume, 3 root, 4 directory, 5 open,
/// 6 write, 7 close.
pub fn append(partition: Partition, dir: &str, file: &str, data: &[u8]) -> Result<(), u8> {
    let manager = VolumeManager::new(Emmc { partition, writable: true }, FileClock);
    let volume = manager.open_volume(VolumeIdx(0)).map_err(|_| 2)?;
    let root = volume.open_root_dir().map_err(|_| 3)?;
    let d = root.open_dir(dir).map_err(|_| 4)?;
    let f = d.open_file_in_dir(file, Mode::ReadWriteCreateOrAppend).map_err(|_| 5)?;
    let written = (|| {
        f.write(data).map_err(|_| 6)?;
        f.close().map_err(|_| 7)?;
        d.close().map_err(|_| 7)?;
        root.close().map_err(|_| 7)?;
        volume.close().map_err(|_| 7)
    })();
    // Whatever happened: nothing may stay collected in memory.
    let flushed = flush_writes().map_err(|_| 6);
    written.and(flushed)
}

/// Delete the file `short` (its long name or its 8.3 name) in the folder
/// `dir` of the root.
/// On failure returns the step: 2 volume, 3 root, 4 folder, 5 the file.
pub fn delete(partition: Partition, dir: &str, short: &str) -> Result<(), u8> {
    let manager = VolumeManager::new(Emmc { partition, writable: true }, FileClock);
    let volume = manager.open_raw_volume(VolumeIdx(0)).map_err(|_| 2)?;
    let deleted = (|| {
        let root = manager.open_root_dir(volume).map_err(|_| 3)?;
        let folder = match lookup(&manager, root, dir) {
            Ok(Some((short, true))) => manager.open_dir(root, &short).map_err(|_| 4),
            _ => Err(4),
        };
        let _ = manager.close_dir(root);
        let folder = folder?;
        // By its long name or its short one. The filesystem code's
        // delete only strikes the entry out and leaves the file's
        // clusters taken; emptying the file first gives back all but
        // its first one.
        let deleted = match lookup(&manager, folder, short) {
            Ok(Some((short, false))) => manager
                .open_file_in_dir(folder, &short, Mode::ReadWriteTruncate)
                .and_then(|file| manager.close_file(file))
                .and_then(|_| manager.delete_entry_in_dir(folder, &short))
                .map_err(|_| 5),
            _ => Err(5),
        };
        let _ = manager.close_dir(folder);
        deleted
    })();
    let _ = manager.close_volume(volume);
    let flushed = flush_writes().map_err(|_| 5);
    deleted.and(flushed)
}

/// Read the last `buf.len()` bytes (or all, if shorter) of `/dir/file`.
/// Returns (file length, bytes read).
pub fn read_tail(partition: Partition, dir: &str, file: &str, buf: &mut [u8]) -> Result<(u32, usize), u8> {
    let manager = VolumeManager::new(Emmc { partition, writable: false }, FileClock);
    let volume = manager.open_volume(VolumeIdx(0)).map_err(|_| 2)?;
    let root = volume.open_root_dir().map_err(|_| 3)?;
    let d = root.open_dir(dir).map_err(|_| 4)?;
    let f = d.open_file_in_dir(file, Mode::ReadOnly).map_err(|_| 5)?;
    let len = f.length();
    f.seek_from_start(len.saturating_sub(buf.len() as u32)).map_err(|_| 6)?;
    let n = f.read(buf).map_err(|_| 6)?;
    Ok((len, n))
}

/// Read a file in the root directory of `partition`, found by its long name
/// (compared without regard to case). Returns the file's length; `buf`
/// receives at most `buf.len()` bytes of it.
/// On failure returns the step: 2 volume, 3 root, 4 not found, 5 open, 6 read.
pub fn read_root_file(partition: Partition, long_name: &str, buf: &mut [u8]) -> Result<usize, u8> {
    let manager = VolumeManager::new(Emmc { partition, writable: false }, FileClock);
    let volume = manager.open_volume(VolumeIdx(0)).map_err(|_| 2)?;
    let root = volume.open_root_dir().map_err(|_| 3)?;

    // The filesystem crate opens files by their short 8.3 name only, so look
    // up which short name belongs to the long one.
    let mut storage = [0u8; 128];
    let mut lfn = LfnBuffer::new(&mut storage);
    let mut short: Option<ShortFileName> = None;
    root.iterate_dir_lfn(&mut lfn, |entry, long| {
        if long.is_some_and(|l| l.eq_ignore_ascii_case(long_name)) {
            short = Some(entry.name.clone());
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .map_err(|_| 3)?;
    let short = short.ok_or(4)?;

    let f = root.open_file_in_dir(&short, Mode::ReadOnly).map_err(|_| 5)?;
    let len = f.length() as usize;
    let mut done = 0;
    while done < len.min(buf.len()) {
        let n = f.read(&mut buf[done..]).map_err(|_| 6)?;
        if n == 0 {
            break;
        }
        done += n;
    }
    Ok(len)
}

/// An existing file opened for rewriting from the start, kept open across
/// many `write` calls (used for receiving a firmware image piece by piece).
///
/// The file must already exist: the filesystem crate cannot create long
/// file names, and the bootloader looks for the long name.
pub struct FileWriter {
    manager: VolumeManager<Emmc, FileClock>,
    volume: RawVolume,
    file: RawFile,
}

impl FileWriter {
    /// Open `/dirs.../long_name` on `partition` and truncate it. Directory
    /// names are short 8.3 names in upper case; the file is found by its
    /// long or its short name (case-insensitive).
    /// On failure returns the step: 2 volume, 3 root, 4 directory,
    /// 5 file not found, 6 open.
    pub fn rewrite(partition: Partition, dirs: &[&str], long_name: &str) -> Result<Self, u8> {
        let manager = VolumeManager::new(Emmc { partition, writable: true }, FileClock);
        let volume = manager.open_raw_volume(VolumeIdx(0)).map_err(|_| 2)?;
        let mut dir: RawDirectory = manager.open_root_dir(volume).map_err(|_| 3)?;
        for name in dirs {
            let next = manager.open_dir(dir, *name).map_err(|_| 4)?;
            let _ = manager.close_dir(dir);
            dir = next;
        }
        let short = match lookup(&manager, dir, long_name).map_err(|_| 4)? {
            Some((short, false)) => short,
            _ => return Err(5),
        };
        let file = manager.open_file_in_dir(dir, &short, Mode::ReadWriteTruncate).map_err(|_| 6)?;
        let _ = manager.close_dir(dir);
        Ok(Self { manager, volume, file })
    }

    /// Create the file `short` (an 8.3 name in capitals) in the folder
    /// `dir` of the root (likewise), or empty it if it is there; the
    /// folder is made if it is missing.
    /// On failure returns the step: 2 volume, 3 root, 4 folder, 6 file.
    pub fn create(partition: Partition, dir: &str, short: &str) -> Result<Self, u8> {
        let manager = VolumeManager::new(Emmc { partition, writable: true }, FileClock);
        let volume = manager.open_raw_volume(VolumeIdx(0)).map_err(|_| 2)?;
        let opened = (|| {
            let root = manager.open_root_dir(volume).map_err(|_| 3)?;
            // Made only if the root has nothing of that name, by its
            // long name or its short one.
            let folder = match lookup(&manager, root, dir) {
                Ok(Some((short, true))) => manager.open_dir(root, &short).map_err(|_| 4),
                Ok(None) => manager.make_dir_in_dir(root, dir).and_then(|_| manager.open_dir(root, dir)).map_err(|_| 4),
                _ => Err(4),
            };
            let _ = manager.close_dir(root);
            let folder = folder?;
            let file = manager.open_file_in_dir(folder, short, Mode::ReadWriteCreateOrTruncate).map_err(|_| 6);
            let _ = manager.close_dir(folder);
            file
        })();
        match opened {
            Ok(file) => Ok(Self { manager, volume, file }),
            Err(step) => {
                let _ = manager.close_volume(volume);
                let _ = flush_writes();
                Err(step)
            }
        }
    }

    /// Append `data` to the file.
    pub fn write(&mut self, data: &[u8]) -> Result<(), ()> {
        let written = self.manager.write(self.file, data).map_err(|_| ());
        // Nothing stays collected in memory once the caller has its answer.
        let flushed = flush_writes().map_err(|_| ());
        written.and(flushed)
    }

    /// Close the file, which also stores its final length.
    pub fn finish(self) -> Result<(), ()> {
        let closed = self.manager.close_file(self.file);
        let _ = self.manager.close_volume(self.volume);
        let flushed = flush_writes().map_err(|_| ());
        closed.map_err(|_| ()).and(flushed)
    }
}

/// Find `name` in an open directory, by long name or by short 8.3 name,
/// without regard to case. Returns the entry's short name (which is what
/// the filesystem crate opens things by) and whether it is a directory.
fn lookup(
    manager: &VolumeManager<Emmc, FileClock>,
    dir: RawDirectory,
    name: &str,
) -> Result<Option<(ShortFileName, bool)>, ()> {
    let mut storage = [0u8; 128];
    let mut lfn = LfnBuffer::new(&mut storage);
    let mut found = None;
    manager
        .iterate_dir_lfn(dir, &mut lfn, |entry, long| {
            let short = &entry.name;
            let (base, ext) = (short.base_name(), short.extension());
            let short_matches = match name.rsplit_once('.') {
                Some((b, e)) if !ext.is_empty() => {
                    b.as_bytes().eq_ignore_ascii_case(base) && e.as_bytes().eq_ignore_ascii_case(ext)
                }
                _ => ext.is_empty() && name.as_bytes().eq_ignore_ascii_case(base),
            };
            if short_matches || long.is_some_and(|l| l.eq_ignore_ascii_case(name)) {
                found = Some((short.clone(), entry.attributes.is_directory()));
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .map_err(|_| ())?;
    Ok(found)
}

/// A file opened for reading from the start, kept open across many `read`
/// calls (used for sending a file to the PC piece by piece).
pub struct FileReader {
    manager: VolumeManager<Emmc, FileClock>,
    volume: RawVolume,
    file: RawFile,
    len: u32,
}

impl FileReader {
    /// Open `path` (components separated by `/`, long or short names) on
    /// `partition`.
    /// On failure returns the step: 2 volume, 3 root, 4 not found, 5 open.
    pub fn open(partition: Partition, path: &str) -> Result<Self, u8> {
        let manager = VolumeManager::new(Emmc { partition, writable: false }, FileClock);
        let volume = manager.open_raw_volume(VolumeIdx(0)).map_err(|_| 2)?;
        let mut dir = manager.open_root_dir(volume).map_err(|_| 3)?;
        let mut parts = path.split('/').filter(|p| !p.is_empty()).peekable();
        while let Some(part) = parts.next() {
            let (short, is_dir) = lookup(&manager, dir, part).map_err(|_| 3)?.ok_or(4)?;
            if parts.peek().is_some() {
                if !is_dir {
                    return Err(4);
                }
                let next = manager.open_dir(dir, &short).map_err(|_| 4)?;
                let _ = manager.close_dir(dir);
                dir = next;
            } else {
                if is_dir {
                    return Err(4);
                }
                let file = manager.open_file_in_dir(dir, &short, Mode::ReadOnly).map_err(|_| 5)?;
                let len = manager.file_length(file).map_err(|_| 5)?;
                let _ = manager.close_dir(dir);
                return Ok(Self { manager, volume, file, len });
            }
        }
        Err(4) // empty path
    }

    /// Length of the file in bytes.
    pub fn len(&self) -> u32 {
        self.len
    }

    /// Read the next bytes; returns how many were read (0 at the end).
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, ()> {
        let mut done = 0;
        while done < buf.len() {
            if self.manager.file_eof(self.file).map_err(|_| ())? {
                break;
            }
            let n = self.manager.read(self.file, &mut buf[done..]).map_err(|_| ())?;
            if n == 0 {
                break;
            }
            done += n;
        }
        Ok(done)
    }

    /// Go to `offset` bytes from the start; the next `read` begins there.
    pub fn seek(&mut self, offset: u32) -> Result<(), ()> {
        self.manager.file_seek_from_start(self.file, offset).map_err(|_| ())
    }

    pub fn close(self) {
        let _ = self.manager.close_file(self.file);
        let _ = self.manager.close_volume(self.volume);
    }
}

/// Call `each` with the name and size of every file in the folder `path`
/// on `partition` (long names where the folder has them). On failure
/// returns the step: 2 volume, 3 root, 4 folder not found, 5 reading.
pub fn list_files(partition: Partition, path: &str, mut each: impl FnMut(&str, u32)) -> Result<(), u8> {
    let manager = VolumeManager::new(Emmc { partition, writable: false }, FileClock);
    let volume = manager.open_raw_volume(VolumeIdx(0)).map_err(|_| 2)?;
    let listed = (|| {
        let mut dir = manager.open_root_dir(volume).map_err(|_| 3)?;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let found = lookup(&manager, dir, part);
            let next = match found {
                Ok(Some((short, true))) => manager.open_dir(dir, &short).map_err(|_| 4),
                _ => Err(4),
            };
            let _ = manager.close_dir(dir);
            dir = next?;
        }
        let mut storage = [0u8; 128];
        let mut lfn = LfnBuffer::new(&mut storage);
        let mut short_name = [0u8; 12];
        let listed = manager.iterate_dir_lfn(dir, &mut lfn, |entry, long| {
            if entry.attributes.is_directory() || entry.attributes.is_volume() {
                return ControlFlow::Continue(());
            }
            match long {
                Some(long) => each(long, entry.size),
                None => {
                    // The short name, written out as "BASE.EXT".
                    let (base, ext) = (entry.name.base_name(), entry.name.extension());
                    let mut n = 0;
                    for &byte in base.iter().chain(if ext.is_empty() { [].iter() } else { b".".iter() }).chain(ext.iter()) {
                        short_name[n] = byte;
                        n += 1;
                    }
                    each(core::str::from_utf8(&short_name[..n]).unwrap_or(""), entry.size);
                }
            }
            ControlFlow::Continue(())
        });
        let _ = manager.close_dir(dir);
        listed.map_err(|_| 5)
    })();
    let _ = manager.close_volume(volume);
    listed
}

/// True if the file at `path` on `partition` starts with exactly the bytes
/// in `expected` (at most 512 are compared).
pub fn file_starts_with(partition: Partition, path: &str, expected: &[u8]) -> bool {
    let Ok(mut reader) = FileReader::open(partition, path) else {
        return false;
    };
    let mut buf = [0u8; 512];
    let n = expected.len().min(buf.len());
    let same = matches!(reader.read(&mut buf[..n]), Ok(got) if got == n) && buf[..n] == expected[..n];
    reader.close();
    same
}
