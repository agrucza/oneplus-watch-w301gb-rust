//! The pages the screen can show, by name: the system names one where a
//! button opens it (`action`). What a page looks like and which gesture
//! leads where is the display's (`ui::pages`, `ui::screens`).

/// What the screen shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// The watch face: the first of the pages side by side.
    Face,
    /// The launcher beside it (`crate::ui::screens::launcher`): the last of them.
    /// Every other page is opened from it.
    Launcher,
    /// The page of status text, opened from the launcher.
    Status,
    /// The panel pulled over the face from the top edge.
    Above,
    /// The panel pulled over the face from the bottom edge.
    Below,
    /// Opened by a long press on the watch face. In the stock app that
    /// leads to another screen, probably the one to choose a face on.
    Faces,
    /// Opened by a long press on the status page. In the stock app a
    /// long press on a page beside the face leads to another screen,
    /// probably the one to arrange those pages on.
    Cards,
    /// Restart, power off and the way back to the stock firmware
    /// (`crate::ui::screens::power`).
    Power,
    /// A time of day being set (`crate::ui::dialogs::picker`), opened from the
    /// settings and left by its two buttons.
    Picker,
    /// The settings app: every setting, as a list (`screens::settings`).
    Settings,
    /// What the compass reports (`crate::ui::screens::compass`).
    Compass,
    /// The watch's sounds, to play (`crate::ui::screens::sounds`).
    Sounds,
    /// What is going over Bluetooth (`crate::ui::overlays::transfer`).
    Transfer,
    /// What the satellite receiver reports (`crate::ui::screens::gps`).
    Gps,
    /// Pairing a new device over Bluetooth (`crate::ui::screens::bluetooth::pair`).
    Pair,
    /// The paired devices, to look at and to remove (`crate::ui::screens::bluetooth::devices`).
    Devices,
    /// The search for headphones (`crate::ui::screens::bluetooth::headphones`).
    Search,
    /// The music player (`crate::ui::screens::music`).
    Music,
    /// A phone call (`crate::ui::overlays::call`); it comes up by itself.
    Call,
    /// The day's activity (`crate::ui::screens::activity`).
    Activity,
}
