//! Sound out of the speaker: the audio codec (Cirrus CS47L15), the
//! speaker amplifier (Awinic AW8896) and the STM32's audio port (SAI1),
//! set up for one sound file and switched off again after it, as the
//! stock app does for its factory speaker test (`wav_play`, 0x080BCACC in
//! B.70). Its everyday sounds take another way, through the Bluetooth
//! chip; this one needs nothing but what is on the STM32.
//!
//! Two parts work together. `Audio` belongs to the main task, which has
//! the sensor bus the amplifier is on: `start` brings codec and
//! amplifier up for a file and `stop` takes them down. The samples are
//! sent by a task of their own (`player`), so that a sound of some
//! seconds does not hold the rest of the firmware up; it says when it
//! is through (`player::finished`), and can be cut short
//! (`player::cut`).
//!
//! The chain, each link read in the stock app and since seen to answer
//! on the watch (2026-11-26): the codec (`drivers::codec`), the
//! amplifier (`drivers::amplifier`) and the audio port (`player`). What
//! codec and amplifier are set up with are files (`files`).

use core::fmt::Write;

use embassy_stm32::gpio::{Level, Output, OutputType, Speed};
use embassy_stm32::spi::{self, Spi};
use embassy_stm32::time::Hertz;
use embassy_stm32::timer::simple_pwm::{PwmPin, SimplePwm};
use embassy_stm32::{peripherals, Peri};
use embassy_time::Timer;

use super::files::{self, CODEC_FILES, VOICE_FILES};
use super::player::{self, Job, Port, RECORD_RATE};
use crate::boot::watchdog;
use crate::drivers::amplifier;
use crate::drivers::codec::{self, Codec};
use crate::drivers::light::I2c2Bus;
use crate::log::Log;
use crate::logic::audio::wav::{self, Wav};
use crate::system::storage::{self, Partition};

pub struct Resources {
    pub amplifier_supply: Peri<'static, peripherals::PG6>,
    pub amplifier_reset: Peri<'static, peripherals::PG10>,
    pub codec_reset: Peri<'static, peripherals::PB6>,
    pub codec_select: Peri<'static, peripherals::PB12>,
    pub codec_spi: Peri<'static, peripherals::SPI2>,
    pub codec_clock: Peri<'static, peripherals::PB10>,
    pub codec_out: Peri<'static, peripherals::PC1>,
    pub codec_in: Peri<'static, peripherals::PC2>,
    pub master_clock_timer: Peri<'static, peripherals::TIM2>,
    pub master_clock: Peri<'static, peripherals::PA3>,
    pub port: Port,
}

/// The codec's and the amplifier's side, without the port.
struct Control {
    codec_select: Peri<'static, peripherals::PB12>,
    codec_spi: Peri<'static, peripherals::SPI2>,
    codec_clock: Peri<'static, peripherals::PB10>,
    codec_out: Peri<'static, peripherals::PC1>,
    codec_in: Peri<'static, peripherals::PC2>,
    master_clock_timer: Peri<'static, peripherals::TIM2>,
    master_clock: Peri<'static, peripherals::PA3>,
}

/// The amplifier's supply and the two resets. The driver holds these
/// lines all the time: low between sounds, which is how the stock app
/// leaves them (0x080A9A78), and not let go, since a pin that is given up
/// floats.
struct Lines {
    amplifier_supply: Output<'static>,
    amplifier_reset: Output<'static>,
    codec_reset: Output<'static>,
}

/// What is switched on while a sound plays; given up, it all goes off.
struct Live {
    codec: Codec,
    _clock: SimplePwm<'static, peripherals::TIM2>,
    /// The amplifier was started (not so for a recording).
    amplifier: bool,
    /// It is up for a phone call: nothing is sent, and nothing ends it
    /// but `stop`.
    voice: bool,
}

