//! What the watch lets be heard: ringing for a call that comes in, the
//! sounds for things that happen and those tapped on the sounds page (to
//! the speaker, or to headphones if they are connected), the recording,
//! and a phone call's own sound.

pub(crate) mod chain;
mod files;
pub(crate) mod player;

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::bus::bluetooth::ToneRequest;
use crate::bus::shared;
use crate::drivers::apollo::Apollo;
use crate::drivers::codec;
use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::system::clock;
use crate::system::bluetooth::pc::server::Server;
use crate::system::i2c2_parts::I2c2Parts;
use crate::logic::audio::sounds;

/// How often the watch vibrates for a call that comes in: two pulses
/// of 0.4 s each time.
const RING_EVERY: Duration = Duration::from_secs(2);

pub(crate) struct Sound {
    /// A sound for something that happened, to be played on the next
    /// pass.
    event: Option<usize>,
    /// The recording, to be played back on the next pass.
    replay: Option<usize>,
    /// A sound is on its way to headphones (`system::bluetooth::tone`).
    to_headphones: bool,
    /// A phone call's sound on the watch: whether bringing it up was
    /// tried since the phone handed it over, and the volume step set.
    voice_tried: bool,
    voice_level: Option<u8>,
    /// A call that comes in is being rung for, and when the watch last
    /// vibrated for it.
    ringing: bool,
    ring_vibrated: Option<Instant>,
}

impl Sound {
    pub(crate) fn new() -> Self {
        Self { event: None, replay: None, to_headphones: false, voice_tried: false, voice_level: None, ringing: false, ring_vibrated: None }
    }

    /// Something happened that has sound `n` of `ui::screens::sounds`: played on
    /// the next pass, if such sounds are on and nothing forbids it.
    pub(crate) fn event(&mut self, n: usize) {
        self.event = Some(n);
    }

    /// A call that comes in is being rung for.
    pub(crate) fn ringing(&self) -> bool {
        self.ringing
    }

    /// A sound waits to be started by the next pass.
    pub(crate) fn waiting(&self) -> bool {
        self.event.is_some() || self.replay.is_some()
    }

    /// A sound is on its way to headphones.
    pub(crate) fn to_headphones(&self) -> bool {
        self.to_headphones
    }

