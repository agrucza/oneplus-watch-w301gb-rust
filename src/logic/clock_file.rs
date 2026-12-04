//! The file the clock's time is saved in, so that a watch that lost its
//! power does not start without one: one line with the local time, the
//! time zone in minutes ahead of GMT, and a check sum over both.
//!
//! "2026-12-04 08:56:10 60 1A2B3C4D\n"

use core::fmt::Write;

/// The most the file takes.
pub const FILE_SIZE: usize = 48;
/// The length of "YYYY-MM-DD HH:MM:SS".
pub const TIME_LEN: usize = 19;
/// The zone is at most this many minutes either way of GMT.
const ZONE_MOST: i16 = 14 * 60;

/// Write the file's text for `time` ("YYYY-MM-DD HH:MM:SS") and `zone`
/// into `out`; returns its length, 0 if `time` has not that form's length.
pub fn text(time: &str, zone: i16, out: &mut [u8; FILE_SIZE]) -> usize {
    if time.len() != TIME_LEN {
        return 0;
    }
    let mut w = Cursor(out, 0);
    let _ = write!(w, "{} {}", time, zone);
    let sum = check(&w.0[..w.1]);
    let _ = writeln!(w, " {:08X}", sum);
    w.1
}

/// The time and the zone a file holds; `None` if it is not whole. Whether
/// the time is one the calendar knows is for the caller to say.
pub fn parse(bytes: &[u8]) -> Option<(&str, i16)> {
    let line = core::str::from_utf8(bytes).ok()?.trim_end();
    let (body, sum) = line.rsplit_once(' ')?;
    if sum.len() != 8 || u32::from_str_radix(sum, 16).ok()? != check(body.as_bytes()) {
        return None;
    }
    let (time, zone) = (body.get(..TIME_LEN)?, body.get(TIME_LEN..)?.strip_prefix(' ')?);
    let zone = zone.parse::<i16>().ok()?;
    (-ZONE_MOST..=ZONE_MOST).contains(&zone).then_some((time, zone))
}

/// A check sum over the line (FNV-1a).
fn check(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5u32, |sum, &b| (sum ^ b as u32).wrapping_mul(0x0100_0193))
}

struct Cursor<'a>(&'a mut [u8], usize);

impl Write for Cursor<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.0.len() - self.1);
        self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
        self.1 += n;
        Ok(())
    }
}
