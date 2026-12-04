//! The main task's loop as it came out of the old `app.rs`: everything
//! that is not on the display, in one function. To be taken apart into
//! units (`docs/system-design.md`, sections 4 and 11).

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::bus::shared;
use crate::drivers::cypress::Link;
use crate::drivers::{apollo, buttons};
use crate::log::Log;
use crate::services::update::server::{Activity, Server};
use crate::services::{bluetooth, clock, storage};
use crate::ui::controls::{Action, Button, Press};
use crate::system::battery::Battery;
use crate::system::days::Days;
use crate::system::files::settings_save;
use crate::system::heart::Heart;
use crate::system::input::Input;
use crate::system::notice;
use crate::system::power::PowerOff;
use crate::system::sensors::Sensors;
use crate::system::sound::Sound;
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
    let mut heart = Heart::new();
    let mut sound = Sound::new();
    let mut battery = Battery::new();
    let mut days = Days::load(&mut log);
    let mut input = Input::new();
    let mut power_off = PowerOff::new();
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
        let now = Instant::now();
        let mut presses: [Option<(Button, Press)>; 3] = [None; 3];
        presses[0] = input.upper(&mut buttons, now, &mut log);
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
                    crate::services::update::server::settle(&mut log);
                    let _ = log.flush();
                    crate::hal::rtc::reset_on_the_second();
                }
                _ if has_screen => shared::send(shared::Event::Act(action)),
                _ => {}
            }
        }
        heart.tend(apollo.as_mut(), &mut log).await;
        if let (Some(settings), Some(partition)) = (shared::take_changed_settings(), crate::services::storage::files()) {
            settings_save(partition, &settings, &mut log);
        }
        sound.tend(&mut server, &mut link, &mut sensors, apollo.as_mut(), &mut log).await;
        let sounding = sensors.audio.as_ref().is_some_and(|(audio, _)| audio.playing());
        power_off.tend(battery.take_empty_off(), apollo.as_mut(), &mut sensors, now, &mut log).await;
        // What the display task needs to know, and what happened for it.
        if has_screen {
            shared::set_state(shared::State {
                readings: apollo.as_ref().map(|a| a.readings),
                lux: sensors.last_lux,
                bluetooth_connected: server.connected,
                measuring_heart: heart.measuring(),
                heart_stopped: heart.stopped(),
                stays: server.staying(),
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
                // (`notice::tell`). The reminder to move, the day's goal
                // in steps reached, and a heart rate that stays high at
                // rest (`messages::heart_monitor`).
                if apollo.take_move_reminder() {
                    notice::tell(apollo, alerts::Kind::Move, &settings, &mut log).await;
                    sound.event(sounds::MESSAGE);
                }
                if apollo.take_goal_reached() {
                    notice::tell(apollo, alerts::Kind::GoalReached, &settings, &mut log).await;
                    sound.event(sounds::MESSAGE);
                }
                if apollo.take_heart_warning().is_some() {
                    notice::tell(apollo, alerts::Kind::HighHeart, &settings, &mut log).await;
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
        if quiet && !server.connected && !server.music.streaming() && !sound.to_headphones() {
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
