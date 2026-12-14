//! What the firmware's two tasks tell each other.
//!
//! The main task looks after the Apollo, Bluetooth, the buttons, the
//! sensors and the log file; the display task reads the touch controller
//! and draws. They run in turn on one executor: whichever is waiting for
//! something lets the other one work. Neither holds any of the other's
//! hardware, so all they share is here:
//!
//! - `State`: what the main task knows that the display shows. The main
//!   task sets it on every pass; it is a state on the bus (`crate::bus`),
//!   so the display task is woken when it differs from the one before.
//!   The same goes for the sound that plays and the past days' steps.
//! - Events for the screen (clicks, wrist gestures, alerts), in a short
//!   queue. A full queue drops the newest event; that is counted, and the
//!   main task says so in the log. Light readings, four a second, have a
//!   queue of their own, so that they cannot crowd the others out.
//! - How long the battery will last, for the status page; a change of
//!   it wakes nobody.
//! - Whether the picture is visible, for the main task to tell the Apollo.
//! - A request to switch the watch off, which the main task passes to the
//!   Apollo.
//! - The settings: read from their file before the tasks start, changed
//!   by the display task, written back to the file by the main task.

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;

use crate::bus;

use crate::logic::alert::Alert;
use crate::ui::controls::Action;
use crate::logic::settings::Settings;
use crate::drivers::apollo::messages::{Readings, WristGesture};

#[derive(Clone, Copy, PartialEq)]
pub struct State {
    /// The Apollo's latest sensor values; `None` without an Apollo.
    pub readings: Option<Readings>,
    /// The last light reading, in lux.
    pub lux: Option<u32>,
    pub pc_connected: bool,
    /// The phone's hands-free connection is there.
    pub phone_connected: bool,
    /// An audio device (headphones) is connected, and its name and
    /// the name's length, as far as the watch knows one.
    pub audio_connected: bool,
    pub audio_name: ([u8; crate::logic::bluetooth::inquiry::NAME_MAX], u8),
    /// A heart-rate measurement is running.
    pub measuring_heart: bool,
    /// The last one ended by itself a moment ago, and why.
    pub heart_stopped: Option<crate::logic::heart::Stop>,
    /// A reset comes back to this firmware (`Server::staying`).
    pub stays: bool,
    /// The clock's time was restored after a loss of power and has not
    /// been set since.
    pub clock_restored: bool,
}

