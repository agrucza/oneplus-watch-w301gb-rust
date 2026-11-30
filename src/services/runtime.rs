//! How long the battery will last, worked out on the watch.
//!
//! The fuel gauge has a run time of its own, but it hangs on the Apollo,
//! whose battery message carries only voltage, percent, the charger flag
//! and a charge-fault value (the stock app's handler at 0x0806D05E in
//! B.70 reads no more). So the time is taken from how fast the percent
//! fell since the charger came off: the gauge counts whole percent, so
//! the fall is measured from the first step down that was seen to the
//! last one, and there is no figure before the second step. A start of
//! the firmware begins it afresh, as does the charger and a percent
//! that rises without one (the gauge thinking again).

use core::sync::atomic::{AtomicU32, Ordering};

/// The minutes left as the display task reads them; `u32::MAX` while
/// there is no figure.
static MINUTES_LEFT: AtomicU32 = AtomicU32::new(u32::MAX);

/// The minutes left, if there is a figure (the display task).
pub fn minutes_left() -> Option<u32> {
    match MINUTES_LEFT.load(Ordering::Relaxed) {
        u32::MAX => None,
        minutes => Some(minutes),
    }
}

/// Hand the figure to the display task (the main loop).
pub fn publish(minutes: Option<u32>) {
    MINUTES_LEFT.store(minutes.unwrap_or(u32::MAX), Ordering::Relaxed);
}

/// The battery counts as low at this many percent, and as critical at
/// this many: the stock app's two warnings (0x0805CE34 in B.70: at 10 %
/// or less, and again under 6 %).
pub const LOW: u32 = 10;
pub const CRITICAL: u32 = 5;
/// The warnings can come again once the percent is back here, or the
/// charger was on.
pub const WARN_AGAIN: u32 = 15;

/// A warning about the battery.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Warning {
    Low = 1,
    Critical = 2,
}

/// The warning that is due at this reading, given the last one that was
/// given (`told`, kept by the caller). Each comes once; a battery found
/// critical gets that warning alone.
pub fn warning(percent: u32, charging: bool, told: &mut Option<Warning>) -> Option<Warning> {
    if charging || percent >= WARN_AGAIN {
        *told = None;
        return None;
    }
    let due = if percent <= CRITICAL {
        Warning::Critical
    } else if percent <= LOW {
        Warning::Low
    } else {
        return None;
    };
    (*told < Some(due)).then(|| {
        *told = Some(due);
        due
    })
}

/// What `Estimate::update` saw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seen {
    /// Nothing new.
    Same,
    /// The percent went a step down.
    Step,
    /// The charger is on, or the percent rose: begun afresh.
    Afresh,
}

/// The fall of the percent since the charger came off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Estimate {
    /// The percent last seen without the charger.
    percent: Option<u8>,
    /// The first and the last step down: when (seconds) and to what.
    first: Option<(u32, u8)>,
    last: Option<(u32, u8)>,
}

impl Estimate {
    pub const fn new() -> Self {
        Self { percent: None, first: None, last: None }
    }

    /// Take a reading of the battery at `now` (seconds).
    pub fn update(&mut self, now: u32, percent: u32, charging: bool) -> Seen {
        let percent = percent.min(100) as u8;
        if charging {
            let was = *self;
            *self = Self::new();
            return if was == *self { Seen::Same } else { Seen::Afresh };
        }
        match self.percent {
            None => {
                self.percent = Some(percent);
                Seen::Same
            }
            Some(before) if percent > before => {
                *self = Self::new();
                self.percent = Some(percent);
                Seen::Afresh
            }
            Some(before) if percent < before => {
                self.percent = Some(percent);
                self.first.get_or_insert((now, percent));
                self.last = Some((now, percent));
                Seen::Step
            }
            Some(_) => Seen::Same,
        }
    }

    /// The fall the figure rests on: percent, and the seconds they took.
    pub fn fall(&self) -> Option<(u32, u32)> {
        let ((t0, p0), (t1, p1)) = (self.first?, self.last?);
        (p0 > p1 && t1 > t0).then(|| ((p0 - p1) as u32, t1 - t0))
    }

    /// The minutes left at `now` until the gauge says 0 %. The time since
    /// the last step counts for one step at most: a step that is late
    /// does not take the figure to nothing.
    pub fn minutes_left(&self, now: u32) -> Option<u32> {
        let (fallen, seconds) = self.fall()?;
        let (t1, p1) = self.last?;
        let a_step = seconds as u64 / fallen as u64;
        let since = (now.saturating_sub(t1) as u64).min(a_step);
        let left = (p1 as u64 * seconds as u64 / fallen as u64).saturating_sub(since);
        Some((left / 60) as u32)
    }
}
