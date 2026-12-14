//! The display's own task, and what it does itself for the power page.

use super::*;

/// The display's own task: reads the touch controller, draws and presents.
///
/// It waits only for the panel (its tearing pulse, a frame on its way) and
/// the blitter, and in those waits the main task does its work. So a
/// picture no longer has to wait for a pass through everything else, which
/// took longer than the panel takes for a frame.
#[embassy_executor::task]
pub(crate) async fn display_task(mut screen: Display, mut touch: Option<touch::Touch>) -> ! {
    let mut log = Log::get();
    let mut inbox = shared::Inbox::new();
    let mut gestures = Gestures::new();
    // How often the loop went round, for the log.
    let (mut display_passes, mut display_passes_since) = (0u32, Instant::now());
    // The touch controller did not confirm its sleep command.
    let mut touch_sleep_failed = false;
    loop {
        let state = shared::state();
        while let Some(event) = shared::next_event() {
            match event {
                shared::Event::Act(action) => {
                    screen.act(action, &mut log).await
                }
                shared::Event::Wrist(gesture) => {
                    screen.gesture(gesture, &mut log).await;
                }
                shared::Event::Light(lux) => screen.ambient(lux),
                shared::Event::Alert(alert, show) => {
                    screen.alert(alert, show, &mut log).await;
                }
                shared::Event::Wake(why) => {
                    screen.wake(why, &mut log).await;
                }
            }
        }
        shared::set_visible(screen.visible);
        // The compass runs while its page is to be seen.
        shared::set_compass(screen.visible && screen.page == Page::Compass);
        // Told whatever is shown: the dial is where it should be when
        // the page is opened.
        let heading = state.readings.as_ref().and_then(|r| r.compass).map(|report| compass::Heading { degrees: report.heading, calibrated: report.accuracy != 0 });
        if tell(&mut screen.compass, Told::Compass { report: heading, now_ms: Instant::now().as_millis() }, &mut screen.t.changes[Page::Compass.index()]) {
            screen.changed |= screen.page == Page::Compass;
        }
        // The satellite receiver runs from the opening of its page until
        // the page is left, through a dark display too: a wrist going
        // down must not throw away minutes of searching. `GPS_RUNS` ends
        // it if the page was forgotten.
        let gps_wanted = screen.page == Page::Gps && screen.gps_since.map_or(true, |since| since.elapsed() < GPS_RUNS);
        shared::set_gps(gps_wanted);
        if screen.page != Page::Gps {
            screen.gps_since = None;
        } else {
            let since = *screen.gps_since.get_or_insert_with(Instant::now);
            let report = if gps_wanted { state.readings.as_ref().and_then(|r| r.gps) } else { None };
            let view = gps::View { report, seconds: since.elapsed().as_secs() as u32, stopped: !gps_wanted };
            if screen.visible {
                screen.changed |= tell(&mut screen.gps, Told::Gps(view), &mut screen.t.changes[Page::Gps.index()]);
            }
        }
        // Told whatever is shown: its picture keeps while it is away.
        if tell(&mut screen.sounds, Told::Playing(shared::playing()), &mut screen.t.changes[Page::Sounds.index()]) {
            screen.changed |= screen.page == Page::Sounds;
        }
        // The power page says where a restart leads.
        tell(&mut screen.power, Told::Stays(state.stays), &mut screen.t.changes[Page::Power.index()]);
        match screen.power_do.take() {
            Some(power::Choice::PowerOff) => {
                // The Apollo switches the watch off, and the main task
                // talks to the Apollo. Dark first: the picture would
                // otherwise stand until the power goes.
                let _ = writeln!(log.stamp(), "power: power off chosen on the watch");
                say(&mut screen.power, Message::Hidden, &mut screen.t.changes[Page::Power.index()]);
                screen.visible = false;
                screen.panel_visible(false, &mut log).await;
                shared::request_power_off();
            }
            Some(choice) => power_do(choice, &mut log),
            None => {}
        }
        // A phone call brings its page up once, with the display lit;
        // the page can be left like any other, and when the call is
        // over the page it came up over is back.
        {
            use crate::logic::bluetooth::call::Stage;
            use crate::bus::bluetooth::CallSound as Sound;
            let now = Some(crate::bus::bluetooth::CALL.get()).filter(|call| call.stage != Stage::None).map(|now| {
                // How long it has been on, in seconds.
                let seconds = if now.stage == Stage::Active { (Instant::now().as_secs() as u32).saturating_sub(now.since) } else { 0 };
                let sound = match (now.sound_here, now.sound) {
                    (false, _) => call::Sound::Phone,
                    (true, Sound::Off) => call::Sound::Coming,
                    (true, Sound::On) => call::Sound::Watch,
                    (true, Sound::Failed) => call::Sound::Failed,
                };
                call::View { incoming: now.stage == Stage::Incoming, seconds, number: now.number, number_len: now.number_len, sound }
            });
            // The running time only matters while it is looked at.
            let shown = screen.page == Page::Call && screen.visible;
            let same = match (now, screen.call_now) {
                (Some(new), Some(old)) => old == call::View { seconds: if shown { new.seconds } else { old.seconds }, ..new },
                (None, None) => true,
                _ => false,
            };
            if !same {
                let began = screen.call_now.is_none();
                let answered = matches!((now, screen.call_now), (Some(new), Some(old)) if old.incoming && !new.incoming);
                screen.call_now = now;
                tell(&mut screen.call, Told::Call(now), &mut screen.t.changes[Page::Call.index()]);
                screen.changed = true;
                if now.is_none() {
                    if screen.page == Page::Call {
                        screen.go_to(screen.call_back, &mut log);
                        screen.active_at = Instant::now();
                    }
                } else if began {
                    if !matches!(screen.page, Page::Call | Page::Transfer | Page::Picker) {
                        screen.call_back = screen.page;
                    } else if screen.page != Page::Call {
                        screen.call_back = Page::Face;
                    }
                    let _ = writeln!(log.stamp(), "display: a phone call is shown");
                    if !screen.open(Page::Call, &mut log).await {
                        let _ = writeln!(log.stamp(), "display: the panel did not take the command");
                    }
                    screen.drawn_for = None;
                    screen.active_at = Instant::now();
                } else if answered {
                    screen.active_at = Instant::now();
                }
            }
        }
        // A transfer over Bluetooth is shown as long as it lasts, with
        // the display lit, whatever was on it; afterwards the face.
        let transfer = crate::bus::bluetooth::TRANSFER.get().now;
        match transfer.map(|progress| (progress.what, progress.percent)) {
            Some(now) => {
                if screen.transfer != Some(now) {
                    screen.transfer = Some(now);
                    tell(&mut screen.transfer_screen, Told::Transfer(transfer), &mut screen.t.changes[Page::Transfer.index()]);
                    screen.changed = true;
                }
                screen.active_at = Instant::now();
                if screen.page != Page::Transfer || !screen.visible {
                    let _ = writeln!(log.stamp(), "display: a transfer over Bluetooth is shown");
                    if !screen.open(Page::Transfer, &mut log).await {
                        let _ = writeln!(log.stamp(), "display: the panel did not take the command");
                    }
                    screen.drawn_for = None;
                }
            }
            None => {
                if let Some((ended, _)) = screen.transfer.take().filter(|_| screen.page == Page::Transfer) {
                    // After the question about a pairing the pairing page
                    // again, which says how it went; else the face.
                    let back = if ended == crate::logic::transfer::Transfer::OfferedPairing { Page::Pair } else { Page::Face };
                    screen.go_to(back, &mut log);
                    screen.active_at = Instant::now();
                }
            }
        }
        // New devices can find the watch while the pairing page is
        // shown, and while a device that asked there is put to the
        // wearer.
        let asked = transfer.is_some_and(|progress| progress.what == crate::logic::transfer::Transfer::OfferedPairing);
        crate::bus::bluetooth::want_found(screen.visible && (screen.page == Page::Pair || (asked && screen.page == Page::Transfer)));
        // The chip may pair only while one of the two pages that pair
        // is shown, or that question (`bus::bluetooth::PAIR_ALLOWED`).
        crate::bus::bluetooth::allow_pairing(screen.visible && (matches!(screen.page, Page::Pair | Page::Search) || (asked && screen.page == Page::Transfer)));
        if !matches!(screen.page, Page::Pair | Page::Search | Page::Transfer) && crate::bus::bluetooth::PAIRING.get().0 != crate::bus::bluetooth::PairingStage::Starting {
            crate::bus::bluetooth::leave_pairing();
        }
        if screen.page == Page::Pair {
            use crate::bus::bluetooth::PairingStage as Stage;
            let (stage, suffix) = crate::bus::bluetooth::PAIRING.get();
            let state = match stage {
                Stage::Starting => pair::State::Starting,
                Stage::Ready => pair::State::Ready,
                Stage::Accepted => pair::State::Accepted,
                Stage::Denied => pair::State::Denied,
                Stage::Paired => pair::State::Paired,
                Stage::Failed => pair::State::Failed,
                Stage::Full => pair::State::Full,
                Stage::NotKept => pair::State::NotKept,
            };
            let view = pair::View { state, suffix };
            if screen.visible {
                screen.changed |= tell(&mut screen.pair, Told::Pairing(view), &mut screen.t.changes[Page::Pair.index()]);
            }
        }
        // The search for headphones runs while its page is shown.
        crate::bus::bluetooth::want_search(screen.visible && screen.page == Page::Search);
        if screen.page == Page::Search && screen.visible {
            use crate::bus::bluetooth::SearchStage as State;
            let (stage, list_changes) = crate::bus::bluetooth::SEARCH.get();
            let state = match stage {
                State::Starting => headphones::State::Starting,
                State::Searching => headphones::State::Searching,
                State::Ended => headphones::State::Ended,
                State::Failed => headphones::State::Failed,
                State::Connecting => headphones::State::Connecting,
                State::Connected => headphones::State::Connected,
                State::NotConnected => headphones::State::NotConnected,
                State::Full => headphones::State::Full,
            };
            let kept = match crate::bus::bluetooth::PAIRING.get().0 {
                crate::bus::bluetooth::PairingStage::Paired => headphones::Kept::Yes,
                crate::bus::bluetooth::PairingStage::NotKept | crate::bus::bluetooth::PairingStage::Full => headphones::Kept::No,
                _ => headphones::Kept::Unknown,
            };
            use crate::bus::bluetooth::Tone;
            let (tone, changes) = crate::bus::bluetooth::TONE.get();
            let sound = match tone {
                Tone::Playing => headphones::Sound::Playing,
                Tone::Played if changes != screen.tone_end_seen => headphones::Sound::Played,
                Tone::Failed if changes != screen.tone_end_seen => headphones::Sound::Failed,
                _ => headphones::Sound::None,
            };
            let now = headphones::Now { state, kept, sound, changes: list_changes, list: &|| crate::bus::bluetooth::SEARCH_FOUND.get(), chosen: &|| crate::bus::bluetooth::SEARCH_CHOSEN.get() };
            screen.changed |= tell(&mut screen.search, Told::Search(&now), &mut screen.t.changes[Page::Search.index()]);
        }
        // How a sound to headphones ended is shown only until the
        // page is left: an end that is there while another page is
        // shown counts as seen.
        if screen.page != Page::Search {
            let (tone, changes) = crate::bus::bluetooth::TONE.get();
            if tone != crate::bus::bluetooth::Tone::Playing {
                screen.tone_end_seen = changes;
            }
        }
        // The watch face is looked after `FACE_PERIOD` apart while it
        // is shown.
        if screen.page == Page::Face && screen.visible && Instant::now() >= screen.face_told_next {
            screen.face_told_next = Instant::now() + FACE_PERIOD;
            screen.tell_face(state.readings.as_ref(), state.measuring_heart);
        }
        if screen.page != Page::Music {
            screen.music.on(Message::Hidden);
        }
        if screen.page == Page::Music && screen.visible {
            use crate::bus::bluetooth::MusicStage as State;
            let player = crate::bus::bluetooth::MUSIC.get();
            let titles = crate::bus::bluetooth::MUSIC_TITLES.get();
            let state = match player.stage {
                State::Stopped => music::State::Stopped,
                State::Starting => music::State::Starting,
                State::Playing => music::State::Playing,
                State::Paused => music::State::Paused,
                State::Failed => music::State::Failed,
                State::NoHeadphones => music::State::NoHeadphones,
            };
            let track = |n: usize| titles[..player.count as usize].get(n).map(|title| Track { name: music::Row::new(title.name()), built_in: title.built_in });
            let now = Player { state, current: player.current, percent: player.percent, count: player.count, changes: player.list_changes, track: &track };
            let lists = &mut screen.t.changes[Page::Music.index()];
            screen.changed |= tell(&mut screen.music, Told::Player(&now), lists);
            screen.changed |= tell(&mut screen.music, Told::Volume(shared::settings().volume.min(settings::VOLUMES - 1)), lists);
        }
        if screen.page == Page::Devices {
            if screen.visible {
                use crate::logic::bluetooth::pair_table::SLOTS;
                let table = crate::bus::bluetooth::PAIRED.get();
                let count = (0..SLOTS).filter(|&n| table.device(n).is_some()).count();
                let device = |n: usize| {
                    let slot = (0..SLOTS).filter(|&slot| table.device(slot).is_some()).nth(n)?;
                    let (kind, address) = table.device(slot)?;
                    // The PC that flashes, if this is its only entry.
                    let serial = table.is_serial(address) && (0..SLOTS).filter_map(|slot| table.device(slot)).filter(|&(_, other)| other == address).count() == 1;
                    // The name the table keeps, and with it the audio button.
                    let (name, name_len) = table.name(slot);
                    let audio = if name_len == 0 {
                        devices::Audio::None
                    } else if crate::bus::bluetooth::AUDIO_DEVICE.get().is(address) {
                        devices::Audio::Connected
                    } else if crate::bus::bluetooth::AUDIO_DEVICE.get().connected {
                        devices::Audio::Busy
                    } else if crate::bus::bluetooth::SEARCH.get().0 == crate::bus::bluetooth::SearchStage::Connecting {
                        devices::Audio::Connecting
                    } else {
                        devices::Audio::Off
                    };
                    Some(devices::Device { slot, kind, address, serial, name, name_len, audio })
                };
                let paired = devices::Paired { count: count as u8, unsaved: table.unsaved, device: &device };
                screen.changed |= tell(&mut screen.devices, Told::Devices(&paired), &mut screen.t.changes[Page::Devices.index()]);
            }
        } else {
            screen.devices.on(Message::Hidden);
        }
        // A panel that did not come up when the display was lit is tried
        // again, for as long as the display is wanted.
        if screen.visible && screen.panel.retry_due() {
            screen.panel_visible(true, &mut log).await;
        }
        // The touch controller sleeps while the display is dark.
        if let Some(touch) = touch.as_mut() {
            if screen.visible && touch.asleep() {
                touch.wake(&mut log).await;
            } else if !screen.visible && !touch.asleep() && !touch_sleep_failed {
                // Not tried again until the display has been lit once more.
                touch_sleep_failed = !touch.sleep(&mut log).await;
                // A finger on the glass now is gone with it.
                gestures = Gestures::new();
                screen.touch_raw(None);
            }
            if screen.visible {
                touch_sleep_failed = false;
                // A chip that is lost is started again, while there is
                // something to touch.
                if touch.needs_restart() {
                    touch.restart(&mut log).await;
                }
            }
            // Lost with a finger on the glass: what the finger had begun
            // is let go.
            if touch.take_lost() {
                gestures = Gestures::new();
                screen.touch_raw(None);
                screen.let_go();
            }
        }
        let touched = touch.as_mut().and_then(|touch| touch.poll(&mut log));
        if touch.as_mut().is_some_and(|touch| touch.take_large_object()) {
            screen.covered(&mut log).await;
        }
        let gesture = gestures.feed(touched, Instant::now());
        if screen.visible {
            if touched.is_some() {
                screen.active_at = Instant::now();
            }
            match touched {
                Some(touch::TouchEvent::Down { x, y }) => screen.touch_raw(Some((x as i32, y as i32))),
                Some(touch::TouchEvent::Up) => screen.touch_raw(None),
                None => {}
            }
            if let Some(gesture) = gesture {
                screen.touch_gesture(gesture, &mut log);
            }
        } else {
            // A dark display takes no gestures (in the stock app the
            // touch controller sleeps then), and a move the finger had
            // begun goes back when the display shows again.
            screen.let_go();
        }
        screen.fade(&mut log).await;
        screen.idle(&mut log).await;
        screen.update(state.readings.as_ref(), state.lux, state.pc_connected, state.measuring_heart, &mut log).await;
        display_passes += 1;
        if display_passes_since.elapsed() >= Duration::from_secs(30) {
            let _ = writeln!(log.stamp(), "display task: {} passes in 30 s", display_passes);
            display_passes = 0;
            display_passes_since = Instant::now();
        }
        // Dark, but the touch controller is still to be put to sleep:
        // that is the next pass's business.
        let touch_settled = touch_sleep_failed || touch.as_ref().is_none_or(|touch| touch.asleep());
        if screen.visible || !touch_settled {
            // Let the main task have its turn even when nothing was presented.
            Timer::after_millis(1).await;
        } else {
            // Dark: nothing to do until the main task has news (a button,
            // a wrist gesture, a request to switch off).
            inbox.wait(DARK_WAIT).await;
        }
    }
}

/// Do what was chosen on the power page. Comes back only if it could
/// not be done.
fn power_do(choice: power::Choice, log: &mut Log) {
    match choice {
        power::Choice::Restart => {
            let _ = writeln!(log.stamp(), "power: restart chosen on the watch");
            crate::system::stay::settle(log);
        }
        power::Choice::Stock => {
            let _ = writeln!(log.stamp(), "power: return to the stock firmware chosen on the watch");
            if ticket::request_install(ticket::Source::PacketA, 0x8C).is_err() {
                let _ = writeln!(log.stamp(), "power: could not book the stock firmware; staying");
                let _ = log.flush();
                return;
            }
            crate::boot::kept::clear_token();
        }
        // Done by the display task's loop: it needs the main task.
        power::Choice::PowerOff => return,
    }
    let _ = log.flush();
    crate::hal::rtc::reset_on_the_second();
}
