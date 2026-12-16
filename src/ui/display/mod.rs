//! The display task and what it keeps: which page is shown, the frames,
//! the light, and one of every screen (`ui::screens`). The screens hold
//! their own state and logic; here is what lies between them and the
//! hardware. In parts: `task` (the loop), `input`, `wishes`, `picture`,
//! `lighting`.

mod auto_brightness;
mod changes;
mod input;
mod lighting;
mod picture;
mod task;
mod wishes;

pub(crate) use task::display_task;

use core::fmt::Write;

use embassy_time::{Duration, Instant, Timer};

use crate::bus::shared;
use crate::logic::readings::{Readings, WristGesture};
use crate::drivers::{panel, touch};
use crate::log::Log;
use auto_brightness::AutoBrightness;
use changes::ChangeLists;
use crate::logic::action::Action;
use crate::logic::date_time::DateTime;
use crate::logic::touch::TouchEvent;
use crate::ui::gestures::{Gesture, Gestures};
use crate::ui::motion::Motion;
use crate::ui::pages::Page;
use crate::ui::screen::{Body, CallWish, DeviceWish, Links, Message, Player, PlayerWish, Screen, SearchWish, Told, Track, Wish};
use crate::logic::settings::{self, Settings};
use crate::ui::dialogs::picker;
use crate::ui::overlays::{call, transfer};
use crate::ui::pages;
use crate::ui::screens::bluetooth::{devices, headphones, pair};
use crate::ui::screens::{self, activity, alerts, compass, face, gps, launcher, music, placeholders, power, quick, sounds, status};

// The pages share out exactly the frames the panel has.
const _: () = assert!(pages::FRAMES == panel::FRAMES);

/// Fixed brightness steps (panel values). The lower button goes from
/// automatic through these and back to automatic.
const BRIGHTNESS: [u8; 4] = [0x20, 0x60, 0x85, 0xFF];
/// What the stock app's panel set-up leaves the brightness at.
const START_BRIGHTNESS: u8 = 0x85;
/// Automatic brightness moves the panel by at most `FADE_STEP` every
/// `FADE_INTERVAL`: from darkest to brightest in about two seconds.
const FADE_STEP: u8 = 4;
const FADE_INTERVAL: Duration = Duration::from_millis(30);

/// How long the display stays lit on the GPS page without a finger or
/// a button: long enough for a first position without help, which takes
/// minutes, and an end to it if the page was forgotten.
const GPS_LIT: Duration = Duration::from_secs(15 * 60);

/// How long the display stays lit on the pairing page without a finger
/// or a button, which is also how long the watch can be found.
const PAIR_LIT: Duration = Duration::from_secs(2 * 60);

/// How long the receiver runs at most after its page was opened, lit or
/// dark; after that the page says so and has to be opened again.
const GPS_RUNS: Duration = Duration::from_secs(15 * 60);

/// How long the display stays lit on the compass page without a finger
/// or a button.
const COMPASS_LIT: Duration = Duration::from_secs(300);

/// How long a "not on the wrist" report has to stand, with the display on,
/// before the status screen shows it.
const NOT_WORN_HOLD: Duration = Duration::from_secs(3);

/// The wear state as the status screen shows it.
///
/// The Apollo's report is taken as it is everywhere else. On the screen a
/// "not on the wrist" is held back for a moment, because of how the
/// Apollo's check behaves (measured): while the arm hangs down, its
/// infrared check loses the skin and it reports "not on the wrist"; about
/// 1.5 s after the arm is raised it finds the skin again. Without the hold
/// the display, switched on by that same raise, would always come up
/// reading "not worn".
struct WearView {
    /// The Apollo's latest report and when the display side first saw it.
    reported: Option<bool>,
    since: Instant,
    shown: Option<bool>,
}

impl WearView {
    fn new() -> Self {
        Self { reported: None, since: Instant::now(), shown: None }
    }

    /// The state to show, given the Apollo's report and since when the
    /// display has been on.
    fn update(&mut self, reported: Option<bool>, display_on_since: Instant) -> Option<bool> {
        if reported != self.reported {
            self.reported = reported;
            self.since = Instant::now();
        }
        match reported {
            Some(false) => {
                // Counted from the report or from the display coming on,
                // whichever is later.
                let standing = self.since.max(display_on_since).elapsed();
                if self.shown.is_none() || standing >= NOT_WORN_HOLD {
                    self.shown = Some(false);
                }
            }
            other => self.shown = other,
        }
        self.shown
    }
}