/// What to play.
#[derive(Clone, Copy)]
pub enum Sound {
    /// A WAV file on the image volume.
    File(&'static str),
    /// What was last recorded from the microphone.
    Recording,
}

pub struct Audio {
    r: Control,
    lines: Lines,
    live: Option<Live>,
}

impl Audio {
    /// The driver for the main task, and the port for the player task.
    pub fn new(r: Resources) -> (Self, Port) {
        let lines = Lines {
            amplifier_supply: Output::new(r.amplifier_supply, Level::Low, Speed::Low),
            amplifier_reset: Output::new(r.amplifier_reset, Level::Low, Speed::Low),
            codec_reset: Output::new(r.codec_reset, Level::Low, Speed::Low),
        };
        let control = Control {
            codec_select: r.codec_select,
            codec_spi: r.codec_spi,
            codec_clock: r.codec_clock,
            codec_out: r.codec_out,
            codec_in: r.codec_in,
            master_clock_timer: r.master_clock_timer,
            master_clock: r.master_clock,
        };
        (Self { r: control, lines, live: None }, r.port)
    }

    /// True from `start` to `stop`.
    pub fn playing(&self) -> bool {
        self.live.is_some()
    }

    /// Bring codec and amplifier up for the sound file `path` on the
    /// volume `image` and have the player task send it, at `volume` (the
    /// codec's mixer value). `codec_awake` is PB1, low between sounds;
    /// `files` is the volume with the amplifier's files. Every step is
    /// logged; the first one that fails ends it, with everything off
    /// again. True if the sound is on its way: then `stop` has to follow
    /// once `finished` says so.
    #[allow(clippy::too_many_arguments)]
    pub async fn start(&mut self, codec_awake: &mut Output<'static>, bus: &mut I2c2Bus, image: Partition, files: Partition, sound: Sound, volume: u32, log: &mut Log) -> bool {
        if self.live.is_some() {
            return false;
        }
        let (path, wav) = match sound {
            Sound::File(path) => {
                // What the file holds.
                let mut head = [0u8; 1024];
                let wav = match storage::FileReader::open(image, path) {
                    Ok(mut reader) => {
                        let n = reader.read(&mut head).unwrap_or(0);
                        reader.close();
                        wav::parse(&head[..n])
                    }
                    Err(_) => None,
                };
                (path, wav.filter(|w| w.bits == 16 && (1..=2).contains(&w.channels)))
            }
            Sound::Recording => {
                let samples = player::recorded();
                ("the recording", (samples > 0).then_some(Wav { channels: 1, rate: RECORD_RATE, bits: 16, data_at: 0, data_len: samples * 2 }))
            }
        };
        let _ = writeln!(log.stamp(), "sound: {} at volume {:#06x}", path, volume);
        if matches!(sound, Sound::Recording) {
            let _ = writeln!(log.stamp(), "sound: the recording is played {} times as loud as recorded", player::replay_gain());
        }
        let Some(wav) = wav else {
            let _ = writeln!(log.stamp(), "sound: {} is not there, or no WAV file of 16-bit samples in one or two channels", path);
            return false;
        };
        let Some(&(_, codec_file)) = CODEC_FILES.iter().find(|(rate, _)| *rate == wav.rate) else {
            let _ = writeln!(log.stamp(), "sound: {} Hz; the codec has settings for 48000 and 44100 only", wav.rate);
            return false;
        };
        let mut live = self.up(codec_awake, true).await;
        let ready = chain(&mut live.codec, bus, image, files, codec_file, wav.rate, volume, true, None, false, log).await;
        self.live = Some(live);
        if !ready {
            self.stop(codec_awake, bus, log);
            return false;
        }
        player::begin(match sound {
            Sound::File(path) => Job::File(image, path, wav),
            Sound::Recording => Job::Recording(wav),
        });
        true
    }

    /// Bring the codec up and have the player task record two seconds
    /// from the microphone into memory, as the stock app's microphone
    /// test does (0x080BE39A): the codec with the settings it has for
    /// playing at 48 kHz, which put the microphone on its second audio
    /// port, and nothing else; the amplifier stays off. True if the
    /// recording is on its way: then `stop` has to follow once `finished`
    /// says so.
    pub async fn record(&mut self, codec_awake: &mut Output<'static>, bus: &mut I2c2Bus, image: Partition, files: Partition, log: &mut Log) -> bool {
        if self.live.is_some() {
            return false;
        }
        let _ = writeln!(log.stamp(), "sound: recording from the microphone");
        let mut live = self.up(codec_awake, false).await;
        let ready = chain(&mut live.codec, bus, image, files, CODEC_FILES[0].1, RECORD_RATE, codec::VOLUME_QUIET, false, Some(codec::INPUT_RECORDING), false, log).await;
        self.live = Some(live);
        if !ready {
            self.stop(codec_awake, bus, log);
            return false;
        }
        player::begin(Job::Record);
        true
    }