#[derive(Clone, Copy)]
pub enum Event {
    /// A button was pressed, and this is what that press does
    /// (`controls::Bindings`).
    Act(Action),
    Wrist(WristGesture),
    /// A new light reading, in lux.
    Light(u32),
    /// Something for the wearer, and whether to bring it up at once.
    Alert(Alert, bool),
    /// Something happened that the wearer will want to see (named for
    /// the log): light the display if it is dark.
    Wake(&'static str),
}

static STATE: bus::State<State, 1> = bus::State::new(State {
    readings: None,
    lux: None,
    pc_connected: false,
    phone_connected: false,
    audio_connected: false,
    audio_name: ([0; crate::logic::bluetooth::inquiry::NAME_MAX], 0),
    measuring_heart: false,
    heart_stopped: None,
    stays: false,
    clock_restored: false,
});
static EVENTS: bus::Commands<Event, 8> = bus::Commands::new();
/// Light readings in lux, apart from the other events.
static LIGHT: bus::Commands<u32, 4> = bus::Commands::new();
/// Events that found the queue full, since the last look.
static LOST: AtomicU32 = AtomicU32::new(0);
static VISIBLE: AtomicBool = AtomicBool::new(true);
static POWER_OFF: AtomicBool = AtomicBool::new(false);
static COMPASS: AtomicBool = AtomicBool::new(false);
static GPS: AtomicBool = AtomicBool::new(false);
/// The sound asked for, as a number in `sounds::SOUNDS`; `NO_SOUND` for
/// none.
static SOUND: AtomicU8 = AtomicU8::new(NO_SOUND);
const NO_SOUND: u8 = 0xFF;
/// The sound that plays, as a number in `sounds::SOUNDS`.
static PLAYING: bus::State<Option<u8>, 1> = bus::State::new(None);

/// Written by `system::battery`: the minutes the battery will last by
/// its fall so far, if there is a figure. Read by the display task for
/// the status page; no one is woken by it.
pub static BATTERY_MINUTES_LEFT: bus::State<Option<u32>, 0> = bus::State::new(None);

pub fn set_state(state: State) {
    STATE.set(state);
}

pub fn state() -> State {
    STATE.get()
}

/// Hand an event to the display task. A light reading that finds its
/// queue full is let go, a newer one follows; any other event that is
/// not taken is counted (`take_lost`).
pub fn send(event: Event) {
    match event {
        Event::Light(lux) => {
            let _ = LIGHT.send(lux);
        }
        event => {
            if !EVENTS.send(event) {
                LOST.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// How many events were not taken since the last call.
pub fn take_lost() -> u32 {
    LOST.swap(0, Ordering::Relaxed)
}

/// The display task's ear: what it is woken by while it waits.
pub struct Inbox {
    transfer: Option<bus::Watcher<bus::bluetooth::TransferState, 1>>,
    call: Option<bus::Watcher<bus::bluetooth::CallState, 1>>,
}

impl Inbox {
    /// For the one task that draws.
    pub fn new() -> Self {
        Self {
            transfer: bus::bluetooth::TRANSFER.watch(),
            call: bus::bluetooth::CALL.watch(),
        }
    }

    /// Wait until there is something that lights a dark display,
    /// `limit` at most: an event, a light reading, a transfer or
    /// question over Bluetooth, a phone call. What the main task sets
    /// for the screens to show (readings, the sound that plays, the
    /// past days) does not end the wait: nothing shows it in the dark,
    /// and the readings change with every pass of the main task.
    pub async fn wait(&mut self, limit: embassy_time::Duration) {
        use embassy_futures::select::select;
        let queued = select(EVENTS.waiting(), LIGHT.waiting());
        let told = select(changed(&mut self.transfer), changed(&mut self.call));
        let _ = embassy_time::with_timeout(limit, select(queued, told)).await;
    }
}

/// Wait for a change through `watcher`; for ever if there is none.
async fn changed<T: Clone + PartialEq + 'static>(watcher: &mut Option<bus::Watcher<T, 1>>) {
    match watcher {
        Some(watcher) => {
            watcher.changed().await;
        }
        None => core::future::pending().await,
    }
}

/// The next event for the screen, if there is one.
pub fn next_event() -> Option<Event> {
    EVENTS.take().or_else(|| LIGHT.take().map(Event::Light))
}

pub fn set_visible(visible: bool) {
    if VISIBLE.swap(visible, Ordering::Relaxed) != visible {
        // The main task may be waiting with the processor allowed to
        // stop; a lit display ends that.
        bus::wake_main();
    }
}

/// Whether the picture is visible (not blanked).
pub fn visible() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}

/// Say whether the compass is wanted: while its page is on a lit screen.
pub fn set_compass(wanted: bool) {
    if COMPASS.swap(wanted, Ordering::Relaxed) != wanted {
        // The main task, which tells the Apollo, may be waiting.
        bus::wake_main();
    }
}

/// Whether the compass is wanted.
pub fn compass() -> bool {
    COMPASS.load(Ordering::Relaxed)
}

/// The same for the satellite receiver.
pub fn set_gps(wanted: bool) {
    if GPS.swap(wanted, Ordering::Relaxed) != wanted {
        bus::wake_main();
    }
}

pub fn gps() -> bool {
    GPS.load(Ordering::Relaxed)
}

/// Ask the main task to play sound `n` of `sounds::SOUNDS`, or, while
/// one plays, to end it.
pub fn request_sound(n: usize) {
    SOUND.store(n as u8, Ordering::Relaxed);
    bus::wake_main();
}

/// The sound asked for since the last call, if one was.
pub fn take_sound() -> Option<usize> {
    let n = SOUND.swap(NO_SOUND, Ordering::Relaxed);
    (n != NO_SOUND).then_some(n as usize)
}

/// Say which sound plays, for the page that lists them.
pub fn set_playing(n: Option<usize>) {
    PLAYING.set(n.map(|n| n as u8));
}

/// The sound that plays, if one does.
pub fn playing() -> Option<usize> {
    PLAYING.get().map(|n| n as usize)
}

/// Ask the main task to have the Apollo switch the watch off.
pub fn request_power_off() {
    POWER_OFF.store(true, Ordering::Relaxed);
}

/// Whether switching off was asked for since the last call.
pub fn take_power_off() -> bool {
    POWER_OFF.swap(false, Ordering::Relaxed)
}

/// The steps of the seven days before today, the latest last, each
/// with its weekday (1 = Monday); `None` for a day without a count.
pub type PastDays = [Option<(u8, u32)>; 7];
static PAST_DAYS: bus::State<PastDays, 1> = bus::State::new([None; 7]);

/// The past days as the main task last put them.
pub fn past_days() -> PastDays {
    PAST_DAYS.get()
}

/// Put the past days there for the display task (the main task).
pub fn set_past_days(days: PastDays) {
    PAST_DAYS.set(days);
}

static SETTINGS: Mutex<CriticalSectionRawMutex, Cell<Settings>> = Mutex::new(Cell::new(Settings::START));
static SETTINGS_CHANGED: AtomicBool = AtomicBool::new(false);

/// The settings as they are now.
pub fn settings() -> Settings {
    SETTINGS.lock(|cell| cell.get())
}

/// Take the settings read from the file at start.
pub fn load_settings(settings: Settings) {
    SETTINGS.lock(|cell| cell.set(settings));
}

/// Change the settings; the main task writes them to their file.
pub fn change_settings(settings: Settings) {
    SETTINGS.lock(|cell| cell.set(settings));
    SETTINGS_CHANGED.store(true, Ordering::Relaxed);
    // The main task may be waiting for a long while.
    bus::wake_main();
}

/// The settings, if they changed since the last call.
pub fn take_changed_settings() -> Option<Settings> {
    SETTINGS_CHANGED.swap(false, Ordering::Relaxed).then(settings)
}
