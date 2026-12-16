//! The card's extended settings: what it says about itself in them, and
//! the two that make it faster, its timing and its data lines.

use embassy_time::{Duration, Instant};

use super::{command, read_data, wait_not_busy, Error, Resp, CARD_HZ, CARD_SECTORS, CLKCR, FAST, KERNEL_HZ, RCA, WIDE};
use crate::hal::reg::modify;

/// Write one byte of the card's extended settings (CMD6, "write byte"),
/// wait until the card is done and check that it took the value.
fn switch(index: u32, value: u32) -> Result<(), Error> {
    command(6, 3 << 24 | index << 16 | value << 8, Resp::Short, false).map_err(|_| Error::Switch)?;
    if !wait_not_busy(Duration::from_millis(500)) {
        return Err(Error::Switch);
    }
    // Status (CMD13): bit 7 = the switch failed; bits 12:9 = state, 4 =
    // ready for transfers.
    let end = Instant::now() + Duration::from_millis(500);
    loop {
        match command(13, RCA << 16, Resp::Short, false) {
            Ok(status) if status & 1 << 7 != 0 => return Err(Error::Switch),
            Ok(status) if (status >> 9) & 0xF == 4 => return Ok(()),
            Ok(_) => {}
            Err(_) => return Err(Error::Switch),
        }
        if Instant::now() > end {
            return Err(Error::Switch);
        }
    }
}

/// Switch the card to its high-speed timing and the clock to 48 MHz.
///
/// As the stock app (0x0804D93A in B.70): CMD6 with the argument
/// 0x03B90100 (extended setting 185, "HS_TIMING", = 1), then the
/// controller's clock divider 0 (the 48 MHz kernel clock undivided) with
/// its high-speed bit (CLKCR bit 19) set.
///
/// On an error the card may be in either timing: call `init` again.
pub fn high_speed() -> Result<(), Error> {
    switch(185, 1)?;
    unsafe { modify(CLKCR, 0x3FF, 1 << 19) };
    CARD_HZ.store(KERNEL_HZ, core::sync::atomic::Ordering::Relaxed);
    FAST.store(true, core::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// Switch the card and the controller to four data lines.
///
/// As the stock app (0x0804D9D2 in B.70): CMD6 with the argument
/// 0x03B70100 (extended setting 183, "BUS_WIDTH", = 1), then the
/// controller's bus width field (CLKCR bits 15:14) = 1.
///
/// On an error the card may be in either width: call `init` again.
pub fn four_data_lines() -> Result<(), Error> {
    switch(183, 1)?;
    unsafe { modify(CLKCR, 0b11 << 14, 0b01 << 14) };
    WIDE.store(true, core::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// The card's extended settings ("EXT_CSD", CMD8): 512 bytes.
fn read_extended_settings(buf: &mut [u32; 128]) -> Result<(), Error> {
    read_data(8, 0, buf)
}

/// What the card says about itself in its extended settings.
#[derive(Clone, Copy)]
pub struct CardInfo {
    /// Capacity in 512-byte sectors (bytes 212 to 215).
    pub sectors: u32,
    /// Version of the settings table (byte 192).
    pub revision: u8,
    /// Speeds the card supports (byte 196): bit 0 = 26 MHz, bit 1 = 52 MHz.
    pub device_type: u8,
    /// Timing in use (byte 185): 0 = slow, 1 = high speed.
    pub timing: u8,
    /// Bus width in use (byte 183): 0 = one, 1 = four, 2 = eight lines.
    pub bus_width: u8,
    /// Power-off notice state (byte 34).
    pub power_notice: u8,
}

/// Read the card's extended settings and pick out `CardInfo`. The capacity
/// is remembered for `sectors`.
pub fn card_info() -> Result<CardInfo, Error> {
    let mut words = [0u32; 128];
    read_extended_settings(&mut words)?;
    let byte = |n: usize| (words[n / 4] >> (8 * (n % 4))) as u8;
    let info = CardInfo {
        sectors: words[212 / 4],
        revision: byte(192),
        device_type: byte(196),
        timing: byte(185),
        bus_width: byte(183),
        power_notice: byte(34),
    };
    CARD_SECTORS.store(info.sectors, core::sync::atomic::Ordering::Relaxed);
    Ok(info)
}
