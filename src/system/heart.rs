//! A heart-rate measurement started by hand: begun and ended with the
//! lower button, ended by itself when the watch is not worn or after two
//! minutes, and lost when the Apollo starts again.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::drivers::apollo::Apollo;
use crate::log::Log;
use crate::logic::heart::{stop_due, Stop};

/// A measurement that is to end and could not be told so is tried again
/// after this long; one that ended by itself is named on the status page
/// for this long.
const STOP_RETRY: Duration = Duration::from_secs(2);
const STOPPED_SHOWN: Duration = Duration::from_secs(10);

pub(crate) struct Heart {
    measuring: bool,
    /// Since when the measurement runs.
    since: Instant,
    /// When ending it by itself was last tried.
    stop_tried: Option<Instant>,
    /// The one that ended by itself, for the status page.
    stopped: Option<(Stop, Instant)>,
}

impl Heart {
    pub(crate) fn new() -> Self {
        Self { measuring: false, since: Instant::now(), stop_tried: None, stopped: None }
    }

    /// A measurement is running.
    pub(crate) fn measuring(&self) -> bool {
        self.measuring
    }

    /// The last one ended by itself a moment ago, and why.
    pub(crate) fn stopped(&self) -> Option<Stop> {
        self.stopped.map(|(stop, _)| stop)
    }

    /// The button: start a measurement, or end the one that runs. Three
    /// pulses for start, two for stop.
    pub(crate) async fn toggle(&mut self, apollo: &mut Apollo, log: &mut Log) {
        // The Apollo counts these: every "on" it took needs its "off".
        // So the state here only follows a message that went out.
        if apollo.measure_heart_rate(!self.measuring, log).await {
            self.measuring = !self.measuring;
            self.since = Instant::now();
            self.stop_tried = None;
            self.stopped = None;
            apollo.vibrate(200, 100, if self.measuring { 3 } else { 2 }, log).await;
        } else {
            let _ = writeln!(log.stamp(), "heart: the Apollo did not take the message; the measurement stays {}", if self.measuring { "on" } else { "off" });
        }
    }

    /// What a measurement needs looked after, on every pass.
    pub(crate) async fn tend(&mut self, mut apollo: Option<&mut Apollo>, log: &mut Log) {
        // The Apollo started again by itself: the measurement it ran is
        // gone with everything else it knew (the settings are sent
        // again by its driver).
        if apollo.as_mut().is_some_and(|apollo| apollo.take_restarted()) && self.measuring {
            self.measuring = false;
            let _ = writeln!(log.stamp(), "heart: the measurement is over, the Apollo having started again");
        }
        // A measurement by hand ends by itself when the Apollo's report
        // says the watch is not worn, and after two minutes at the
        // latest (the user's decisions; the Apollo ends none). Told as
        // a stop by the button is, with two pulses; the status page
        // says why for a while.
        if self.measuring {
            if let Some(apollo) = apollo.as_mut() {
                let due = stop_due(self.since.elapsed().as_secs() as u32, apollo.readings.heart_status);
                if let (Some(stop), true) = (due, self.stop_tried.is_none_or(|at| at.elapsed() >= STOP_RETRY)) {
                    self.stop_tried = Some(Instant::now());
                    let sent = apollo.measure_heart_rate(false, log).await;
                    let _ = writeln!(log.stamp(), "heart: the measurement is ended after {} s ({:?}): {}", self.since.elapsed().as_secs(), stop, if sent { "sent" } else { "NOT sent, tried again shortly" });
                    if sent {
                        self.measuring = false;
                        self.stopped = Some((stop, Instant::now()));
                        apollo.vibrate(200, 100, 2, log).await;
                    }
                }
            }
        }
        if self.stopped.is_some_and(|(_, at)| at.elapsed() >= STOPPED_SHOWN) {
            self.stopped = None;
        }
    }
}
