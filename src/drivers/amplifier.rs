//! The speaker amplifier, an Awinic AW8896, at 0x36 on the bus it shares
//! with the light sensor: PG6 high, PG10 its reset (active high).
//!
//! One-byte registers, two-byte values, high byte first. It takes its
//! clock from the codec's bit clock. Its start (stock app, B.70:
//! 0x080D91E0 and what that calls, and the maker's own Linux driver,
//! which does the same): audio format, a table of 18 registers, PLL
//! locked, the ROM version read from its memory (`begin`), then a patch
//! for its processor and a block of settings written into its memory,
//! its watchdog seen to run, power up, PLL locked again, unmute
//! (`bring_up`).
//!
//! Where this departs from the stock app, each time to the careful side:
//! the amplifier stays muted from its table on until everything is
//! loaded (the stock app's table unmutes and three transfers later it
//! mutes again); the amplifier's processor stays in the path (the
//! factory test bypasses it and plays 21 dB louder); the patch is
//! written in pieces of 64 bytes, not 128, because this bus gives a
//! transfer 10 ms.

use core::fmt::Write;

use embassy_time::Timer;

use crate::boot::watchdog;
use crate::drivers::light::I2c2Bus;
use crate::log::Log;

const ADDRESS: u8 = 0x36;

/// Its table of start values (the stock app's, 0x081E3058),
/// register and value, with the last one changed to stay muted.
const TABLE: [(u8, u16); 18] = [
    (0x06, 0x0039),
    (0x07, 0x00A0),
    (0x09, 0x0401),
    (0x0A, 0x6464),
    (0x20, 0x0007),
    (0x21, 0x2101),
    (0x22, 0x0000),
    (0x23, 0x1F1F),
    (0x60, 0x1AA3),
    (0x61, 0xD6FE),
    (0x62, 0x307F),
    (0x63, 0x0002),
    (0x64, 0x0000),
    (0x65, 0x0482),
    (0x66, 0x0144),
    (0x67, 0x0500),
    (0x04, 0x0240),
    (0x08, 0xA00F),
];

fn read(bus: &mut I2c2Bus, register: u8) -> Option<u16> {
    let mut value = [0u8; 2];
    bus.blocking_write_read(ADDRESS, &[register], &mut value).ok().map(|()| u16::from_be_bytes(value))
}

fn write(bus: &mut I2c2Bus, register: u8, value: u16) -> bool {
    let v = value.to_be_bytes();
    bus.blocking_write(ADDRESS, &[register, v[0], v[1]]).is_ok()
}

/// Set and clear bits of a register.
fn change(bus: &mut I2c2Bus, register: u8, clear: u16, set: u16) -> bool {
    match read(bus, register) {
        Some(value) => write(bus, register, value & !clear | set),
        None => false,
    }
}

/// Write a file's words into its memory from `at` on: the address once,
/// then the words in pieces, each word high byte first (the files hold
/// them low byte first).
fn load(bus: &mut I2c2Bus, at: u16, words: &[u8]) -> bool {
    if !write(bus, 0x40, at) {
        return false;
    }
    for piece in words.chunks(64) {
        let mut frame = [0u8; 65];
        frame[0] = 0x41;
        for (pair, out) in piece.chunks_exact(2).zip(frame[1..].chunks_exact_mut(2)) {
            out[0] = pair[1];
            out[1] = pair[0];
        }
        if bus.blocking_write(ADDRESS, &frame[..1 + piece.len()]).is_err() {
            return false;
        }
    }
    true
}

/// Wait for its PLL to lock to the codec's bit clock: five looks, 2 ms
/// apart.
async fn pll_locked(bus: &mut I2c2Bus) -> bool {
    for _ in 0..5 {
        if read(bus, 0x01).is_some_and(|status| status & 1 != 0) {
            return true;
        }
        Timer::after_millis(2).await;
    }
    false
}

/// Mute it. Whether it took that.
pub fn mute(bus: &mut I2c2Bus) -> bool {
    change(bus, 0x08, 0, 1)
}

/// Power it down. Whether it took that.
pub fn power_down(bus: &mut I2c2Bus) -> bool {
    change(bus, 0x04, 0, 1)
}

