//! The card's sectors, read and written with care.
//!
//! Between the filesystem (`volume`, the files in `storage`) and the
//! eMMC driver (`hal::sdmmc`): a sector that fails is tried again, and
//! a card that fails twice is started again; sectors read front to back
//! are fetched ahead in runs, and sectors written one after the other
//! are collected and sent together. What went wrong is counted for the
//! log.

use core::fmt;

use crate::hal::sdmmc;

/// Block-device error: an eMMC driver error, or a refused write.
#[derive(Debug, Clone, Copy)]
pub enum DeviceError {
    Emmc(u8),
    ReadOnly,
    /// A write outside the partition this device was opened for.
    OutOfBounds,
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceError::Emmc(code) => write!(f, "eMMC error {}", code),
            DeviceError::ReadOnly => f.write_str("storage is read-only"),
            DeviceError::OutOfBounds => f.write_str("write outside the partition"),
        }
    }
}

impl core::error::Error for DeviceError {}

/// Sector writes collected to go out with one command.
///
/// The filesystem crate writes one sector per call. Measured on a 256 KB
/// file: 530 sector writes, 504 of them to the sector right after the one
/// before, in runs of up to 64 (one cluster), with a few writes to the
/// allocation table in between. So consecutive writes are collected here
/// and sent together (`sdmmc::write_sectors`).
///
/// What is collected goes to the card when a write is not the next sector,
/// when the run is full, when one of its sectors is asked for, and before
/// any of this module's writing functions returns (`flush_writes`). So
/// nothing stays in memory once a caller has its answer.
struct Collected {
    first: u32,
    /// Sectors waiting in `data`; 0 = nothing.
    count: u32,
    data: [u32; COLLECT * 128],
}

const COLLECT: usize = 64;

// What went wrong with the card since start, for the log (`card_trouble`):
// runs of sectors that failed as a whole, single sectors that were read
// or written a second time, and those that failed the second time too.
static FAILED_RUNS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static SECOND_TRIES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static FAILED_SECTORS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// This many runs may fail before runs are given up for the rest of
/// this start (reading ahead and collecting writes each count their
/// own); a single failure costs one run and nothing more.
const RUNS_MAY_FAIL: u32 = 3;
static FAILED_READ_RUNS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static FAILED_WRITE_RUNS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Runs that failed, single sectors tried a second time, and single
/// sectors that failed twice, since start.
pub fn card_trouble() -> (u32, u32, u32) {
    use core::sync::atomic::Ordering::Relaxed;
    (FAILED_RUNS.load(Relaxed), SECOND_TRIES.load(Relaxed), FAILED_SECTORS.load(Relaxed))
}

// A card that fails a sector twice is started again
// (`sdmmc::restart`) and the sector tried a third time. Not more often
// than every `RESTART_GAP_S` seconds, and after `RESTARTS_OFTEN`
// restarts in a row that did not bring it back every
// `RESTART_SELDOM_S`: a card that is gone makes every start-up wait
// for seconds.
const RESTART_GAP_S: u32 = 10;
const RESTART_SELDOM_S: u32 = 60;
const RESTARTS_OFTEN: u32 = 5;
static RESTARTS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static RESTARTS_FAILED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static RESTARTS_IN_VAIN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// The second since start of the last restart, plus one; 0 for none.
static RESTARTED_AT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// How often the card was started again since start, and how often of
/// those its start-up failed.
pub fn card_restarts() -> (u32, u32) {
    use core::sync::atomic::Ordering::Relaxed;
    (RESTARTS.load(Relaxed), RESTARTS_FAILED.load(Relaxed))
}

/// Start the card again if it is time for that. True if it came up.
fn restart_card() -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    let now = embassy_time::Instant::now().as_secs() as u32 + 1;
    let gap = if RESTARTS_IN_VAIN.load(Relaxed) < RESTARTS_OFTEN { RESTART_GAP_S } else { RESTART_SELDOM_S };
    let last = RESTARTED_AT.load(Relaxed);
    if last != 0 && now - last < gap {
        return false;
    }
    RESTARTED_AT.store(now, Relaxed);
    RESTARTS.fetch_add(1, Relaxed);
    crate::boot::watchdog::feed();
    let up = sdmmc::restart().is_ok();
    crate::boot::watchdog::feed();
    if !up {
        RESTARTS_FAILED.fetch_add(1, Relaxed);
        RESTARTS_IN_VAIN.fetch_add(1, Relaxed);
    }
    up
}

