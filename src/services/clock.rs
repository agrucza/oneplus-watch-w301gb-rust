//! The date and time of day.
//!
//! The clock holds local time, as under the stock firmware (see
//! `hal::rtc`). It is set from the PC with `tools/ota.sh time`, which sends
//! `AT^W301TIME=YYYY-MM-DD HH:MM:SS +HHMM`; the last part is the time zone
//! and may be left out, the zone then stays as it is.
//!
//! The time is saved in a file beside the settings (`save`): every ten
//! minutes, when it is set, and when the firmware is left in an orderly
//! way. A start after a loss of power, which finds the clock unset, takes
//! the time from there (`restore`). That time is behind by up to ten
//! minutes and by however long the watch was off, so it is marked as
//! restored until the clock is set (`restored`).

use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, Ordering};

use crate::hal::rtc;
pub use crate::hal::rtc::DateTime;
use crate::log::Log;
use crate::logic::clock_file;
use crate::services::storage;

/// The file with the saved time, beside the settings.
const SAVE_DIR: &str = "LOG";
const SAVE_FILE: &str = "RUST.CLK";

struct Cursor<'a>(&'a mut [u8], usize);

impl core::fmt::Write for Cursor<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.0.len() - self.1);
        self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
        self.1 += n;
        Ok(())
    }
}

/// Set when the clock or the time zone was changed; see `take_changed`.
static CHANGED: AtomicBool = AtomicBool::new(false);

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

impl DateTime {
    /// "Mon" ... "Sun".
    pub fn weekday_name(&self) -> &'static str {
        WEEKDAYS.get(self.weekday.wrapping_sub(1) as usize).copied().unwrap_or("???")
    }
}

/// "2026-11-22 12:45:10"
impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02} {:02}:{:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }
}

/// Switch the clock's interface on and log what it says.
pub fn start(log: &mut Log) {
    let state = rtc::enable();
    match rtc::now() {
        Some(t) => {
            let _ = write!(log.stamp(), "clock: {} {}", t.weekday_name(), t);
        }
        None => {
            let _ = write!(log.stamp(), "clock: not set");
        }
    }
    let _ = write!(log, ", zone {} min", rtc::time_zone());
    let _ = writeln!(log, " (RTC_CR={:#010x} ISR={:#010x} PRER={:#010x})", state.cr, state.isr, state.prer);
}

/// True once after the clock or the time zone was set: whoever keeps a
/// copy of the time (the Apollo) has to be told.
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::Relaxed)
}

/// "+HHMM" or "-HHMM" as minutes; at most 14 hours either way.
fn parse_zone(text: &str) -> Option<i16> {
    let b = text.as_bytes();
    if b.len() != 5 || !b[1..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let sign = match b[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (hours, minutes) = (text[1..3].parse::<i16>().ok()?, text[3..5].parse::<i16>().ok()?);
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 60 + minutes))
}

/// The current local date and time; `None` if the clock was never set.
pub fn now() -> Option<DateTime> {
    rtc::now()
}

/// The clock as text for the PC, which compares it with its own
/// (`tools/clock.py`): local time to the millisecond, the time since
/// this firmware started, and the clock's calibration register. Returns
/// how many bytes of `out` were written.
pub fn report(out: &mut [u8]) -> usize {
    let mut w = Cursor(out, 0);
    let up_ms = embassy_time::Instant::now().as_millis();
    let _ = match rtc::now_ms() {
        Some((t, ms)) => write!(
            w,
            "W301TIME:{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} up={} calr={:#010x}\r\n",
            t.year,
            t.month,
            t.day,
            t.hour,
            t.minute,
            t.second,
            ms,
            up_ms,
            rtc::calibration()
        ),
        None => write!(w, "W301TIME:unset up={}\r\n", up_ms),
    };
    w.1
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 => 29, // enough for 2000 to 2099
        2 => 28,
        _ => 31,
    }
}

/// Day of the week for a date from 2000 to 2099: 1 = Monday ... 7 = Sunday.
fn weekday(year: u16, month: u8, day: u8) -> u8 {
    let mut days = (year - 2000) as u32 * 365 + (year - 2000 + 3) as u32 / 4;
    for m in 1..month {
        days += days_in_month(year, m) as u32;
    }
    days += day as u32 - 1;
    // 2000-01-01 was a Saturday (6).
    ((days + 5) % 7) as u8 + 1
}

