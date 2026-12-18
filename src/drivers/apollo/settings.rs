//! The settings the Apollo is told, each once after its start and
//! whenever it changes; and the heart rate measured by hand, which takes
//! the place of one of them for a while.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::{messages, Apollo};
use crate::log::Log;

/// The settings the Apollo acknowledges, and in what kind of message
/// they go. Measured at eight starts: it acknowledged the setup status
/// (140), wrist-raise detection (121), do-not-disturb (122) and the
/// heart-rate monitoring (123), each within 40 ms, and none of the
/// screen state (130), the day's goal (137), the body (128) and the
/// sedentary reminder (125). Only for those is there anything to
/// go by when a message is lost on the way. The off-wrist timeout (11) is
/// acknowledged too by what was read in the Apollo's image (0x1554E).
pub(super) const ACKED: [u32; 4] = [messages::RAISE_TO_WAKE, messages::DO_NOT_DISTURB, messages::HEART_RATE_SET, messages::OFF_WRIST];
const RAISE: usize = 0;
const QUIET: usize = 1;
const MONITOR: usize = 2;
const OFF_WRIST: usize = 3;
/// One of them that is not acknowledged within this time is sent
/// again, this often at most.
const ACK_WAIT: Duration = Duration::from_secs(3);
const RESENDS: u8 = 3;
/// With heart-rate monitoring on, the Apollo is asked for a result this
/// often while its light is on: three in a periodic measurement of 30 s.
const HEART_REPORT_S: u16 = 10;
/// Off the wrist for this long with the display dark, the Apollo stops
/// reporting a raised wrist, so that a watch carried in a bag does not
/// light its display (`messages::off_wrist_timeout`). The user's choice.
const OFF_WRIST_MINUTES: u8 = 10;

impl Apollo {
    /// Tell the driver whether the screen is on; the Apollo is told on the
    /// next `service`.
    pub fn set_screen(&mut self, on: bool) {
        self.screen_on = on;
    }

    /// Whether the Apollo is to report a raised wrist (the user's
    /// setting). The Apollo is told when this changes.
    pub fn set_raise_to_wake(&mut self, on: bool) {
        self.raise_to_wake = on;
    }

    /// The daily quiet hours (the Apollo's do-not-disturb), `None` for
    /// none. The Apollo is told when this changes.
    pub fn set_quiet(&mut self, window: Option<(u16, u16)>) {
        self.quiet = window;
    }

    /// The daily hours in which the Apollo reminds the wearer to move,
    /// `None` for never. The Apollo is told when this changes.
    pub fn set_move_reminder(&mut self, window: Option<(u16, u16)>) {
        self.move_reminder = window;
    }

    /// Whether the compass is to run (while its page is shown). The
    /// Apollo is told when this changes.
    pub fn set_compass(&mut self, on: bool) {
        self.compass = on;
    }

    /// Whether the satellite receiver is to run (while its page is
    /// shown). The Apollo is told when this changes.
    pub fn set_gps(&mut self, on: bool) {
        self.gps = on;
    }

    /// The wearer's body, for distance and energy: male, age, weight in
    /// kg, height in cm, with 0 for what is not set; `None` while
    /// nothing is. The Apollo is told when this changes.
    pub fn set_body(&mut self, body: Option<(bool, u8, u16, u16)>) {
        self.body = body;
    }

    /// The Apollo's own heart-rate monitoring: 0 none, 1 periodic, 2
    /// continuous; and the limit of its warning for a high heart rate
    /// at rest, if one is wanted. The Apollo is told when either
    /// changes.
    pub fn set_heart_monitor(&mut self, mode: u8, alert: Option<u8>) {
        self.heart_monitor = mode;
        self.heart_alert = alert;
    }

    /// The steps a day the wearer aims for. The Apollo is told when
    /// this changes.
    pub fn set_step_goal(&mut self, steps: u32) {
        self.step_goal = steps;
    }