/// The card did what it was asked after a restart: it is back.
fn card_is_back() {
    RESTARTS_IN_VAIN.store(0, core::sync::atomic::Ordering::Relaxed);
}

/// Whether reading ahead and collecting writes are still on.
pub fn card_runs() -> (bool, bool) {
    use core::sync::atomic::Ordering::Relaxed;
    (AHEAD_ON.load(Relaxed), COLLECT_ON.load(Relaxed))
}

/// Write one sector; if the card does not take it, get the card out of
/// whatever it is in and write it once more.
fn write_one(sector: u32, words: &[u32]) -> Result<(), DeviceError> {
    use core::sync::atomic::Ordering::Relaxed;
    if sdmmc::write_sectors(sector, words).is_ok() {
        return Ok(());
    }
    SECOND_TRIES.fetch_add(1, Relaxed);
    sdmmc::stop_transfer();
    let Err(e) = sdmmc::write_sectors(sector, words) else {
        return Ok(());
    };
    FAILED_SECTORS.fetch_add(1, Relaxed);
    // Twice in vain: the card itself is started again, and the sector
    // written a third time.
    if restart_card() {
        if let Err(e) = sdmmc::write_sectors(sector, words) {
            RESTARTS_IN_VAIN.fetch_add(1, Relaxed);
            return Err(DeviceError::Emmc(e as u8));
        }
        card_is_back();
        return Ok(());
    }
    Err(DeviceError::Emmc(e as u8))
}

struct SharedCollected(core::cell::UnsafeCell<Collected>);
// Safety: only touched from thread mode, by the one executor thread.
unsafe impl Sync for SharedCollected {}
static COLLECTED: SharedCollected = SharedCollected(core::cell::UnsafeCell::new(Collected { first: 0, count: 0, data: [0; COLLECT * 128] }));
/// Safety valve: false sends every sector on its own.
static COLLECT_ON: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// Send what is collected to the card.
pub fn flush_writes() -> Result<(), DeviceError> {
    // Safety: see `SharedCollected`.
    let c = unsafe { &mut *COLLECTED.0.get() };
    let count = core::mem::take(&mut c.count) as usize;
    if count == 0 {
        return Ok(());
    }
    if count == 1 {
        let result = write_one(c.first, &c.data[..128]);
        crate::boot::watchdog::feed();
        return result;
    }
    let result = sdmmc::write_sectors(c.first, &c.data[..count * 128]);
    crate::boot::watchdog::feed();
    if result.is_ok() {
        return Ok(());
    }
    // The run failed as a whole: get the card out of the transfer and
    // write the sectors one by one. After a few such failures collecting
    // is given up for the rest of this start.
    use core::sync::atomic::Ordering::Relaxed;
    FAILED_RUNS.fetch_add(1, Relaxed);
    if FAILED_WRITE_RUNS.fetch_add(1, Relaxed) + 1 >= RUNS_MAY_FAIL {
        COLLECT_ON.store(false, Relaxed);
    }
    sdmmc::stop_transfer();
    for i in 0..count {
        write_one(c.first + i as u32, &c.data[i * 128..][..128])?;
        crate::boot::watchdog::feed();
    }
    Ok(())
}

