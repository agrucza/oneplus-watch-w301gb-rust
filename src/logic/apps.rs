//! What the launcher opens: the apps by name, and the shelf of those
//! opened last, which is kept in the settings file.

/// What the launcher opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    /// The day's steps and what goes with them.
    Activity,
    Alerts,
    Compass,
    /// The satellite receiver.
    Gps,
    /// Music for the headphones.
    Music,
    Power,
    /// The quick settings (the panel that is also pulled down over the
    /// watch face).
    Settings,
    /// The watch's sounds, to play.
    Sound,
    Status,
}

/// The apps in the order of the list: by name.
pub const APPS: [App; 9] = [App::Activity, App::Alerts, App::Compass, App::Gps, App::Music, App::Power, App::Settings, App::Sound, App::Status];

/// How many apps the shelf holds.
pub const SHELF: usize = 3;

/// The apps opened last, the latest first.
pub type Recent = [Option<App>; SHELF];

impl App {
    /// The app's name, in the list and in the settings file.
    pub const fn name(self) -> &'static str {
        match self {
            App::Activity => "ACTIVITY",
            App::Alerts => "ALERTS",
            App::Compass => "COMPASS",
            App::Gps => "GPS",
            App::Music => "MUSIC",
            App::Power => "POWER",
            App::Settings => "SETTINGS",
            App::Sound => "SOUNDS",
            App::Status => "STATUS",
        }
    }

    /// The app with this name.
    pub fn named(name: &str) -> Option<App> {
        APPS.into_iter().find(|app| app.name() == name)
    }
}
