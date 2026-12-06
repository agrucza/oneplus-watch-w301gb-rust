//! The main task's loop as it came out of the old `app.rs`: everything
//! that is not on the display, in one function. To be taken apart into
//! units (`docs/system-design.md`, sections 4 and 11).

use core::fmt::Write;

use embassy_time::Instant;

use crate::bus::shared;
use crate::drivers::cypress::Link;
use crate::drivers::{apollo, buttons};
use crate::log::Log;
use crate::system::bluetooth::pc::server::{Activity, Server};
use crate::system::clock;
use crate::ui::controls::{Action, Button, Press};
use crate::system::battery::Battery;
use crate::system::days::Days;
use crate::system::storage::settings_file;
use crate::system::heart::Heart;
use crate::system::input::Input;
use crate::system::housekeeping::Housekeeping;
use crate::system::bluetooth::link_care::LinkCare;
use crate::system::alert;
use crate::system::power::PowerOff;
use crate::system::i2c2_parts::I2c2Parts;
use crate::system::audio::Sound;
use crate::logic::audio::sounds;
use crate::logic::alert as alerts;

/// Everything besides the display, once the hardware is up: the Apollo,
/// Bluetooth, the buttons, the light sensor and the log file. Each pass takes
/// at most about 20 ms unless a packet is being dealt with. Ends only in a
/// reset: an installed update, a return to the stock firmware, or the
/// watchdog.
pub(crate) async fn main_loop(
    mut link: Link,
    mut server: Server,
    mut apollo: Option<apollo::Apollo>,
    mut buttons: buttons::Buttons,
    has_screen: bool,
    mut parts: I2c2Parts,
) -> ! {
    let mut log = Log::get();
    let mut heart = Heart::new();
    let mut sound = Sound::new();
    let mut battery = Battery::new();
    let mut days = Days::load(&mut log);
    let mut input = Input::new();
    let mut power_off = PowerOff::new();
    // The question over Bluetooth the motor last pulsed for.
    let mut question_felt: Option<crate::logic::transfer::Transfer> = None;
    let mut care = LinkCare::new();
    let mut keep = Housekeeping::new();
    crate::hal::wake::start();
    loop {
        // The Apollo's handshake cannot wait long, so look after it on every
        // pass - but not while a package is streaming in.
        if !server.transferring() {
            if let Some(apollo) = apollo.as_mut() {
                apollo.service(&mut log).await;
            }
        }

        let lux = if server.transferring() { None } else { parts.poll_light(&mut log) };
        parts.restore_light(&mut log).await;

        care.retry(&mut link, &mut log).await;

        // Buttons: the upper one is ours, the lower one comes through the
        // Apollo. Up to two presses can come out of one pass.
        let now = Instant::now();
        let mut presses: [Option<(Button, Press)>; 3] = [None; 3];
        presses[0] = input.upper(&mut buttons, now, &mut log);
        // A transfer offered over Bluetooth is accepted by the upper
        // button too, here in the main task: that needs neither the touch
        // controller nor the display, nor the task that draws.
        if presses[0].is_some() && crate::system::bluetooth::pc::progress::now().is_some_and(|(what, _)| what.is_offer()) {
            let _ = writeln!(log.stamp(), "button: the offered transfer is accepted");
            crate::bus::bluetooth::ask_transfer(crate::bus::bluetooth::TransferRequest::Answer(true));
            presses[0] = None;
        }
        // A question that comes up over Bluetooth is felt: it waits
        // 30 s at most, and the wearer may not be looking. Once for
        // each question, in the quiet hours too, since it is asked by
        // somebody who waits for the answer.
        let question = crate::system::bluetooth::pc::progress::now().map(|(what, _)| what).filter(|what| what.is_offer());
        if question != question_felt {
            question_felt = question;
            if let (Some(apollo), Some(what)) = (apollo.as_mut(), question) {
                let sent = apollo.vibrate(200, 150, 2, &mut log).await;
                let _ = writeln!(log.stamp(), "bluetooth: a question is shown ({:?}); two pulses of the motor {}", what, if sent { "sent" } else { "could NOT be sent" });
            }
        }
        if clock::take_changed() {
            clock::save(&mut log);
            if let Some(apollo) = apollo.as_mut() {
                apollo.time_changed();
            }
        }
        [presses[1], presses[2]] = input.lower(apollo.as_mut(), now, &mut log).await;
        for (button, press) in presses.into_iter().flatten() {
            let action = input.action(button, press);
            let _ = writeln!(log.stamp(), "button: {:?} {:?} -> {:?}", button, press, action);
            match action {
                Action::Nothing => {}
                Action::ToggleHeartRate => {
                    if let Some(apollo) = apollo.as_mut() {
                        heart.toggle(apollo, &mut log).await;
                    }
                }
                Action::Restart => {
                    // The way out, done here and not by the display task.
                    let _ = writeln!(log.stamp(), "button: restarting");
                    crate::system::stay::settle(&mut log);
                    let _ = log.flush();
                    crate::hal::rtc::reset_on_the_second();
                }
                _ if has_screen => shared::send(shared::Event::Act(action)),
                _ => {}
            }
        }
        heart.tend(apollo.as_mut(), &mut log).await;
        if let (Some(settings), Some(partition)) = (shared::take_changed_settings(), crate::system::storage::files()) {
            settings_file::save(partition, &settings, &mut log);
        }
        sound.tend(&mut server, &mut link, &mut parts, apollo.as_mut(), &mut log).await;
        let sounding = parts.audio.as_ref().is_some_and(|(audio, _)| audio.playing());
        power_off.tend(battery.take_empty_off(), apollo.as_mut(), &mut parts, now, &mut log).await;
        // What the display task needs to know, and what happened for it.
        if has_screen {
            shared::set_state(shared::State {
                readings: apollo.as_ref().map(|a| a.readings),
                lux: parts.light.last_lux,
                pc_connected: server.connected,
                phone_connected: server.reconnect.connected(),
                audio_connected: server.search.audio_connected(),
                audio_name: server.search.audio_name(),
                measuring_heart: heart.measuring(),
                heart_stopped: heart.stopped(),
                stays: server.staying(),
                clock_restored: clock::restored(),
            });
            if let Some(lux) = lux {
                shared::send(shared::Event::Light(lux));
            }
            if let Some(apollo) = apollo.as_mut() {
                if let Some(gesture) = apollo.take_gesture() {
                    shared::send(shared::Event::Wrist(gesture));
                }
                days.tend(apollo.readings.day, clock::now(), &mut log);
                // The Apollo is told whenever this changes.
                apollo.set_screen(shared::visible() || days.fetching());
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
                // The Apollo only says so: telling the wearer is ours
                // (`alert::tell`). The reminder to move, the day's goal
                // in steps reached, and a heart rate that stays high at
                // rest (`messages::heart_monitor`).
                if apollo.take_move_reminder() {
                    alert::tell(apollo, alerts::Kind::Move, &settings, &mut log).await;
                    sound.event(sounds::MESSAGE);
                }
                if apollo.take_goal_reached() {
                    alert::tell(apollo, alerts::Kind::GoalReached, &settings, &mut log).await;
                    sound.event(sounds::MESSAGE);
                }
                if apollo.take_heart_warning().is_some() {
                    alert::tell(apollo, alerts::Kind::HighHeart, &settings, &mut log).await;
                    sound.event(sounds::MESSAGE);
                }
                if let Some(sound_for_it) = battery.tend(apollo, &settings, &mut log).await {
                    sound.event(sound_for_it);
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
            && !input.waiting()
            && !power_off.pending()
            && !battery.empty_pending()
            && !sounding
            && !sound.ringing()
            // A sound that waits to be started is started by the next pass.
            && !sound.waiting()
            && !server.transferring();
        if care.rest(quiet, sound.to_headphones(), &mut link, &server, &mut keep, &mut log).await {
            continue;
        }
        keep.tend(&mut log);
        if !server.transferring() {
            keep.save_clock_when_due(&mut log);
        }
        care.ask_alive(&mut link, &mut server, &mut log).await;
        let activity = server.step(&mut link, care.wait(quiet), &mut log).await;
        care.heard(activity, &mut link, &mut server, &mut log).await;
        server.pairing.poll(&mut link, &mut log).await;
        server.search.poll(&mut link, &mut log).await;
        let chip_fresh = server.calls.poll(&mut link, &mut log).await;
        let transferring = server.transferring();
        server.reconnect.poll(&mut link, chip_fresh, transferring, &mut log).await;
        server.tone.poll(&mut log);
        if let Some(files) = crate::system::storage::files() {
            let step = shared::settings().volume.min(3) as usize;
            let headphones = (crate::system::bluetooth::tone::HEADPHONES[step], crate::system::bluetooth::search::remote().0);
            server.music.poll(&mut link, parts.image, files, crate::system::bluetooth::search::connected(), crate::system::bluetooth::search::handle(), headphones, &mut log).await;
        }
        care.silent_caller(activity, &mut link, &mut server, &mut log).await;
        keep.save_log_when_idle(activity == Activity::Idle && !server.transferring(), &mut log);
    }
}
