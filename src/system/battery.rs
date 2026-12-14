//! The battery as the Apollo reports it: the charger put on and taken
//! off, how long the charge will last, what is wrong with charging, the
//! warnings when it gets low, and switching off when it is empty.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::bus::shared;
use crate::drivers::apollo::Apollo;
use crate::log::Log;
use crate::system::clock;
use crate::system::battery_life::{self, Estimate, Seen, Warning};
use crate::system::alert;
use crate::logic::alert::{Alert, ChargeFault, Kind};
use crate::logic::settings::Settings;
use crate::logic::audio::sounds;

/// How long the notice of an empty battery stands before the watch
/// switches itself off.
const EMPTY_OFF_AFTER: Duration = Duration::from_secs(5);

pub(crate) struct Battery {
    /// Whether the charger was on at the last look.
    was_charging: Option<bool>,
    /// The low-battery warning given since it got low.
    warned: Option<Warning>,
    /// How fast the battery falls, for the time it will last.
    run_time: Estimate,
    /// The charge faults the wearer has been told of, as the Apollo's
    /// bits.
    faults_told: u8,
    /// The wearer has been told it is empty, and when the watch
    /// switches itself off for it.
    empty_told: bool,
    empty_off_at: Option<Instant>,
}

impl Battery {
    pub(crate) fn new() -> Self {
        Self { was_charging: None, warned: None, run_time: Estimate::new(), faults_told: 0, empty_told: false, empty_off_at: None }
    }

    /// The watch is about to switch itself off for an empty battery.
    pub(crate) fn empty_pending(&self) -> bool {
        self.empty_off_at.is_some()
    }

    /// True once, when the time to switch off for an empty battery has
    /// come.
    pub(crate) fn take_empty_off(&mut self) -> bool {
        let due = self.empty_off_at.is_some_and(|at| Instant::now() >= at);
        if due {
            self.empty_off_at = None;
        }
        due
    }

    /// On every pass, with the Apollo's latest report. Returns the sound
    /// to play for what happened, if any (`ui::screens::sounds`).
    pub(crate) async fn tend(&mut self, apollo: &mut Apollo, settings: &Settings, log: &mut Log) -> Option<usize> {
        let (percent, mv, charging) = apollo.readings.battery?;
        let mut sound = None;
        // The charger put on, and the battery getting low: once each
        // time, with a sound; the low battery also as an alert, with
        // the same regard for the quiet hours.
        if self.was_charging == Some(false) && charging {
            sound = Some(sounds::CHARGING);
        }
        if self.was_charging.is_some_and(|was| was != charging) {
            let _ = writeln!(log.stamp(), "charger: {}", if charging { "put on" } else { "taken off" });
            // Either is worth a look at the battery.
            shared::send(shared::Event::Wake(if charging { "the charger put on" } else { "the charger taken off" }));
        }
        self.was_charging = Some(charging);
        // How long it will last, by its fall so far.
        let seconds = Instant::now().as_secs() as u32;
        let seen = self.run_time.update(seconds, percent, charging);
        let left = self.run_time.minutes_left(seconds);
        shared::BATTERY_MINUTES_LEFT.set(left);
        if seen != Seen::Same {
            let line = log.stamp();
            let _ = match (seen, self.run_time.fall(), left) {
                (Seen::Afresh, _, _) => writeln!(line, "battery: {} %{}; the run time is worked out afresh", percent, if charging { ", charger on" } else { ", risen" }),
                (_, Some((fallen, took)), Some(left)) => writeln!(line, "battery: {} %; {} % fell in {} min, so about {} h {} min are left", percent, fallen, took / 60, left / 60, left % 60),
                _ => writeln!(line, "battery: {} %, the first step down seen; a run time comes with the next", percent),
            };
        }
        // What the Apollo finds wrong with charging: each cause is told
        // once, and again if it comes back.
        let fault = apollo.readings.charge_fault;
        if fault != self.faults_told {
            let _ = writeln!(log.stamp(), "charge fault: the Apollo's value is {:#04x}, it was {:#04x}", fault, self.faults_told);
            let (at, quiet) = alert::stamp_and_quiet(settings);
            let mut any = false;
            for cause in ChargeFault::of(fault & !self.faults_told) {
                any = true;
                shared::send(shared::Event::Alert(Alert { kind: Kind::ChargeFault(cause), at }, !quiet));
            }
            if any && !quiet {
                apollo.vibrate(200, 150, 2, log).await;
            }
            self.faults_told = fault;
        }
        // Empty, as the stock app takes it (0x0805CC3A): 0 % with a
        // voltage and no charger. The wearer is told, and the watch
        // switches itself off a moment later; the charger put on in
        // that moment calls it off.
        if percent == 0 && mv > 0.0 && !charging {
            if !self.empty_told {
                self.empty_told = true;
                let _ = writeln!(log.stamp(), "battery: empty (0 %, {:.0} mV, no charger); switching off in {} s", mv, EMPTY_OFF_AFTER.as_secs());
                apollo.vibrate(400, 0, 1, log).await;
                let alert = Alert { kind: Kind::Empty, at: clock::now().map(|t| (t.hour, t.minute)) };
                shared::send(shared::Event::Alert(alert, true));
                self.empty_off_at = Some(Instant::now() + EMPTY_OFF_AFTER);
            }
        } else if self.empty_told {
            self.empty_told = false;
            self.empty_off_at = None;
            let _ = writeln!(log.stamp(), "battery: no longer empty ({} %{}); not switching off", percent, if charging { ", charger on" } else { "" });
        }
        if let Some(warning) = battery_life::warning(percent, charging, &mut self.warned) {
            let critical = warning == Warning::Critical;
            let _ = writeln!(log.stamp(), "battery: {} %, the {} warning is given", percent, if critical { "critical" } else { "low" });
            alert::tell(apollo, if critical { Kind::CriticalBattery } else { Kind::LowBattery }, settings, log).await;
            sound = Some(sounds::LOW_BATTERY);
        }
        sound
    }
}