/// Take one sector for writing: collect it, or send it at once.
pub(super) fn write_collected(sector: u32, contents: &[u8; 512]) -> Result<(), DeviceError> {
    // Safety: see `SharedCollected`.
    let c = unsafe { &mut *COLLECTED.0.get() };
    let fits = c.count != 0 && sector == c.first + c.count && (c.count as usize) < COLLECT;
    if !fits {
        flush_writes()?;
        c.first = sector;
    }
    let slot = &mut c.data[c.count as usize * 128..][..128];
    for (word, bytes) in slot.iter_mut().zip(contents.chunks_exact(4)) {
        *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    c.count += 1;
    if !COLLECT_ON.load(core::sync::atomic::Ordering::Relaxed) {
        flush_writes()?;
    }
    Ok(())
}

/// True if `sector` is waiting to be written.
pub(super) fn is_collected(sector: u32) -> bool {
    // Safety: see `SharedCollected`.
    let c = unsafe { &*COLLECTED.0.get() };
    c.count != 0 && sector >= c.first && sector < c.first + c.count
}

/// Sectors fetched with one command when a file is read front to back.
const READ_AHEAD: usize = 64;

/// The last run of sectors fetched ahead, and what is needed to notice
/// reading in sequence.
///
/// The filesystem crate asks for one sector at a time, also when it reads
/// a file from front to back, and in between it re-reads the allocation
/// table. One command per sector costs about 0.15 ms each; a run of 64
/// sectors with one command costs 2 ms (measured: 1 MB in 312 ms against
/// 64 ms). So: a request for the sector right after the previous request,
/// or right after the run, fetches a whole run; any other request (the
/// allocation table, directories) is read on its own and leaves the run
/// alone.
struct ReadAhead {
    first: u32,
    /// Sectors in `data` that are valid; 0 = nothing.
    count: u32,
    /// The sector asked for last.
    last: u32,
    data: [u32; READ_AHEAD * 128],
}

struct SharedReadAhead(core::cell::UnsafeCell<ReadAhead>);
// Safety: only touched from thread mode, by the one executor thread, and
// never across an await.
unsafe impl Sync for SharedReadAhead {}
static AHEAD: SharedReadAhead =
    SharedReadAhead(core::cell::UnsafeCell::new(ReadAhead { first: 0, count: 0, last: 0, data: [0; READ_AHEAD * 128] })); // all zero: takes no room in the image // all zero: takes no room in the image
/// Safety valve: false switches reading ahead off.
static AHEAD_ON: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// Forget what was fetched ahead; called after every write.
pub(super) fn forget_read_ahead() {
    // Safety: see `SharedReadAhead`.
    unsafe { (*AHEAD.0.get()).count = 0 };
}

/// Read `sector`, which lies in a partition that ends before `end`, using
/// and filling the read-ahead run.
pub(super) fn read_cached(sector: u32, end: u32, out: &mut [u8; 512]) -> Result<(), DeviceError> {
    // Safety: see `SharedReadAhead`.
    let a = unsafe { &mut *AHEAD.0.get() };
    let in_sequence = sector == a.last.wrapping_add(1) || (a.count != 0 && sector == a.first + a.count);
    a.last = sector;
    if !AHEAD_ON.load(core::sync::atomic::Ordering::Relaxed) {
        return read_raw(sector, out);
    }
    if a.count == 0 || sector < a.first || sector >= a.first + a.count {
        let run = (end.saturating_sub(sector) as usize).min(READ_AHEAD);
        if !in_sequence || run < 2 {
            return read_raw(sector, out);
        }
        a.count = 0;
        if sdmmc::read_sectors(sector, &mut a.data[..run * 128]).is_err() {
            // Get the card out of the transfer and read the one sector
            // the plain way. After a few such failures reading ahead is
            // given up for the rest of this start.
            use core::sync::atomic::Ordering::Relaxed;
            FAILED_RUNS.fetch_add(1, Relaxed);
            if FAILED_READ_RUNS.fetch_add(1, Relaxed) + 1 >= RUNS_MAY_FAIL {
                AHEAD_ON.store(false, Relaxed);
            }
            sdmmc::stop_transfer();
            return read_raw(sector, out);
        }
        a.first = sector;
        a.count = run as u32;
        crate::boot::watchdog::feed();
    }
    let words = &a.data[(sector - a.first) as usize * 128..][..128];
    for (bytes, word) in out.chunks_exact_mut(4).zip(words) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    Ok(())
}

pub(super) fn read_raw(sector: u32, out: &mut [u8; 512]) -> Result<(), DeviceError> {
    let mut aligned = [0u32; 128]; // the controller's DMA needs a word-aligned buffer
    if sdmmc::read_sector(sector, &mut aligned).is_err() {
        // Once more, with the card taken out of whatever it is in.
        use core::sync::atomic::Ordering::Relaxed;
        SECOND_TRIES.fetch_add(1, Relaxed);
        sdmmc::stop_transfer();
        if let Err(e) = sdmmc::read_sector(sector, &mut aligned) {
            FAILED_SECTORS.fetch_add(1, Relaxed);
            // Twice in vain: the card itself is started again, and
            // the sector read a third time.
            if !restart_card() {
                return Err(DeviceError::Emmc(e as u8));
            }
            if let Err(e) = sdmmc::read_sector(sector, &mut aligned) {
                RESTARTS_IN_VAIN.fetch_add(1, Relaxed);
                return Err(DeviceError::Emmc(e as u8));
            }
            card_is_back();
        }
    }
    for (bytes, word) in out.chunks_exact_mut(4).zip(aligned.iter()) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    crate::boot::watchdog::feed();
    Ok(())
}
