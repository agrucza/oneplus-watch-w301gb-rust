//! The light sensor's readings: four a second while the display is lit,
//! none in the dark, and setting the sensor up again when it has lost
//! its settings. The sensor shares its bus with the amplifier, so the
//! bus is handed in (`i2c2_parts`).

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::bus::shared;
use crate::drivers::light::{I2c2Bus, LightSensor, Raw};
use crate::log::Log;

const LIGHT_INTERVAL: Duration = Duration::from_millis(250);
/// After this many readings of nothing in a row (5 s) the light
/// sensor's state register is looked at, and again after as many more;
/// once it has been set up again a few times in vain, only every 60 s.
const LIGHT_NOTHING: u32 = 20;
const LIGHT_NOTHING_SELDOM: u32 = 240;
const LIGHT_RESTARTS_OFTEN: u32 = 5;
/// The sensor reads 0 until its first measurement is finished (measured:
/// 0 after 22 ms, a real value after 270 ms), so wait this long after
/// switching it on.
const LIGHT_FIRST_READING: Duration = Duration::from_millis(400);

pub(crate) struct Light {
    /// The sensor; none if it did not answer at start.
    sensor: Option<LightSensor>,
    last_raw: Option<Raw>,
    /// The last reading in lux.
    pub(crate) last_lux: Option<u32>,
    /// From when the sensor's values can be used.
    ready_at: Instant,
    /// When the sensor was last read.
    read_at: Option<Instant>,
    /// Readings in a row that were nothing at all (no answer, or zero in
    /// both channels, which a sensor without its settings gives and so
    /// does the dark), and whether the sensor is to be set up again.
    nothing: u32,
    restart_due: bool,
    restarts: u32,
    /// The sensor was told to stop measuring, the display being dark,
    /// and how often it was told one or the other.
    resting: bool,
    rests: u32,
    /// Uptime second of the last reading written to the log.
    logged_for: Option<u64>,
    logged: u32,
    /// Highest light channel value logged so far.
    brightest: u16,
}

impl Light {
    /// With the sensor as it was switched on a moment ago.
    pub(crate) fn new(sensor: Option<LightSensor>) -> Self {
        Self {
            sensor,
            last_raw: None,
            last_lux: None,
            ready_at: Instant::now() + LIGHT_FIRST_READING,
            read_at: None,
            nothing: 0,
            restart_due: false,
            restarts: 0,
            resting: false,
            rests: 0,
            logged_for: None,
            logged: 0,
            brightest: 0,
        }
    }
}

impl Light {
    /// Read the light sensor four times a second; returns the brightness in
    /// lux when there is a new reading. The first values and then one
    /// reading every ten seconds go to the log.
    pub(crate) fn poll(&mut self, bus: &mut I2c2Bus, log: &mut Log) -> Option<u32> {
        let light = self.sensor.as_mut()?;
        // The sensor measures only while the display is lit: nothing
        // uses its value in the dark. Said in the log the first times.
        let lit = shared::visible();
        if lit == self.resting {
            self.resting = !lit;
            let taken = if lit { light.measure(bus) } else { light.standby(bus) };
            if lit {
                self.ready_at = Instant::now() + LIGHT_FIRST_READING;
                self.nothing = 0;
            }
            self.rests += 1;
            if self.rests <= 6 || !taken {
                let _ = writeln!(log.stamp(), "light sensor: {}: {}", if lit { "measuring again" } else { "at rest while the display is dark" }, if taken { "taken" } else { "NOT taken" });
            }
        }
        if !lit {
            return None;
        }
        if Instant::now() < self.ready_at || self.read_at.is_some_and(|at| at.elapsed() < LIGHT_INTERVAL) {
            return None;
        }
        self.read_at = Some(Instant::now());
        self.last_raw = light.read(bus);
        self.last_lux = self.last_raw.map(|raw| light.lux(raw));
        // Nothing for a while: the dark, or a sensor that has lost its
        // settings. Its state register tells them apart.
        if self.last_raw.is_none_or(|raw| raw.light == 0 && raw.second == 0) {
            self.nothing += 1;
            let every = if self.restarts < LIGHT_RESTARTS_OFTEN { LIGHT_NOTHING } else { LIGHT_NOTHING_SELDOM };
            if self.nothing % every == 0 {
                if let Some(state) = light.lost(bus) {
                    let _ = match state {
                        Some(state) => writeln!(log.stamp(), "light sensor: its state register reads {:#04x}, not what it read when switched on; it is set up again", state),
                        None => writeln!(log.stamp(), "light sensor: its state register cannot be read; it is set up again"),
                    };
                    self.restart_due = true;
                }
            }
        } else {
            self.nothing = 0;
        }
        let now = Instant::now().as_secs();
        if (self.logged < 5 || now % 10 == 0) && self.logged_for != Some(now) {
            self.logged_for = Some(now);
            self.logged += 1;
            match self.last_raw {
                Some(raw) => {
                    let _ = writeln!(
                        log.stamp(),
                        "light sensor: {} lux (raw {} / {})",
                        light.lux(raw),
                        raw.light,
                        raw.second
                    );
                }
                None => {
                    let _ = writeln!(log.stamp(), "light sensor: no answer");
                }
            }
        }
        // Every new maximum (by a quarter or more) goes to the log, to see
        // how the sensor behaves in bright light.
        if let Some(raw) = self.last_raw {
            if raw.light >= 1000 && raw.light as u32 * 4 >= self.brightest as u32 * 5 {
                self.brightest = raw.light;
                let _ = writeln!(
                    log.stamp(),
                    "light sensor: new maximum, {} lux (raw {} / {})",
                    light.lux(raw),
                    raw.light,
                    raw.second
                );
            }
        }
        self.last_lux
    }
}

impl Light {
    /// Set the sensor up again if `poll` found it lost.
    pub(crate) async fn restore(&mut self, bus: &mut I2c2Bus, log: &mut Log) {
        if !core::mem::take(&mut self.restart_due) {
            return;
        }
        if let Some(light) = self.sensor.as_mut() {
            self.restarts += 1;
            let back = light.restart(bus, log).await;
            let _ = writeln!(log.stamp(), "light sensor: set up again (time {}): {}", self.restarts, if back { "done" } else { "FAILED; tried again later" });
            self.ready_at = Instant::now() + LIGHT_FIRST_READING;
        }
    }
}
