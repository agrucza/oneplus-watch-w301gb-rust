//! The card's four partitions, and one of them as the device the
//! filesystem crate works on.
//!
//! A device is read-only unless opened for writing, and even then
//! refuses any sector outside its own partition.

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx, TimeSource, Timestamp};

use super::card::{flush_writes, forget_read_ahead, is_collected, read_cached, read_raw, write_collected, DeviceError};
use crate::hal::{rtc, sdmmc};

/// Filesystem found in a partition's boot sector.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FsKind {
    Fat16 = 1,
    Fat32 = 2,
    /// FAT12, exFAT or not a FAT boot sector at all.
    Other = 3,
}

/// One entry of the card's partition table, plus what its boot sector says.
#[derive(Clone, Copy, Debug)]
pub struct Partition {
    pub start: u32,
    pub sectors: u32,
    pub kind: FsKind,
}

/// Look at partition `index` (0..=3) the way FatFs does: ignore the type byte
/// in the partition table and classify by the boot sector's own parameters.
pub fn inspect(index: usize) -> Result<Partition, DeviceError> {
    let mut s = [0u8; 512];
    read_raw(0, &mut s)?;
    let e = &s[0x1BE + 16 * index..][..16];
    let start = u32::from_le_bytes([e[8], e[9], e[10], e[11]]);
    let sectors = u32::from_le_bytes([e[12], e[13], e[14], e[15]]);

    read_raw(start, &mut s)?;
    let u16_at = |i: usize| u16::from_le_bytes([s[i], s[i + 1]]) as u32;
    let u32_at = |i: usize| u32::from_le_bytes([s[i], s[i + 1], s[i + 2], s[i + 3]]);
    let bytes_per_sector = u16_at(11);
    let sectors_per_cluster = s[13] as u32;
    let kind = if s[510] != 0x55 || s[511] != 0xAA || bytes_per_sector != 512 || sectors_per_cluster == 0 {
        FsKind::Other // includes exFAT, whose classic parameter block is all zero
    } else {
        // Microsoft's rule: the FAT type follows from the cluster count alone.
        let fat_size = if u16_at(22) != 0 { u16_at(22) } else { u32_at(36) };
        let total = if u16_at(19) != 0 { u16_at(19) } else { u32_at(32) };
        let root_dir = (u16_at(17) * 32).div_ceil(512);
        let meta = u16_at(14) + s[16] as u32 * fat_size + root_dir;
        match total.saturating_sub(meta) / sectors_per_cluster {
            0..=4084 => FsKind::Other, // FAT12
            4085..=65524 => FsKind::Fat16,
            _ => FsKind::Fat32,
        }
    };
    Ok(Partition { start, sectors, kind })
}

/// One partition of the eMMC as a block device for the filesystem crate.
///
/// The crate insists on finding the volume through a partition table with a
/// type byte it knows. FatFs never looks at that byte, so the stock card may
/// carry anything there. This device therefore answers sector 0 with a
/// one-entry table of its own (correct type, real position); every other
/// sector is the card's. `sdmmc::init()` must have succeeded.
pub struct Emmc {
    pub(super) partition: Partition,
    pub(super) writable: bool,
}

/// A last line of defence: when a writable device goes away, whatever is
/// still collected goes to the card.
impl Drop for Emmc {
    fn drop(&mut self) {
        if self.writable {
            let _ = flush_writes();
        }
    }
}

impl BlockDevice for Emmc {
    type Error = DeviceError;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), DeviceError> {
        for (i, block) in blocks.iter_mut().enumerate() {
            let sector = start.0 + i as u32;
            if sector == 0 {
                let p = &self.partition;
                block.contents = [0; 512];
                let e = &mut block.contents[0x1BE..0x1CE];
                e[4] = if p.kind == FsKind::Fat16 { 0x06 } else { 0x0C };
                e[8..12].copy_from_slice(&p.start.to_le_bytes());
                e[12..16].copy_from_slice(&p.sectors.to_le_bytes());
                block.contents[510] = 0x55;
                block.contents[511] = 0xAA;
            } else {
                if is_collected(sector) {
                    flush_writes()?; // the card must have it before it is read
                }
                let p = &self.partition;
                let end = p.start.saturating_add(p.sectors);
                if sector >= p.start && sector < end {
                    read_cached(sector, end, &mut block.contents)?;
                } else {
                    read_raw(sector, &mut block.contents)?;
                }
            }
        }
        Ok(())
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), DeviceError> {
        if !self.writable {
            return Err(DeviceError::ReadOnly);
        }
        let p = &self.partition;
        for (i, block) in blocks.iter().enumerate() {
            let sector = start.0 + i as u32;
            // Never the partition table, never another partition.
            if sector < p.start || sector - p.start >= p.sectors || p.start == 0 {
                return Err(DeviceError::OutOfBounds);
            }
            forget_read_ahead();
            write_collected(sector, &block.contents)?;
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, DeviceError> {
        // The card's own figure once it has been read; until then no limit.
        // Not if it would cut into this partition: then the figure is not
        // to be trusted.
        let end = self.partition.start.saturating_add(self.partition.sectors);
        Ok(BlockCount(match sdmmc::sectors() {
            n if n != 0 && n >= end => n,
            _ => u32::MAX,
        }))
    }
}

/// File timestamps: fixed until the RTC is wired in.
pub struct FileClock;

impl TimeSource for FileClock {
    /// The time written to files: the real-time clock's, or 2026-01-01 if
    /// that was never set.
    fn get_timestamp(&self) -> Timestamp {
        match rtc::now() {
            Some(t) => Timestamp {
                year_since_1970: (t.year - 1970) as u8,
                zero_indexed_month: t.month - 1,
                zero_indexed_day: t.day - 1,
                hours: t.hour,
                minutes: t.minute,
                seconds: t.second,
            },
            None => Timestamp { year_since_1970: 56, zero_indexed_month: 0, zero_indexed_day: 0, hours: 0, minutes: 0, seconds: 0 },
        }
    }
}
