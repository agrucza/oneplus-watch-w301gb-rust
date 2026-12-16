//! What the watch's sensors say, as the Apollo reports it. The numbers
//! are taken out of its messages in `drivers::apollo::messages`, where
//! the kinds and fields named here are listed too.

/// The latest sensor values the Apollo has reported.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Readings {
    /// Percent, millivolts, USB power present.
    pub battery: Option<(u32, f32, bool)>,
    /// What the Apollo finds wrong with charging, one bit a cause
    /// (field 7 of the battery message; the bits are named in
    /// `logic::alert::ChargeFault`). 0 while nothing is.
    pub charge_fault: u8,
    /// Three temperature sensors, degrees Celsius.
    pub temperatures: Option<[f32; 3]>,
    /// Pascal, metres.
    pub barometer: Option<(f32, f32)>,
    /// The latest wear report.
    pub wear: Option<Wear>,
    /// The Apollo's off-wrist notification (kind `OFF_WRIST`, field 2):
    /// true once the watch has been off the wrist for longer than the
    /// timeout set with `off_wrist_timeout`.
    pub off_wrist_long: Option<bool>,
    /// The Apollo's reported (shutdown type, reset reason).
    pub apollo_reset: Option<(u32, u32)>,
    /// Heart rate in beats per minute from the latest heart report (kind
    /// `HEART`, field 2; the stock app logs that field as "hr" at
    /// 0x0806CB8A). 0 while the Apollo has no result yet.
    pub heart_bpm: Option<u32>,
    /// What the latest heart report says of itself (field 25): 0
    /// nothing yet, 1 valid, 2 failed, 3 not worn (`logic::heart`).
    pub heart_status: Option<u32>,
    /// How many heart reports in a row, up to the latest, said "failed".
    pub heart_failed: u32,
    /// The compass's latest report, while it is switched on.
    pub compass: Option<Compass>,
    /// The satellite receiver's latest report, while it is switched on.
    pub gps: Option<Gps>,
    /// The latest heart rate the Apollo called valid (field 25 = 1) and
    /// of some quality (field 4 at least 3, the limit its own warning for
    /// a high heart rate takes), from a measurement by hand or from its
    /// monitoring. Measured (2026-11-26): the first valid value of a
    /// periodic measurement came with quality 1 and said 100, the next
    /// ones with quality 6 said 70 and 74.
    pub heart_last: Option<u32>,
    /// Steps today, from the latest summary of the day's activity (kind
    /// `DAILY`): the first four bytes of its field 3, which the stock
    /// app's decoder (B.70: 0x08053D56) logs as `rpt->step_number`.
    ///
    /// Read in the Apollo's image 0704: its daily-activity algorithm
    /// runs from start without being asked, counts in RAM and starts at
    /// zero when the day changes (`lcAlgoDaily_pre_cal`, 0x26058). By
    /// that reading a restart of the Apollo starts it at zero too, but
    /// measured (2026-11-24) the count was still there 11 s after a
    /// restart of this firmware: 7629 steps in the evening of a worn
    /// day. Either the Apollo is not restarted with the STM32 or it
    /// gets the count back; not looked into. The summary is sent
    /// (`lcAlgoDaily_send_report_internal`, 0x2847A) when something
    /// changed and only while the Apollo was told the screen is on;
    /// there is no message to ask for it. So this is the count as of
    /// the last time the display was lit.
    pub steps: Option<u32>,
    /// The whole of that summary (`Day`).
    pub day: Option<Day>,
}

/// A wear report (kind `WEAR`).
///
/// How the Apollo decides (`lcAlgoWearWristCheckExe`, 0x3282C in its image;
/// its own log texts name the inputs "cap" and "ir"):
///
///   - Two sensors feed it: the capacitive sensor (near / far) and the
///     optical sensor's infrared check (near / far).
///   - Not worn becomes worn when both have reported "near" and each has
///     done so for at least a second. Reason: `PutOn`.
///   - Worn becomes not worn when the infrared check reports "far"
///     (`InfraredFar`), or when the capacitive sensor reported "far" and a
///     second check confirmed it (`CapacitiveFar`).
///   - Inside the Apollo the state is 8 for worn and 3 for not worn; the
///     message carries 2 and 1.
///
/// The Apollo sends a report when the state has changed and stayed changed
/// for half a second, and once after its start (`Start`). Its capacitive
/// sensor is only on after the setup status (`setup_finished`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Wear {
    pub on_wrist: bool,
    pub reason: WearReason,
    /// Field 4: three status bytes of the capacitive sensor at the moment
    /// of a `CapacitiveFar` removal (`lcAlgoSetCapSensorResult`), 0
    /// otherwise. The stock app only logs it ("offbodyData").
    pub capacitive_status: u32,
}