    /// On every pass.
    pub(crate) async fn tend(&mut self, server: &mut Server, link: &mut Link, parts: &mut I2c2Parts, mut apollo: Option<&mut Apollo>, log: &mut Log) {
        // A call that comes in: the watch rings and vibrates until it
        // is answered or gone, except in the quiet hours (the user's
        // decisions). The ring is the watch's own sound for a call,
        // started again whenever it has played out, and like every
        // sound for something that happens it obeys the setting for
        // those and goes to headphones if they are connected; music
        // that plays is stopped for it. Stopping the ring is what ends
        // it: the sound is cut and the motor told to stop.
        {
            let settings = shared::settings();
            let quiet_hours = clock::now().is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
            let ring = server.calls.incoming() && !quiet_hours;
            if ring {
                if !self.ringing {
                    let _ = writeln!(log.stamp(), "call: ringing");
                    if server.music.active() {
                        crate::bus::bluetooth::ask_music(crate::bus::bluetooth::MusicRequest::Stop);
                    }
                }
                if self.ring_vibrated.is_none_or(|at| at.elapsed() >= RING_EVERY) {
                    if let Some(apollo) = apollo.as_mut() {
                        apollo.vibrate(400, 200, 2, log).await;
                    }
                    self.ring_vibrated = Some(Instant::now());
                }
                if self.event.is_none() {
                    self.event = Some(sounds::CALL);
                }
            } else if self.ringing {
                let _ = writeln!(log.stamp(), "call: no longer ringing");
                self.event = None;
                if self.to_headphones {
                    server.tone.cut();
                } else if parts.audio.as_ref().is_some_and(|(audio, _)| audio.playing() && !audio.in_voice()) {
                    player::cut();
                }
                if let Some(apollo) = apollo.as_mut() {
                    apollo.stop_vibration(log).await;
                }
                self.ring_vibrated = None;
            }
            self.ringing = ring;
        }
        // Sound. A tap on the sounds page while one plays ends that one,
        // otherwise it starts the sound tapped. Something that happened
        // (`event`) plays its sound if that is switched on, nothing
        // else is playing and it is not the quiet hours. The samples are
        // the player task's business; when it is through, everything is
        // switched off.
        {
            let settings = shared::settings();
            let tapped = shared::take_sound();
            let quiet_hours = clock::now().is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
            let happened = self.event.take().filter(|_| settings.event_sounds && !quiet_hours);
            // The button on the page of headphones plays the message's sound.
            let tapped = tapped.or(crate::bus::bluetooth::take_tone_request().map(|ToneRequest::Play| sounds::MESSAGE));
            // A sound on its way to headphones has ended.
            if self.to_headphones && !server.tone.playing() {
                self.to_headphones = false;
                shared::set_playing(None);
            }
            let playing = self.to_headphones || parts.audio.as_ref().is_some_and(|(audio, _)| audio.playing());
            let start = match (tapped, playing) {
                (Some(_), true) => {
                    if self.to_headphones {
                        server.tone.cut();
                    } else {
                        player::cut();
                    }
                    None
                }
                (Some(n), false) => Some(n),
                (None, false) => self.replay.take().or(happened),
                (None, true) => None,
            };
            // With headphones connected a sound file goes to them (the
            // user's decision), the headphones' own volume set by the
            // watch's volume setting; one the
            // chip cannot be given, and the recording, to the speaker.
            let start = match start {
                Some(n) if n < sounds::SOUNDS.len() && server.search.audio_connected() && !server.music.active() => {
                    let volume = crate::system::bluetooth::tone::HEADPHONES[settings.volume.min(3) as usize];
                    if server.tone.start(link, parts.image, sounds::SOUNDS[n].1, volume, server.search.remote().0, log).await {
                        self.to_headphones = true;
                        shared::set_playing(Some(n));
                        None
                    } else {
                        Some(n)
                    }
                }
                other => other,
            };
            if let Some(n) = start {
                match (parts.audio.as_mut(), crate::system::storage::files()) {
                    (Some((audio, awake)), Some(files)) => {
                        // The codec's mixer value: from the stock speaker
                        // test's own, in steps of 6 dB up to 4 dB below full.
                        let volume = codec::VOLUME_QUIET + 12 * settings.volume.min(3) as u32;
                        let started = if n == sounds::RECORD {
                            audio.record(awake, &mut parts.bus, parts.image, files, log).await
                        } else {
                            let sound = if n == sounds::REPLAY { chain::Sound::Recording } else { chain::Sound::File(sounds::SOUNDS[n % sounds::SOUNDS.len()].1) };
                            audio.start(awake, &mut parts.bus, parts.image, files, sound, volume, log).await
                        };
                        if started {
                            // The recording's row shows both its halves.
                            shared::set_playing(Some(n.min(sounds::RECORD)));
                        }
                    }
                    _ => {
                        let _ = writeln!(log.stamp(), "sound: not on this board revision");
                    }
                }
                let _ = log.flush();
            }
        }
        // A phone call's sound: codec and amplifier are brought up when
        // the phone hands it to the watch, and taken down when it takes
        // it back or the call is over. A watch sound that is playing
        // is cut first; none starts while the call's sound is here.
        {
            use crate::bus::bluetooth::CallSound as Sound;
            use crate::system::bluetooth::calls::set_sound;
            let wanted = server.calls.voice();
            if wanted.is_none() {
                self.voice_tried = false;
                self.voice_level = None;
            }
            if let (Some((audio, awake)), Some(files)) = (parts.audio.as_mut(), crate::system::storage::files()) {
                match wanted {
                    Some((wide, level)) if !audio.in_voice() && !self.voice_tried => {
                        if audio.playing() {
                            player::cut();
                        } else {
                            self.voice_tried = true;
                            let up = audio.voice(awake, &mut parts.bus, parts.image, files, wide, level, log).await;
                            self.voice_level = up.then_some(level);
                            set_sound(if up { Sound::On } else { Sound::Failed });
                            let _ = log.flush();
                        }
                    }
                    Some((_, level)) if audio.in_voice() && self.voice_level != Some(level) => {
                        audio.voice_level(level, log);
                        self.voice_level = Some(level);
                    }
                    None if audio.in_voice() => {
                        audio.stop(awake, &mut parts.bus, log);
                        let _ = log.flush();
                    }
                    _ => {}
                }
            }
            if wanted.is_none() {
                set_sound(Sound::Off);
            }
        }
        if let Some(outcome) = player::finished() {
            if let Some((audio, awake)) = parts.audio.as_mut() {
                if outcome.recorded {
                    let _ = writeln!(
                        log.stamp(),
                        "sound: {} samples recorded, samples lost {} times, largest {} and on average {} of 32768{}{}",
                        outcome.sent,
                        outcome.dry,
                        outcome.peak,
                        outcome.level,
                        if outcome.cut { "; cut short on request" } else { "" },
                        if outcome.failed { "; it FAILED (nothing came from the codec)" } else { "" }
                    );
                    // What was recorded is played back next.
                    if !outcome.failed && !outcome.cut {
                        self.replay = Some(sounds::REPLAY);
                        crate::hal::wake::nudge();
                    }
                } else {
                    let _ = writeln!(
                        log.stamp(),
                        "sound: {} samples sent, the port ran dry {} times{}{}",
                        outcome.sent,
                        outcome.dry,
                        if outcome.cut { "; cut short on request" } else { "" },
                        if outcome.failed { "; it FAILED (no clock from the codec, or the file)" } else { "" }
                    );
                }
                audio.stop(awake, &mut parts.bus, log);
            }
            shared::set_playing(None);
            let _ = log.flush();
        }
    }
}
