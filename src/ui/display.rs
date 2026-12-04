//! The display side as it came out of the old `app.rs`: every screen's
//! state and logic in one struct (`Screen`), and the task that reads the
//! touch controller and draws. To be taken apart screen by screen
//! (`docs/system-design.md`, section 10).

use core::fmt::Write;

use embassy_time::{Duration, Instant, Timer};

use crate::boot::{ticket, watchdog};
use crate::bus::shared;
use crate::drivers::apollo::messages::{Readings, WristGesture};
use crate::drivers::{panel, touch};
use crate::log::Log;
use crate::logic::brightness::AutoBrightness;
use crate::logic::damage::Damage;
use crate::services::clock;
use crate::ui::controls::Action;
use crate::ui::gestures::{Gesture, Gestures};
use crate::ui::motion::Motion;
use crate::ui::pages::Page;
use crate::ui::settings::Settings;
use crate::ui::{activity, alerts, call, compass, confirm, devices, face, gps, launcher, menu, music, pages, pair, panels, picker, power, search, settings, sounds, status, theme, transfer};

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

/// How often the watch face is looked at for something that moved: about
/// 15 times a second.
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
    /// `dsi::starved_ever` when the change began.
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
    /// What every element of the watch face showed when it was last
    /// looked at (`face::key`).
    face_keys: [Option<u32>; face::ELEMENTS],
    /// Where every element of the watch face was when it was last drawn.
    face_rects: [embedded_graphics::primitives::Rectangle; face::ELEMENTS],
    /// The lines of the status page as they were last composed.
    lines: Option<[status::Line; status::LINES]>,
    /// For every page (`Page::index`): what has changed on its picture
    /// since each of its frames was drawn. At first that is everything.
    damage: [Damage; Page::COUNT],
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
            face_keys: [None; face::ELEMENTS],
            face_rects: [embedded_graphics::primitives::Rectangle::zero(); face::ELEMENTS],
            lines: None,
            damage: [const { Damage::new() }; Page::COUNT],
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

/// The panel and what is currently shown on it.
pub(crate) struct Screen {
    panel: panel::Panel,
    visible: bool,
    /// What the user has set (`settings`): the brightness, the time until
    /// the display goes dark, whether raising the wrist lights it.
    settings: Settings,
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
    sound_shown: Option<usize>,
    /// What the GPS page shows, and since when the receiver is wanted.
    gps: gps::View,
    gps_since: Option<Instant>,
    /// What the pairing page shows.
    pair: pair::View,
    /// What the page of paired devices shows, which of them, and whether
    /// the question to remove it is up.
    devices: devices::View,
    /// What the search for headphones shows, and the number of the
    /// list it was made from.
    search: search::View,
    /// What the music player's page shows, and the number of the list
    /// its rows were made from.
    music: music::View,
    music_changes: u8,
    /// The track the question whether to delete it is about.
    music_asking: Option<usize>,
    search_changes: u8,
    device: usize,
    device_asking: bool,
    /// The phone call the call page shows, and the page it came up
    /// over, to go back to.
    call: Option<call::View>,
    call_back: Page,
    /// The Bluetooth transfer the transfer page shows.
    transfer: Option<(crate::logic::transfer::Transfer, u8)>,
    /// The compass's report as the compass page shows it, and when it
    /// was last taken over.
    compass: Option<compass::View>,
    /// What the activity page shows.
    activity: activity::View,
    /// The heading the dial has got to on its way after the reports, and
    /// when it was last carried on.
    compass_heading: f32,
    compass_at: Instant,
    /// The page for setting a time, while it is open, and what for; and
    /// the page it was opened from, to go back to.
    picker: Option<(picker::Picker, PickFor)>,
    picker_from: Page,
    /// How far the settings app's list is moved.
    scroll: menu::Scroll,
    /// Which page is shown.
    page: Page,
    /// The frame the panel was sent last, whole; `None` before the first
    /// picture.
    on_screen: Option<usize>,
    /// The power page: the row tapped once, the row tapped twice (to be
    /// done by `display_task`), and whether a restart comes back here.
    power_chosen: Option<power::Choice>,
    power_do: Option<power::Choice>,
    stays: bool,
    /// A change of page under the finger or running out by itself.
    pull: Option<Pull>,
    /// The bulky part of what the screen keeps track of (see `Tracking`).
    t: &'static mut Tracking,
    /// When the watch face is next looked at.
    next_frame: Instant,
    /// The second the clock showed last, and when it was seen to begin.
    clock_second: Option<u8>,
    second_began: Instant,
    /// Diagnosis: pictures drawn, time spent drawing and pixels repainted
    /// since the last log line, and when the next line is due.
    pictures: u32,
    drawing_us: u64,
    drawing_max_us: u64,
    pixels: u64,
    /// Rectangles repainted and elements drawn into them (watch face).
    areas: u32,
    draws: u32,
    /// Processor cycles spent in each stage of drawing the watch face.
    stages: [u64; 9],
    stats_due: u64,
    /// The picture has changed since it was last sent to the panel.
    changed: bool,
    /// Uptime second the screen was last drawn for.
    drawn_for: Option<u64>,
    refresh_logged: bool,
}

impl Screen {
    pub(crate) fn new(panel: panel::Panel) -> Self {
        start_cycle_counter();
        Self {
            panel,
            visible: true,
            settings: shared::settings(),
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
            sound_shown: None,
            gps: gps::View { report: None, seconds: 0, stopped: false },
            gps_since: None,
            pair: pair::View { state: pair::State::Starting, suffix: [0; 4] },
            devices: devices::View { count: 0, index: 0, kind: 0, address: [0; 6], serial: false, asking: false, unsaved: false, name: [0; 32], name_len: 0, audio: devices::Audio::None },
            search: search::View { state: search::State::Starting, list: crate::logic::inquiry::List::new(), chosen: crate::logic::inquiry::Found::NONE, kept: search::Kept::Unknown, sound: search::Sound::None },
            search_changes: 0,
            music: music::View { state: music::State::Stopped, count: 0, current: 0, percent: 0, first: 0, rows: [music::Row::NONE; music::ROWS], asking: None, volume: 0, volumes: settings::VOLUMES },
            music_changes: 0,
            music_asking: None,
            call: None,
            call_back: Page::Face,
            device: 0,
            device_asking: false,
            transfer: None,
            compass: None,
            activity: activity::View { day: None, step_goal: 0, past: [None; 7] },
            compass_heading: 0.0,
            compass_at: Instant::now(),
            picker: None,
            picker_from: Page::Above,
            scroll: menu::Scroll::new(menu::window(), menu::longest(), 0),
            page: Page::Face,
            on_screen: None,
            power_chosen: None,
            power_do: None,
            stays: false,
            pull: None,
            t: Tracking::take(),
            next_frame: Instant::now(),
            clock_second: None,
            second_began: Instant::now(),
            pictures: 0,
            drawing_us: 0,
            drawing_max_us: 0,
            pixels: 0,
            areas: 0,
            draws: 0,
            stages: [0; 9],
            stats_due: 30,
            changed: false,
            drawn_for: None,
            refresh_logged: false,
        }
    }