    /// Start or stop a heart-rate measurement. Results arrive in
    /// `readings.heart_bpm`.
    pub async fn measure_heart_rate(&mut self, on: bool, log: &mut Log) -> bool {
        if !on {
            self.readings.heart_bpm = None;
        }
        // What an earlier report said of itself is not this
        // measurement's.
        self.readings.heart_status = None;
        self.readings.heart_failed = 0;
        self.heart_logged = 0;
        // The Apollo keeps the latest heart-rate message whole: this one
        // replaces what the monitoring set (whether and how often it
        // reports). That is wanted while the measurement runs, a result
        // a second; once it is over the monitoring is sent again.
        if !on {
            self.heart_monitor_told = None;
        }
        // An acknowledgement still waited for is that of a message
        // this one replaces.
        self.awaited[MONITOR] = None;
        let sent = self.send(messages::HEART_RATE_SET, messages::heart_rate(on).as_bytes(), log).await;
        if sent {
            self.measuring = on;
        }
        sent
    }

    /// A setting the Apollo did not acknowledge is sent again: it
    /// counts as not told, and `tell_settings` sends it.
    pub(super) fn send_again(&mut self, log: &mut Log) {
        for which in 0..ACKED.len() {
            let Some((sequence, at)) = self.awaited[which] else {
                continue;
            };
            if at.elapsed() < ACK_WAIT {
                continue;
            }
            self.awaited[which] = None;
            // The monitoring is not sent into a measurement by hand,
            // which the same kind of message started; it is sent anyway
            // when that ends.
            if which == MONITOR && self.measuring {
                continue;
            }
            if self.resent[which] >= RESENDS {
                self.resent[which] = 0;
                let _ = writeln!(log.stamp(), "apollo: kind {} (sequence {}) was not acknowledged after {} more tries either; left at that until it changes", ACKED[which], sequence, RESENDS);
                continue;
            }
            self.resent[which] += 1;
            let _ = writeln!(log.stamp(), "apollo: kind {} (sequence {}) was not acknowledged within {} s; sent again (time {})", ACKED[which], sequence, ACK_WAIT.as_secs(), self.resent[which]);
            match which {
                RAISE => self.raise_to_wake_told = None,
                QUIET => self.quiet_told = None,
                MONITOR => self.heart_monitor_told = None,
                _ => self.off_wrist_told = false,
            }
        }
    }

