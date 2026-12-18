//! What is told to the Apollo when it has started: the board revision,
//! the time, this firmware's version and the setup status; and all of
//! it once more when it starts again.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::settings::ACKED;
use super::{messages, Apollo};
use crate::hal::rtc;
use crate::log::Log;

/// The setup status is tried this often with the short pause between
/// tries, and from then on with the long one, for as long as it takes.
const SETUP_TRIES: u32 = 10;
const SETUP_RETRY: Duration = Duration::from_secs(3);
const SETUP_RETRY_SLOW: Duration = Duration::from_secs(30);
/// How this firmware names itself to the Apollo.
const VERSION_TEXT: &str = "W301_RUST";
/// Diagnosis: have the Apollo send its own log text during this window of
/// seconds after start, with its start level and module mask.
const APOLLO_LOG_WINDOW: Option<(u64, u64)> = None;
const APOLLO_LOG_LEVEL: u8 = 4;
const APOLLO_LOG_MODULES: u32 = 0x0018_01CF;

impl Apollo {
    /// Tell the driver the board revision, for the Apollo's question.
    pub fn set_revision(&mut self, revision: u8) {
        self.revision = revision;
    }

    /// The clock or the time zone was set: the Apollo is told on the next
    /// `service` (before its announcement the start-up exchange covers it).
    pub fn time_changed(&mut self) {
        self.time_changed = true;
    }

    /// The exchange that follows the Apollo's start.
    pub(super) async fn start_up(&mut self, log: &mut Log) {
        if self.revision_asked {
            self.revision_asked = false;
            self.revision_answers += 1;
            if self.revision_answers <= 5 {
                let _ = writeln!(log.stamp(), "apollo: asked for the board revision; answering {}", self.revision);
            }
            self.send(messages::PIN, messages::revision_answer(self.revision).as_bytes(), log).await;
        }
        // What the stock app sends when the Apollo has announced itself
        // (see `messages::time`): the time and our version once, then the
        // setup status. Without the setup status the Apollo's wear
        // detection stays off. Measured: sent right after the first
        // heartbeat, before the Apollo's announcement, the Apollo takes
        // the setup status but does not act on it; so it is repeated until
        // the Apollo acknowledges it.
        let announced = self.setup_tries == 0 && self.setup_due.is_some_and(|due| Instant::now() >= due);
        if announced && self.apollo_log == 0 && APOLLO_LOG_WINDOW.is_some_and(|(from, _)| from == 0) {
            // Diagnosis from the very start: before our first message.
            if self.send(messages::LOG_SETTING, messages::log_setting(true, APOLLO_LOG_LEVEL, APOLLO_LOG_MODULES).as_bytes(), log).await {
                self.apollo_log = 1;
            }
        }
        if announced {
            match rtc::gmt_and_zone() {
                Some((gmt, zone)) => {
                    let _ = writeln!(log.stamp(), "apollo: sending the time: {} s GMT, zone {} min", gmt, zone);
                    self.send(messages::TIME, messages::time(gmt, zone).as_bytes(), log).await;
                }
                None => {
                    let _ = writeln!(log.stamp(), "apollo: no time to send, the clock is not set");
                }
            }
        }
        if self.time_changed && self.setup_tries > 0 {
            if let Some((gmt, zone)) = rtc::gmt_and_zone() {
                let _ = writeln!(log.stamp(), "apollo: the clock was set; sending the time: {} s GMT, zone {} min", gmt, zone);
                if self.send(messages::TIME, messages::time(gmt, zone).as_bytes(), log).await {
                    self.time_changed = false;
                }
            }
        }
        if announced {
            self.send(messages::VERSION, messages::version(VERSION_TEXT).as_bytes(), log).await;
        }
        if !self.setup_acknowledged && self.setup_due.is_some_and(|due| Instant::now() >= due) {
            self.setup_tries += 1;
            self.setup_due = Some(Instant::now() + if self.setup_tries < SETUP_TRIES { SETUP_RETRY } else { SETUP_RETRY_SLOW });
            if self.send(messages::SETUP_STATUS, messages::setup_finished().as_bytes(), log).await {
                self.setup_sequence = self.sequence;
            }
            if self.setup_tries == SETUP_TRIES {
                let _ = writeln!(log.stamp(), "apollo: setup status not acknowledged in {} tries; tried on every {} s (no wear detection and no settings until then)", SETUP_TRIES, SETUP_RETRY_SLOW.as_secs());
            }
        }
    }

    /// The window of `APOLLO_LOG_WINDOW` opens and closes.
    pub(super) async fn log_window(&mut self, log: &mut Log) {
        if let Some((from, to)) = APOLLO_LOG_WINDOW {
            let now = Instant::now().as_secs();
            if self.apollo_log == 0 && now >= from && self.setup_acknowledged {
                if self.send(messages::LOG_SETTING, messages::log_setting(true, APOLLO_LOG_LEVEL, APOLLO_LOG_MODULES).as_bytes(), log).await {
                    self.apollo_log = 1;
                }
            } else if self.apollo_log == 1 && now >= to {
                if self.send(messages::LOG_SETTING, messages::log_setting(false, 0, 0).as_bytes(), log).await {
                    self.apollo_log = 2;
                }
            }
        }
    }

    /// The Apollo has announced itself a second time: it started again
    /// while this firmware ran. It keeps nothing it was told across its
    /// start (`messages`), so the start-up exchange begins anew and
    /// every setting counts as not told.
    pub(super) fn started_again(&mut self, log: &mut Log) {
        self.restarts += 1;
        self.restarted_pending = true;
        let _ = writeln!(log.stamp(), "apollo: it has started again (time {} since this firmware's start); the time, the setup status and all settings are sent again", self.restarts);
        self.setup_due = Some(Instant::now());
        self.setup_sequence = 0;
        self.setup_tries = 0;
        self.setup_acknowledged = false;
        self.time_changed = false;
        self.screen_told = None;
        self.raise_to_wake_told = None;
        self.off_wrist_told = false;
        self.quiet_told = None;
        self.move_reminder_told = None;
        self.heart_monitor_told = None;
        self.step_goal_told = None;
        self.body_told = None;
        // Its switches are off again.
        self.compass_told = false;
        self.gps_told = false;
        self.gps_time_due = false;
        self.readings.compass = None;
        self.readings.gps = None;
        self.readings.heart_bpm = None;
        self.readings.heart_status = None;
        self.readings.heart_failed = 0;
        self.key_down_at = None;
        self.apollo_log = 0;
        self.awaited = [None; ACKED.len()];
        self.resent = [0; ACKED.len()];
        self.measuring = false;
    }
}