/// Parse "YYYY-MM-DD HH:MM:SS"; `None` if it is not a valid time between
/// 2000 and 2099.
pub fn parse(text: &str) -> Option<DateTime> {
    let b = text.as_bytes();
    if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let number = |range: core::ops::Range<usize>| text.get(range)?.parse::<u16>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)? as u8, number(8..10)? as u8);
    let (hour, minute, second) = (number(11..13)? as u8, number(14..16)? as u8, number(17..19)? as u8);
    let valid = (2000..=2099).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year, month)
        && hour < 24
        && minute < 60
        && second < 60;
    valid.then(|| DateTime { year, month, day, weekday: weekday(year, month, day), hour, minute, second })
}

/// Set the clock from "YYYY-MM-DD HH:MM:SS" (local time). False if the text
/// is not a valid time or the clock did not take it.
pub fn set_from_text(text: &str, log: &mut Log) -> bool {
    // An optional time zone follows the time: " +0100", " -0530".
    let (text, zone) = match text.get(19..) {
        Some(rest) if !rest.is_empty() => match parse_zone(rest.trim()) {
            Some(zone) => (&text[..19], Some(zone)),
            None => {
                let _ = writeln!(log.stamp(), "clock: {:?} is not a time zone", rest);
                return false;
            }
        },
        _ => (text, None),
    };
    if let Some(zone) = zone {
        let before = rtc::time_zone();
        rtc::set_time_zone(zone);
        let _ = writeln!(log.stamp(), "clock: time zone set to {} min ahead of GMT (was {})", rtc::time_zone(), before);
    }
    let Some(t) = parse(text) else {
        let _ = writeln!(log.stamp(), "clock: {:?} is not a time", text);
        return false;
    };
    let before = rtc::now();
    let taken = rtc::set(&t);
    if taken {
        rtc::set_restored(false);
    }
    CHANGED.store(true, Ordering::Relaxed);
    let _ = write!(log.stamp(), "clock: {} {} {}", if taken { "set to" } else { "could NOT be set to" }, t.weekday_name(), t);
    match before {
        Some(b) => {
            let _ = writeln!(log, " (was {})", b);
        }
        None => {
            let _ = writeln!(log, " (was not set)");
        }
    }
    taken
}

/// Whether the time is one restored after a loss of power and not set
/// since: behind by an unknown time.
pub fn restored() -> bool {
    rtc::restored()
}

/// Save the time and the time zone to their file. Nothing to save while
/// the clock is not set. True if they are stored; only a failure is
/// logged. Not folded into its callers, whose stack frames it would
/// enlarge for good.
#[inline(never)]
pub fn save(log: &mut Log) -> bool {
    let (Some(t), Some(files)) = (rtc::now(), storage::files()) else {
        return false;
    };
    let mut time = [0u8; clock_file::TIME_LEN];
    let _ = write!(Cursor(&mut time, 0), "{}", t);
    let mut text = [0u8; clock_file::FILE_SIZE];
    let n = clock_file::text(core::str::from_utf8(&time).unwrap_or(""), rtc::time_zone(), &mut text);
    let written = (|| {
        // The file has to exist before it can be rewritten.
        storage::append(files, SAVE_DIR, SAVE_FILE, &[]).map_err(|_| 1u8)?;
        let mut writer = storage::FileWriter::rewrite(files, &[SAVE_DIR], SAVE_FILE).map_err(|_| 2u8)?;
        writer.write(&text[..n]).map_err(|()| 3u8)?;
        writer.finish().map_err(|()| 4u8)
    })();
    if let Err(step) = written {
        let _ = writeln!(log.stamp(), "clock: the time could NOT be saved (step {})", step);
    }
    written.is_ok()
}

/// At a start that finds the clock unset, as after a loss of power: set
/// it to the time last saved, with its time zone, and mark it as
/// restored. Without a file that is whole the clock stays unset.
#[inline(never)]
pub fn restore(log: &mut Log) {
    if rtc::now().is_some() {
        return;
    }
    let Some(files) = storage::files() else {
        return;
    };
    let mut text = [0u8; clock_file::FILE_SIZE];
    let saved = match storage::read_tail(files, SAVE_DIR, SAVE_FILE, &mut text) {
        Ok((_, n)) => clock_file::parse(&text[..n]).and_then(|(time, zone)| Some((parse(time)?, zone))),
        Err(step) => {
            let _ = writeln!(log.stamp(), "clock: no saved time to restore (step {})", step);
            return;
        }
    };
    let Some((t, zone)) = saved else {
        let _ = writeln!(log.stamp(), "clock: the saved time is not whole; the clock stays unset");
        return;
    };
    rtc::set_time_zone(zone);
    let taken = rtc::set(&t);
    if taken {
        rtc::set_restored(true);
    }
    let _ = writeln!(
        log.stamp(),
        "clock: {} the time last saved, {} {}, zone {} min; it is behind by the time since then",
        if taken { "restored to" } else { "could NOT be set to" },
        t.weekday_name(),
        t,
        zone
    );
}
