//! The storage chip beyond its first bring-up: the switch to its full
//! speed, each step of it checked by reading the same sectors before and
//! after.

use core::fmt::Write;

use crate::boot::watchdog;
use crate::hal::sdmmc;
use crate::log::Log;

/// Run the card at 48 MHz instead of 12 (`sdmmc::high_speed`).
pub(crate) const EMMC_HIGH_SPEED: bool = true;
/// Run the card on four data lines instead of one (`sdmmc::four_data_lines`).
pub(crate) const EMMC_FOUR_LINES: bool = true;
/// How many sectors from the start of the card are read to check a
/// change.
const CHECKED_SECTORS: u32 = 8;

/// Read the checked sectors; returns a sum over their data.
fn check_read() -> Result<u32, sdmmc::Error> {
    let mut buffer = [0u32; 128];
    let mut sum = 0u32;
    watchdog::feed();
    for sector in 0..CHECKED_SECTORS {
        sdmmc::read_sector(sector, &mut buffer)?;
        sum = buffer.iter().fold(sum, |s, &w| s.rotate_left(1) ^ w);
    }
    Ok(sum)
}

/// Apply one change to the card's bus and check it: the same sectors are
/// read before and after and compared. False if the change failed or the
/// data differs; the card is then in an unknown state.
fn card_step(what: &str, reference: u32, change: fn() -> Result<(), sdmmc::Error>, log: &mut Log) -> bool {
    match change().and_then(|()| check_read()) {
        Ok(sum) => {
            let same = sum == reference;
            if !same {
                let _ = writeln!(log.stamp(), "emmc: {}: the data read afterwards is DIFFERENT", what);
            }
            same
        }
        Err(e) => {
            let _ = writeln!(log.stamp(), "emmc: {} failed (error {})", what, e as u8);
            false
        }
    }
}

/// Bring the card's bus up to the stock firmware's speed, one step at a
/// time. A step that fails is taken back by starting the card again and
/// repeating the steps that worked. False only if the card could not be
/// brought back: then there is no storage and the caller must give up.
pub(crate) fn speed_up_card(log: &mut Log) -> bool {
    let Ok(reference) = check_read() else {
        let _ = writeln!(log.stamp(), "emmc: reading failed before any change");
        return sdmmc::init().is_ok();
    };
    let steps: [(bool, &str, fn() -> Result<(), sdmmc::Error>); 2] =
        [(EMMC_HIGH_SPEED, "48 MHz", sdmmc::high_speed), (EMMC_FOUR_LINES, "four data lines", sdmmc::four_data_lines)];
    let mut done = 0;
    for (n, &(wanted, what, change)) in steps.iter().enumerate() {
        if !wanted {
            break;
        }
        if card_step(what, reference, change, log) {
            done = n + 1;
            continue;
        }
        // Start the card again and repeat what worked before this step.
        let _ = writeln!(log.stamp(), "emmc: taking \"{}\" back", what);
        if sdmmc::init().is_err() {
            let _ = writeln!(log.stamp(), "emmc: CARD RESTART FAILED");
            return false;
        }
        for &(_, _, earlier) in &steps[..done] {
            if earlier().is_err() {
                // Even that fails now: stay at the slow settings.
                return sdmmc::init().is_ok();
            }
        }
        break;
    }
    // What the card says about itself, which also shows that it took the
    // settings above.
    let info_read = match sdmmc::card_info() {
        Ok(info) => {
            let _ = writeln!(
                log.stamp(),
                "emmc: {} sectors ({} MB), settings revision {}, speeds {:#04x}, timing {}, bus width {}, power notice {}",
                info.sectors,
                info.sectors / 2048,
                info.revision,
                info.device_type,
                info.timing,
                info.bus_width,
                info.power_notice
            );
            true
        }
        Err(e) => {
            let _ = writeln!(log.stamp(), "emmc: extended settings could not be read (error {})", e as u8);
            false
        }
    };
    if !info_read {
        // Start the card again and repeat the steps that had worked.
        let _ = writeln!(log.stamp(), "emmc: restarting the card after the failed read");
        if sdmmc::init().is_err() {
            let _ = writeln!(log.stamp(), "emmc: CARD RESTART FAILED");
            return false;
        }
        for &(_, _, step) in &steps[..done] {
            if step().is_err() {
                return sdmmc::init().is_ok();
            }
        }
    }
    true
}
