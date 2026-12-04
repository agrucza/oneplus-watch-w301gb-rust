//! The main task's loop as it came out of the old `app.rs`: everything
//! that is not on the display, in one function. To be taken apart into
//! units (`docs/system-design.md`, sections 4 and 11).

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::bus::shared;
use crate::drivers::apollo::messages::KeyEvent;
use crate::drivers::cypress::Link;
use crate::drivers::{apollo, audio, buttons};
use crate::log::Log;
use crate::services::update::server::{Activity, Server};
use crate::services::{bluetooth, clock, storage};
use crate::ui::controls::{Action, Bindings, Button, Hold, Press, Taps};
use crate::system::files::{days_load, days_save, settings_save, DAYS_SAVE_EVERY};
use crate::system::sensors::Sensors;
use crate::ui::{alerts, sounds};

/// Whether the Bluetooth link sleeps and the processor may stop while it
/// is dark and quiet.
const STOP_WHILE_DARK: bool = true;
/// How long it has to be quiet, with nobody connected, before the
/// Bluetooth link is closed and the processor may stop. It was 10 s
/// while the sleeping was being tried out. Worn for a day (2026-11-24)
/// the display went dark about 700 times, and those waits came to 1.4 h
/// of running at full power in the dark, about a third of the day's
/// drain. The stock app waits 6 or 24 ms (0x08096946 in B.70).
const STOP_AFTER: Duration = Duration::from_secs(2);
/// How long after a packet that asks nothing of the watch the link
/// sleeps again, if the chip woke it and nothing else came: the stock
/// app's longer time (0x08096946 in B.70). A connected phone sends such
/// a packet every 3.5 s on average (`cypress::EVT_HID_DATA`), and with
/// `STOP_AFTER` after each the watch was awake for about half of a
/// dark hour.
const NAP_AFTER: Duration = Duration::from_millis(24);
/// How long a pass waits for the chip meanwhile.
const NAP_WAIT: Duration = Duration::from_millis(30);
/// How often at most the log says how these short wakes went.
const NAP_REPORT: Duration = Duration::from_secs(60);
/// How long the main loop waits between passes while the processor may
/// stop; a button or the Apollo ends the wait at once.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How long the main loop waits for something from the Bluetooth chip
/// before its next pass: while anything is under way, and while the
/// display is dark and nothing is.
const BUSY_WAIT: Duration = Duration::from_millis(20);
const QUIET_WAIT: Duration = Duration::from_millis(200);
/// How often the watch vibrates for a call that comes in: two pulses
/// of 0.4 s each time.
const RING_EVERY: Duration = Duration::from_secs(2);

/// How long after the message to the Apollo the STM32 switches itself
/// off: time for the Apollo's acknowledgement (31 ms when measured) and
/// for the log file.
const POWER_OFF_MS: u64 = 500;
/// How long the notice of an empty battery stands before the watch
/// switches itself off.
const EMPTY_OFF_AFTER: Duration = Duration::from_secs(5);

/// A measurement by hand that is to end and could not be told so is
/// tried again after this long; one that ended by itself is named on
/// the status page for this long.
const HEART_STOP_RETRY: Duration = Duration::from_secs(2);
const HEART_STOPPED_SHOWN: Duration = Duration::from_secs(10);

/// A Bluetooth chip that is down is switched off and on this long after
/// the last try, and after a few tries in vain less often.
const CHIP_RETRY: Duration = Duration::from_secs(30);
const CHIP_RETRY_SELDOM: Duration = Duration::from_secs(300);
const CHIP_TRIES_OFTEN: u32 = 5;
/// A Bluetooth chip that has said nothing for this long is asked for
/// its address, the question its set-up asks too; a link that sleeps
/// is woken for it. Without an answer in `ALIVE_ANSWER` it is asked
/// once more, and after `ALIVE_ASKS` questions in vain it is switched
/// off and on.
const ALIVE_EVERY: Duration = Duration::from_secs(300);
const ALIVE_ANSWER: Duration = Duration::from_secs(3);
const ALIVE_ASKS: u32 = 2;