    /// Do what a press of a button stands for (`controls::Bindings`).
    async fn act(&mut self, action: Action, log: &mut Log) {
        self.active_at = Instant::now();

        let taken = match action {
            Action::HomeOrSleep => {
                if self.visible && self.page != Page::Face {
                    // Lit, on another page: back to the launcher if the
                    // page was opened from it, to the watch face otherwise.
                    self.pull = None;
                    let back = if self.from_launcher && self.page != Page::Launcher { Page::Launcher } else { Page::Face };
                    self.go_to(back, log);
                    true
                } else {
                    self.visible = !self.visible;
                    self.visible_since = Instant::now();
                    let _ = writeln!(log.stamp(), "display: {}", if self.visible { "shown" } else { "blanked" });
                    self.panel_visible(self.visible, log).await
                }
            }
            Action::PowerMenu => {
                self.open(Page::Power, log).await
            }
            Action::Open(page) => {
                // On that page already: back to the watch face.
                let page = if self.visible && self.page == page { Page::Face } else { page };
                self.open(page, log).await
            }
            Action::StepBrightness => {
                self.set(settings::Tap::NextBrightness, log);
                true // `fade` takes it from here
            }
            // Done by the main task, never sent here.
            Action::Nothing | Action::ToggleHeartRate | Action::Restart => true,
        };
        if !taken {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None; // show the change at once
    }

    /// Something for the wearer: it goes on the alerts page, and with
    /// `show` that page is brought up, lighting the display if it is dark.
    async fn alert(&mut self, alert: alerts::Alert, show: bool, log: &mut Log) {
        let _ = writeln!(log.stamp(), "alert: {:?}{}", alert.kind, if show { "" } else { ", not shown: quiet hours" });
        self.alerts.add(alert);
        self.t.damage[Page::Below.index()].add(face::whole());
        self.changed = true;
        if show {
            self.active_at = Instant::now();
            if !self.open(Page::Below, log).await {
                let _ = writeln!(log.stamp(), "display: the panel did not take the command");
            }
            self.drawn_for = None;
        }
    }

    /// Something happened that is worth a look: a dark display comes on
    /// with the face, a lit one stays as it is and lit for its full time.
    async fn wake(&mut self, why: &str, log: &mut Log) {
        let _ = writeln!(log.stamp(), "display: woken by {}", why);
        self.active_at = Instant::now();
        if !self.visible {
            if !self.open(Page::Face, log).await {
                let _ = writeln!(log.stamp(), "display: the panel did not take the command");
            }
            self.drawn_for = None;
        }
    }

    /// Show `page`, lighting the display if it is dark. False if the
    /// panel did not take the command to light up.
    async fn open(&mut self, page: Page, log: &mut Log) -> bool {
        self.pull = None;
        self.go_to(page, log);
        if self.visible {
            return true;
        }
        self.visible = true;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: shown");
        self.panel_visible(true, log).await
    }

    /// React to a wrist gesture from the Apollo: raising the wrist shows
    /// a blanked display, lowering it blanks a lit one, however it was
    /// lit, except on the pairing page, a question and a transfer. With
    /// the setting off neither does anything.
    /// Returns true if the display changed.
    async fn gesture(&mut self, gesture: WristGesture, log: &mut Log) -> bool {
        let show = match gesture {
            WristGesture::Raised if !self.visible && self.settings.raise_to_wake => true,
            // What is to be seen through stays: the pairing page, the
            // search for headphones, a question, a transfer.
            WristGesture::Lowered if self.visible && self.settings.raise_to_wake && !matches!(self.page, Page::Pair | Page::Search | Page::Transfer) => false,
            _ => return false,
        };
        self.visible = show;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: {} by wrist gesture", if show { "shown" } else { "blanked" });
        if !self.panel_visible(show, log).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None;
        true
    }

    /// Switch the panel off or on (`Panel::set_visible`). A panel coming
    /// on has lost its picture: the page's frame is sent again by the
    /// next `update`.
    async fn panel_visible(&mut self, visible: bool, log: &mut Log) -> bool {
        if visible {
            self.on_screen = None;
        }
        self.panel.set_visible(visible, log).await
    }

    /// The display's switch-off timer: dark after the time set
    /// (`Settings::display_off_s`) without a finger or a button, counted from the display coming on
    /// if that was later. Not while a page is under the finger.
    async fn idle(&mut self, log: &mut Log) {
        // The compass is looked at without touching it: there the display
        // stays on, for `COMPASS_LIT` at most in case it was forgotten.
        let timeout = match self.page {
            Page::Compass => COMPASS_LIT,
            // A first position takes minutes, to be watched without
            // touching.
            Page::Gps => GPS_LIT,
            // As long as the watch is to be found by new devices.
            Page::Pair | Page::Search => PAIR_LIT,
            _ => Duration::from_secs(self.settings.display_off_s as u64),
        };
        if !self.visible || self.pull.is_some() || self.visible_since.max(self.active_at).elapsed() < timeout {
            return;
        }
        self.visible = false;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: blanked after {} s without a finger or a button", timeout.as_secs());
        if !self.panel_visible(false, log).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None;
    }

    /// A hand covers the glass: blank the display, as the stock app does
    /// on the touch controller's "large object" (its routine `0x8033DB0`,
    /// which logs "cover off" and suspends the display). Stock does this
    /// once each time the display has been lit, and with one of its
    /// settings on only on one particular screen; that setting was not
    /// read further and is not kept here.
    async fn covered(&mut self, log: &mut Log) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: blanked by a covering hand");
        if !self.panel_visible(false, log).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None;
    }

    /// The finger no longer counts: a move it had begun goes back.
    fn let_go(&mut self) {
        if let Some(pull) = self.pull.as_mut() {
            pull.release.get_or_insert(false);
        }
    }

