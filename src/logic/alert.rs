//! What the watch has to tell its wearer: an alert, what it is about,
//! and when it came.

/// What an alert is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The Apollo's sedentary reminder: sitting for long.
    Move,
    /// The day's goal in steps is reached, says the Apollo.
    GoalReached,
    /// The heart rate stays high at rest, says the Apollo.
    HighHeart,
    /// The battery has got low.
    LowBattery,
    /// It has got lower still: the second warning.
    CriticalBattery,
    /// The battery is empty and the watch switches itself off.
    Empty,
    /// The Apollo finds something wrong with charging.
    ChargeFault(ChargeFault),
}

/// What the Apollo can find wrong with charging: the bits of its
/// charge-fault value, as its firmware sets them (its routine at
/// 0x77820). The stock app acts on `Charger` and `Voltage` only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChargeFault {
    /// The side on the skin at 42 C or more, twice in a row.
    SkinWarm,
    /// The battery at 50 to 55 C on the charger.
    BatteryWarm,
    /// The battery at 0 C or less on the charger.
    BatteryCold,
    /// The battery at 55 C or more on the charger.
    BatteryHot,
    /// The side on the skin at 60 C or more.
    SkinHot,
    /// The charger chip reports a fault of its input.
    Charger,
    /// The battery at 4.5 V or more on the charger.
    Voltage,
}

impl ChargeFault {
    /// Each fault with its bit.
    pub const ALL: [(u8, ChargeFault); 7] = [
        (0x01, ChargeFault::SkinWarm),
        (0x02, ChargeFault::BatteryWarm),
        (0x04, ChargeFault::BatteryCold),
        (0x08, ChargeFault::BatteryHot),
        (0x10, ChargeFault::SkinHot),
        (0x20, ChargeFault::Charger),
        (0x40, ChargeFault::Voltage),
    ];

    /// The faults whose bits are set in `mask`.
    pub fn of(mask: u8) -> impl Iterator<Item = ChargeFault> {
        Self::ALL.into_iter().filter(move |(bit, _)| mask & bit != 0).map(|(_, fault)| fault)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Alert {
    pub kind: Kind,
    /// When it came, as hour and minute; `None` without a clock.
    pub at: Option<(u8, u8)>,
}