/// How long the display task waits for news while the display is dark.
/// Long, so that it does not end a stop for nothing: news ends the wait.
const DARK_WAIT: Duration = Duration::from_secs(10);

// One brightness for each step the settings know.
const _: () = assert!(settings::LEVELS as usize == BRIGHTNESS.len());

/// How often the watch face is told the time, so that it shows a new
/// second soon after the clock has it: about 15 times a second.
const FACE_PERIOD: Duration = Duration::from_millis(66);

/// The processor's cycle counter, for timing short stretches of code.
fn cycles() -> u32 {
    cortex_m::peripheral::DWT::cycle_count()
}

/// Cycles since `*since`, which is moved on to now.
fn lap(since: &mut u32) -> u64 {
    let now = cycles();
    let passed = now.wrapping_sub(*since);
    *since = now;
    passed as u64
}

/// Switch the cycle counter on.
fn start_cycle_counter() {
    // Safety: only these two debug registers are touched, and nothing else
    // in this firmware uses them.
    let mut core = unsafe { cortex_m::Peripherals::steal() };
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
}

/// Pictures a change of page takes when it runs the whole width by
/// itself; a shorter run takes fewer in proportion.
const SLIDE_STEPS: usize = 14;

/// A change of page under way: one page moves out, the other follows in.
/// Kept small on purpose: it is passed about by value.
#[derive(Clone, Copy)]
struct Pull {
    /// The page being left, and the one being pulled in (the same page
    /// if it only gives).
    from: Page,
    target: Page,
    motion: Motion,
    /// How far the picture should be moved, in pixels: where the finger is.
    wanted: usize,
    /// How far they were moved in the last picture; `None` until the two
    /// pages' pictures have been made.
    shown: Option<usize>,
    /// The finger has let go: finish the change, or let it fall back.
    release: Option<bool>,
    began: Instant,
    /// How long keeping the old picture and drawing the new page took.
    prepared: Duration,
    /// Pictures presented while the finger was down.
    pictures: u32,
    /// No blitter error and no missed pulse so far.
    good: bool,
    /// `Panel::starved_ever` when the change began.
    starved: u32,
}

/// What the screen keeps track of to redraw only what changes: several
/// kilobytes of rectangles and keys.
///
/// It lives in memory of its own, not inside `Screen`, because `Screen` is
/// handed about by value while the firmware starts, and every such
/// hand-over needs room for the whole of it on the stack. With these
/// tables inside it, the function that starts the firmware needed 54 KB
/// of the 64 KB stack for itself, and the first page pull ran out of it.
///
/// Every page has frames of its own (`Page::frames`) and keeps its
/// picture while another page is shown. So everything here that says
/// what is in a page's frames stays valid while the page is away, and
/// coming back to a page means drawing only what changed meanwhile.
struct Tracking {
    /// The watch face (`ui::screens::face`): here for its tables, which say what
    /// each of its elements showed and where.
    face: face::Face,
    /// The status page (`ui::screens::status`): here for its lines.
    status: status::StatusScreen,
    /// For every page (`Page::index`): what has changed on its picture
    /// since each of its frames was drawn. At first that is everything.
    changes: [ChangeLists; Page::COUNT],
    /// For every page: which of its frames holds its latest picture
    /// (0 or 1; always 0 for a page with one frame).
    front: [usize; Page::COUNT],
}

impl Tracking {
    /// The one there is. It has its start values from the outset, in
    /// memory of its own: built while the firmware runs it would pass
    /// over the stack, all of it, and it is some 30 KB.
    fn take() -> &'static mut Self {
        static TAKEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
        static mut THE_ONE: Tracking = Tracking::new();
        assert!(!TAKEN.swap(true, core::sync::atomic::Ordering::Relaxed), "one screen");
        // Handed out once only (checked above), so nothing else refers
        // to it.
        unsafe { &mut *core::ptr::addr_of_mut!(THE_ONE) }
    }

    const fn new() -> Self {
        Self {
            face: face::Face::new(),
            status: status::StatusScreen::new(),
            changes: [const { ChangeLists::new() }; Page::COUNT],
            front: [0; Page::COUNT],
        }
    }
}

