//! What the user can set on the watch, and the file it is kept in.
//!
//! Each of them is something the firmware acts on: how bright the
//! display is (by the light, or one of four fixed steps), after how long
//! without a finger or a button it goes dark, whether raising the wrist
//! lights it, quiet hours (the Apollo's do-not-disturb: no display on a
//! raised wrist, and no vibration for a reminder), and the reminder to
//! move after sitting for long (the Apollo's sedentary reminder).
//!
//! The file is text, a line a setting ("display_off=15"), so that it can
//! be read and written by hand. A line that is not understood is left
//! out; whatever is missing keeps its start value. The two daily times
//! ("quiet_time=22:00-07:00") are set on a page of their own
//! (`ui::picker`), opened by a tap on the time.

/// The most the file's text takes.
pub const FILE_SIZE: usize = 384;
/// The fixed brightness steps there are.
pub const LEVELS: u8 = 4;
/// The times to choose from after which the display goes dark, seconds.
pub const TIMEOUTS: [u16; 4] = [10, 15, 30, 60];
/// The limits to choose from for the warning about a high heart rate at
/// rest, in beats a minute; `None` is no warning.
pub const HEART_ALERTS: [Option<u8>; 7] = [None, Some(100), Some(110), Some(120), Some(130), Some(140), Some(150)];
/// The daily step goals to choose from.
pub const STEP_GOALS: [u32; 5] = [6_000, 8_000, 10_000, 12_000, 15_000];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    /// `None`: the brightness follows the light. `Some(n)`: fixed step
    /// `n`, counted from 0.
    pub brightness: Option<u8>,
    /// Dark after this many seconds without a finger or a button.
    pub display_off_s: u16,
    /// Raising the wrist lights the display.
    pub raise_to_wake: bool,
    /// Quiet hours are kept, and from when to when (`Window`).
    pub quiet: bool,
    pub quiet_time: Window,
    /// The reminder to move is on, and from when to when.
    pub move_reminder: bool,
    pub move_time: Window,
    /// The steps a day at which the watch face's arc is full.
    pub step_goal: u32,
    /// Whether the Apollo measures the heart rate by itself.
    pub heart_monitor: HeartMonitor,
    /// The Apollo warns when the heart rate at rest stays at or above
    /// this many beats a minute; `None`: no warning. It can only do so
    /// while it measures by itself (`heart_monitor`).
    pub heart_alert: Option<u8>,
    /// How loud sounds are, 0 (quiet) up to `VOLUMES - 1`.
    pub volume: u8,
    /// Whether things that happen (the charger put on, the battery low,
    /// the reminder to move) are told by a sound.
    pub event_sounds: bool,
    /// The apps opened last, for the launcher's shelf.
    pub recent: crate::logic::apps::Recent,
    /// The wearer's body, for the Apollo's reckoning of distance and
    /// energy.
    pub body: Body,
}

/// The wearer's body, as far as it was set. What is not set the Apollo
/// takes its own value for: a woman of 30 years, 70 kg and 175 cm.
///
/// These are the wearer's own and stay out of the log: printed, a
/// `Body` only says whether anything is set.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Body {
    pub male: Option<bool>,
    pub born: Option<u16>,
    pub weight_kg: Option<u16>,
    pub height_cm: Option<u16>,
}

/// What the wheels for the body offer: the least, the most, and where
/// a wheel stands while nothing is set.
pub const BORN: (u16, u16, u16) = (1920, 2020, 1990);
pub const WEIGHT_KG: (u16, u16, u16) = (30, 250, 70);
pub const HEIGHT_CM: (u16, u16, u16) = (100, 230, 175);

impl Body {
    pub const NOT_SET: Body = Body { male: None, born: None, weight_kg: None, height_cm: None };

    pub fn is_set(&self) -> bool {
        *self != Self::NOT_SET
    }

    /// The age in `year`, if the year of birth is set; 1 to 149.
    pub fn age(&self, year: u16) -> Option<u8> {
        self.born.map(|born| year.saturating_sub(born).clamp(1, 149) as u8)
    }
}

impl core::fmt::Debug for Body {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(if self.is_set() { "Body(set)" } else { "Body(not set)" })
    }
}