    /// True while codec and amplifier are up for a phone call.
    pub fn in_voice(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.voice)
    }

    /// Bring codec and amplifier up for a phone call, as the stock app
    /// does when the phone hands the call's sound over (0x080A9C22,
    /// 0x080BDCB2). The sound itself does not come by here: the
    /// Bluetooth chip and the codec pass it between them, and the
    /// codec's signal processor takes the speaker's echo out of what
    /// the microphone hears. `wide` is for sound at 16 kHz, `level` the
    /// volume step. True if it is up: then `stop` has to follow when
    /// the sound goes back to the phone.
    #[allow(clippy::too_many_arguments)]
    pub async fn voice(&mut self, codec_awake: &mut Output<'static>, bus: &mut I2c2Bus, image: Partition, files: Partition, wide: bool, level: u8, log: &mut Log) -> bool {
        if self.live.is_some() {
            return false;
        }
        let _ = writeln!(log.stamp(), "sound: a phone call, {} kHz, volume step {}", if wide { 16 } else { 8 }, level);
        let mut live = self.up(codec_awake, true).await;
        live.voice = true;
        // The amplifier's port runs at 48 kHz in a call too.
        let ready = chain(&mut live.codec, bus, image, files, VOICE_FILES[wide as usize], 48_000, codec::voice_volume(level), true, None, true, log).await;
        self.live = Some(live);
        if !ready {
            self.stop(codec_awake, bus, log);
        }
        ready
    }

    /// Set a call's volume step while the call's sound is here.
    pub fn voice_level(&mut self, level: u8, log: &mut Log) {
        if let Some(live) = self.live.as_mut().filter(|live| live.voice) {
            let taken = live.codec.set_voice_volume(codec::voice_volume(level));
            let _ = writeln!(log.stamp(), "sound: the call's volume step {}: {}", level, if taken { "set" } else { "NOT set" });
        }
    }

    /// Supplies, clock and buses on, in the stock app's order
    /// (0x080A9B88); `amplifier` says whether it will be started.
    async fn up(&mut self, codec_awake: &mut Output<'static>, amplifier: bool) -> Live {

        // Safety: the pins and peripherals are this driver's own, and
        // nothing made of them is alive (`live` is `None`).
        let r = &self.r;
        let pb12 = unsafe { r.codec_select.clone_unchecked() };
        let (spi2, pb10, pc1, pc2) = unsafe { (r.codec_spi.clone_unchecked(), r.codec_clock.clone_unchecked(), r.codec_out.clone_unchecked(), r.codec_in.clone_unchecked()) };
        let (tim2, pa3) = unsafe { (r.master_clock_timer.clone_unchecked(), r.master_clock.clone_unchecked()) };

        // Up, in the stock app's order (0x080A9B88).
        self.lines.amplifier_reset.set_low();
        let select = Output::new(pb12, Level::High, Speed::VeryHigh);
        let mut config = spi::Config::default();
        config.mode = spi::MODE_0;
        config.frequency = Hertz(7_500_000);
        let codec = Spi::new_blocking(spi2, pb10, pc1, pc2, config);
        let clock_pin = PwmPin::new(pa3, OutputType::PushPull);
        let mut clock = SimplePwm::new(tim2, None, None, None, Some(clock_pin), Hertz(3_000_000), Default::default());
        {
            let mut channel = clock.ch4();
            channel.set_duty_cycle(channel.max_duty_cycle() / 2);
            channel.enable();
        }
        codec_awake.set_high();
        self.lines.amplifier_supply.set_high();
        self.lines.codec_reset.set_high();
        self.lines.amplifier_reset.set_high();
        Timer::after_millis(5).await;
        self.lines.amplifier_reset.set_low();
        Timer::after_millis(15).await;
        watchdog::feed();
        Live { codec: Codec::new(codec, select), _clock: clock, amplifier, voice: false }
    }