    /// Send what the Apollo was not told yet.
    pub(super) async fn tell_settings(&mut self, log: &mut Log) {
        // The screen state: once after the setup status (the stock app
        // sends it last of its settings), then whenever it changes.
        if self.setup_acknowledged && self.screen_told != Some(self.screen_on) {
            let on = self.screen_on;
            if self.send(messages::SCREEN, messages::screen_status(on).as_bytes(), log).await {
                self.screen_told = Some(on);
            }
        }
        // Wrist-raise detection, all day or not at all, as the stock app
        // sends it: without "on" the Apollo reports "lowered" but never
        // "raised". Once after the screen status, then on every change.
        if self.screen_told.is_some() && self.raise_to_wake_told != Some(self.raise_to_wake) {
            let on = self.raise_to_wake;
            if self.send(messages::RAISE_TO_WAKE, messages::raise_to_wake(on, (0, 1439)).as_bytes(), log).await {
                self.raise_to_wake_told = Some(on);
                self.awaited[RAISE] = Some((self.sequence, Instant::now()));
            }
        }
        // When to stop doing so with the watch off the wrist: once after
        // the Apollo's start.
        if self.setup_acknowledged && !self.off_wrist_told {
            if self.send(messages::OFF_WRIST, messages::off_wrist_timeout(OFF_WRIST_MINUTES).as_bytes(), log).await {
                self.off_wrist_told = true;
                self.awaited[OFF_WRIST] = Some((self.sequence, Instant::now()));
            }
        }
        self.log_window(log).await;
        // Do-not-disturb and the sedentary reminder follow the setup
        // status, as in the stock app: once at start, also when they are
        // off, then on every change. "Off" is sent with the stock app's
        // values for it.
        if self.setup_acknowledged && self.quiet_told != Some(self.quiet) {
            let quiet = self.quiet;
            if self.send(messages::DO_NOT_DISTURB, messages::do_not_disturb(quiet.is_some(), quiet.unwrap_or((0, 1439)), None).as_bytes(), log).await {
                self.quiet_told = Some(quiet);
                self.awaited[QUIET] = Some((self.sequence, Instant::now()));
            }
        }
        self.tell_sensors(log).await;
        // Heart-rate monitoring, as the stock app sends it at start (there
        // always "none") and when the setting changes.
        if self.setup_acknowledged && self.heart_monitor_told != Some((self.heart_monitor, self.heart_alert)) {
            let (mode, alert) = (self.heart_monitor, self.heart_alert);
            if self.send(messages::HEART_RATE_SET, messages::heart_monitor(mode, HEART_REPORT_S, alert).as_bytes(), log).await {
                self.heart_monitor_told = Some((mode, alert));
                self.awaited[MONITOR] = Some((self.sequence, Instant::now()));
            }
        }
        // The day's goal in steps, at every start and whenever it
        // changes: the Apollo then says when it is reached.
        if self.setup_acknowledged && self.step_goal != 0 && self.step_goal_told != Some(self.step_goal) {
            let goal = self.step_goal;
            if self.send(messages::DAILY_GOALS, messages::daily_goals(goal).as_bytes(), log).await {
                self.step_goal_told = Some(goal);
            }
        }
        // The wearer's body, once anything of it is set and whenever it
        // changes (the stock app: when the phone sets a profile). The
        // values stay out of the log.
        if let (true, Some((male, age, kg, cm))) = (self.setup_acknowledged && self.body != self.body_told, self.body) {
            let sent = self.send(messages::BODY, messages::body(male, age, kg, cm).as_bytes(), log).await;
            let _ = writeln!(log.stamp(), "apollo: the wearer's body: {}", if sent { "given" } else { "NOT given" });
            if sent {
                self.body_told = self.body;
            }
        }
        if self.setup_acknowledged && self.move_reminder_told != Some(self.move_reminder) {
            let window = self.move_reminder;
            // The Apollo does not acknowledge this one.
            if self.send(messages::SEDENTARY, messages::sedentary(window, false).as_bytes(), log).await {
                self.move_reminder_told = Some(window);
            }
        }
    }

    /// The two sensors that run while their page is shown.
    async fn tell_sensors(&mut self, log: &mut Log) {
        // The compass, on while its page is shown: the stock compass
        // page's own two messages.
        if self.setup_acknowledged && self.compass_told != self.compass {
            let on = self.compass;
            if self.send(messages::SENSOR_SWITCH, messages::compass(on).as_bytes(), log).await {
                self.compass_told = on;
                if !on {
                    self.readings.compass = None;
                }
            }
        }
        // The satellite receiver, on while its page is shown: the stock
        // app's own two messages, and when the Apollo says the chip is
        // up, the one that has it give the chip the time of day.
        if self.setup_acknowledged && self.gps_told != self.gps {
            let on = self.gps;
            if self.send(messages::SENSOR_SWITCH, messages::gps(on).as_bytes(), log).await {
                self.gps_told = on;
                self.gps_time_due = false;
                self.readings.gps = None;
                let _ = writeln!(log.stamp(), "apollo: gps switched {}", if on { "on" } else { "off" });
            }
        }
        if self.gps_time_due && self.gps_told {
            self.gps_time_due = false;
            let sent = self.send(messages::GPS_REFERENCE, messages::gps_time().as_bytes(), log).await;
            let _ = writeln!(log.stamp(), "apollo: gps: the chip is up; time of day {}", if sent { "given" } else { "NOT given" });
        }
    }
}
