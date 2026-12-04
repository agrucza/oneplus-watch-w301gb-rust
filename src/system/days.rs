//! The totals of the past days: read once from their file, kept up from
//! the Apollo's summaries of the day, handed to the display, and written
//! back when they changed.

use core::fmt::Write;

use embassy_time::Instant;

use crate::bus::shared;
use crate::drivers::apollo::messages::Day;
use crate::hal::rtc::DateTime;
use crate::log::Log;
use crate::logic::days::{fetch_due, Date, History, Total};
use crate::services::storage;
use crate::system::files::{days_load, days_save, DAYS_SAVE_EVERY};

pub(crate) struct Days {
    /// `None` without a volume to keep them on.
    history: Option<History>,
    changed: bool,
    saved_at: Instant,
    /// The Apollo's summary that was last taken into the history.
    noted: Option<Day>,
    /// Shortly before midnight the Apollo is asked for the day's last
    /// count (`fetching`).
    fetching: bool,
}

impl Days {
    /// Read the history from its file.
    pub(crate) fn load(log: &mut Log) -> Self {
        Self { history: storage::files().map(|partition| days_load(partition, log)), changed: false, saved_at: Instant::now(), noted: None, fetching: false }
    }

    /// Whether the Apollo is to be told the display is on, dark as it
    /// may be, so that it sends the day's last count.
    pub(crate) fn fetching(&self) -> bool {
        self.fetching
    }

    /// On every pass: the Apollo's summary goes to today's total, the
    /// past days go to the display, and what changed is written.
    pub(crate) fn tend(&mut self, summary: Option<Day>, now: Option<DateTime>, log: &mut Log) {
        let fetch = now.is_some_and(|t| fetch_due(t.hour as u16 * 60 + t.minute as u16, t.second));
        if fetch != self.fetching {
            self.fetching = fetch;
            let _ = writeln!(log.stamp(), "days: {}", if fetch { "asking the Apollo for the day's last count" } else { "no longer asking" });
        }
        let (Some(history), Some(t)) = (self.history.as_mut(), now) else {
            return;
        };
        let today = Date { year: t.year, month: t.month, day: t.day, weekday: t.weekday };
        let minute = t.hour as u16 * 60 + t.minute as u16;
        // Only a summary that has just come: an old one may be the day
        // before's.
        if summary != self.noted {
            self.noted = summary;
            if let Some(day) = summary {
                let total = Total { date: today, steps: day.steps, distance_m: day.distance_m, energy: day.calories, floors: day.floors, exercise_minutes: day.exercise_minutes };
                self.changed |= history.note(total, minute);
            }
        }
        let mut past = [None; 7];
        for (slot, day) in past.iter_mut().zip(history.before(today)) {
            *slot = day.map(|day| (day.date.weekday, day.steps));
        }
        shared::set_past_days(past);
        // Written while it changes, at most every half hour, and at once
        // in the day's last minute.
        if self.changed && (self.saved_at.elapsed() >= DAYS_SAVE_EVERY || minute == 24 * 60 - 1) {
            if let Some(partition) = storage::files() {
                days_save(partition, history, log);
            }
            self.changed = false;
            self.saved_at = Instant::now();
        }
    }
}
