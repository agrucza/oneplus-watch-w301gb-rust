//! What every screen is to be (`docs/system-design.md`, section 10): a
//! unit with its own state that is told things, says what it asks of
//! the system, and draws itself. It touches no chip, no service and no
//! other screen; so it builds and is tested on the PC as it is.
//!
//! Screens are moved to it one by one, and it holds only what the moved
//! ones need: a message, a wish or a piece of data is
//! added here when the screen that needs it moves. Not here yet: what a screen wants next
//! with nothing happening (the second, frames, the Bluetooth link), which
//! comes when the display task waits by it; until then a screen that
//! runs on by itself is told the time with `Tick` on every pass.

use embedded_graphics::primitives::Rectangle;

use crate::logic::date_time::DateTime;
use crate::ui::pages::Page;
use super::overlays::call;
use super::screens::bluetooth::{devices, headphones, pair};
use super::screens::settings as list;
use super::screens::{activity, compass, gps, launcher, music, power, status};
use crate::logic::settings;
use crate::logic::alert::Alert;
use crate::logic::transfer::Progress;
use crate::logic::font::Paint;
use crate::logic::bluetooth::inquiry::NAME_MAX;

/// Everything a screen can be told.
pub enum Message<'a> {
    /// The screen is opened afresh.
    Shown,
    /// The screen is not the one shown (any more).
    Hidden,
    /// A tap, and a finger resting, at a place.
    Tap { x: i32, y: i32 },
    LongPress { x: i32, y: i32 },
    /// Where the finger is, as the touch controller reports it (`None`:
    /// it lifted), for a screen that follows the finger itself, and the
    /// time in ms since the start.
    Finger { at: Option<(i32, i32)>, now_ms: u64 },
    /// The finger on the screen is moving the page away, not what the
    /// screen shows.
    LetGo,
    /// Time has passed: it is `now_ms` since the start. For what runs on
    /// by itself after the finger let it go.
    Tick { now_ms: u64 },
    /// Something the system knows that a screen may show, as it is now.
    Told(Told<'a>),
}

/// Who is connected over Bluetooth: the phone (its hands-free
/// connection), the PC (its serial connection), an audio device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Links {
    pub phone: bool,
    pub pc: bool,
    pub audio: bool,
    /// The audio device's name and its length, where the watch knows
    /// one. It knows none for the phone or the PC.
    pub audio_name: ([u8; NAME_MAX], u8),
}

impl Links {
    pub const NONE: Links = Links { phone: false, pc: false, audio: false, audio_name: ([0; NAME_MAX], 0) };

    /// The name to show in place of the three kinds: the audio
    /// device's, while it alone is connected and has said its name.
    pub fn name(&self) -> Option<&str> {
        let (name, len) = &self.audio_name;
        let alone = self.audio && !self.phone && !self.pc;
        core::str::from_utf8(name.get(..*len as usize)?).ok().filter(|name| alone && !name.is_empty())
    }
}

/// What the system tells a screen about, one subject at a time. A screen
/// takes the subjects it shows and lets the others pass.
pub enum Told<'a> {
    Player(&'a Player<'a>),
    /// The step of the watch's volume setting, from 0.
    Volume(u8),
    /// The clock's time; `None` if the clock is not set.
    Clock(Option<DateTime>),
    Body(Body),
    /// The steps a day the wearer has set as the goal.
    StepGoal(u32),
    /// Who is connected over Bluetooth.
    Links(Links),
    /// The sound that plays, as a number in `logic::audio::sounds`.
    Playing(Option<usize>),
    /// How far a pairing is.
    Pairing(pair::View),
    /// What the satellite receiver reports.
    Gps(gps::View),
    /// The phone call there is, if any.
    Call(Option<call::View>),
    /// The transfer or question over Bluetooth, if there is one.
    Transfer(Option<Progress>),
    /// The search for headphones.
    Search(&'a headphones::Now<'a>),
    /// The paired devices.
    Devices(&'a devices::Paired<'a>),
    /// The compass's latest report, if it has made one, and the time
    /// in ms since the start.
    Compass { report: Option<compass::Heading>, now_ms: u64 },
    /// The day's counts so far, the goal, and the last seven days.
    Activity(activity::View),
    /// Whether a restart comes back to this firmware.
    Stays(bool),
    /// Something new for the wearer.
    Alert(Alert),
    /// The settings as they are.
    Settings(settings::Settings),
    /// Everything the status page shows.
    Status(&'a status::Status),
}

/// What the watch knows of itself and its wearer right now.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Body {
    /// Battery charge in percent and whether power is connected.
    pub battery: Option<(u8, bool)>,
    /// Heart rate in beats a minute, if there is one to show.
    pub heart: Option<u16>,
    /// Steps today, as far as known.
    pub steps: Option<u32>,
}

/// The music player as the system has it.
pub struct Player<'a> {
    pub state: music::State,
    /// The track that is chosen, and how far through it in hundredths.
    pub current: u8,
    pub percent: u8,
    /// How many tracks there are, and a number that changes whenever
    /// the list does.
    pub count: u8,
    pub changes: u8,
    /// Track `n` of the list, if there is one.
    pub track: &'a dyn Fn(usize) -> Option<Track>,
}

/// A track of the player's list.
#[derive(Clone, Copy)]
pub struct Track {
    pub name: music::Row,
    /// It came with the watch and is not to be deleted.
    pub built_in: bool,
}

/// What a screen asks of the system.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wish {
    Player(PlayerWish),
    /// The watch's volume setting to this step.
    Volume(u8),
    /// Play this sound of `logic::audio::sounds`, or end the one that plays.
    Sound(usize),
    /// Go to another screen.
    Open(Page),
    Call(CallWish),
    /// The wearer's answer to a question over Bluetooth.
    Answer(bool),
    /// End the transfer that is under way.
    CancelTransfer,
    Search(SearchWish),
    Devices(DeviceWish),
    /// Restart, switch off, or return to the stock firmware.
    Power(power::Choice),
    /// Change a setting, or open what sets it.
    Setting(settings::Tap),
    /// Open what the launcher's row stands for.
    Launch(launcher::App),
    /// What a row of the settings list leads to.
    Menu(list::Hit),
    /// The value being set is given up (`None`) or saved: the time in
    /// seconds since midnight, or the number.
    Picked(Option<u32>),
}

/// A device is named by its place in the table of paired devices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeviceWish {
    /// Connect to it as an audio device.
    Connect(usize),
    /// End the audio connection there is.
    Disconnect,
    /// Take it out of the table.
    Remove(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchWish {
    /// Play a sound to the headphones that are connected.
    Sound,
    /// Search once more.
    Again,
    /// Connect to the device at this place of the list.
    Connect(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallWish {
    Answer,
    /// End the call, or turn down the one that comes in.
    HangUp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayerWish {
    /// Play track `n` of the list from its start.
    Play(usize),
    Stop,
    Previous,
    /// Play, or pause what plays.
    Toggle,
    Next,
    /// Take track `n` off the watch.
    Delete(usize),
}

pub trait Screen {
    /// Something happened. The answer is what the screen asks of the
    /// system for it, if anything.
    fn on(&mut self, message: Message) -> Option<Wish>;

    /// Hand over the parts of the picture that have come to differ since
    /// this was last asked: each as a rectangle, given to `into`.
    fn changed(&mut self, into: &mut dyn FnMut(Rectangle));

    /// Draw the picture as it is now. Only pixels inside `clip` are
    /// worked out.
    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle);
}
