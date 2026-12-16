//! A date and the time of day.

use core::fmt;

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// A date and time as the clock holds it (local time).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// 1 = Monday ... 7 = Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl DateTime {
    /// Seconds since 1970-01-01 00:00:00, taking the fields as they are
    /// (no time zone applied). Valid for 2000 to 2099.
    pub fn unix_seconds(&self) -> u32 {
        const DAYS_BEFORE_MONTH: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let years = (self.year - 2000) as u32;
        // 2000-01-01 is day 10957; leap days before this year, then this year's.
        let mut days = 10957 + years * 365 + (years + 3) / 4 + DAYS_BEFORE_MONTH[(self.month - 1) as usize] + self.day as u32 - 1;
        if self.year % 4 == 0 && self.month > 2 {
            days += 1;
        }
        days * 86400 + self.hour as u32 * 3600 + self.minute as u32 * 60 + self.second as u32
    }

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
