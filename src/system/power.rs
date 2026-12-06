//! Switching the watch off: on the wearer's request or for an empty
//! battery. The Apollo is asked first, since only it can start the watch
//! again; the STM32 follows a moment later.

use core::fmt::Write;

use embassy_time::Instant;

use crate::bus::shared;
use crate::drivers::apollo::Apollo;
use crate::log::Log;
use crate::system::sensors::Sensors;
use crate::ui::controls::Action;

/// How long after the message to the Apollo the STM32 switches itself
/// off: time for the Apollo's acknowledgement (31 ms when measured) and
/// for the log file.
const AFTER_MS: u64 = 500;

pub(crate) struct PowerOff {
    /// When the STM32 switches itself off, in ms since the start, after
    /// the Apollo was asked to.
    at: Option<u64>,
}

impl PowerOff {
    pub(crate) fn new() -> Self {
        Self { at: None }
    }

    /// The Apollo has been asked and the STM32 is about to follow.
    pub(crate) fn pending(&self) -> bool {
        self.at.is_some()
    }

    /// On every pass. `empty` says that the time to switch off for an
    /// empty battery has come. Does not return once the STM32's own
    /// moment has come.
    pub(crate) async fn tend(&mut self, empty: bool, mut apollo: Option<&mut Apollo>, sensors: &mut Sensors, now: Instant, log: &mut Log) {
        let now_ms = now.as_millis();
        if shared::take_power_off() || empty {
            let sent = match apollo.as_mut() {
                Some(apollo) => {
                    let _ = log.flush();
                    if empty {
                        apollo.power_off_empty(log).await
                    } else {
                        apollo.power_off(log).await
                    }
                }
                None => false,
            };
            if sent {
                let _ = writeln!(log.stamp(), "power: the Apollo was asked to switch the watch off{}", if empty { ", the battery being empty" } else { "" });
                // The Apollo acknowledges and then goes to sleep; the
                // STM32 follows a moment later (below).
                self.at = Some(now_ms + AFTER_MS);
            } else {
                // Without the Apollo asleep nothing would start the watch
                // again: stay on.
                let _ = writeln!(log.stamp(), "power: the Apollo did not take the message; staying on");
                if !empty {
                    shared::send(shared::Event::Act(Action::PowerMenu));
                }
            }
            let _ = log.flush();
        }
        if self.at.is_some_and(|at| now_ms >= at) {
            // What sounds is taken down first: the amplifier muted and
            // powered down, the supplies off.
            if let Some((audio, awake)) = sensors.audio.as_mut() {
                audio.stop(awake, &mut sensors.bus, log);
            }
            crate::system::bluetooth::pc::server::settle(log);
            let _ = writeln!(log.stamp(), "power: entering the STM32's Shutdown mode");
            let _ = log.flush();
            crate::hal::shutdown::enter();
        }
    }
}