/// Everything besides the display, once the hardware is up: the Apollo,
/// Bluetooth, the buttons, the sensors and the log file. Each pass takes
/// at most about 20 ms unless a packet is being dealt with. Ends only in a
/// reset: an installed update, a return to the stock firmware, or the
/// watchdog.
pub(crate) async fn main_loop(
    mut link: Link,
    mut server: Server,
    mut apollo: Option<apollo::Apollo>,
    mut buttons: buttons::Buttons,
    has_screen: bool,
    mut sensors: Sensors,
) -> ! {
    let mut log = Log::get();
    let mut last_save = Instant::now();
    let mut measuring_heart = false;
    // Since when the measurement runs; when ending it by itself was last
    // tried; and the one that ended by itself, for the status page.
    let mut heart_since = Instant::now();
    let mut heart_stop_tried: Option<Instant> = None;
    let mut heart_stopped: Option<(crate::logic::heart::Stop, Instant)> = None;
    // A sound for something that happened, to be played on the next pass.
    let mut event_sound: Option<usize> = None;
    // The recording, to be played back on the next pass.
    let mut replay: Option<usize> = None;
    // A sound is on its way to headphones (`services::tone`).
    let mut to_headphones = false;
    // A phone call's sound on the watch: whether bringing it up was
    // tried since the phone handed it over, and the volume step set.
    let mut voice_tried = false;
    // A call that comes in is being rung for, and when the watch last
    // vibrated for it.
    let mut ringing = false;
    let mut ring_vibrated: Option<Instant> = None;
    let mut voice_level: Option<u8> = None;
    // Whether the charger was on at the last look, and whether the low
    // battery has been told since it got low.
    let mut was_charging: Option<bool> = None;
    let mut battery_warned: Option<crate::services::runtime::Warning> = None;
    // How fast the battery falls, for the time it will last.
    let mut run_time = crate::services::runtime::Estimate::new();
    // The totals of the past days: read once, kept up from the Apollo's
    // summaries, written when they changed.
    let mut days = crate::services::storage::files().map(|partition| days_load(partition, &mut log));
    let mut days_changed = false;
    let mut days_saved_at = Instant::now();
    let mut days_noted: Option<crate::drivers::apollo::messages::Day> = None;
    let mut days_fetching = false;
    // The charge faults the wearer has been told of, as the Apollo's
    // bits, and when the watch switches itself off for an empty battery.
    let mut faults_told = 0u8;
    let mut empty_off_at: Option<Instant> = None;
    let mut empty_told = false;
    let bindings = Bindings::new();
    let (mut hold, mut taps) = (Hold::new(), Taps::new());
    // When the STM32 switches itself off, after the Apollo was asked to.
    let mut power_off_at: Option<u64> = None;
    // How often the loop went round, for the log.
    let (mut passes, mut passes_since) = (0u32, Instant::now());
    // The Bluetooth chip could not be set up again: since when (the last
    // try), and how many tries there were.
    let mut chip_down: Option<(Instant, u32)> = None;
    // When the chip last said anything, the question whether it is
    // still there that is not answered yet (when it was asked, and how
    // often by now), and how many such questions were answered.
    let mut chip_heard_at = Instant::now();
    let mut alive_asked: Option<(Instant, u32)> = None;
    let mut alive_answers = 0u32;
    // This start has run long enough to count as settled.
    let mut settled = false;
    // The question over Bluetooth the motor last pulsed for.
    let mut question_felt: Option<crate::logic::transfer::Transfer> = None;
    // The storage chip's trouble as last written to the log.
    let mut card_trouble = ((0u32, 0u32, 0u32), (0u32, 0u32));
    // Since when it has been quiet with nobody connected, and how many
    // waits the processor could have stopped in.
    let mut quiet_since: Option<Instant> = None;
    let mut stop_waits = 0u32;
    // How often the Bluetooth link was put to sleep, since when it
    // sleeps, and when the chip last woke it.
    let mut link_sleeps = 0u32;
    let mut asleep_since = Instant::now();
    let mut chip_called_at: Option<Instant> = None;
    // The chip woke the link and nothing has come since but packets
    // that ask nothing: when the last of them came, when the link woke,
    // and the line about the waking, which is only written if more
    // comes of it (seconds asleep, waits).
    let mut nap = false;
    let mut nap_packet_at: Option<Instant> = None;
    let mut woke_at = Instant::now();
    let mut wake_unsaid: Option<(u64, u32)> = None;
    // Those short wakes since the log last said so: how many, the time
    // asleep before them and awake for them, in ms.
    let (mut naps, mut naps_asleep, mut naps_awake, mut naps_since) = (0u32, 0u64, 0u64, Instant::now());
    crate::hal::wake::start();
    loop {
        // The Apollo's handshake cannot wait long, so look after it on every
        // pass - but not while a package is streaming in.
        if !server.transferring() {
            if let Some(apollo) = apollo.as_mut() {
                apollo.service(&mut log).await;
            }
        }

        let lux = if server.transferring() { None } else { sensors.poll(&mut log) };
        sensors.restore_light(&mut log).await;

        // A Bluetooth chip that could not be set up again is switched
        // off and on and tried once more, for as long as it takes: it
        // is the only way to this firmware from outside.
        if let Some((since, tries)) = chip_down {
            let gap = if tries <= CHIP_TRIES_OFTEN { CHIP_RETRY } else { CHIP_RETRY_SELDOM };
            if since.elapsed() >= gap {
                let back = link.power_cycle().await && bluetooth::set_up(&mut link, &mut log).await;
                let _ = writeln!(log.stamp(), "cypress: switched off and on again (try {}): the chip is {}", tries + 1, if back { "back" } else { "NOT back" });
                let _ = log.flush();
                chip_down = (!back).then(|| (Instant::now(), tries + 1));
                chip_heard_at = Instant::now();
            }
        }

        // Buttons: the upper one is ours, the lower one comes through the
        // Apollo. Up to two presses can come out of one pass.
        let now_ms = Instant::now().as_millis();
        let mut presses: [Option<(Button, Press)>; 3] = [None; 3];
        let _ = buttons.poll(&mut log);
        presses[0] = hold.feed(buttons.upper_pressed(), now_ms).map(|press| (Button::Upper, press));
        // A transfer offered over Bluetooth is accepted by the upper
        // button too, here in the main task: that needs neither the touch
        // controller nor the display, nor the task that draws.
        if presses[0].is_some() && crate::services::progress::now().is_some_and(|(what, _)| what.is_offer()) {
            let _ = writeln!(log.stamp(), "button: the offered transfer is accepted");
            crate::services::progress::decide(true);
            presses[0] = None;
        }
        // A question that comes up over Bluetooth is felt: it waits
        // 30 s at most, and the wearer may not be looking. Once for
        // each question, in the quiet hours too, since it is asked by
        // somebody who waits for the answer.
        let question = crate::services::progress::now().map(|(what, _)| what).filter(|what| what.is_offer());
        if question != question_felt {
            question_felt = question;
            if let (Some(apollo), Some(what)) = (apollo.as_mut(), question) {
                let sent = apollo.vibrate(200, 150, 2, &mut log).await;
                let _ = writeln!(log.stamp(), "bluetooth: a question is shown ({:?}); two pulses of the motor {}", what, if sent { "sent" } else { "could NOT be sent" });
            }
        }
        if clock::take_changed() {
            if let Some(apollo) = apollo.as_mut() {
                apollo.time_changed();
            }
        }
        let lower = apollo.as_mut().and_then(|a| a.take_key());
        // Short presses are counted from the press and release reports;
        // the Apollo's own "clicked" comes 300 ms late and not for every
        // press (see `messages::KeyEvent`).
        let lower_presses = apollo.as_mut().map_or(0, |a| a.take_short_presses());
        // Short presses of the lower button are told apart as click and
        // double click here; long ones the Apollo reports.
        for _ in 0..lower_presses {
            if let Some(press) = taps.pressed(now_ms, bindings.waits_for_double(Button::Lower)) {
                presses[1] = Some((Button::Lower, press));
            }
        }
        if let (None, Some(press)) = (presses[1], taps.tick(now_ms)) {
            presses[1] = Some((Button::Lower, press));
        }
        presses[2] = match lower {
            Some(KeyEvent::LongPressed) => Some((Button::Lower, Press::Long)),
            Some(KeyEvent::VeryLongPressed) => Some((Button::Lower, Press::VeryLong)),
            _ => None,
        };
        // Feedback through the vibration motor: one short pulse for a
        // short press of the lower button.
        if let (Some(apollo), true) = (apollo.as_mut(), lower_presses > 0) {
            apollo.vibrate(200, 0, 1, &mut log).await;
        }
        for (button, press) in presses.into_iter().flatten() {
            let action = bindings.action(button, press);
            let _ = writeln!(log.stamp(), "button: {:?} {:?} -> {:?}", button, press, action);
            match action {
                Action::Nothing => {}
                Action::ToggleHeartRate => {
                    // Three pulses for start, two for stop.
if let Some(apollo) = apollo.as_mut() {
                        // The Apollo counts these: every "on" it took
                        // needs its "off". So the state here only
                        // follows a message that went out.
                        if apollo.measure_heart_rate(!measuring_heart, &mut log).await {
                            measuring_heart = !measuring_heart;
                            heart_since = Instant::now();
                            heart_stop_tried = None;
                            heart_stopped = None;
                            apollo.vibrate(200, 100, if measuring_heart { 3 } else { 2 }, &mut log).await;
                        } else {
                            let _ = writeln!(log.stamp(), "heart: the Apollo did not take the message; the measurement stays {}", if measuring_heart { "on" } else { "off" });
                        }
                    }
                }
                Action::Restart => {
                    // The way out, done here and not by the display task.
                    let _ = writeln!(log.stamp(), "button: restarting");
                    crate::services::update::server::settle(&mut log);
                    let _ = log.flush();
                    crate::hal::rtc::reset_on_the_second();
                }
                _ if has_screen => shared::send(shared::Event::Act(action)),
                _ => {}
            }
        }
        // The Apollo started again by itself: the measurement it ran is
        // gone with everything else it knew (the settings are sent
        // again by its driver).
        if apollo.as_mut().is_some_and(|apollo| apollo.take_restarted()) && measuring_heart {
            measuring_heart = false;
            let _ = writeln!(log.stamp(), "heart: the measurement is over, the Apollo having started again");
        }
        // A measurement by hand ends by itself when the Apollo's report
        // says the watch is not worn, and after two minutes at the
        // latest (the user's decisions; the Apollo ends none). Told as
        // a stop by the button is, with two pulses; the status page
        // says why for a while.
        if measuring_heart {
            if let Some(apollo) = apollo.as_mut() {
                let due = crate::logic::heart::stop_due(heart_since.elapsed().as_secs() as u32, apollo.readings.heart_status);
                if let (Some(stop), true) = (due, heart_stop_tried.is_none_or(|at| at.elapsed() >= HEART_STOP_RETRY)) {
                    heart_stop_tried = Some(Instant::now());
                    let sent = apollo.measure_heart_rate(false, &mut log).await;
                    let _ = writeln!(log.stamp(), "heart: the measurement is ended after {} s ({:?}): {}", heart_since.elapsed().as_secs(), stop, if sent { "sent" } else { "NOT sent, tried again shortly" });
                    if sent {
                        measuring_heart = false;
                        heart_stopped = Some((stop, Instant::now()));
                        apollo.vibrate(200, 100, 2, &mut log).await;
                    }
                }
            }
        }
        if heart_stopped.is_some_and(|(_, at)| at.elapsed() >= HEART_STOPPED_SHOWN) {
            heart_stopped = None;
        }
        if let (Some(settings), Some(partition)) = (shared::take_changed_settings(), crate::services::storage::files()) {
            settings_save(partition, &settings, &mut log);
        }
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
                if !ringing {
                    let _ = writeln!(log.stamp(), "call: ringing");
                    if server.music.active() {
                        crate::services::music::command(crate::services::music::Command::Stop);
                    }
                }
                if ring_vibrated.is_none_or(|at| at.elapsed() >= RING_EVERY) {
                    if let Some(apollo) = apollo.as_mut() {
                        apollo.vibrate(400, 200, 2, &mut log).await;
                    }
                    ring_vibrated = Some(Instant::now());
                }
                if event_sound.is_none() {
                    event_sound = Some(sounds::CALL);
                }
            } else if ringing {
                let _ = writeln!(log.stamp(), "call: no longer ringing");
                event_sound = None;
                if to_headphones {
                    server.tone.cut();
                } else if sensors.audio.as_ref().is_some_and(|(audio, _)| audio.playing() && !audio.in_voice()) {
                    audio::cut();
                }
                if let Some(apollo) = apollo.as_mut() {
                    apollo.stop_vibration(&mut log).await;
                }
                ring_vibrated = None;
            }
            ringing = ring;
        }
        // Sound. A tap on the sounds page while one plays ends that one,
        // otherwise it starts the sound tapped. Something that happened
        // (`event_sound`) plays its sound if that is switched on, nothing
        // else is playing and it is not the quiet hours. The samples are
        // the player task's business; when it is through, everything is
        // switched off.
        {
            let settings = shared::settings();
            let tapped = shared::take_sound();
            let quiet_hours = clock::now().is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
            let happened = event_sound.take().filter(|_| settings.event_sounds && !quiet_hours);
            // The button on the page of headphones plays the message's sound.
            let tapped = tapped.or(crate::services::tone::take_asked().then_some(sounds::MESSAGE));
            // A sound on its way to headphones has ended.
            if to_headphones && !server.tone.playing() {
                to_headphones = false;
                shared::set_playing(None);
            }
            let playing = to_headphones || sensors.audio.as_ref().is_some_and(|(audio, _)| audio.playing());
            let start = match (tapped, playing) {
                (Some(_), true) => {
                    if to_headphones {
                        server.tone.cut();
                    } else {
                        audio::cut();
                    }
                    None
                }
                (Some(n), false) => Some(n),
                (None, false) => replay.take().or(happened),
                (None, true) => None,
            };
            // With headphones connected a sound file goes to them (the
            // user's decision), the headphones' own volume set by the
            // watch's volume setting; one the
            // chip cannot be given, and the recording, to the speaker.
            let start = match start {
                Some(n) if n < sounds::SOUNDS.len() && crate::services::search::connected() && !server.music.active() => {
                    let volume = crate::services::tone::HEADPHONES[settings.volume.min(3) as usize];
                    if server.tone.start(&mut link, sensors.image, sounds::SOUNDS[n].1, volume, crate::services::search::remote().0, &mut log).await {
                        to_headphones = true;
                        shared::set_playing(Some(n));
                        None
                    } else {
                        Some(n)
                    }
                }
                other => other,
            };
            if let Some(n) = start {
                match (sensors.audio.as_mut(), crate::services::storage::files()) {
                    (Some((audio, awake)), Some(files)) => {
                        // The codec's mixer value: from the stock speaker
                        // test's own, in steps of 6 dB up to 4 dB below full.
                        let volume = audio::VOLUME_QUIET + 12 * settings.volume.min(3) as u32;
                        let started = if n == sounds::RECORD {
                            audio.record(awake, &mut sensors.bus, sensors.image, files, &mut log).await
                        } else {
                            let sound = if n == sounds::REPLAY { audio::Sound::Recording } else { audio::Sound::File(sounds::SOUNDS[n % sounds::SOUNDS.len()].1) };
                            audio.start(awake, &mut sensors.bus, sensors.image, files, sound, volume, &mut log).await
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
            use crate::services::calls::{set_sound, Sound};
            let wanted = server.calls.voice();
            if wanted.is_none() {
                voice_tried = false;
                voice_level = None;
            }
            if let (Some((audio, awake)), Some(files)) = (sensors.audio.as_mut(), crate::services::storage::files()) {
                match wanted {
                    Some((wide, level)) if !audio.in_voice() && !voice_tried => {
                        if audio.playing() {
                            audio::cut();
                        } else {
                            voice_tried = true;
                            let up = audio.voice(awake, &mut sensors.bus, sensors.image, files, wide, level, &mut log).await;
                            voice_level = up.then_some(level);
                            set_sound(if up { Sound::On } else { Sound::Failed });
                            let _ = log.flush();
                        }
                    }
                    Some((_, level)) if audio.in_voice() && voice_level != Some(level) => {
                        audio.voice_level(level, &mut log);
                        voice_level = Some(level);
                    }
                    None if audio.in_voice() => {
                        audio.stop(awake, &mut sensors.bus, &mut log);
                        let _ = log.flush();
                    }
                    _ => {}
                }
            }
            if wanted.is_none() {
                set_sound(Sound::Off);
            }
        }
        if let Some(outcome) = audio::finished() {
            if let Some((audio, awake)) = sensors.audio.as_mut() {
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
                        replay = Some(sounds::REPLAY);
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
                audio.stop(awake, &mut sensors.bus, &mut log);
            }
            shared::set_playing(None);
            let _ = log.flush();
        }
        let sounding = sensors.audio.as_ref().is_some_and(|(audio, _)| audio.playing());
        let empty_off = empty_off_at.is_some_and(|at| Instant::now() >= at);
        if empty_off {
            empty_off_at = None;
        }
        if shared::take_power_off() || empty_off {
            let sent = match apollo.as_mut() {
                Some(apollo) => {
                    let _ = log.flush();
                    if empty_off {
                        apollo.power_off_empty(&mut log).await
                    } else {
                        apollo.power_off(&mut log).await
                    }
                }
                None => false,
            };
            if sent {
                let _ = writeln!(log.stamp(), "power: the Apollo was asked to switch the watch off{}", if empty_off { ", the battery being empty" } else { "" });
                // The Apollo acknowledges and then goes to sleep; the
                // STM32 follows a moment later (below).
                power_off_at = Some(now_ms + POWER_OFF_MS);
            } else {
                // Without the Apollo asleep nothing would start the watch
                // again: stay on.
                let _ = writeln!(log.stamp(), "power: the Apollo did not take the message; staying on");
                if !empty_off {
                    shared::send(shared::Event::Act(Action::PowerMenu));
                }
            }
            let _ = log.flush();
        }
        if power_off_at.is_some_and(|at| now_ms >= at) {
            // What sounds is taken down first: the amplifier muted and
            // powered down, the supplies off.
            if let Some((audio, awake)) = sensors.audio.as_mut() {
                audio.stop(awake, &mut sensors.bus, &mut log);
            }
            crate::services::update::server::settle(&mut log);
            let _ = writeln!(log.stamp(), "power: entering the STM32's Shutdown mode");
            let _ = log.flush();
            crate::hal::power::shutdown();
        }
        // What the display task needs to know, and what happened for it.
        if has_screen {
            shared::set_state(shared::State {
                readings: apollo.as_ref().map(|a| a.readings),
                lux: sensors.last_lux,
                bluetooth_connected: server.connected,
                measuring_heart,
                heart_stopped: heart_stopped.map(|(stop, _)| stop),
                stays: server.staying(),
            });
            if let Some(lux) = lux {
                shared::send(shared::Event::Light(lux));
            }
            if let Some(apollo) = apollo.as_mut() {
                if let Some(gesture) = apollo.take_gesture() {
                    shared::send(shared::Event::Wrist(gesture));
                }
                // The totals of the days: the Apollo's summary goes to
                // today's, and shortly before midnight the Apollo is
                // told the display is on, dark as it may be, so that it
                // sends the day's last count.
                let now = clock::now();
                let fetch = now.is_some_and(|t| crate::logic::days::fetch_due(t.hour as u16 * 60 + t.minute as u16, t.second));
                if fetch != days_fetching {
                    days_fetching = fetch;
                    let _ = writeln!(log.stamp(), "days: {}", if fetch { "asking the Apollo for the day's last count" } else { "no longer asking" });
                }
                if let (Some(history), Some(t)) = (days.as_mut(), now) {
                    use crate::logic::days::{Date, Total};
                    let today = Date { year: t.year, month: t.month, day: t.day, weekday: t.weekday };
                    let minute = t.hour as u16 * 60 + t.minute as u16;
                    // Only a summary that has just come: an old one may
                    // be the day before's.
                    let summary = apollo.readings.day;
                    if summary != days_noted {
                        days_noted = summary;
                        if let Some(day) = summary {
                            let total = Total { date: today, steps: day.steps, distance_m: day.distance_m, energy: day.calories, floors: day.floors, exercise_minutes: day.exercise_minutes };
                            days_changed |= history.note(total, minute);
                        }
                    }
                    let mut past = [None; 7];
                    for (slot, day) in past.iter_mut().zip(history.before(today)) {
                        *slot = day.map(|day| (day.date.weekday, day.steps));
                    }
                    shared::set_past_days(past);
                    // Written while it changes, at most every half hour,
                    // and at once in the day's last minute.
                    if days_changed && (days_saved_at.elapsed() >= DAYS_SAVE_EVERY || minute == 24 * 60 - 1) {
                        if let Some(partition) = crate::services::storage::files() {
                            days_save(partition, history, &mut log);
                        }
                        days_changed = false;
                        days_saved_at = Instant::now();
                    }
                }
                // The Apollo is told whenever this changes.
                apollo.set_screen(shared::visible() || days_fetching);
                let settings = shared::settings();
                apollo.set_raise_to_wake(settings.raise_to_wake);
                apollo.set_quiet(settings.quiet.then_some(settings.quiet_time));
                apollo.set_move_reminder(settings.move_reminder.then_some(settings.move_time));
                apollo.set_heart_monitor(settings.heart_monitor.mode(), settings.heart_alert);
                apollo.set_step_goal(settings.step_goal);
                // The age comes from the year of birth and the clock;
                // without a clock it is left out.
                let body = settings.body;
                let age = clock::now().and_then(|t| body.age(t.year)).unwrap_or(0);
                apollo.set_body(body.is_set().then_some((body.male == Some(true), age, body.weight_kg.unwrap_or(0), body.height_cm.unwrap_or(0))));
                apollo.set_compass(shared::compass());
                apollo.set_gps(shared::gps());
                if apollo.take_move_reminder() {
                    // The Apollo only says so: the vibration is ours, and
                    // so is leaving the wearer alone in the quiet hours
                    // (the alert is listed all the same).
                    let now = clock::now();
                    let quiet = now.is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
                    if !quiet {
                        apollo.vibrate(200, 150, 2, &mut log).await;
                    }
                    let alert = alerts::Alert { kind: alerts::Kind::Move, at: now.map(|t| (t.hour, t.minute)) };
                    shared::send(shared::Event::Alert(alert, !quiet));
                    event_sound = Some(sounds::MESSAGE);
                }
                // The day's goal in steps is reached, says the Apollo:
                // told as the reminder to move is.
                if apollo.take_goal_reached() {
                    let now = clock::now();
                    let quiet = now.is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
                    if !quiet {
                        apollo.vibrate(200, 150, 2, &mut log).await;
                    }
                    let alert = alerts::Alert { kind: alerts::Kind::GoalReached, at: now.map(|t| (t.hour, t.minute)) };
                    shared::send(shared::Event::Alert(alert, !quiet));
                    event_sound = Some(sounds::MESSAGE);
                }
                // The heart rate stays high at rest, says the Apollo
                // (`messages::heart_monitor`): told in the same way.
                if apollo.take_heart_warning().is_some() {
                    let now = clock::now();
                    let quiet = now.is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
                    if !quiet {
                        apollo.vibrate(200, 150, 2, &mut log).await;
                    }
                    let alert = alerts::Alert { kind: alerts::Kind::HighHeart, at: now.map(|t| (t.hour, t.minute)) };
                    shared::send(shared::Event::Alert(alert, !quiet));
                    event_sound = Some(sounds::MESSAGE);
                }
                // The charger put on, and the battery getting low: once
                // each time, with a sound; the low battery also as an
                // alert, with the same regard for the quiet hours.
                if let Some((percent, mv, charging)) = apollo.readings.battery {
                    if was_charging == Some(false) && charging {
                        event_sound = Some(sounds::CHARGING);
                    }
                    if was_charging.is_some_and(|was| was != charging) {
                        let _ = writeln!(log.stamp(), "charger: {}", if charging { "put on" } else { "taken off" });
                        // Either is worth a look at the battery.
                        shared::send(shared::Event::Wake(if charging { "the charger put on" } else { "the charger taken off" }));
                    }
                    was_charging = Some(charging);
                    // How long it will last, by its fall so far.
                    let seconds = Instant::now().as_secs() as u32;
                    let seen = run_time.update(seconds, percent, charging);
                    let left = run_time.minutes_left(seconds);
                    crate::services::runtime::publish(left);
                    if seen != crate::services::runtime::Seen::Same {
                        let line = log.stamp();
                        let _ = match (seen, run_time.fall(), left) {
                            (crate::services::runtime::Seen::Afresh, _, _) => writeln!(line, "battery: {} %{}; the run time is worked out afresh", percent, if charging { ", charger on" } else { ", risen" }),
                            (_, Some((fallen, took)), Some(left)) => writeln!(line, "battery: {} %; {} % fell in {} min, so about {} h {} min are left", percent, fallen, took / 60, left / 60, left % 60),
                            _ => writeln!(line, "battery: {} %, the first step down seen; a run time comes with the next", percent),
                        };
                    }
                    // What the Apollo finds wrong with charging: each
                    // cause is told once, and again if it comes back.
                    let fault = apollo.readings.charge_fault;
                    if fault != faults_told {
                        let _ = writeln!(log.stamp(), "charge fault: the Apollo's value is {:#04x}, it was {:#04x}", fault, faults_told);
                        let now = clock::now();
                        let quiet = now.is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
                        let mut any = false;
                        for cause in alerts::Fault::of(fault & !faults_told) {
                            any = true;
                            let alert = alerts::Alert { kind: alerts::Kind::ChargeFault(cause), at: now.map(|t| (t.hour, t.minute)) };
                            shared::send(shared::Event::Alert(alert, !quiet));
                        }
                        if any && !quiet {
                            apollo.vibrate(200, 150, 2, &mut log).await;
                        }
                        faults_told = fault;
                    }
                    // Empty, as the stock app takes it (0x0805CC3A): 0 %
                    // with a voltage and no charger. The wearer is told,
                    // and the watch switches itself off a moment later;
                    // the charger put on in that moment calls it off.
                    if percent == 0 && mv > 0.0 && !charging {
                        if !empty_told {
                            empty_told = true;
                            let _ = writeln!(log.stamp(), "battery: empty (0 %, {:.0} mV, no charger); switching off in {} s", mv, EMPTY_OFF_AFTER.as_secs());
                            apollo.vibrate(400, 0, 1, &mut log).await;
                            let alert = alerts::Alert { kind: alerts::Kind::Empty, at: clock::now().map(|t| (t.hour, t.minute)) };
                            shared::send(shared::Event::Alert(alert, true));
                            empty_off_at = Some(Instant::now() + EMPTY_OFF_AFTER);
                        }
                    } else if empty_told {
                        empty_told = false;
                        empty_off_at = None;
                        let _ = writeln!(log.stamp(), "battery: no longer empty ({} %{}); not switching off", percent, if charging { ", charger on" } else { "" });
                    }
                    if let Some(warning) = crate::services::runtime::warning(percent, charging, &mut battery_warned) {
                        let critical = warning == crate::services::runtime::Warning::Critical;
                        let _ = writeln!(log.stamp(), "battery: {} %, the {} warning is given", percent, if critical { "critical" } else { "low" });
                        let now = clock::now();
                        let quiet = now.is_some_and(|t| settings.quiet_at(t.hour as u16 * 60 + t.minute as u16));
                        if !quiet {
                            apollo.vibrate(200, 150, 2, &mut log).await;
                        }
                        let alert = alerts::Alert { kind: if critical { alerts::Kind::CriticalBattery } else { alerts::Kind::LowBattery }, at: now.map(|t| (t.hour, t.minute)) };
                        shared::send(shared::Event::Alert(alert, !quiet));
                        event_sound = Some(sounds::LOW_BATTERY);
                    }
                }
            }
        }

        // With the display dark and nothing under way, the pass after
        // this one can wait: a button, the Apollo or Bluetooth ends the
        // wait at once (`hal::wake`), as does anything arriving from the
        // Bluetooth chip.
        let quiet = has_screen
            && !shared::visible()
            && !buttons.upper_pressed()
            && buttons.settled()
            && !taps.waiting()
            && power_off_at.is_none()
            && empty_off_at.is_none()
            && !sounding
            && !ringing
            // A sound that waits to be started is started by the next pass.
            && event_sound.is_none()
            && replay.is_none()
            && !server.transferring();
        // The Bluetooth link sleeps and the processor may stop, the way
        // the stock app does it (its routines at 0x080969B6 and
        // 0x08096A58; see `cypress::Link::close`): after a while of dark
        // and quiet with nobody connected, and only while the chip's own
        // line says that it has nothing for us. The chip stays
        // connectable meanwhile, keeps what it has to say, and raises
        // that line, which wakes the link at once. So does the end of
        // the quiet: a button, the Apollo, a lit display. Not while
        // music or a sound goes to headphones: the chip then asks for
        // more every fraction of a second, and the link would be closed
        // and opened again and again between two of its requests.
        if quiet && !server.connected && !server.music.streaming() && !to_headphones {
            quiet_since.get_or_insert(Instant::now());
        } else {
            quiet_since = None;
            nap = false;
        }
        let napped = nap && nap_packet_at.is_some_and(|at| at.elapsed() >= NAP_AFTER);
        let sleep_now = STOP_WHILE_DARK
            && link.is_open()
            && !link.chip_wants_host()
            // Not with a question to the chip still open.
            && alive_asked.is_none()
            && quiet_since.is_some_and(|since| napped || since.elapsed() >= STOP_AFTER);
        // A waking of which more came than packets that ask nothing is
        // said in the log after all.
        if !nap || (sleep_now && !napped) {
            if let Some((asleep_ms, waits)) = wake_unsaid.take() {
                let _ = writeln!(log.stamp(), "stop: Bluetooth link was woken {} ms ago after {} s asleep ({} waits in which the processor could stop): the chip called", woke_at.elapsed().as_millis(), asleep_ms / 1000, waits);
            }
        }
        if sleep_now {
            link.close();
            let _ = crate::hal::wake::take_bluetooth_changed();
            if napped {
                // Back to sleep without a word and without saving the
                // log; the sleeping loop below saves it now and then.
                if let Some((asleep_ms, _)) = wake_unsaid.take() {
                    naps += 1;
                    naps_asleep += asleep_ms;
                    naps_awake += woke_at.elapsed().as_millis();
                }
            } else {
                if link_sleeps < 5 {
                    crate::hal::stop::allow();
                    let _ = write!(log.stamp(), "stop: Bluetooth link asleep after {} s of quiet; with nothing to run the HAL would enter ", STOP_AFTER.as_secs());
                    crate::hal::stop::write_outlook(&mut log);
                    crate::hal::stop::forbid();
                    let _ = writeln!(log, "");
                }
                link_sleeps += 1;
                let _ = log.flush();
                last_save = Instant::now();
            }
            nap = false;
            nap_packet_at = None;
            stop_waits = 0;
            asleep_since = Instant::now();
        }
        if !link.is_open() {
            let edge = crate::hal::wake::take_bluetooth_changed();
            let chip_calls = link.chip_wants_host() || edge;
            // The chip has said nothing for long: the link is woken to
            // ask whether it is still there (below).
            let ask = !chip_calls && quiet_since.is_some() && chip_down.is_none() && chip_heard_at.elapsed() >= ALIVE_EVERY;
            if quiet_since.is_none() || chip_calls || ask {
                let opened = link.open();
                woke_at = Instant::now();
                if naps > 0 && (naps_since.elapsed() >= NAP_REPORT || !(opened && chip_calls)) {
                    let _ = writeln!(
                        log.stamp(),
                        "stop: in the last {} s the chip woke the link {} times for packets that ask nothing; asleep {} s before them, awake {} ms for them",
                        naps_since.elapsed().as_secs(),
                        naps,
                        naps_asleep / 1000,
                        naps_awake
                    );
                    (naps, naps_asleep, naps_awake) = (0, 0, 0);
                }
                if naps == 0 {
                    naps_since = Instant::now();
                }
                if opened && chip_calls {
                    // Said only if more comes of it than a packet that
                    // asks nothing.
                    nap = true;
                    nap_packet_at = None;
                    wake_unsaid = Some((asleep_since.elapsed().as_millis(), stop_waits));
                } else if opened && ask {
                    // Back to sleep as soon as the chip has answered,
                    // as after a packet that asks nothing.
                    nap = true;
                    nap_packet_at = None;
                } else {
                    if ask {
                        // Not asked over and over: again when the time
                        // is up once more.
                        chip_heard_at = Instant::now();
                    }
                    let _ = writeln!(
                        log.stamp(),
                        "stop: Bluetooth link {} after {} s asleep ({} waits in which the processor could stop): {}",
                        if opened { "awake" } else { "could NOT be woken" },
                        asleep_since.elapsed().as_secs(),
                        stop_waits,
                        if chip_calls { "the chip called" } else if ask { "to ask the chip whether it is there" } else { "the quiet ended" }
                    );
                }
                quiet_since = None;
                chip_called_at = chip_calls.then(Instant::now);
            } else {
                // Ten minutes up: this start has settled
                // (`logic::stay`). Here too, or a watch lying dark
                // would not settle before something wakes it.
                if !settled && Instant::now().as_secs() >= crate::logic::stay::SETTLED_AFTER_S {
                    settled = true;
                    crate::services::update::server::settle(&mut log);
                }
                // The log is written out now and then, awake.
                if log.pending() && last_save.elapsed() > Duration::from_secs(120) {
                    let _ = log.flush();
                    last_save = Instant::now();
                }
                stop_waits += 1;
                crate::hal::stop::allow();
                let _ = embassy_time::with_timeout(STOP_WAIT, crate::hal::wake::edge()).await;
                crate::hal::stop::forbid();
                continue;
            }
        }
        // Ten minutes up: this start has settled (`logic::stay`).
        if !settled && Instant::now().as_secs() >= crate::logic::stay::SETTLED_AFTER_S {
            settled = true;
            crate::services::update::server::settle(&mut log);
        }
        // Trouble with the storage chip is said when there is more of it.
        let (trouble, restarts) = (storage::card_trouble(), storage::card_restarts());
        if (trouble, restarts) != card_trouble {
            card_trouble = (trouble, restarts);
            let (ahead, collecting) = storage::card_runs();
            let _ = writeln!(
                log.stamp(),
                "storage: since start {} runs of sectors failed, {} single sectors needed a second try and {} failed twice; the chip was started again {} times and its start-up failed at {} of them; reading ahead is {}, collecting writes {}",
                trouble.0,
                trouble.1,
                trouble.2,
                restarts.0,
                restarts.1,
                if ahead { "on" } else { "off" },
                if collecting { "on" } else { "off" }
            );
        }
        let lost = shared::take_lost();
        if lost > 0 {
            let _ = writeln!(log.stamp(), "screen: {} events were not taken, the display task's queue being full", lost);
        }
        passes += 1;
        if passes_since.elapsed() >= Duration::from_secs(30) {
            let (button, apollo_edges, bluetooth) = crate::hal::wake::take_counts();
            let _ = writeln!(log.stamp(), "main loop: {} passes in 30 s; line changes: button {}, Apollo {}, Bluetooth {}", passes, button, apollo_edges, bluetooth);
            passes = 0;
            passes_since = Instant::now();
        }
        // Is the Bluetooth chip still there? It is the only way to this
        // firmware from outside, and one that hangs says nothing. After
        // a long silence it is asked for its address; whatever it sends
        // counts as an answer.
        if chip_down.is_some() {
            // It is being switched off and on already.
            alive_asked = None;
        }
        if chip_down.is_none() && link.is_open() && !server.transferring() {
            let ask = match alive_asked {
                None => (chip_heard_at.elapsed() >= ALIVE_EVERY).then_some(1),
                Some((at, _)) if at.elapsed() < ALIVE_ANSWER => None,
                Some((_, asks)) if asks < ALIVE_ASKS => Some(asks + 1),
                Some((_, asks)) => {
                    let _ = writeln!(log.stamp(), "cypress: {} questions whether it is there, after {} s of silence, were not answered; switching it off and on", asks, chip_heard_at.elapsed().as_secs());
                    server.chip_gone(&mut log);
                    let back = link.power_cycle().await && bluetooth::set_up(&mut link, &mut log).await;
                    let _ = writeln!(log.stamp(), "cypress: the chip is {}", if back { "back" } else { "NOT back; tried again later" });
                    let _ = log.flush();
                    chip_down = (!back).then(|| (Instant::now(), 1));
                    chip_heard_at = Instant::now();
                    alive_asked = None;
                    None
                }
            };
            if let Some(asks) = ask {
                if !link.send(crate::drivers::cypress::CMD_READ_LOCAL_BDA, &[]).await {
                    let _ = writeln!(log.stamp(), "cypress: the question whether it is there could not be sent (the chip did not let us send within 1 s)");
                }
                alive_asked = Some((Instant::now(), asks));
            }
        }
        let activity = server.step(&mut link, if nap { NAP_WAIT } else if quiet { QUIET_WAIT } else { BUSY_WAIT }, &mut log).await;
        if activity != Activity::Idle {
            // Whatever it was, the chip is there.
            if let Some((at, asks)) = alive_asked.take() {
                alive_answers += 1;
                if alive_answers <= 5 || asks > 1 {
                    let _ = writeln!(log.stamp(), "cypress: asked whether it is there after {} s of silence (question {}): a packet came {} ms later (time {})", chip_heard_at.elapsed().as_secs(), asks, at.elapsed().as_millis(), alive_answers);
                }
            }
            chip_heard_at = Instant::now();
        }
        match activity {
            Activity::Nothing if nap => nap_packet_at = Some(Instant::now()),
            Activity::Handled => nap = false,
            _ => {}
        }
        // The chip started again by itself: set up as at this firmware's
        // start, which is what the stock app does on that packet.
        if server.take_chip_started() {
            let back = bluetooth::configure(&mut link, &mut log).await;
            let _ = writeln!(log.stamp(), "cypress: set up again after its own start: {}", if back { "done" } else { "FAILED; switched off and on later" });
            chip_down = (!back).then(|| (Instant::now(), 0));
        }
        server.pairing.poll(&mut link, &mut log).await;
        server.search.poll(&mut link, &mut log).await;
        server.calls.poll(&mut link, &mut log).await;
        server.tone.poll(&mut log);
        if let Some(files) = crate::services::storage::files() {
            let step = shared::settings().volume.min(3) as usize;
            let headphones = (crate::services::tone::HEADPHONES[step], crate::services::search::remote().0);
            server.music.poll(&mut link, sensors.image, files, crate::services::search::connected(), crate::services::search::handle(), headphones, &mut log).await;
        }
        // The chip woke the link and then said nothing: that is how the
        // chip looked when it was lost once (2026-11-23, with the "ready"
        // line not yet driven by hand). Switched off and on, it works
        // again.
        if activity != Activity::Idle {
            chip_called_at = None;
        } else if chip_called_at.is_some_and(|at| at.elapsed() > Duration::from_secs(5)) {
            chip_called_at = None;
            if link.chip_wants_host() {
                let _ = writeln!(log.stamp(), "stop: the chip has been calling for 5 s and said nothing; switching it off and on");
                server.chip_gone(&mut log);
                let back = link.power_cycle().await && bluetooth::set_up(&mut link, &mut log).await;
                let _ = writeln!(log.stamp(), "stop: the chip is {}", if back { "back" } else { "NOT back; tried again later" });
                chip_down = (!back).then(|| (Instant::now(), 1));
            } else {
                let _ = writeln!(log.stamp(), "stop: the chip called, said nothing and stopped calling");
            }
        }

        // Nothing is arriving: a good moment to save what was logged, so
        // that it survives if the app dies. Not during a transfer, where the
        // sender is waiting for us.
        if activity == Activity::Idle
            && !server.transferring()
            && log.pending()
            && last_save.elapsed() > Duration::from_secs(2)
        {
            let _ = log.flush();
            last_save = Instant::now();
        }
    }
}
