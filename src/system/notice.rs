//! Telling the wearer that something happened: listed among the alerts
//! always, shown at once and felt unless the quiet hours forbid it.

use crate::bus::shared;
use crate::drivers::apollo::Apollo;
use crate::log::Log;
use crate::services::clock;
use crate::logic::alert::{Alert, Kind};
use crate::logic::settings::Settings;

/// The time to stamp an alert with (hour and minute; `None` without a
/// clock), and whether the quiet hours hold now.
pub(crate) fn stamp_and_quiet(settings: &Settings) -> (Option<(u8, u8)>, bool) {
    let now = clock::now();
    (now.map(|t| (t.hour, t.minute)), now.is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16)))
}

/// Tell the wearer of `kind`: two pulses of the motor and the alert
/// brought up, or in the quiet hours neither; the alert is listed all
/// the same.
pub(crate) async fn tell(apollo: &mut Apollo, kind: Kind, settings: &Settings, log: &mut Log) {
    let (at, quiet) = stamp_and_quiet(settings);
    if !quiet {
        apollo.vibrate(200, 150, 2, log).await;
    }
    shared::send(shared::Event::Alert(Alert { kind, at }, !quiet));
}