/// The first half of its start, for sound at `rate`: up to the version
/// of its ROM, by which the caller chooses the patch. The bit clock has
/// to run. It stays muted. `None` if a step failed (said in the log).
pub async fn begin(bus: &mut I2c2Bus, rate: u32, log: &mut Log) -> Option<u32> {
    if read(bus, 0x00) != Some(0x0310) {
        let _ = writeln!(log.stamp(), "sound: the amplifier does not answer with its ID");
        return None;
    }
    // Mono of both channels, the rate (8 = 48 kHz, 7 = 44.1 kHz), 16 bit,
    // 32 clocks a frame.
    let rate_code = if rate == 48_000 { 8 } else { 7 };
    let mut taken = change(bus, 0x05, 0x000F | 3 << 4 | 3 << 6 | 3 << 10, rate_code | 3 << 10);
    for (register, value) in TABLE {
        taken &= write(bus, register, value);
    }
    if !taken || !pll_locked(bus).await {
        let _ = writeln!(log.stamp(), "sound: amplifier table {}, its PLL NOT locked (status {:#06x})", if taken { "taken" } else { "NOT taken" }, read(bus, 0x01).unwrap_or(0));
        return None;
    }
    Some({
        let mut word = |at: u16| if write(bus, 0x40, at) { read(bus, 0x41) } else { None };
        match (word(0x0F80), word(0x0F81)) {
            (Some(low), Some(high)) => (high as u32) << 16 | low as u32,
            _ => 1,
        }
    })
}

/// The second half: `patch` (of the name `patch_file`) and `settings`
/// into its memory, then power and sound on. True if it is unmuted; it
/// is left as it is if a step fails.
pub async fn bring_up(bus: &mut I2c2Bus, version: u32, patch_file: &str, patch: &[u8], settings: &[u8], log: &mut Log) -> bool {
    if patch.len() % 2 != 0 || settings.len() != 124 {
        let _ = writeln!(log.stamp(), "sound: the amplifier's files have {} and {} bytes; an even number and 124 are expected", patch.len(), settings.len());
        return false;
    }
    // Muted, its processor out of the path, then the patch and the
    // settings into its memory (0x080D8E64 on).
    let mut loaded = change(bus, 0x08, 0, 1) && change(bus, 0x04, 0, 4);
    loaded = loaded && load(bus, 0x8C00, patch) && load(bus, 0x8380, settings);
    watchdog::feed();
    // The processor back in; a millisecond later its watchdog register
    // must count.
    loaded = loaded && change(bus, 0x04, 4, 0);
    Timer::after_millis(1).await;
    let watchdog_counts = read(bus, 0x42).unwrap_or(0);
    if !loaded || watchdog_counts == 0 {
        let _ = writeln!(log.stamp(), "sound: amplifier ROM {:#010x}, {} ({} bytes) and settings {}, watchdog register {:#06x}", version, patch_file, patch.len(), if loaded { "loaded" } else { "NOT loaded" }, watchdog_counts);
        // As the stock app leaves it then: processor out, muted.
        change(bus, 0x04, 0, 4);
        return false;
    }
    // Its data output on (and for the older ROM a bit of its own), power
    // up, PLL locked, unmute (0x080D8BF0, 0x080D8B94).
    let mut ready = change(bus, 0x06, 0, 1);
    if version == 0 {
        ready &= change(bus, 0x20, 0, 0x8000);
    }
    ready &= change(bus, 0x04, 1, 0);
    Timer::after_millis(2).await;
    if !ready || !pll_locked(bus).await {
        let _ = writeln!(log.stamp(), "sound: the amplifier did not come up (status {:#06x})", read(bus, 0x01).unwrap_or(0));
        return false;
    }
    // Read its three status registers, which clears what was pending, and
    // let it report clock and supply trouble (0x080D8A0E, 0x080D89A4).
    let status = read(bus, 0x01).unwrap_or(0);
    let _ = (read(bus, 0x02), read(bus, 0x03));
    change(bus, 0x03, 0x4073, 0);
    let unmuted = change(bus, 0x08, 1, 0);
    let _ = writeln!(log.stamp(), "sound: amplifier patched ({}), up with status {:#06x}, {}", patch_file, status, if unmuted { "unmuted" } else { "NOT unmuted" });
    unmuted
}