    /// React to what the finger did.
    ///
    /// Dragging sideways pulls the next page in: to the left on the watch
    /// face brings the status page, to the right on the status page
    /// brings the face back. Dragging down on the watch face pulls a
    /// panel in over it from the top edge, dragging up one from the
    /// bottom edge; each panel is pushed back out the way it came. The
    /// picture follows the finger; letting go far enough or with a flick
    /// (`Motion::finishes`) finishes the change, anything less lets it
    /// fall back. Where no page lies sideways (to the right on the face,
    /// to the left on the status page) the page gives `motion::GIVE`
    /// pixels and goes back. All of that is laid down in `pages::drag`.
    /// A long press on the face or the status page opens a page of its
    /// own, which a tap leaves again.
    fn touch_gesture(&mut self, gesture: Gesture, log: &mut Log) {
        match gesture {
            // The page for setting a time and the settings list follow
            // the finger themselves (`touch_raw`); only taps reach them
            // as gestures.
            Gesture::DragStart { .. } | Gesture::Drag { .. } | Gesture::DragEnd { .. } if matches!(self.page, Page::Picker | Page::Settings) => {}
            Gesture::DragStart { direction, dx, dy, .. } if self.pull.is_none() => {
                let Some((target, motion)) = pages::drag(self.page, direction) else {
                    let _ = writeln!(log.stamp(), "touch: drag {:?}, nothing there", direction);
                    return;
                };
                self.pull = Some(Pull {
                    from: self.page,
                    target,
                    motion,
                    wanted: motion.along(dx, dy).clamp(0, motion.extent() as i32) as usize,
                    shown: None,
                    release: None,
                    began: Instant::now(),
                    prepared: Duration::from_ticks(0),
                    pictures: 0,
                    good: true,
                    starved: crate::hal::dsi::starved_ever(),
                });
            }
            Gesture::Drag { dx, dy } => {
                if let Some(pull) = self.pull.as_mut() {
                    pull.wanted = pull.motion.along(dx, dy).clamp(0, pull.motion.extent() as i32) as usize;
                }
            }
            Gesture::DragEnd { dx, dy, speed_x, speed_y } => {
                if let Some(pull) = self.pull.as_mut() {
                    let (travel, speed) = (pull.motion.along(dx, dy), pull.motion.along(speed_x, speed_y));
                    pull.wanted = travel.clamp(0, pull.motion.extent() as i32) as usize;
                    pull.release = Some(pull.motion.finishes(travel, speed));
                    let _ = writeln!(log.stamp(), "touch: let go after {} px at {} px/s", travel, speed);
                } else {
                    let _ = writeln!(log.stamp(), "touch: drag ended {}, {} from its start", dx, dy);
                }
            }
            Gesture::Tap { x, y } => {
                let _ = writeln!(log.stamp(), "touch: tap at {}, {}", x, y);
                if self.page == Page::Launcher {
                    if self.pull.is_some() {
                        return;
                    }
                    match self.launcher.tap(x, y) {
                        None => {}
                        Some(app) => {
                            let _ = writeln!(log.stamp(), "launcher: {:?} opened", app);
                            if self.launcher.opened(app) {
                                // The shelf changed: it is kept in the
                                // settings file.
                                self.settings.recent = self.launcher.recent();
                                shared::change_settings(self.settings);
                                self.t.damage[Page::Launcher.index()].add(face::whole());
                            }
                            let page = match app {
                                launcher::App::Settings => Page::Settings,
                                launcher::App::Alerts => Page::Below,
                                launcher::App::Status => Page::Status,
                                launcher::App::Activity => Page::Activity,
                                launcher::App::Compass => Page::Compass,
                                launcher::App::Gps => Page::Gps,
                                launcher::App::Sound => Page::Sounds,
                                launcher::App::Music => {
                                    // Files may have come since it was last open.
                                    crate::services::music::rescan();
                                    Page::Music
                                }
                                launcher::App::Power => Page::Power,
                            };
                            self.go_to(page, log);
                            self.from_launcher = true;
                        }
                    }
                    // The tap is used up: it is not also a tap on the
                    // page it opened.
                    return;
                }
                if let (Some(page), None) = (pages::tap(self.page), self.pull) {
                    self.go_to(page, log);
                }
                if self.page == Page::Above && self.pull.is_none() {
                    match settings::tap_at(x, y) {
                        Some(settings::Tap::PickQuietTime) => self.pick(PickFor::QuietFrom, log),
                        Some(settings::Tap::PickMoveTime) => self.pick(PickFor::MoveFrom, log),
                        Some(tap) => self.set(tap, log),
                        None => {}
                    }
                } else if self.page == Page::Transfer {
                    use crate::services::progress;
                    if self.transfer.is_some_and(|(what, _)| what.is_offer()) {
                        if let Some(accept) = confirm::answer_at(x, y) {
                            progress::decide(accept);
                        }
                    } else if transfer::cancel_at(x, y) {
                        let _ = writeln!(log.stamp(), "transfer: ended by a tap on the watch");
                        progress::cancel();
                    }
                } else if self.page == Page::Call {
                    match self.call.and_then(|view| call::tap_at(x, y, &view)) {
                        Some(call::Tap::Accept) => {
                            let _ = writeln!(log.stamp(), "call: answered by a tap");
                            crate::services::calls::answer();
                        }
                        Some(call::Tap::Reject) | Some(call::Tap::HangUp) => {
                            let _ = writeln!(log.stamp(), "call: ended by a tap");
                            crate::services::calls::hang_up();
                        }
                        None => {}
                    }
                } else if self.page == Page::Pair {
                    if pair::devices_at(x, y) {
                        self.device = 0;
                        self.device_asking = false;
                        self.go_to(Page::Devices, log);
                    } else if pair::search_at(x, y) {
                        self.go_to(Page::Search, log);
                    }
                } else if self.page == Page::Music {
                    use crate::services::music::{command, Command};
                    match music::tap_at(x, y, &self.music) {
                        Some(music::Tap::Answer(delete)) => {
                            if let (true, Some(n)) = (delete, self.music_asking) {
                                let _ = writeln!(log.stamp(), "music: deleting track {} was asked for by a tap", n + 1);
                                crate::services::music::delete(n);
                            }
                            self.music_asking = None;
                        }
                        // A tap on the track that plays stops it.
                        Some(music::Tap::Track(n)) if n == self.music.current as usize && matches!(self.music.state, music::State::Starting | music::State::Playing | music::State::Paused) => command(Command::Stop),
                        Some(music::Tap::Track(n)) => command(Command::Play(n)),
                        Some(music::Tap::Previous) => command(Command::Previous),
                        Some(music::Tap::Toggle) => command(Command::Toggle),
                        Some(music::Tap::Next) => command(Command::Next),
                        Some(music::Tap::Quieter) if self.music.volume > 0 => self.set(settings::Tap::Volume(self.music.volume - 1), log),
                        Some(music::Tap::Louder) if self.music.volume + 1 < settings::VOLUMES => self.set(settings::Tap::Volume(self.music.volume + 1), log),
                        Some(music::Tap::Quieter | music::Tap::Louder) => {}
                        None => {}
                    }
                } else if self.page == Page::Search {
                    if search::play_at(x, y, &self.search) {
                        let _ = writeln!(log.stamp(), "search: a sound for the headphones was asked for by a tap");
                        crate::services::tone::play();
                    } else if search::again_at(x, y, &self.search) {
                        crate::services::search::again();
                    } else if let Some(n) = search::device_at(x, y, &self.search) {
                        let _ = writeln!(log.stamp(), "search: place {} of the list was tapped", n + 1);
                        crate::services::search::connect(n);
                    }
                } else if self.page == Page::Devices {
                    match devices::tap_at(x, y, &self.devices) {
                        Some(devices::Tap::Next) => self.device += 1,
                        Some(devices::Tap::Ask) => self.device_asking = true,
                        Some(devices::Tap::Connect) => {
                            let slot = (0..crate::logic::pair_table::SLOTS).filter(|&n| crate::services::pairing::shown(n).is_some()).nth(self.devices.index as usize);
                            if let Some(slot) = slot {
                                let _ = writeln!(log.stamp(), "devices: connecting to the device in slot {} was asked for by a tap", slot);
                                crate::services::search::connect_paired(slot);
                            }
                        }
                        Some(devices::Tap::Disconnect) => {
                            let _ = writeln!(log.stamp(), "devices: ending the audio connection was asked for by a tap");
                            crate::services::search::disconnect();
                        }
                        Some(devices::Tap::Answer(remove)) => {
                            self.device_asking = false;
                            // The main task does it (`services::pairing`).
                            let slot = (0..crate::logic::pair_table::SLOTS).filter(|&n| crate::services::pairing::shown(n).is_some()).nth(self.devices.index as usize);
                            if let (true, Some(slot)) = (remove, slot) {
                                let _ = writeln!(log.stamp(), "devices: removing the device in slot {} was asked for by a tap", slot);
                                crate::services::pairing::request_remove(slot);
                            }
                        }
                        None => {}
                    }
                } else if self.page == Page::Sounds {
                    // The main task plays it, or ends what plays.
                    if let Some(n) = sounds::tap_at(x, y) {
                        shared::request_sound(n);
                    }
                } else if self.page == Page::Settings {
                    match menu::tap_at(x, y, self.scroll.moved()) {
                        Some(menu::Hit::Quick) => self.go_to(Page::Above, log),
                        Some(menu::Hit::Pair) => self.go_to(Page::Pair, log),
                        Some(menu::Hit::Setting(settings::Tap::PickQuietTime)) => self.pick(PickFor::QuietFrom, log),
                        Some(menu::Hit::Setting(settings::Tap::PickMoveTime)) => self.pick(PickFor::MoveFrom, log),
                        Some(menu::Hit::Setting(settings::Tap::PickBorn)) => self.pick(PickFor::Born, log),
                        Some(menu::Hit::Setting(settings::Tap::PickWeight)) => self.pick(PickFor::Weight, log),
                        Some(menu::Hit::Setting(settings::Tap::PickHeight)) => self.pick(PickFor::Height, log),
                        Some(menu::Hit::Setting(tap)) => self.set(tap, log),
                        None => {}
                    }
                } else if self.page == Page::Picker {
                    let outcome = self.picker.as_mut().map_or(picker::Outcome::Nothing, |(picker, _)| picker.tap(x, y));
                    let what = self.picker.as_ref().map(|&(_, what)| what);
                    match (outcome, what) {
                        (picker::Outcome::Stepped, _) => self.wheels_turned(),
                        // The first of a pair leads on to the second.
                        (picker::Outcome::Save(seconds), Some(what)) => {
                            // These are times of day in minutes.
                            let minutes = (seconds / 60) as u16;
                            match what {
                                PickFor::QuietFrom => self.pick(PickFor::QuietTo(minutes), log),
                                PickFor::MoveFrom => self.pick(PickFor::MoveTo(minutes), log),
                                PickFor::QuietTo(from) => {
                                    self.set(settings::Tap::QuietTime((from, minutes)), log);
                                    self.go_to(self.picker_from, log);
                                }
                                PickFor::MoveTo(from) => {
                                    self.set(settings::Tap::MoveTime((from, minutes)), log);
                                    self.go_to(self.picker_from, log);
                                }
                                PickFor::Born | PickFor::Weight | PickFor::Height => {
                                    // For these the page gives the number itself.
                                    let number = Some(seconds as u16);
                                    let body = match what {
                                        PickFor::Born => settings::Body { born: number, ..self.settings.body },
                                        PickFor::Weight => settings::Body { weight_kg: number, ..self.settings.body },
                                        _ => settings::Body { height_cm: number, ..self.settings.body },
                                    };
                                    self.set(settings::Tap::Body(body), log);
                                    self.go_to(self.picker_from, log);
                                }
                            }
                        }
                        (picker::Outcome::Cancel, _) => self.go_to(self.picker_from, log),
                        _ => {}
                    }
                }
                if self.page == Page::Power {
                    // The first tap on a row chooses it, the second
                    // does it; a tap anywhere else takes the choice back.
                    let hit = power::choice_at(x, y);
                    if hit.is_some() && hit == self.power_chosen {
                        self.power_do = hit;
                    } else {
                        self.power_chosen = hit;
                    }
                    self.t.damage[Page::Power.index()].add(face::whole());
                    self.changed = true;
                }
            }
            Gesture::LongPress { x, y } => {
                let _ = writeln!(log.stamp(), "touch: long press at {}, {}", x, y);
                if let (Some(page), None) = (pages::long_press(self.page), self.pull) {
                    self.go_to(page, log);
                } else if self.page == Page::Music && self.music_asking.is_none() {
                    // On a file's name: ask whether to delete it. Not
                    // the one that came with the watch, which stays.
                    if let Some(music::Tap::Track(n)) = music::tap_at(x, y, &self.music) {
                        if crate::services::music::track(n).is_some_and(|track| !track.built_in) {
                            self.music_asking = Some(n);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Open the page for setting a time, for `what`, with the wheels on
    /// the time that is set now.
    fn pick(&mut self, what: PickFor, log: &mut Log) {
        // A number of the wearer's body: one wheel, on what is set or
        // on a usual value.
        let body = self.settings.body;
        let number = match what {
            PickFor::Born => Some(("BORN IN", settings::BORN, body.born, "")),
            PickFor::Weight => Some(("WEIGHT", settings::WEIGHT_KG, body.weight_kg, "KG")),
            PickFor::Height => Some(("HEIGHT", settings::HEIGHT_CM, body.height_cm, "CM")),
            _ => None,
        };
        if let Some((title, (least, most, usual), set, unit)) = number {
            self.picker = Some((picker::Picker::number(title, least as i32, most as i32, set.unwrap_or(usual) as i32, unit), what));
            self.t.damage[Page::Picker.index()].add(face::whole());
            if self.page != Page::Picker {
                self.picker_from = self.page;
                self.go_to(Page::Picker, log);
            }
            self.changed = true;
            return;
        }
        let (title, minutes) = match what {
            PickFor::QuietFrom => ("QUIET FROM", self.settings.quiet_time.0),
            PickFor::QuietTo(_) => ("QUIET UNTIL", self.settings.quiet_time.1),
            PickFor::MoveFrom => ("MOVE ALERT FROM", self.settings.move_time.0),
            PickFor::MoveTo(_) => ("MOVE ALERT UNTIL", self.settings.move_time.1),
            PickFor::Born | PickFor::Weight | PickFor::Height => return,
        };
        self.picker = Some((picker::Picker::new(title, minutes), what));
        self.t.damage[Page::Picker.index()].add(face::whole());
        if self.page != Page::Picker {
            self.picker_from = self.page;
            self.go_to(Page::Picker, log);
        }
        self.changed = true;
    }

    /// Where the finger is, as the touch controller reports it (`None`:
    /// lifted), for the page that follows the finger itself.
    fn touch_raw(&mut self, at: Option<(i32, i32)>) {
        let now_ms = Instant::now().as_millis();
        if self.page == Page::Settings && self.scroll.touch(at, now_ms) {
            self.t.damage[Page::Settings.index()].add(menu::moving_rect());
            self.changed = true;
        }
        // The launcher's list follows the finger unless the finger is
        // pulling the page away to the watch face.
        if self.page == Page::Launcher {
            let moved = if self.pull.is_some() { self.launcher.let_go() } else { self.launcher.touch(at, now_ms) };
            if moved {
                self.t.damage[Page::Launcher.index()].add(face::whole());
                self.changed = true;
            }
        }
        if self.page != Page::Picker {
            return;
        }
        if self.picker.as_mut().is_some_and(|(picker, _)| picker.touch(at, now_ms)) {
            self.wheels_turned();
        }
    }

    /// Carry the compass page on after the compass's latest report: the
    /// dial follows the heading with a short delay (`compass::follow`).
    /// Drawn again when what the page
    /// shows has changed, seven times a second at most.
    fn compass_report(&mut self, report: Option<crate::drivers::apollo::messages::Compass>) {
        let Some(report) = report else {
            if self.compass.take().is_some() {
                self.t.damage[Page::Compass.index()].add(face::whole());
                self.changed |= self.page == Page::Compass;
            }
            return;
        };
        let passed = self.compass_at.elapsed();
        if self.compass.is_some() && passed < Duration::from_millis(150) {
            return;
        }
        self.compass_at = Instant::now();
        if self.compass.is_none() {
            // The first report: the dial starts where it says.
            self.compass_heading = report.heading;
        } else {
            self.compass_heading = compass::follow(self.compass_heading, report.heading, passed.as_millis() as u32);
        }
        let view = compass::View { degrees: compass::whole_degrees(self.compass_heading), calibrated: report.accuracy != 0 };
        if self.compass != Some(view) {
            self.compass = Some(view);
            // The dial turns as a whole.
            self.t.damage[Page::Compass.index()].add(face::whole());
            self.changed |= self.page == Page::Compass;
        }
    }

    /// A wheel of the page for setting a time has moved.
    fn wheels_turned(&mut self) {
        self.t.damage[Page::Picker.index()].add(picker::wheels_rect());
        self.changed = true;
    }

    /// Change a setting: it holds from now on, the settings page shows
    /// it, and the main task writes it to the file.
    fn set(&mut self, tap: settings::Tap, log: &mut Log) {
        let new = self.settings.after(tap);
        if new == self.settings {
            return;
        }
        let _ = writeln!(log.stamp(), "settings: {:?}", tap);
        self.settings = new;
        shared::change_settings(new);
        self.t.damage[Page::Above.index()].add(face::whole());
        self.t.damage[Page::Settings.index()].add(menu::window());
        self.changed = true;
    }

    /// Show `page` from the next picture on, without a move in between.
    fn go_to(&mut self, page: Page, log: &mut Log) {
        let _ = writeln!(log.stamp(), "display: {:?} -> {:?}", self.page, page);
        let (pictures, least, most) = core::mem::replace(&mut self.launcher_drawn, (0, u32::MAX, 0));
        if pictures > 0 {
            let _ = writeln!(log.stamp(), "launcher: {} pictures of the list, each drawn in {} to {} us", pictures, least, most);
        }
        // A row chosen on the power page does not outlast the page.
        if self.power_chosen.take().is_some() {
            self.t.damage[Page::Power.index()].add(face::whole());
        }
        // Back at the watch face or the launcher, the next page is not
        // one opened from the launcher until the launcher says so.
        if matches!(page, Page::Face | Page::Launcher) {
            self.from_launcher = false;
        }
        // Two pages share a frame: what it holds may be the other one.
        if page.shared_frame() {
            self.t.damage[page.index()].add(face::whole());
        }
        // A time being set is given up by leaving its page.
        if page != Page::Picker {
            self.picker = None;
        }
        // The page's own frames hold its picture as it was last drawn;
        // the next picture brings it up to date and shows it.
        self.page = page;
        self.changed = true;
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

    /// A new light reading, in lux.
    fn ambient(&mut self, lux: u32) {
        self.auto.feed(lux);
    }

    /// Keep the panel at the brightness that is set: a fixed step at
    /// once, and in automatic mode one step at a time towards what the
    /// light asks for. Call on every pass; does nothing most of the time.
    async fn fade(&mut self, log: &mut Log) {
        if !self.visible {
            return;
        }
        let wanted = match self.settings.brightness {
            Some(step) => BRIGHTNESS[step as usize % BRIGHTNESS.len()],
            None => self.auto.wanted(),
        };
        if self.level == wanted {
            return;
        }
        if self.settings.brightness.is_some() {
            let _ = writeln!(log.stamp(), "display: brightness fixed at {}", wanted);
            self.level = wanted;
            self.level_logged = wanted;
        } else {
            if self.faded_at.elapsed() < FADE_INTERVAL {
                return;
            }
            self.faded_at = Instant::now();
            let step = self.level.abs_diff(wanted).min(FADE_STEP);
            self.level = if wanted > self.level { self.level + step } else { self.level - step };
        }
        if !self.panel.set_brightness(self.level).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take brightness {}", self.level);
        }
    }

    /// Bring the picture up to date and present it, if anything on it
    /// changed. Only what changed is drawn (see `logic::damage`).
    async fn update(
        &mut self,
        readings: Option<&Readings>,
        lux: Option<u32>,
        bluetooth_connected: bool,
        measuring_heart: bool,
        log: &mut Log,
    ) {
        let now = Instant::now();
        let uptime_s = now.as_secs();
        let new_second = self.drawn_for != Some(uptime_s);
        if self.visible && self.pull.is_some() {
            self.pull_on(now, readings, lux, bluetooth_connected, measuring_heart, log).await;
            return;
        }
        // The activity page follows the Apollo's summary of the day and
        // the goal.
        let activity = activity::View {
            day: readings.and_then(|r| r.day).map(|day| activity::Day {
                steps: day.steps,
                distance_m: day.distance_m,
                energy: day.calories,
                floors: day.floors,
                exercise_minutes: day.exercise_minutes,
                active_hours: day.active_hours,
            }),
            step_goal: self.settings.step_goal,
            // The six days before today, and today as far as it is known.
            past: {
                let before = shared::past_days();
                let today = clock::now().map(|t| (t.weekday, readings.and_then(|r| r.steps).unwrap_or(0)));
                [before[1], before[2], before[3], before[4], before[5], before[6], today]
            },
        };
        if activity != self.activity {
            self.activity = activity;
            self.t.damage[Page::Activity.index()].add(face::whole());
            self.changed |= self.page == Page::Activity;
        }
        // The settings list let go runs on by itself.
        if self.page == Page::Settings && self.scroll.tick(now.as_millis()) {
            self.t.damage[Page::Settings.index()].add(menu::moving_rect());
            self.changed = true;
        }
        // So does the launcher's, and it comes to rest on a row.
        if self.page == Page::Launcher && self.launcher.tick(now.as_millis()) {
            self.t.damage[Page::Launcher.index()].add(face::whole());
            self.changed = true;
        }
        // A wheel let go runs out by itself.
        if self.page == Page::Picker && self.picker.as_mut().is_some_and(|(picker, _)| picker.tick(now.as_millis())) {
            self.wheels_turned();
        }
        // The watch face moves: it is looked at again every `FACE_PERIOD`.
        let frame_due = self.page == Page::Face && now >= self.next_frame;
        // Off the watch face a change is brought to the second frame at
        // once. The watch face is drawn again shortly anyway, and that
        // picture brings the second frame up to date as well.
        let catch_up = self.page != Page::Face && self.t.damage[self.page.index()].pending(self.back_slot(self.page));
        // The page was changed without a move: its picture is not on the
        // screen yet.
        let not_shown = self.on_screen != Some(self.front_frame(self.page));
        if !self.visible || !(new_second || self.changed || frame_due || catch_up || not_shown) {
            return;
        }
        self.next_frame = now + FACE_PERIOD;
        self.panel.settle().await;
        if let Some((started, pixels)) = self.draw(now, new_second, readings, lux, bluetooth_connected, measuring_heart, log) {
            self.present(started, pixels, uptime_s, log).await;
        } else if self.on_screen != Some(self.front_frame(self.page)) {
            // Nothing to draw, but the page's picture is not the one on
            // the screen.
            let frame = self.front_frame(self.page);
            let _ = self.panel.present(frame).await;
            self.on_screen = Some(frame);
        }
    }

    /// Draw what changed on the current page into the one of its frames
    /// that does not hold its latest picture; that frame holds it
    /// afterwards. Returns when drawing began and how many pixels were
    /// repainted, or `None` if nothing had changed.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        now: Instant,
        new_second: bool,
        readings: Option<&Readings>,
        lux: Option<u32>,
        bluetooth_connected: bool,
        measuring_heart: bool,
        log: &mut Log,
    ) -> Option<(Instant, u32)> {
        let uptime_s = now.as_secs();
        let page = self.page.index();
        let back = self.back_slot(self.page);
        let frame = self.page.frames().0 + back;

        self.changed = false;
        if new_second {
            self.drawn_for = Some(uptime_s);
            self.log_brightness(log);
        }

        let started = Instant::now();
        let worn = self.wear.update(readings.and_then(|r| r.wear).map(|w| w.on_wrist), self.visible_since);
        if self.page == Page::Face {
            // What every element shows now; those whose key differs from
            // what is on the screen have changed.
            // The clock counts whole seconds; the part of a second comes
            // from when it was last seen to step.
            let time = clock::now();
            let second = time.map(|t| t.second);
            if second != self.clock_second {
                self.clock_second = second;
                self.second_began = now;
            }
            let state = face::State {
                millis: now.duration_since(self.second_began).as_millis().min(999) as u16,
                ticks: now.as_millis() as u32,
                time: time.map(|t| face::Time {
                    year: t.year,
                    month: t.month,
                    day: t.day,
                    weekday: t.weekday,
                    hour: t.hour,
                    minute: t.minute,
                    second: t.second,
                }),
                battery: readings.and_then(|r| r.battery).map(|(percent, _, power)| (percent.min(100) as u8, power)),
                // While a measurement by hand runs, what it says right
                // now; otherwise, with the Apollo's monitoring on, the
                // latest value it called valid.
                heart: readings
                    .and_then(|r| {
                        if measuring_heart {
                            r.heart_bpm
                        } else if self.settings.heart_monitor != settings::HeartMonitor::Off {
                            r.heart_last
                        } else {
                            None
                        }
                    })
                    .map(|bpm| bpm.min(999) as u16),
                measuring: measuring_heart,
                bluetooth: bluetooth_connected,
                worn,
                temperature: readings.and_then(|r| r.temperatures).map(|t| (t[0] * 10.0) as i16),
                steps: readings.and_then(|r| r.steps),
                step_goal: self.settings.step_goal,
            };
            let mut stage = cycles();
            for n in 0..face::ELEMENTS {
                let key = Some(face::key(n, &state));
                if self.t.face_keys[n] != key {
                    // Where it was and where it is now: an element may
                    // have moved.
                    let rect = face::rect(n, &state);
                    let old = self.t.face_rects[n];
                    if self.t.face_keys[n].is_some() && face::overlap(&old, &rect) {
                        // Moved a little: one rectangle round both places
                        // is cheaper to repaint than two that overlap.
                        self.t.damage[page].add(face::around(&old, &rect));
                    } else {
                        if self.t.face_keys[n].is_some() {
                            self.t.damage[page].add(old);
                        }
                        self.t.damage[page].add(rect);
                    }
                    self.t.face_keys[n] = key;
                    self.t.face_rects[n] = rect;
                }
            }
            let changes = self.t.damage[page].take(back);
            self.stages[0] += lap(&mut stage); // comparing, listing changes
            if changes.is_empty() {
                return None;
            }
            // Repaint each changed rectangle: background, then every
            // element that reaches into it, cut off at its edge.
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                let clipped = &mut canvas;
                theme::clear(clipped, &area);
                self.areas += 1;
                self.stages[1] += lap(&mut stage); // background
                for n in 0..face::ELEMENTS {
                    if face::overlap(&self.t.face_rects[n], &area) {
                        self.stages[2] += lap(&mut stage); // finding what overlaps
                        face::draw(clipped, &area, n, &state);
                        self.draws += 1;
                        self.stages[3 + face::kind(n)] += lap(&mut stage);
                    }
                }
                self.stages[2] += lap(&mut stage);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Above {
            // Changes on a tap only, like the power page.
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                settings::draw(&mut canvas, &area, &self.settings);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Activity {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                activity::draw(&mut canvas, &area, &self.activity);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Gps {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                gps::draw(&mut canvas, &area, &self.gps);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Music {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                music::draw(&mut canvas, &area, &self.music);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Search {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                search::draw(&mut canvas, &area, &self.search);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Devices {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                devices::draw(&mut canvas, &area, &self.devices);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Pair {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                pair::draw(&mut canvas, &area, &self.pair);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Call {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            // A call that is gone leaves the page in the same pass.
            let view = self.call.unwrap_or(call::View { incoming: false, seconds: 0, number: [0; call::NUMBER_MAX], number_len: 0, sound: call::Sound::Phone });
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                call::draw(&mut canvas, &area, &view);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Transfer {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let (kind, percent) = self.transfer.unwrap_or((crate::logic::transfer::Transfer::Sending, 100));
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                transfer::draw(&mut canvas, &area, kind, percent, crate::services::progress::number(), crate::services::progress::name());
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Sounds {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                sounds::draw(&mut canvas, &area, self.sound_shown);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Compass {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                compass::draw(&mut canvas, &area, self.compass);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Settings {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                menu::draw(&mut canvas, &area, &self.settings, self.scroll.moved());
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Launcher {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            let began = Instant::now();
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                launcher::draw(&mut canvas, &area, &self.launcher);
            }
            let took = began.elapsed().as_micros() as u32;
            let (pictures, least, most) = self.launcher_drawn;
            self.launcher_drawn = (pictures + 1, least.min(took), most.max(took));
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Picker {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            if let Some((picker, _)) = self.picker.as_ref() {
                for area in changes.rects(face::whole()) {
                    canvas.clip_to(&area);
                    picker::draw(&mut canvas, &area, picker);
                }
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Below {
            // Changes when an alert comes.
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                alerts::draw(&mut canvas, &area, &self.alerts);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Power {
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                power::draw(&mut canvas, &area, self.power_chosen, self.stays);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if panels::draws(self.page) {
            // These pages always look the same: one is drawn where a
            // frame does not have it yet, and never again.
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                panels::draw(&mut canvas, &area, self.page);
            }
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        // The status page. What the lines say now; those that differ from
        // what is on the screen have changed.
        let lines = status::compose(&status::Status {
            time: clock::now().map(|t| face::Time {
                year: t.year,
                month: t.month,
                day: t.day,
                weekday: t.weekday,
                hour: t.hour,
                minute: t.minute,
                second: t.second,
            }),
            uptime_s,
            battery: readings.and_then(|r| r.battery),
            minutes_left: crate::services::runtime::minutes_left(),
            charge_fault: readings.is_some_and(|r| r.charge_fault != 0),
            temperatures: readings.and_then(|r| r.temperatures),
            barometer: readings.and_then(|r| r.barometer),
            heart_bpm: readings.and_then(|r| r.heart_bpm),
            // As on the watch face: with the Apollo's monitoring on, the
            // latest value it called valid.
            heart_last: readings.and_then(|r| r.heart_last).filter(|_| self.settings.heart_monitor != settings::HeartMonitor::Off),
            lux,
            bluetooth_connected,
            worn,
            measuring_heart,
            heart_status: readings.and_then(|r| crate::logic::heart::shown(r.heart_status, r.heart_failed)),
            heart_stopped: shared::state().heart_stopped,
            brightness_step: self.settings.brightness.map(|n| (n as usize + 1, BRIGHTNESS.len())),
            brightness: self.level,
        });
        for row in 0..status::LINES {
            if self.t.lines.map_or(true, |old| old[row] != lines[row]) {
                self.t.damage[page].add(status::line_rect(row));
            }
        }
        self.t.lines = Some(lines);

        let changes = self.t.damage[page].take(back);
        if changes.is_empty() {
            return None;
        }
        // Repaint each changed rectangle: background, then whatever
        // reaches into it, in the order it lies on the screen. Drawing is
        // cut off at the rectangle's edge.
        let mut canvas = self.panel.canvas(frame);
        for area in changes.rects(status::whole()) {
            canvas.clip_to(&area);
            status::background(&mut canvas, &area);
            for (row, line) in lines.iter().enumerate() {
                if face::overlap(&status::line_rect(row), &area) {
                    status::draw_line(&mut canvas, &area, row, line);
                }
            }
        }
        self.t.front[page] = back;
        Some((started, changes.area(status::whole())))
    }

    /// Carry a change of page forward.
    ///
    /// On the first call the picture of the page being pulled in is
    /// brought up to date in a frame of its own, which is not shown. From
    /// then on the display controller makes every picture from the two
    /// pages' frames as they are, a piece of each (`move_to`); nothing is
    /// copied. While the finger is down the picture is wherever the
    /// finger is; once it has let go, a short run takes it to the end or
    /// back to the start.
    #[allow(clippy::too_many_arguments)]
    async fn pull_on(&mut self, now: Instant, readings: Option<&Readings>, lux: Option<u32>, bluetooth_connected: bool, measuring_heart: bool, log: &mut Log) {
        let Some(mut pull) = self.pull.take() else {
            return;
        };
        let gives = matches!(pull.motion, Motion::Give { .. });
        if pull.shown.is_none() && gives {
            // The page stays the one it is; nothing is drawn.
            pull.shown = Some(0);
        }
        if pull.shown.is_none() {
            let began = Instant::now();
            // Bring the picture of the page coming up to date, in a frame
            // of its own: only what changed since that page was last
            // shown is drawn.
            self.page = pull.target;
            self.drawn_for = Some(now.as_secs());
            self.panel.settle().await;
            let _ = self.draw(now, true, readings, lux, bluetooth_connected, measuring_heart, log);
            pull.shown = Some(0);
            pull.prepared = began.elapsed();
        }
        let shown = pull.shown.unwrap_or(0);
        let Some(finish) = pull.release else {
            // Under the finger: one picture, where the finger is now.
            if pull.wanted != shown {
                pull.good &= self.move_to(&pull, pull.wanted).await;
                pull.shown = Some(pull.wanted);
                pull.pictures += 1;
            }
            self.pull = Some(pull);
            return;
        };
        // Let go: run to the end or back to the start, in one go without
        // going back to the rest of the firmware in between (that round
        // trip takes longer than a picture).
        let end = if finish { pull.motion.extent() } else { 0 };
        let distance = end.abs_diff(shown);
        let steps = (distance * SLIDE_STEPS / panel::WIDTH).max(2);
        let run_began = Instant::now();
        for step in 1..=steps {
            // Ease out: fast first, slowing into place.
            let t = step * 1024 / steps;
            let eased = 1024 - (1024 - t) * (1024 - t) / 1024;
            let offset = if step == steps { end } else if finish { shown + distance * eased / 1024 } else { shown - distance * eased / 1024 };
            pull.good &= self.move_to(&pull, offset).await;
            watchdog::feed();
        }
        // The screen shows one of the two pages whole, from its own
        // frame; the other page keeps its picture for the next time.
        if !finish {
            self.page = pull.from;
        }
        self.on_screen = Some(self.front_frame(self.page));
        let _ = writeln!(
            log.stamp(),
            "display: {:?} {}{}: {} ms to draw the other page, {} pictures under the finger in {} ms, then {} pictures in {} ms; {} frames starved",
            pull.motion,
            if finish { "finished" } else { "fell back" },
            if pull.good { "" } else { " (with an ERROR or a missed pulse)" },
            pull.prepared.as_millis(),
            pull.pictures,
            (run_began - pull.began).as_millis().saturating_sub(pull.prepared.as_millis()),
            steps,
            run_began.elapsed().as_millis(),
            crate::hal::dsi::starved_ever().wrapping_sub(pull.starved)
        );
    }

    /// Show the picture of a change of page that has got `offset` pixels
    /// on its way: pieces of the two pages' pictures, which the display
    /// controller shows from the frames they are in (`Motion::pieces`).
    /// False if the panel's pulse was missed.
    async fn move_to(&mut self, pull: &Pull, offset: usize) -> bool {
        let pieces = pull.motion.pieces(offset).map(|piece| {
            piece.map(|p| panel::Piece {
                coming: p.coming,
                from: (p.from_x as u32, p.from_y as u32),
                to: (p.to_x as u32, p.to_y as u32),
                size: (p.width as u32, p.height as u32),
            })
        });
        let (leaving, coming) = (self.front_frame(pull.from), self.front_frame(pull.target));
        self.panel.present_move(pieces, leaving, coming).await.in_step
    }

    /// Present the picture that was just drawn (drawing began at
    /// `started` and repainted `pixels` pixels), and keep the statistics.
    async fn present(&mut self, started: Instant, pixels: u32, uptime_s: u64, log: &mut Log) {
        let drawing = started.elapsed();
        self.pictures += 1;
        self.drawing_us += drawing.as_micros();
        self.drawing_max_us = self.drawing_max_us.max(drawing.as_micros());
        self.pixels += pixels as u64;

        let started = Instant::now();
        let frame = self.front_frame(self.page);
        let r = self.panel.present(frame).await;
        self.on_screen = Some(frame);
        // The first picture and every failure go to the log.
        if !r.done || !r.in_step || !self.refresh_logged {
            self.refresh_logged = true;
            let _ = writeln!(
                log.stamp(),
                "display: picture presented after {} ms{}{}; WISR={:#010x} ISR0={:#010x} ISR1={:#010x} PSR={:#010x}",
                started.elapsed().as_millis(),
                if r.done { "" } else { ", the frame before had NOT gone out" },
                if r.in_step { ", in step with the panel" } else { ", NO tearing-effect pulse" },
                r.wisr,
                r.isr0,
                r.isr1,
                r.psr
            );
        }
        // Diagnosis: what drawing costs, twice a minute.
        if uptime_s >= self.stats_due {
            self.stats_due = uptime_s + 30;
            let _ = writeln!(
                log.stamp(),
                "display: a picture every {} ms ({} in 30 s); {} us of each is drawing, {} us at most; a picture on average: {} pixels in {} rectangles, {} elements drawn",
                30_000 / self.pictures.max(1),
                self.pictures,
                self.drawing_us / self.pictures.max(1) as u64,
                self.drawing_max_us,
                self.pixels / self.pictures.max(1) as u64,
                self.areas / self.pictures.max(1),
                self.draws / self.pictures.max(1)
            );
            let _ = writeln!(log.stamp(), "stack: {} of {} bytes used at most", crate::boot::stack::most_used(), crate::boot::stack::SIZE);
            let _ = writeln!(log.stamp(), "display: {} frames in which the display controller ran short of pixels", crate::hal::dsi::take_starved());
            let (shortest, longest) = crate::hal::dsi::take_travel_us();
            let _ = writeln!(log.stamp(), "display: a frame took {} to {} us from its start to the end of refresh", shortest, longest);
            if !crate::drivers::canvas::blitter_usable() {
                let _ = writeln!(log.stamp(), "display: the blitter did NOT finish an operation once; the processor draws everything now");
            }
            // Processor cycles at 120 a microsecond.
            let us = |cycles: u64| cycles / 120 / self.pictures.max(1) as u64;
            let _ = writeln!(
                log.stamp(),
                "display: drawing by stage, us a picture: comparing {}, background {}, finding overlaps {}; drawing rings {}, digits {}, text {}, dials {}, marks {}, bars {}",
                us(self.stages[0]),
                us(self.stages[1]),
                us(self.stages[2]),
                us(self.stages[3]),
                us(self.stages[4]),
                us(self.stages[5]),
                us(self.stages[6]),
                us(self.stages[7]),
                us(self.stages[8])
            );
            self.stages = [0; 9];
            (self.pictures, self.drawing_us, self.drawing_max_us, self.pixels, self.areas, self.draws) = (0, 0, 0, 0, 0, 0);
        }
    }

    /// Where automatic brightness has arrived, at most once a second.
    fn log_brightness(&mut self, log: &mut Log) {
        if self.settings.brightness.is_none() && self.level == self.auto.wanted() && self.level != self.level_logged {
            let _ = writeln!(
                log.stamp(),
                "display: automatic brightness {} -> {} at {} lux",
                self.level_logged,
                self.level,
                self.auto.lux()
            );
            self.level_logged = self.level;
        }
    }
}

/// The display's own task: reads the touch controller, draws and presents.
///
/// It waits only for the panel (its tearing pulse, a frame on its way) and
/// the blitter, and in those waits the main task does its work. So a
/// picture no longer has to wait for a pass through everything else, which
/// took longer than the panel takes for a frame.
#[embassy_executor::task]
pub(crate) async fn display_task(mut screen: Screen, mut touch: Option<touch::Touch>) -> ! {
    let mut log = Log::get();
    let mut inbox = shared::Inbox::new();
    let mut gestures = Gestures::new();
    // How often the loop went round, for the log.
    let (mut display_passes, mut display_passes_since) = (0u32, Instant::now());
    // The touch controller did not confirm its sleep command.
    let mut touch_sleep_failed = false;
    loop {
        let state = shared::state();
        while let Some(event) = shared::next_event() {
            match event {
                shared::Event::Act(action) => {
                    let _turn = crate::services::turn::take().await;
                    screen.act(action, &mut log).await
                }
                shared::Event::Wrist(gesture) => {
                    let _turn = crate::services::turn::take().await;
                    screen.gesture(gesture, &mut log).await;
                }
                shared::Event::Light(lux) => screen.ambient(lux),
                shared::Event::Alert(alert, show) => {
                    let _turn = crate::services::turn::take().await;
                    screen.alert(alert, show, &mut log).await;
                }
                shared::Event::Wake(why) => {
                    let _turn = crate::services::turn::take().await;
                    screen.wake(why, &mut log).await;
                }
            }
        }
        shared::set_visible(screen.visible);
        // The compass runs while its page is to be seen.
        shared::set_compass(screen.visible && screen.page == Page::Compass);
        screen.compass_report(state.readings.as_ref().and_then(|r| r.compass));
        // The satellite receiver runs from the opening of its page until
        // the page is left, through a dark display too: a wrist going
        // down must not throw away minutes of searching. `GPS_RUNS` ends
        // it if the page was forgotten.
        let gps_wanted = screen.page == Page::Gps && screen.gps_since.map_or(true, |since| since.elapsed() < GPS_RUNS);
        shared::set_gps(gps_wanted);
        if screen.page != Page::Gps {
            screen.gps_since = None;
        } else {
            let since = *screen.gps_since.get_or_insert_with(Instant::now);
            let report = if gps_wanted { state.readings.as_ref().and_then(|r| r.gps) } else { None };
            let view = gps::View { report, seconds: since.elapsed().as_secs() as u32, stopped: !gps_wanted };
            if screen.visible && screen.gps != view {
                screen.gps = view;
                screen.t.damage[Page::Gps.index()].add(face::whole());
                screen.changed = true;
            }
        }
        if screen.sound_shown != shared::playing() {
            screen.sound_shown = shared::playing();
            screen.t.damage[Page::Sounds.index()].add(face::whole());
            screen.changed |= screen.page == Page::Sounds;
        }
        if screen.stays != state.stays {
            // The power page says where a restart leads.
            screen.stays = state.stays;
            screen.t.damage[Page::Power.index()].add(face::whole());
        }
        match screen.power_do.take() {
            Some(power::Choice::PowerOff) => {
                // The Apollo switches the watch off, and the main task
                // talks to the Apollo. Dark first: the picture would
                // otherwise stand until the power goes.
                let _ = writeln!(log.stamp(), "power: power off chosen on the watch");
                screen.power_chosen = None;
                screen.t.damage[Page::Power.index()].add(face::whole());
                screen.visible = false;
                screen.panel_visible(false, &mut log).await;
                shared::request_power_off();
            }
            Some(choice) => power_do(choice, &mut log),
            None => {}
        }
        // A phone call brings its page up once, with the display lit;
        // the page can be left like any other, and when the call is
        // over the page it came up over is back.
        {
            use crate::logic::call::Stage;
            use crate::services::calls::Sound;
            let now = crate::services::calls::now().map(|now| {
                let sound = match (now.sound_here, now.sound) {
                    (false, _) => call::Sound::Phone,
                    (true, Sound::Off) => call::Sound::Coming,
                    (true, Sound::On) => call::Sound::Watch,
                    (true, Sound::Failed) => call::Sound::Failed,
                };
                call::View { incoming: now.stage == Stage::Incoming, seconds: now.seconds, number: now.number, number_len: now.number_len, sound }
            });
            // The running time only matters while it is looked at.
            let shown = screen.page == Page::Call && screen.visible;
            let same = match (now, screen.call) {
                (Some(new), Some(old)) => old == call::View { seconds: if shown { new.seconds } else { old.seconds }, ..new },
                (None, None) => true,
                _ => false,
            };
            if !same {
                let began = screen.call.is_none();
                let answered = matches!((now, screen.call), (Some(new), Some(old)) if old.incoming && !new.incoming);
                screen.call = now;
                screen.t.damage[Page::Call.index()].add(face::whole());
                screen.changed = true;
                if now.is_none() {
                    if screen.page == Page::Call {
                        screen.go_to(screen.call_back, &mut log);
                        screen.active_at = Instant::now();
                    }
                } else if began {
                    if !matches!(screen.page, Page::Call | Page::Transfer | Page::Picker) {
                        screen.call_back = screen.page;
                    } else if screen.page != Page::Call {
                        screen.call_back = Page::Face;
                    }
                    let _turn = crate::services::turn::take().await;
                    let _ = writeln!(log.stamp(), "display: a phone call is shown");
                    if !screen.open(Page::Call, &mut log).await {
                        let _ = writeln!(log.stamp(), "display: the panel did not take the command");
                    }
                    screen.drawn_for = None;
                    screen.active_at = Instant::now();
                } else if answered {
                    screen.active_at = Instant::now();
                }
            }
        }
        // A transfer over Bluetooth is shown as long as it lasts, with
        // the display lit, whatever was on it; afterwards the face.
        match crate::services::progress::now() {
            Some(now) => {
                if screen.transfer != Some(now) {
                    screen.transfer = Some(now);
                    screen.t.damage[Page::Transfer.index()].add(face::whole());
                    screen.changed = true;
                }
                screen.active_at = Instant::now();
                if screen.page != Page::Transfer || !screen.visible {
                    let _turn = crate::services::turn::take().await;
                    let _ = writeln!(log.stamp(), "display: a transfer over Bluetooth is shown");
                    if !screen.open(Page::Transfer, &mut log).await {
                        let _ = writeln!(log.stamp(), "display: the panel did not take the command");
                    }
                    screen.drawn_for = None;
                }
            }
            None => {
                if let Some((ended, _)) = screen.transfer.take().filter(|_| screen.page == Page::Transfer) {
                    // After the question about a pairing the pairing page
                    // again, which says how it went; else the face.
                    let back = if ended == crate::logic::transfer::Transfer::OfferedPairing { Page::Pair } else { Page::Face };
                    screen.go_to(back, &mut log);
                    screen.active_at = Instant::now();
                }
            }
        }
        // New devices can find the watch while the pairing page is
        // shown, and while a device that asked there is put to the
        // wearer.
        let asked = crate::services::progress::now().is_some_and(|(what, _)| what == crate::logic::transfer::Transfer::OfferedPairing);
        crate::services::pairing::want(screen.visible && (screen.page == Page::Pair || (asked && screen.page == Page::Transfer)));
        // The chip may pair only while one of the two pages that pair
        // is shown, or that question (`services::pairing`).
        crate::services::pairing::allow(screen.visible && (matches!(screen.page, Page::Pair | Page::Search) || (asked && screen.page == Page::Transfer)));
        if !matches!(screen.page, Page::Pair | Page::Search | Page::Transfer) && crate::services::pairing::stage() != crate::services::pairing::Stage::Starting {
            crate::services::pairing::left();
        }
        if screen.page == Page::Pair {
            use crate::services::pairing::Stage;
            let state = match crate::services::pairing::stage() {
                Stage::Starting => pair::State::Starting,
                Stage::Ready => pair::State::Ready,
                Stage::Accepted => pair::State::Accepted,
                Stage::Denied => pair::State::Denied,
                Stage::Paired => pair::State::Paired,
                Stage::Failed => pair::State::Failed,
                Stage::Full => pair::State::Full,
                Stage::NotKept => pair::State::NotKept,
            };
            let view = pair::View { state, suffix: crate::services::pairing::suffix() };
            if screen.visible && screen.pair != view {
                screen.pair = view;
                screen.t.damage[Page::Pair.index()].add(face::whole());
                screen.changed = true;
            }
        }
        // The search for headphones runs while its page is shown.
        crate::services::search::want(screen.visible && screen.page == Page::Search);
        if screen.page == Page::Search && screen.visible {
            use crate::services::search::State;
            let state = match crate::services::search::state() {
                State::Starting => search::State::Starting,
                State::Searching => search::State::Searching,
                State::Ended => search::State::Ended,
                State::Failed => search::State::Failed,
                State::Connecting => search::State::Connecting,
                State::Connected => search::State::Connected,
                State::NotConnected => search::State::NotConnected,
                State::Full => search::State::Full,
            };
            let kept = match crate::services::pairing::stage() {
                crate::services::pairing::Stage::Paired => search::Kept::Yes,
                crate::services::pairing::Stage::NotKept | crate::services::pairing::Stage::Full => search::Kept::No,
                _ => search::Kept::Unknown,
            };
            let sound = match crate::services::tone::state() {
                crate::services::tone::State::Idle => search::Sound::None,
                crate::services::tone::State::Playing => search::Sound::Playing,
                crate::services::tone::State::Played => search::Sound::Played,
                crate::services::tone::State::Failed => search::Sound::Failed,
            };
            let changes = crate::services::search::changes();
            if screen.search.state != state || screen.search.kept != kept || screen.search.sound != sound || screen.search_changes != changes {
                screen.search = search::View { state, list: crate::services::search::list(), chosen: crate::services::search::chosen(), kept, sound };
                screen.search_changes = changes;
                screen.t.damage[Page::Search.index()].add(face::whole());
                screen.changed = true;
            }
        }
        if screen.page != Page::Search {
            crate::services::tone::clear();
        }
        if screen.page != Page::Music {
            screen.music_asking = None;
        }
        if screen.page == Page::Music && screen.visible {
            use crate::services::music::{self as player, State};
            let state = match player::state() {
                State::Stopped => music::State::Stopped,
                State::Starting => music::State::Starting,
                State::Playing => music::State::Playing,
                State::Paused => music::State::Paused,
                State::Failed => music::State::Failed,
                State::NoHeadphones => music::State::NoHeadphones,
            };
            let (current, percent, changes) = (player::current() as u8, player::percent(), player::changes());
            let asking = screen.music_asking.and_then(player::track).map(|track| music::Row::new(track.shown()));
            if asking.is_none() {
                screen.music_asking = None;
            }
            let volume = shared::settings().volume.min(settings::VOLUMES - 1);
            if screen.music.state != state || screen.music.current != current || screen.music.percent != percent || screen.music_changes != changes || screen.music.asking != asking || screen.music.volume != volume {
                screen.music.asking = asking;
                screen.music.volume = volume;
                // The names only when the list or the place in it changed.
                if screen.music_changes != changes || screen.music.current != current {
                    let count = player::count();
                    let first = music::first_shown(count, current as usize);
                    let mut rows = [music::Row::NONE; music::ROWS];
                    for (n, row) in rows.iter_mut().enumerate() {
                        if let Some(track) = player::track(first + n) {
                            *row = music::Row::new(track.shown());
                        }
                    }
                    screen.music.count = count as u8;
                    screen.music.first = first as u8;
                    screen.music.rows = rows;
                    screen.music_changes = changes;
                }
                screen.music.state = state;
                screen.music.current = current;
                screen.music.percent = percent;
                screen.t.damage[Page::Music.index()].add(face::whole());
                screen.changed = true;
            }
        }
        if screen.page == Page::Devices {
            use crate::logic::pair_table::SLOTS;
            use crate::services::pairing;
            let count = (0..SLOTS).filter(|&n| pairing::shown(n).is_some()).count();
            if count > 0 {
                screen.device %= count;
            }
            let shown = (0..SLOTS).filter_map(pairing::shown).nth(screen.device);
            let (kind, address) = shown.unwrap_or((0, [0; 6]));
            // The PC that flashes, if this is its only entry.
            let serial = pairing::serial(address) && (0..SLOTS).filter_map(pairing::shown).filter(|&(_, other)| other == address).count() == 1;
            // The name the table keeps, and with it the audio button.
            let slot = (0..SLOTS).filter(|&n| pairing::shown(n).is_some()).nth(screen.device);
            let (name, name_len) = slot.map_or(([0; 32], 0), pairing::shown_name);
            let audio = if name_len == 0 || count == 0 {
                devices::Audio::None
            } else if crate::services::search::connected_to(address) {
                devices::Audio::Connected
            } else if crate::services::search::connected() {
                devices::Audio::Busy
            } else if crate::services::search::state() == crate::services::search::State::Connecting {
                devices::Audio::Connecting
            } else {
                devices::Audio::Off
            };
            let view = devices::View { count: count as u8, index: screen.device as u8, kind, address, serial, asking: screen.device_asking && count > 1, unsaved: pairing::unsaved(), name, name_len, audio };
            if screen.visible && screen.devices != view {
                screen.devices = view;
                screen.t.damage[Page::Devices.index()].add(face::whole());
                screen.changed = true;
            }
        } else {
            screen.device_asking = false;
        }
        // A panel that did not come up when the display was lit is tried
        // again, for as long as the display is wanted.
        if screen.visible && screen.panel.retry_due() {
            let _turn = crate::services::turn::take().await;
            screen.panel_visible(true, &mut log).await;
        }
        // The touch controller sleeps while the display is dark.
        if let Some(touch) = touch.as_mut() {
            if screen.visible && touch.asleep() {
                touch.wake(&mut log).await;
            } else if !screen.visible && !touch.asleep() && !touch_sleep_failed {
                // Not tried again until the display has been lit once more.
                touch_sleep_failed = !touch.sleep(&mut log).await;
                // A finger on the glass now is gone with it.
                gestures = Gestures::new();
                screen.touch_raw(None);
            }
            if screen.visible {
                touch_sleep_failed = false;
                // A chip that is lost is started again, while there is
                // something to touch.
                if touch.needs_restart() {
                    touch.restart(&mut log).await;
                }
            }
            // Lost with a finger on the glass: what the finger had begun
            // is let go.
            if touch.take_lost() {
                gestures = Gestures::new();
                screen.touch_raw(None);
                screen.let_go();
            }
        }
        let touched = touch.as_mut().and_then(|touch| touch.poll(&mut log));
        if touch.as_mut().is_some_and(|touch| touch.take_large_object()) {
            let _turn = crate::services::turn::take().await;
            screen.covered(&mut log).await;
        }
        let gesture = gestures.feed(touched, Instant::now());
        if screen.visible {
            if touched.is_some() {
                screen.active_at = Instant::now();
            }
            match touched {
                Some(touch::TouchEvent::Down { x, y }) => screen.touch_raw(Some((x as i32, y as i32))),
                Some(touch::TouchEvent::Up) => screen.touch_raw(None),
                None => {}
            }
            if let Some(gesture) = gesture {
                screen.touch_gesture(gesture, &mut log);
            }
        } else {
            // A dark display takes no gestures (in the stock app the
            // touch controller sleeps then), and a move the finger had
            // begun goes back when the display shows again.
            screen.let_go();
        }
        {
            // Not while a block is being exchanged with the Apollo; see
            // `services::turn`.
            let _turn = crate::services::turn::take().await;
            screen.fade(&mut log).await;
            screen.idle(&mut log).await;
            screen.update(state.readings.as_ref(), state.lux, state.bluetooth_connected, state.measuring_heart, &mut log).await;
        }
        display_passes += 1;
        if display_passes_since.elapsed() >= Duration::from_secs(30) {
            let _ = writeln!(log.stamp(), "display task: {} passes in 30 s", display_passes);
            display_passes = 0;
            display_passes_since = Instant::now();
        }
        // Dark, but the touch controller is still to be put to sleep:
        // that is the next pass's business.
        let touch_settled = touch_sleep_failed || touch.as_ref().is_none_or(|touch| touch.asleep());
        if screen.visible || !touch_settled {
            // Let the main task have its turn even when nothing was presented.
            Timer::after_millis(1).await;
        } else {
            // Dark: nothing to do until the main task has news (a button,
            // a wrist gesture, a request to switch off).
            inbox.wait(DARK_WAIT).await;
        }
    }
}

/// Do what was chosen on the power page. Comes back only if it could
/// not be done.
fn power_do(choice: power::Choice, log: &mut Log) {
    match choice {
        power::Choice::Restart => {
            let _ = writeln!(log.stamp(), "power: restart chosen on the watch");
            crate::services::update::server::settle(log);
        }
        power::Choice::Stock => {
            let _ = writeln!(log.stamp(), "power: return to the stock firmware chosen on the watch");
            if ticket::request_install(ticket::Source::PacketA, 0x8C).is_err() {
                let _ = writeln!(log.stamp(), "power: could not book the stock firmware; staying");
                let _ = log.flush();
                return;
            }
            crate::boot::kept::clear_token();
        }
        // Done by the display task's loop: it needs the main task.
        power::Choice::PowerOff => return,
    }
    let _ = log.flush();
    crate::hal::rtc::reset_on_the_second();
}