/// How many steps of loudness there are.
pub const VOLUMES: u8 = 4;

/// The Apollo's own heart-rate monitoring, while the watch is worn. Its
/// periodic kind cannot be given another rhythm: 30 seconds in every
/// ten and a half minutes are fixed in the Apollo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeartMonitor {
    Off,
    Periodic,
    Always,
}

impl HeartMonitor {
    pub const ALL: [HeartMonitor; 3] = [HeartMonitor::Off, HeartMonitor::Periodic, HeartMonitor::Always];

    /// The mode for the Apollo (`messages::heart_monitor`).
    pub fn mode(self) -> u8 {
        match self {
            HeartMonitor::Off => 0,
            HeartMonitor::Periodic => 1,
            HeartMonitor::Always => 2,
        }
    }

    /// The word in the settings file.
    fn word(self) -> &'static str {
        match self {
            HeartMonitor::Off => "off",
            HeartMonitor::Periodic => "periodic",
            HeartMonitor::Always => "always",
        }
    }
}

/// A stretch of the day, from and to in minutes since midnight. The
/// Apollo's rule for its windows (`lcAlgoCheckDNDMode`, 0x371C0 in its
/// image), which this firmware keeps too: with from before to, both
/// minutes belong to it; otherwise it runs over midnight, and from equal
/// to to is the whole day.
pub type Window = (u16, u16);

/// Whether minute `now` of the day lies in `window`.
pub fn within(window: Window, now: u16) -> bool {
    let (from, to) = window;
    if from < to { from <= now && now <= to } else { now >= from || now < to }
}

/// What a tap on the page changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tap {
    Brightness(Option<u8>),
    DisplayOff(u16),
    RaiseToWake,
    Quiet,
    MoveReminder,
    /// The time beside a switch was tapped: it is to be set (on the
    /// page `ui::picker`). Changes nothing by itself.
    PickQuietTime,
    PickMoveTime,
    /// The same for the year of birth, the weight and the height.
    PickBorn,
    PickWeight,
    PickHeight,
    /// The body as it was set there.
    Body(Body),
    /// The next of female and male.
    NextSex,
    /// A time that was set there.
    QuietTime(Window),
    MoveTime(Window),
    /// The next of the choices there are, round and round: for a row of
    /// the settings list, which has no room for a button each.
    NextBrightness,
    NextDisplayOff,
    NextStepGoal,
    NextHeartMonitor,
    NextHeartAlert,
    NextVolume,
    /// A volume step chosen outright, from 0 (the music page's buttons).
    Volume(u8),
    EventSounds,
}

/// The entry after `now` in `choices`, the first after the last; the
/// first if `now` is none of them.
fn next<T: Copy + PartialEq>(choices: &[T], now: T) -> T {
    let at = choices.iter().position(|&choice| choice == now).map_or(0, |n| (n + 1) % choices.len());
    choices[at]
}