/// Which of the settings' times the page for setting a time is open for;
/// the second of a pair carries the first, already set.
#[derive(Clone, Copy)]
enum PickFor {
    QuietFrom,
    QuietTo(u16),
    MoveFrom,
    MoveTo(u16),
    /// The wearer's year of birth, weight and height.
    Born,
    Weight,
    Height,
}

/// What the display calls of the system by itself, handed in at the
/// start.
pub(crate) struct Calls {
    /// The local time; `None` if the clock is not set.
    pub(crate) clock: fn() -> Option<DateTime>,
    /// The two ways out on the power page. Not asked of the main task:
    /// they have to be there if that one hangs. `to_stock` comes back
    /// only if it could not be done.
    pub(crate) restart: fn(&mut Log) -> !,
    pub(crate) to_stock: fn(&mut Log),
}

/// The panel and what is currently shown on it.
pub(crate) struct Display {
    panel: panel::Panel,
    calls: Calls,
    visible: bool,
    /// What the user has set (`settings`): the brightness, the time until
    /// the display goes dark, whether raising the wrist lights it.
    settings: Settings,
    /// The quick settings: the panel pulled down over the watch face.
    quick: quick::Quick,
    auto: AutoBrightness,
    /// What the panel is set to now.
    level: u8,
    /// The last level written to the log.
    level_logged: u8,
    faded_at: Instant,
    /// Since when the display has been on.
    visible_since: Instant,
    /// When a finger or a button was last used.
    active_at: Instant,
    wear: WearView,
    /// What the alerts page lists.
    alerts: alerts::Alerts,
    /// The launcher, and whether the page shown was opened from it: the
    /// button then leads back to it.
    launcher: launcher::Launcher,
    from_launcher: bool,
    /// The launcher's pictures since it was last told in the log: how
    /// many, and the shortest and the longest time one took to draw, in
    /// microseconds.
    launcher_drawn: (u32, u32, u32),
    /// The sound the sounds page shows as playing.
    sounds: sounds::Sounds,
    /// What the GPS page shows, and since when the receiver is wanted.
    gps: gps::Position,
    gps_since: Option<Instant>,
    /// What the pairing page shows.
    pair: pair::Pair,
    /// What the page of paired devices shows, which of them, and whether
    /// the question to remove it is up.
    devices: devices::Devices,
    /// What the search for headphones shows, and the number of the
    /// list it was made from.
    search: headphones::Search,
    /// The music player's screen.
    music: music::Music,
    /// The phone call the call page shows, and the page it came up
    /// over, to go back to.
    call: call::Call,
    /// The call the display last saw, by which it brings the call's
    /// screen up and takes it away again.
    call_now: Option<call::View>,
    transfer_screen: transfer::TransferScreen,
    call_back: Page,
    /// The Bluetooth transfer the transfer page shows.
    transfer: Option<(crate::logic::transfer::Transfer, u8)>,
    compass: compass::Compass,
    activity: activity::Activity,
    /// The page for setting a time, while it is open, and what for; and
    /// the page it was opened from, to go back to.
    picker: Option<(picker::Picker, PickFor)>,
    picker_from: Page,
    /// How far the settings app's list is moved.
    list: screens::settings::List,
    /// Which page is shown.
    page: Page,
    /// The frame the panel was sent last, whole; `None` before the first
    /// picture.
    on_screen: Option<usize>,
    power: power::Power,
    /// What the power screen asked for, to be done by `display_task` on
    /// its next pass.
    power_do: Option<power::Choice>,
    /// A change of page under the finger or running out by itself.
    pull: Option<Pull>,
    /// The bulky part of what the screen keeps track of (see `Tracking`).
    t: &'static mut Tracking,
    /// When the watch face is next told the time.
    face_told_next: Instant,
    /// The count of `bus::bluetooth::TONE` at the last end of a sound
    /// to headphones that is not to be shown: another page was shown
    /// since.
    tone_end_seen: u32,
    /// Diagnosis: pictures drawn, time spent drawing and pixels repainted
    /// since the last log line, and when the next line is due.
    pictures: u32,
    drawing_us: u64,
    drawing_max_us: u64,
    pixels: u64,
    /// Rectangles repainted (watch face).
    areas: u32,
    /// Processor cycles spent on the watch face: finding what changed,
    /// and drawing it.
    stages: [u64; 2],
    stats_due: u64,
    /// The picture has changed since it was last sent to the panel.
    changed: bool,
    /// Uptime second the screen was last drawn for.
    drawn_for: Option<u64>,
    refresh_logged: bool,
}

