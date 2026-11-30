//! The totals of the past days.
//!
//! The Apollo counts a day's activity and starts again at midnight; it
//! keeps no past days. Here the last total seen of each day is kept,
//! today's and seven before it, and written to a small file so that
//! they outlast a restart.
//!
//! The Apollo reports a count only while the display is reported on.
//! So that a finished day gets its last count, the main loop asks for
//! one shortly before midnight (`fetch_due`).
//!
//! Two clocks run, the Apollo's and this processor's, set alike but not
//! to the second. Around midnight a count can therefore arrive that
//! belongs to the other day: nothing is taken in the first two minutes
//! of a day, and within a day a count never replaces a higher one.

use core::fmt::Write;

/// How many days are kept: today and seven before it.
pub const KEPT: usize = 8;
/// The most the file takes: `KEPT` lines.
pub const FILE_SIZE: usize = 512;

/// A day of the calendar.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// 1 = Monday ... 7 = Sunday.
    pub weekday: u8,
}

/// What a day came to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Total {
    pub date: Date,
    pub steps: u32,
    pub distance_m: u32,
    /// Kilocalories.
    pub energy: u16,
    pub floors: u16,
    pub exercise_minutes: u16,
}

/// The days kept, the oldest first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct History {
    days: [Option<Total>; KEPT],
}

/// The minutes of a day in which nothing is taken: its first two.
const NOT_BEFORE: u16 = 2;
/// From this minute of the day on the main loop asks the Apollo for the
/// day's last count.
const FETCH_FROM: u16 = 23 * 60 + 58;

/// Whether it is time to ask for the day's last count: in the last two
/// minutes of the day, but not in its last 20 seconds, when the answer
/// might be the next day's.
pub fn fetch_due(minute_of_day: u16, second: u8) -> bool {
    minute_of_day >= FETCH_FROM && !(minute_of_day == 24 * 60 - 1 && second >= 40)
}

impl History {
    pub const fn new() -> Self {
        Self { days: [None; KEPT] }
    }

    /// Take a count that arrived at `minute_of_day` of its date. True
    /// if anything changed.
    pub fn note(&mut self, total: Total, minute_of_day: u16) -> bool {
        if minute_of_day < NOT_BEFORE {
            return false;
        }
        let key = |date: Date| (date.year, date.month, date.day);
        if let Some(kept) = self.days.iter_mut().flatten().find(|kept| key(kept.date) == key(total.date)) {
            if total.steps < kept.steps || *kept == total {
                return false;
            }
            *kept = total;
            return true;
        }
        // A new day: in its place by date, the oldest dropped if there
        // is no room. A day older than all that are kept is not taken.
        let newer = self.days.iter().flatten().filter(|kept| key(kept.date) > key(total.date)).count();
        let held = self.days.iter().flatten().count();
        if held == KEPT && newer == KEPT {
            return false;
        }
        let mut days = [None; KEPT];
        let mut out = 0;
        let skip = (held + 1).saturating_sub(KEPT);
        let mut placed = false;
        for kept in self.days.iter().flatten().skip(skip) {
            if !placed && key(kept.date) > key(total.date) {
                days[out] = Some(total);
                out += 1;
                placed = true;
            }
            days[out] = Some(*kept);
            out += 1;
        }
        if !placed {
            days[out] = Some(total);
        }
        self.days = days;
        true
    }

    /// The days before `today`, the latest last, at most seven.
    pub fn before(&self, today: Date) -> [Option<Total>; KEPT - 1] {
        let mut past = [None; KEPT - 1];
        let earlier = self.days.iter().flatten().filter(|kept| (kept.date.year, kept.date.month, kept.date.day) < (today.year, today.month, today.day));
        let count = earlier.clone().count();
        for (slot, kept) in past.iter_mut().zip(earlier.skip(count.saturating_sub(KEPT - 1))) {
            *slot = Some(*kept);
        }
        // The latest at the right end.
        let held = past.iter().flatten().count();
        past.rotate_right(KEPT - 1 - held);
        past
    }

    /// The file's text: a line a day. Returns its length.
    pub fn text(&self, out: &mut [u8; FILE_SIZE]) -> usize {
        struct Into<'a>(&'a mut [u8; FILE_SIZE], usize);
        impl Write for Into<'_> {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                let n = s.len().min(self.0.len() - self.1);
                self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
                self.1 += n;
                Ok(())
            }
        }
        let mut into = Into(out, 0);
        for day in self.days.iter().flatten() {
            let date = day.date;
            let _ = writeln!(into, "{:04}-{:02}-{:02} {} {} {} {} {} {}", date.year, date.month, date.day, date.weekday, day.steps, day.distance_m, day.energy, day.floors, day.exercise_minutes);
        }
        into.1
    }

    /// The days in a file's text; lines that cannot be read are left out.
    pub fn parse(text: &[u8]) -> History {
        let mut history = History::new();
        for line in text.split(|&b| b == b'\n') {
            let Ok(line) = core::str::from_utf8(line) else {
                continue;
            };
            let mut words = line.split_whitespace();
            let Some(date) = words.next() else {
                continue;
            };
            let mut parts = date.split('-');
            let number = |word: Option<&str>| word.and_then(|word| word.parse::<u32>().ok());
            let (Some(year), Some(month), Some(day)) = (number(parts.next()), number(parts.next()), number(parts.next())) else {
                continue;
            };
            let (Some(weekday), Some(steps), Some(distance_m), Some(energy), Some(floors), Some(exercise_minutes)) =
                (number(words.next()), number(words.next()), number(words.next()), number(words.next()), number(words.next()), number(words.next()))
            else {
                continue;
            };
            if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1..=7).contains(&weekday) {
                continue;
            }
            let date = Date { year: year as u16, month: month as u8, day: day as u8, weekday: weekday as u8 };
            history.note(Total { date, steps, distance_m, energy: energy as u16, floors: floors as u16, exercise_minutes: exercise_minutes as u16 }, NOT_BEFORE);
        }
        history
    }
}
