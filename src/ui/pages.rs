//! The pages the screen can show, and which gesture leads from which
//! page to which. What the stock app does is in docs/hardware-plan.md,
//! 3.1.

use crate::ui::motion::Motion;
use crate::ui::gestures::Direction;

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

/// How many frames the pages have between them (`Page::frames`).
pub const FRAMES: usize = 9;

impl Page {
    /// A number for each page, from 0, for tables with an entry a page.
    pub const COUNT: usize = 20;
    pub fn index(self) -> usize {
        match self {
            Page::Face => 0,
            Page::Status => 1,
            Page::Above => 2,
            Page::Below => 3,
            Page::Faces => 4,
            Page::Cards => 5,
            Page::Power => 6,
            Page::Picker => 7,
            Page::Launcher => 8,
            Page::Settings => 9,
            Page::Compass => 10,
            Page::Sounds => 11,
            Page::Transfer => 12,
            Page::Gps => 13,
            Page::Pair => 14,
            Page::Devices => 15,
            Page::Search => 16,
            Page::Music => 17,
            Page::Call => 18,
            Page::Activity => 19,
        }
    }

    /// The frames that are this page's own: the first one's number and
    /// how many. Every page keeps its picture, so that it is there when
    /// the page is wanted again. A page whose picture changes while it
    /// is shown has two frames, to draw into the one that is not on the
    /// screen; a page that always looks the same has one, and so has
    /// the power page, which changes only on a tap: its frame is drawn
    /// into between two pictures, and the panel shows what it was sent
    /// until the next one. The same goes for the page a time is set on.
    /// The two pages opened by a long press, the page a time is set on
    /// and the settings app share a frame: only one of them can be on the screen, and
    /// whichever is opened is drawn afresh (`shared_frame`).
    pub fn frames(self) -> (usize, usize) {
        match self {
            Page::Face => (0, 2),
            Page::Status => (2, 2),
            Page::Above => (4, 1),
            Page::Below => (5, 1),
            Page::Faces => (6, 1),
            Page::Cards => (6, 1),
            Page::Picker => (6, 1),
            Page::Settings => (6, 1),
            Page::Compass => (6, 1),
            Page::Sounds => (6, 1),
            Page::Transfer => (6, 1),
            Page::Gps => (6, 1),
            Page::Pair => (6, 1),
            Page::Devices => (6, 1),
            Page::Search => (6, 1),
            Page::Music => (6, 1),
            Page::Call => (6, 1),
            Page::Activity => (6, 1),
            Page::Launcher => (7, 1),
            Page::Power => (8, 1),
        }
    }
}

impl Page {
    /// True for a page whose frame another page uses too: its picture
    /// may be gone when it is opened.
    pub fn shared_frame(self) -> bool {
        matches!(self, Page::Faces | Page::Cards | Page::Picker | Page::Settings | Page::Compass | Page::Sounds | Page::Transfer | Page::Gps | Page::Pair | Page::Devices | Page::Search | Page::Music | Page::Call | Page::Activity)
    }
}

/// Where a drag that starts off in `direction` on `page` leads, and how
/// the picture moves on the way there. `None` if nothing lies that way.
pub fn drag(page: Page, direction: Direction) -> Option<(Page, Motion)> {
    Some(match (page, direction) {
        (Page::Face, Direction::Left) => (Page::Launcher, Motion::Pages { leftwards: true }),
        (Page::Launcher, Direction::Right) => (Page::Face, Motion::Pages { leftwards: false }),
        (Page::Face, Direction::Down) => (Page::Above, Motion::PanelIn { from_top: true }),
        (Page::Face, Direction::Up) => (Page::Below, Motion::PanelIn { from_top: false }),
        (Page::Above, Direction::Up) => (Page::Face, Motion::PanelOut { to_top: true }),
        (Page::Below, Direction::Down) => (Page::Face, Motion::PanelOut { to_top: false }),
        // The first and the last of the pages side by side: nothing lies
        // further out, the page only gives.
        (Page::Face, Direction::Right) => (Page::Face, Motion::Give { leftwards: false }),
        (Page::Launcher, Direction::Left) => (Page::Launcher, Motion::Give { leftwards: true }),
        _ => return None,
    })
}

/// The page a long press on `page` opens, if any.
pub fn long_press(page: Page) -> Option<Page> {
    match page {
        Page::Face => Some(Page::Faces),
        Page::Status => Some(Page::Cards),
        _ => None,
    }
}

/// The page a tap on `page` leads to, if any: the pages a long press
/// opened are left by a tap, back to where they were opened from.
pub fn tap(page: Page) -> Option<Page> {
    match page {
        Page::Faces => Some(Page::Face),
        Page::Cards => Some(Page::Status),
        _ => None,
    }
}