impl Display {
    pub(crate) fn new(panel: panel::Panel, calls: Calls) -> Self {
        start_cycle_counter();
        Self {
            panel,
            calls,
            visible: true,
            settings: shared::settings(),
            quick: quick::Quick::new(shared::settings()),
            auto: AutoBrightness::new(START_BRIGHTNESS),
            level: START_BRIGHTNESS,
            level_logged: START_BRIGHTNESS,
            faded_at: Instant::now(),
            visible_since: Instant::now(),
            active_at: Instant::now(),
            wear: WearView::new(),
            alerts: alerts::Alerts::new(),
            launcher: launcher::Launcher::new(shared::settings().recent),
            from_launcher: false,
            launcher_drawn: (0, u32::MAX, 0),
            sounds: sounds::Sounds::new(),
            gps: gps::Position::new(),
            gps_since: None,
            pair: pair::Pair::new(),
            devices: devices::Devices::new(),
            search: headphones::Search::new(),
            music: music::Music::new(),
            call: call::Call::new(),
            call_now: None,
            transfer_screen: transfer::TransferScreen::new(),
            call_back: Page::Face,
            transfer: None,
            compass: compass::Compass::new(),
            activity: activity::Activity::new(),
            picker: None,
            picker_from: Page::Above,
            list: screens::settings::List::new(shared::settings()),
            page: Page::Face,
            on_screen: None,
            power: power::Power::new(),
            power_do: None,
            pull: None,
            t: Tracking::take(),
            face_told_next: Instant::now(),
            tone_end_seen: 0,
            pictures: 0,
            drawing_us: 0,
            drawing_max_us: 0,
            pixels: 0,
            areas: 0,
            stages: [0; 2],
            stats_due: 30,
            changed: false,
            drawn_for: None,
            refresh_logged: false,
        }
    }

    /// The frame with `page`'s latest picture.
    fn front_frame(&self, page: Page) -> usize {
        page.frames().0 + self.t.front[page.index()]
    }

    /// Which of `page`'s frames to draw its next picture into, as 0 or
    /// 1: the one that is not its latest, if it has two.
    fn back_slot(&self, page: Page) -> usize {
        match page.frames().1 {
            2 => 1 - self.t.front[page.index()],
            _ => 0,
        }
    }
}

/// Tell a screen something, and take what that changed on its picture
/// into `lists`, the list of what is to be repainted of it. True if
/// anything changed.
fn tell<S: Screen>(screen: &mut S, told: Told, lists: &mut ChangeLists) -> bool {
    say(screen, Message::Told(told), lists).1
}

/// Give a screen a message, and take what that changed on its picture
/// into `lists`. Returns what the screen asks for, and whether anything
/// changed.
fn say<S: Screen>(screen: &mut S, message: Message, lists: &mut ChangeLists) -> (Option<Wish>, bool) {
    let wish = screen.on(message);
    let mut any = false;
    screen.changed(&mut |part| {
        lists.add(part);
        any = true;
    });
    (wish, any)
}

/// Repaint what has changed of `screen`, whose page is `page`, in that
/// page's frame `back`, which holds its latest picture afterwards.
/// Returns how many pixels were repainted, or `None` if nothing had
/// changed.
fn repaint<S: Screen>(panel: &mut panel::Panel, t: &mut Tracking, screen: &S, page: Page, back: usize) -> Option<u32> {
    let changes = t.changes[page.index()].take(back);
    if changes.is_empty() {
        return None;
    }
    let mut canvas = panel.canvas(page.frames().0 + back);
    for area in changes.rects(face::whole()) {
        canvas.clip_to(&area);
        screen.draw(&mut canvas, &area);
    }
    t.front[page.index()] = back;
    Some(changes.area(face::whole()))
}