/// Why the wear state is what it is (field 3 of the report).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WearReason {
    /// The first report after the Apollo's start.
    Start,
    /// Taken off: the infrared check no longer sees skin.
    InfraredFar,
    /// Taken off: the capacitive sensor no longer senses the arm.
    CapacitiveFar,
    /// Put on.
    PutOn,
    /// A value the Apollo's code does not set.
    Other(u32),
}

impl WearReason {
    pub fn name(self) -> &'static str {
        match self {
            WearReason::Start => "first report",
            WearReason::InfraredFar => "infrared sees no skin",
            WearReason::CapacitiveFar => "capacitive sensor senses no arm",
            WearReason::PutOn => "put on",
            WearReason::Other(_) => "unknown reason",
        }
    }
}

/// What the Apollo's wrist-raise algorithm saw (kind `WRIST_GESTURE`,
/// field 2). The Apollo runs it on every motion sample together with the
/// screen state it was told (`screen_status`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WristGesture {
    /// The wrist was raised and turned towards the wearer (value 1). The
    /// stock app turns the screen on (0x08041210).
    Raised,
    /// The wrist was lowered or turned away (value 2). The stock app turns
    /// the screen off if the screen is on and one of its settings has the
    /// value 2; which setting is not read yet.
    Lowered,
    Other(u32),
}

/// The day so far, as the Apollo's summary gives it (kind `DAILY`, the
/// first 42 bytes of field 3; the struct at 0x100337E8 in the Apollo's
/// image 0704, written out by its builder at 0x2847A and read by the
/// stock app's decoder B.70 0x08053D56; the names are those of the
/// Apollo's own log texts). Steps, distance, energy and floors come out
/// of the motion library, whose reckoning was not read; it works from a
/// body of 30 years, 70 kg and 175 cm unless told otherwise (message
/// 128, which this firmware does not send yet).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Day {
    pub steps: u32,
    /// Minutes with more than 100 steps.
    pub exercise_minutes: u16,
    /// Energy, by its size in kilocalories; whether with or without
    /// what a body burns at rest is not known.
    pub calories: u16,
    /// Bit h is set if hour h of the day had a minute of 31 steps or
    /// more; the stock app counts these as the hours stood.
    pub active_hours: u32,
    pub distance_m: u32,
    pub floors: u16,
    /// The day's stress values (1 to 100): average, lowest, highest;
    /// `None` while there are none.
    pub stress: Option<(u8, u8, u8)>,
    /// How long the heart rate was in each of five zones (50 to 60 %
    /// of the highest rate for the age, and so on in steps of ten), in
    /// counts that are about seconds.
    pub heart_zones: [u32; 5],
}

/// What the compass says (kind `COMPASS`), about 23 times a second
/// while it is on (measured): field 2 the heading in degrees as a
/// float, 3 how sure the chip's driver is of its calibration, 4 to 6
/// three more floats from the driver (`MMC5603_angle_data`, 0x99B30 in
/// the Apollo's image).
///
/// Measured 2026-11-26 with the watch turned by hand: the heading went
/// through 137, 291, 306, 335 degrees; field 3 did not come at all at
/// first (so 0: not calibrated) and came once the watch had been moved
/// about. The three floats are about (0.4, 1.9, 0.4) while the quality
/// is 0 and small afterwards, about 0.46 together lying still; what
/// they are is not known.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Compass {
    /// Degrees clockwise from north, 0 up to 360.
    pub heading: f32,
    pub accuracy: u32,
    pub other: [f32; 3],
}

/// What the satellite receiver reports (kind `GPS_REPORT`; encoder in
/// the Apollo's image 0704 at 0x11D84, the stock app's decoder at
/// 0x0806CE44): field 1 the time of the position in seconds since 1970,
/// 2 longitude and 3 latitude in degrees as doubles (east and north
/// positive), 4 satellites used, 5 satellites in view, 6 their numbers
/// and 7 their signals (dB-Hz) as 40 bytes each, 10 the time to the
/// first position in ms, 12 the position's quality (0 none), 14 the
/// speed in km/h as a double. Reports come without a position too, with
/// the satellites in view.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Gps {
    /// A position is there: quality and time to the first one not zero,
    /// the stock app's rule.
    pub fix: bool,
    pub used: u8,
    pub in_view: u8,
    /// The twelve strongest satellites in view, strongest first: number
    /// and signal in dB-Hz; zeros where there are fewer.
    pub strongest: [[u8; 2]; 12],
    /// Latitude and longitude in ten-millionths of a degree.
    pub lat_e7: i32,
    pub lon_e7: i32,
    /// Speed in tenths of a km/h.
    pub speed_dmh: u16,
    /// Seconds since 1970 of the position.
    pub utc: u32,
    /// How long the first position took, in ms; 0 before it.
    pub ttff_ms: u32,
}