    /// Take codec and amplifier down again (0x080A9A78): the amplifier
    /// muted and powered down, then the supplies, the buses, the clock
    /// and the resets.
    pub fn stop(&mut self, codec_awake: &mut Output<'static>, bus: &mut I2c2Bus, log: &mut Log) {
        let Some(live) = self.live.take() else {
            return;
        };
        let amplifier = live.amplifier;
        let muted = amplifier && amplifier::mute(bus);
        let down = amplifier && amplifier::power_down(bus);
        codec_awake.set_low();
        self.lines.amplifier_supply.set_low();
        drop(live);
        self.lines.amplifier_reset.set_low();
        self.lines.codec_reset.set_low();
        watchdog::feed();
        if !amplifier {
            let _ = writeln!(log.stamp(), "sound: codec and clock off");
            return;
        }
        let _ = writeln!(
            log.stamp(),
            "sound: amplifier {} and {}, codec and clock off",
            if muted { "muted" } else { "NOT seen to mute" },
            if down { "powered down" } else { "NOT seen to power down" }
        );
    }
}

/// Codec set up for `rate` and, with `amplifier`, the amplifier started
/// and unmuted. With `voice` the codec is set up for a phone call: its
/// signal processor's program and parameters follow the settings, and
/// `volume` is the call's. Leaves the
/// amplifier as it is if a step fails; the caller takes everything down.
#[allow(clippy::too_many_arguments)]
async fn chain(codec: &mut Codec, bus: &mut I2c2Bus, image: Partition, files: Partition, codec_file: &str, rate: u32, volume: u32, amplifier: bool, input: Option<u32>, voice: bool, log: &mut Log) -> bool {
    let id = codec.id();
    if id != 0x6370 {
        let _ = writeln!(log.stamp(), "sound: the codec's register 0 reads {:#06x}, not 0x6370", id);
        return false;
    }
    // The codec's settings.
    let Some(mut taken) = files::codec_settings(codec, image, codec_file, input, log).await else {
        return false;
    };
    if voice {
        if !files::codec_program(codec, image, files::VOICE_PROGRAM, log) {
            return false;
        }
        let Some(parameters) = files::codec_settings(codec, image, files::VOICE_PARAMETERS, None, log).await else {
            return false;
        };
        // The call's sound on its way to the amplifier.
        taken &= parameters && codec.set_voice_volume(volume);
    } else {
        taken &= codec.set_volume(volume);
    }
    // The amplifier wants the bit clock for 5 ms before it is spoken to.
    Timer::after_millis(20).await;
    watchdog::feed();
    let status = codec.clock_status();
    let _ = writeln!(log.stamp(), "sound: codec settings {} for {} Hz, clock status {:#06x}, volume {:#06x}", if taken { "taken" } else { "NOT all taken" }, rate, status, codec.volume(voice));
    if !taken || !amplifier {
        return taken;
    }

    let Some(version) = amplifier::begin(bus, rate, log).await else {
        return false;
    };
    let patch_file = match version {
        0 => files::PATCH_FILES[0],
        0xDEAC_97D6 => files::PATCH_FILES[1],
        _ => {
            let _ = writeln!(log.stamp(), "sound: amplifier ROM version {:#010x}: no patch is known for it", version);
            return false;
        }
    };
    let mut patch_buffer = [0u8; 512];
    let mut settings_buffer = [0u8; 128];
    let settings_file = if voice { files::VOICE_SETTINGS_FILE } else { files::SETTINGS_FILE };
    let (Some(patch), Some(settings)) = (files::read_file(files, patch_file, &mut patch_buffer), files::read_file(files, settings_file, &mut settings_buffer)) else {
        let _ = writeln!(log.stamp(), "sound: {} or {} is not on the log volume (put them there with tools/ota.sh put)", patch_file, settings_file);
        return false;
    };
    amplifier::bring_up(bus, version, patch_file, patch, settings, log).await
}
