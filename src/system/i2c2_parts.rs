//! The I2C bus the light sensor and the amplifier share, and what the
//! main task holds on it: the light sensor's readings (`light`) and
//! the audio chain (`audio::chain`), with the volume its files lie on.

use crate::drivers::light::I2c2Bus;
use crate::log::Log;
use crate::system::audio::chain::Audio;
use crate::system::light::Light;
use crate::system::storage;

pub(crate) struct I2c2Parts {
    pub(crate) bus: I2c2Bus,
    /// Sound, and the pin that wakes the codec; `None` on a board
    /// revision whose steps are not known.
    pub(crate) audio: Option<(Audio, embassy_stm32::gpio::Output<'static>)>,
    /// The volume with the stock app's files (codec settings, sounds).
    pub(crate) image: storage::Partition,
    pub(crate) light: Light,
}

impl I2c2Parts {
    /// Read the light sensor (`Light::poll`).
    pub(crate) fn poll_light(&mut self, log: &mut Log) -> Option<u32> {
        self.light.poll(&mut self.bus, log)
    }

    /// Set the light sensor up again if it was found lost.
    pub(crate) async fn restore_light(&mut self, log: &mut Log) {
        self.light.restore(&mut self.bus, log).await
    }
}
