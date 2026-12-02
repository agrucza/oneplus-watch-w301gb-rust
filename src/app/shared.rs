//! What the firmware's two tasks tell each other.
//!
//! The main task looks after the Apollo, Bluetooth, the buttons, the
//! sensors and the log file; the display task reads the touch controller
//! and draws. They run in turn on one executor: whichever is waiting for
//! something lets the other one work. Neither holds any of the other's
//! hardware, so all they share is here:
//!
//! - `State`: what the main task knows that the display shows. The main
//!   task puts a fresh copy here on every pass; the display task takes a
//!   copy when it draws.
//! - Events for the screen (clicks, wrist gestures, alerts), in a short
//!   queue. A full queue drops the newest event; that is counted, and the
//!   main task says so in the log. Light readings, four a second, have a
//!   queue of their own, so that they cannot crowd the others out.
//! - Whether the picture is visible, for the main task to tell the Apollo.
//! - A request to switch the watch off, which the main task passes to the
//!   Apollo.
//! - The settings: read from their file before the tasks start, changed
//!   by the display task, written back to the file by the main task.

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::channel::Channel;

use super::alerts::Alert;
use super::controls::Action;
use super::settings::Settings;
use crate::drivers::apollo::messages::{Readings, WristGesture};

#[derive(Clone, Copy)]
pub struct State {
    /// The Apollo's latest sensor values; `None` without an Apollo.
    pub readings: Option<Readings>,
    /// The last light reading, in lux.
    pub lux: Option<u32>,
    pub bluetooth_connected: bool,
    /// A heart-rate measurement is running.
    pub measuring_heart: bool,
    /// The last one ended by itself a moment ago, and why.
    pub heart_stopped: Option<crate::services::heart::Stop>,
    /// A reset comes back to this firmware (`Server::staying`).
    pub stays: bool,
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

static STATE: Mutex<CriticalSectionRawMutex, Cell<State>> = Mutex::new(Cell::new(State {
    readings: None,
    lux: None,
    bluetooth_connected: false,
    measuring_heart: false,
    heart_stopped: None,
    stays: false,
}));
static EVENTS: Channel<CriticalSectionRawMutex, Event, 8> = Channel::new();
/// Light readings in lux, apart from the other events.
static LIGHT: Channel<CriticalSectionRawMutex, u32, 4> = Channel::new();
/// Events that found the queue full, since the last look.
static LOST: AtomicU32 = AtomicU32::new(0);
static VISIBLE: AtomicBool = AtomicBool::new(true);
static POWER_OFF: AtomicBool = AtomicBool::new(false);
static COMPASS: AtomicBool = AtomicBool::new(false);
static GPS: AtomicBool = AtomicBool::new(false);
/// The sound asked for and the sound playing, as numbers in
/// `sounds::SOUNDS`; `NO_SOUND` for none.
static SOUND: AtomicU8 = AtomicU8::new(NO_SOUND);
static PLAYING: AtomicU8 = AtomicU8::new(NO_SOUND);
const NO_SOUND: u8 = 0xFF;

pub fn set_state(state: State) {
    STATE.lock(|cell| cell.set(state));
}

pub fn state() -> State {
    STATE.lock(|cell| cell.get())
}

/// Hand an event to the display task. A light reading that finds its
/// queue full is let go, a newer one follows; any other event that is
/// not taken is counted (`take_lost`).
pub fn send(event: Event) {
    match event {
        Event::Light(lux) => {
            let _ = LIGHT.try_send(lux);
        }
        event => {
            if EVENTS.try_send(event).is_err() {
                LOST.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// How many events were not taken since the last call.
pub fn take_lost() -> u32 {
    LOST.swap(0, Ordering::Relaxed)
}

/// Something the display task looks at by itself has changed.
static NEWS: embassy_sync::signal::Signal<CriticalSectionRawMutex, ()> = embassy_sync::signal::Signal::new();

/// End the display task's wait: something it looks at by itself, and
/// is not sent as an event, has changed (a question over Bluetooth).
pub fn nudge() {
    NEWS.signal(());
}

/// Wait until there is an event for the screen, `limit` at most.
pub async fn wait_event(limit: embassy_time::Duration) {
    let any = embassy_futures::select::select3(EVENTS.ready_to_receive(), LIGHT.ready_to_receive(), NEWS.wait());
    let _ = embassy_time::with_timeout(limit, any).await;
}

/// The next event for the screen, if there is one.
pub fn next_event() -> Option<Event> {
    EVENTS.try_receive().ok().or_else(|| LIGHT.try_receive().ok().map(Event::Light))
}

pub fn set_visible(visible: bool) {
    if VISIBLE.swap(visible, Ordering::Relaxed) != visible {
        // The main task may be waiting with the processor allowed to
        // stop; a lit display ends that.
        crate::hal::wake::nudge();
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
        crate::hal::wake::nudge();
    }
}

/// Whether the compass is wanted.
pub fn compass() -> bool {
    COMPASS.load(Ordering::Relaxed)
}

/// The same for the satellite receiver.
pub fn set_gps(wanted: bool) {
    if GPS.swap(wanted, Ordering::Relaxed) != wanted {
        crate::hal::wake::nudge();
    }
}

pub fn gps() -> bool {
    GPS.load(Ordering::Relaxed)
}

/// Ask the main task to play sound `n` of `sounds::SOUNDS`, or, while
/// one plays, to end it.
pub fn request_sound(n: usize) {
    SOUND.store(n as u8, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// The sound asked for since the last call, if one was.
pub fn take_sound() -> Option<usize> {
    let n = SOUND.swap(NO_SOUND, Ordering::Relaxed);
    (n != NO_SOUND).then_some(n as usize)
}

/// Say which sound plays, for the page that lists them.
pub fn set_playing(n: Option<usize>) {
    PLAYING.store(n.map_or(NO_SOUND, |n| n as u8), Ordering::Relaxed);
}

/// The sound that plays, if one does.
pub fn playing() -> Option<usize> {
    let n = PLAYING.load(Ordering::Relaxed);
    (n != NO_SOUND).then_some(n as usize)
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
static PAST_DAYS: Mutex<CriticalSectionRawMutex, Cell<PastDays>> = Mutex::new(Cell::new([None; 7]));

/// The past days as the main task last put them.
pub fn past_days() -> PastDays {
    PAST_DAYS.lock(|cell| cell.get())
}

/// Put the past days there for the display task (the main task).
pub fn set_past_days(days: PastDays) {
    PAST_DAYS.lock(|cell| cell.set(days));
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
    crate::hal::wake::nudge();
}

/// The settings, if they changed since the last call.
pub fn take_changed_settings() -> Option<Settings> {
    SETTINGS_CHANGED.swap(false, Ordering::Relaxed).then(settings)
}