/// "22:00-07:00" as a window.
fn parse_window(text: &str) -> Option<Window> {
    let minutes = |text: &str| {
        let (hours, minutes) = text.trim().split_once(':')?;
        let (hours, minutes) = (hours.parse::<u16>().ok()?, minutes.parse::<u16>().ok()?);
        (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
    };
    let (from, to) = text.split_once('-')?;
    Some((minutes(from)?, minutes(to)?))
}

impl Settings {
    /// The settings of a watch that has no file yet.
    /// The two daily times are the stock firmware's start values.
    pub const START: Settings = Settings {
        brightness: None,
        display_off_s: 15,
        raise_to_wake: true,
        quiet: false,
        quiet_time: (22 * 60, 7 * 60),
        move_reminder: false,
        move_time: (9 * 60, 21 * 60),
        step_goal: 10_000,
        heart_monitor: HeartMonitor::Off,
        heart_alert: None,
        volume: 0,
        event_sounds: false,
        recent: [None; crate::logic::apps::SHELF],
        body: Body::NOT_SET,
    };

    /// Whether the quiet hours are on and minute `now` of the day lies
    /// in them.
    pub fn quiet_at(&self, now: u16) -> bool {
        self.quiet && within(self.quiet_time, now)
    }

    /// The settings a file's text holds.
    pub fn parse(text: &[u8]) -> Settings {
        let mut settings = Settings::START;
        for line in text.split(|&b| b == b'\n') {
            let Ok(line) = core::str::from_utf8(line) else {
                continue;
            };
            let Some((name, value)) = line.trim().split_once('=') else {
                continue;
            };
            match (name.trim(), value.trim()) {
                ("brightness", "auto") => settings.brightness = None,
                ("brightness", step) => {
                    if let Some(step) = step.parse::<u8>().ok().filter(|step| (1..=LEVELS).contains(step)) {
                        settings.brightness = Some(step - 1);
                    }
                }
                ("display_off", seconds) => {
                    if let Some(seconds) = seconds.parse().ok().filter(|seconds| TIMEOUTS.contains(seconds)) {
                        settings.display_off_s = seconds;
                    }
                }
                ("raise_to_wake", "on") => settings.raise_to_wake = true,
                ("raise_to_wake", "off") => settings.raise_to_wake = false,
                ("event_sounds", "on") => settings.event_sounds = true,
                ("event_sounds", "off") => settings.event_sounds = false,
                ("last_used", names) => {
                    // Names not known (any more) are left out.
                    let mut recent = [None; crate::logic::apps::SHELF];
                    for (place, app) in recent.iter_mut().zip(names.split(',').filter_map(|name| crate::logic::apps::App::named(name.trim()))) {
                        *place = Some(app);
                    }
                    settings.recent = recent;
                }
                ("body_sex", "male") => settings.body.male = Some(true),
                ("body_sex", "female") => settings.body.male = Some(false),
                ("body_born", year) => settings.body.born = year.parse().ok().filter(|year| (BORN.0..=BORN.1).contains(year)),
                ("body_weight_kg", kg) => settings.body.weight_kg = kg.parse().ok().filter(|kg| (WEIGHT_KG.0..=WEIGHT_KG.1).contains(kg)),
                ("body_height_cm", cm) => settings.body.height_cm = cm.parse().ok().filter(|cm| (HEIGHT_CM.0..=HEIGHT_CM.1).contains(cm)),
                ("quiet", "on") => settings.quiet = true,
                ("quiet", "off") => settings.quiet = false,
                ("move_reminder", "on") => settings.move_reminder = true,
                ("move_reminder", "off") => settings.move_reminder = false,
                ("step_goal", steps) => {
                    if let Some(steps) = steps.parse().ok().filter(|steps| STEP_GOALS.contains(steps)) {
                        settings.step_goal = steps;
                    }
                }
                ("heart_monitor", word) => {
                    if let Some(&monitor) = HeartMonitor::ALL.iter().find(|monitor| monitor.word() == word) {
                        settings.heart_monitor = monitor;
                    }
                }
                ("heart_alert", "off") => settings.heart_alert = None,
                ("heart_alert", limit) => {
                    if let Some(limit) = limit.parse::<u8>().ok().filter(|limit| HEART_ALERTS.contains(&Some(*limit))) {
                        settings.heart_alert = Some(limit);
                    }
                }
                ("volume", step) => {
                    if let Some(step) = step.parse::<u8>().ok().filter(|step| (1..=VOLUMES).contains(step)) {
                        settings.volume = step - 1;
                    }
                }
                ("quiet_time", window) => settings.quiet_time = parse_window(window).unwrap_or(settings.quiet_time),
                ("move_time", window) => settings.move_time = parse_window(window).unwrap_or(settings.move_time),
                _ => {}
            }
        }
        settings
    }

    /// The file's text for these settings, written into `out`. Returns
    /// its length.
    pub fn text(&self, out: &mut [u8; FILE_SIZE]) -> usize {
        use core::fmt::Write;
        struct Into<'a>(&'a mut [u8; FILE_SIZE], usize);
        impl Write for Into<'_> {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                let n = s.len().min(self.0.len() - self.1);
                self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
                self.1 += n;
                Ok(())
            }
        }
        let mut into = Into(out, 0);
        match self.brightness {
            None => {
                let _ = writeln!(into, "brightness=auto");
            }
            Some(step) => {
                let _ = writeln!(into, "brightness={}", step + 1);
            }
        }
        let _ = writeln!(into, "display_off={}", self.display_off_s);
        let on = |on: bool| if on { "on" } else { "off" };
        let _ = writeln!(into, "raise_to_wake={}", on(self.raise_to_wake));
        let time = |(from, to): Window| (from / 60, from % 60, to / 60, to % 60);
        let (a, b, c, d) = time(self.quiet_time);
        let _ = writeln!(into, "quiet={}", on(self.quiet));
        let _ = writeln!(into, "quiet_time={:02}:{:02}-{:02}:{:02}", a, b, c, d);
        let (a, b, c, d) = time(self.move_time);
        let _ = writeln!(into, "move_reminder={}", on(self.move_reminder));
        let _ = writeln!(into, "move_time={:02}:{:02}-{:02}:{:02}", a, b, c, d);
        let _ = writeln!(into, "step_goal={}", self.step_goal);
        let _ = writeln!(into, "heart_monitor={}", self.heart_monitor.word());
        match self.heart_alert {
            None => {
                let _ = writeln!(into, "heart_alert=off");
            }
            Some(limit) => {
                let _ = writeln!(into, "heart_alert={}", limit);
            }
        }
        let _ = writeln!(into, "volume={}", self.volume + 1);
        let _ = writeln!(into, "event_sounds={}", on(self.event_sounds));
        let _ = write!(into, "last_used=");
        for (n, app) in self.recent.iter().flatten().enumerate() {
            let _ = write!(into, "{}{}", if n > 0 { "," } else { "" }, app.name());
        }
        let _ = writeln!(into);
        if let Some(male) = self.body.male {
            let _ = writeln!(into, "body_sex={}", if male { "male" } else { "female" });
        }
        for (name, value) in [("body_born", self.body.born), ("body_weight_kg", self.body.weight_kg), ("body_height_cm", self.body.height_cm)] {
            if let Some(value) = value {
                let _ = writeln!(into, "{}={}", name, value);
            }
        }
        into.1
    }

    /// The settings after `tap`.
    pub fn after(self, tap: Tap) -> Settings {
        match tap {
            Tap::Brightness(brightness) => Settings { brightness, ..self },
            Tap::DisplayOff(display_off_s) => Settings { display_off_s, ..self },
            Tap::RaiseToWake => Settings { raise_to_wake: !self.raise_to_wake, ..self },
            Tap::Quiet => Settings { quiet: !self.quiet, ..self },
            Tap::MoveReminder => Settings { move_reminder: !self.move_reminder, ..self },
            Tap::PickQuietTime | Tap::PickMoveTime | Tap::PickBorn | Tap::PickWeight | Tap::PickHeight => self,
            Tap::Body(body) => Settings { body, ..self },
            Tap::NextSex => Settings { body: Body { male: Some(self.body.male != Some(true)), ..self.body }, ..self },
            Tap::QuietTime(quiet_time) => Settings { quiet_time, ..self },
            Tap::MoveTime(move_time) => Settings { move_time, ..self },
            Tap::NextBrightness => {
                let brightness = match self.brightness {
                    None => Some(0),
                    Some(step) if step + 1 < LEVELS => Some(step + 1),
                    Some(_) => None,
                };
                Settings { brightness, ..self }
            }
            Tap::NextDisplayOff => Settings { display_off_s: next(&TIMEOUTS, self.display_off_s), ..self },
            Tap::NextStepGoal => Settings { step_goal: next(&STEP_GOALS, self.step_goal), ..self },
            Tap::NextHeartMonitor => Settings { heart_monitor: next(&HeartMonitor::ALL, self.heart_monitor), ..self },
            Tap::NextHeartAlert => Settings { heart_alert: next(&HEART_ALERTS, self.heart_alert), ..self },
            Tap::NextVolume => Settings { volume: (self.volume + 1) % VOLUMES, ..self },
            Tap::Volume(step) => Settings { volume: step.min(VOLUMES - 1), ..self },
            Tap::EventSounds => Settings { event_sounds: !self.event_sounds, ..self },
        }
    }
}
