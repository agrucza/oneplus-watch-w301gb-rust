//! The picture: what the screens are told before it, which page is
//! drawn into which frame, and the frame's way to the panel.

use super::*;

impl Display {
    /// Tell the watch face the time and what the watch knows of its
    /// wearer, and take what that changed on its picture into the list
    /// of what is to be repainted.
    pub(super) fn tell_face(&mut self, readings: Option<&Readings>, measuring_heart: bool) {
        let mut stage = cycles();
        // Whether the watch is worn is followed while the face is up, so
        // that the status page's hold counts from the report itself.
        self.wear.update(readings.and_then(|r| r.wear).map(|w| w.on_wrist), self.visible_since);
        let time = clock::now().map(|t| face::Time { year: t.year, month: t.month, day: t.day, weekday: t.weekday, hour: t.hour, minute: t.minute, second: t.second });
        // While a measurement by hand runs, what it says right now;
        // otherwise, with the Apollo's monitoring on, the latest value
        // it called valid.
        let heart = readings.and_then(|r| {
            if measuring_heart {
                r.heart_bpm
            } else if self.settings.heart_monitor != settings::HeartMonitor::Off {
                r.heart_last
            } else {
                None
            }
        });
        let body = Body {
            battery: readings.and_then(|r| r.battery).map(|(percent, _, power)| (percent.min(100) as u8, power)),
            heart: heart.map(|bpm| bpm.min(999) as u16),
            steps: readings.and_then(|r| r.steps),
        };
        let face = &mut self.t.face;
        face.on(Message::Told(Told::Clock(time)));
        face.on(Message::Told(Told::Body(body)));
        face.on(Message::Told(Told::StepGoal(self.settings.step_goal)));
        let state = shared::state();
        face.on(Message::Told(Told::Links(Links { phone: state.phone_connected, pc: state.bluetooth_connected, audio: state.audio_connected, audio_name: state.audio_name })));
        let (damage, mut any) = (&mut self.t.damage[Page::Face.index()], false);
        face.changed(&mut |part| {
            damage.add(part);
            any = true;
        });
        self.changed |= any;
        self.stages[0] += lap(&mut stage);
    }

    /// Bring the picture up to date and present it, if anything on it
    /// changed. Only what changed is drawn (see `logic::damage`).
    pub(super) async fn update(
        &mut self,
        readings: Option<&Readings>,
        lux: Option<u32>,
        bluetooth_connected: bool,
        measuring_heart: bool,
        log: &mut Log,
    ) {
        let now = Instant::now();
        let uptime_s = now.as_secs();
        let new_second = self.drawn_for != Some(uptime_s);
        if self.visible && self.pull.is_some() {
            self.pull_on(now, readings, lux, bluetooth_connected, measuring_heart, log).await;
            return;
        }
        // The activity page follows the Apollo's summary of the day and
        // the goal.
        let activity = activity::View {
            day: readings.and_then(|r| r.day).map(|day| activity::Day {
                steps: day.steps,
                distance_m: day.distance_m,
                energy: day.calories,
                floors: day.floors,
                exercise_minutes: day.exercise_minutes,
                active_hours: day.active_hours,
            }),
            step_goal: self.settings.step_goal,
            // The six days before today, and today as far as it is known.
            past: {
                let before = shared::past_days();
                let today = clock::now().map(|t| (t.weekday, readings.and_then(|r| r.steps).unwrap_or(0)));
                [before[1], before[2], before[3], before[4], before[5], before[6], today]
            },
        };
        if tell(&mut self.activity, Told::Activity(activity), &mut self.t.damage[Page::Activity.index()]) {
            self.changed |= self.page == Page::Activity;
        }
        // The settings list let go runs on by itself.
        let tick = || Message::Tick { now_ms: now.as_millis() };
        if self.page == Page::Settings {
            self.changed |= say(&mut self.list, tick(), &mut self.t.damage[Page::Settings.index()]).1;
        }
        // So does the launcher's, and it comes to rest on a row.
        if self.page == Page::Launcher {
            self.changed |= say(&mut self.launcher, tick(), &mut self.t.damage[Page::Launcher.index()]).1;
        }
        // A wheel let go runs out by itself.
        if let (Page::Picker, Some((picker, _))) = (self.page, self.picker.as_mut()) {
            self.changed |= say(picker, tick(), &mut self.t.damage[Page::Picker.index()]).1;
        }
        // A change is brought to the page's second frame at once.
        let catch_up = self.t.damage[self.page.index()].pending(self.back_slot(self.page));
        // The page was changed without a move: its picture is not on the
        // screen yet.
        let not_shown = self.on_screen != Some(self.front_frame(self.page));
        if !self.visible || !(new_second || self.changed || catch_up || not_shown) {
            return;
        }
        self.panel.settle().await;
        if let Some((started, pixels)) = self.draw(now, new_second, readings, lux, bluetooth_connected, measuring_heart, log) {
            self.present(started, pixels, uptime_s, log).await;
        } else if self.on_screen != Some(self.front_frame(self.page)) {
            // Nothing to draw, but the page's picture is not the one on
            // the screen.
            let frame = self.front_frame(self.page);
            let _ = self.panel.present(frame).await;
            self.on_screen = Some(frame);
        }
    }

    /// Draw what changed on the current page into the one of its frames
    /// that does not hold its latest picture; that frame holds it
    /// afterwards. Returns when drawing began and how many pixels were
    /// repainted, or `None` if nothing had changed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        now: Instant,
        new_second: bool,
        readings: Option<&Readings>,
        lux: Option<u32>,
        bluetooth_connected: bool,
        measuring_heart: bool,
        log: &mut Log,
    ) -> Option<(Instant, u32)> {
        let uptime_s = now.as_secs();
        let page = self.page.index();
        let back = self.back_slot(self.page);
        let frame = self.page.frames().0 + back;

        self.changed = false;
        if new_second {
            self.drawn_for = Some(uptime_s);
            self.log_brightness(log);
        }

        let started = Instant::now();
        let worn = self.wear.update(readings.and_then(|r| r.wear).map(|w| w.on_wrist), self.visible_since);
        if self.page == Page::Face {
            // Told once more, so that what is drawn is the face as it is
            // at this moment (a page move draws it without the display
            // task having looked after it); then what changed on it is
            // repainted.
            self.tell_face(readings, measuring_heart);
            let changes = self.t.damage[page].take(back);
            if changes.is_empty() {
                return None;
            }
            let mut stage = cycles();
            let mut canvas = self.panel.canvas(frame);
            for area in changes.rects(face::whole()) {
                canvas.clip_to(&area);
                self.t.face.draw(&mut canvas, &area);
                self.areas += 1;
            }
            self.stages[1] += lap(&mut stage);
            self.t.front[page] = back;
            return Some((started, changes.area(face::whole())));
        }
        if self.page == Page::Above {
            return repaint(&mut self.panel, self.t, &self.quick, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Activity {
            return repaint(&mut self.panel, self.t, &self.activity, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Gps {
            return repaint(&mut self.panel, self.t, &self.gps, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Music {
            return repaint(&mut self.panel, self.t, &self.music, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Search {
            return repaint(&mut self.panel, self.t, &self.search, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Devices {
            return repaint(&mut self.panel, self.t, &self.devices, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Pair {
            return repaint(&mut self.panel, self.t, &self.pair, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Call {
            return repaint(&mut self.panel, self.t, &self.call, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Transfer {
            return repaint(&mut self.panel, self.t, &self.transfer_screen, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Sounds {
            return repaint(&mut self.panel, self.t, &self.sounds, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Compass {
            return repaint(&mut self.panel, self.t, &self.compass, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Settings {
            return repaint(&mut self.panel, self.t, &self.list, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Launcher {
            let began = Instant::now();
            let pixels = repaint(&mut self.panel, self.t, &self.launcher, self.page, back)?;
            let took = began.elapsed().as_micros() as u32;
            let (pictures, least, most) = self.launcher_drawn;
            self.launcher_drawn = (pictures + 1, least.min(took), most.max(took));
            return Some((started, pixels));
        }
        if self.page == Page::Picker {
            let Some((picker, _)) = self.picker.as_ref() else {
                // Nothing to set: the page's changes are taken all the
                // same, so that it does not ask to be drawn for ever.
                return repaint(&mut self.panel, self.t, &panels::Still(self.page), self.page, back).map(|pixels| (started, pixels));
            };
            return repaint(&mut self.panel, self.t, picker, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Below {
            return repaint(&mut self.panel, self.t, &self.alerts, self.page, back).map(|pixels| (started, pixels));
        }
        if self.page == Page::Power {
            return repaint(&mut self.panel, self.t, &self.power, self.page, back).map(|pixels| (started, pixels));
        }
        // These pages always look the same: one is drawn where a
        // frame does not have it yet, and never again.
        if panels::draws(self.page) {
            return repaint(&mut self.panel, self.t, &panels::Still(self.page), self.page, back).map(|pixels| (started, pixels));
        }
        // The status page: told what there is to show, then repainted
        // where its lines changed.
        let status = status::Status {
            time: clock::now().map(|t| face::Time {
                year: t.year,
                month: t.month,
                day: t.day,
                weekday: t.weekday,
                hour: t.hour,
                minute: t.minute,
                second: t.second,
            }),
            time_restored: shared::state().clock_restored,
            uptime_s,
            battery: readings.and_then(|r| r.battery),
            minutes_left: crate::services::runtime::minutes_left(),
            charge_fault: readings.is_some_and(|r| r.charge_fault != 0),
            temperatures: readings.and_then(|r| r.temperatures),
            barometer: readings.and_then(|r| r.barometer),
            heart_bpm: readings.and_then(|r| r.heart_bpm),
            // As on the watch face: with the Apollo's monitoring on, the
            // latest value it called valid.
            heart_last: readings.and_then(|r| r.heart_last).filter(|_| self.settings.heart_monitor != settings::HeartMonitor::Off),
            lux,
            bluetooth_connected,
            phone_connected: shared::state().phone_connected,
            worn,
            measuring_heart,
            heart_status: readings.and_then(|r| crate::logic::heart::shown(r.heart_status, r.heart_failed)),
            heart_stopped: shared::state().heart_stopped,
            brightness_step: self.settings.brightness.map(|n| (n as usize + 1, BRIGHTNESS.len())),
            brightness: self.level,
        };
        let (board, damage) = (&mut self.t.status, &mut self.t.damage[page]);
        tell(board, Told::Status(&status), damage);
        let changes = self.t.damage[page].take(back);
        if changes.is_empty() {
            return None;
        }
        let mut canvas = self.panel.canvas(frame);
        for area in changes.rects(status::whole()) {
            canvas.clip_to(&area);
            self.t.status.draw(&mut canvas, &area);
        }
        self.t.front[page] = back;
        Some((started, changes.area(status::whole())))
    }

    /// Carry a change of page forward.
    ///
    /// On the first call the picture of the page being pulled in is
    /// brought up to date in a frame of its own, which is not shown. From
    /// then on the display controller makes every picture from the two
    /// pages' frames as they are, a piece of each (`move_to`); nothing is
    /// copied. While the finger is down the picture is wherever the
    /// finger is; once it has let go, a short run takes it to the end or
    /// back to the start.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pull_on(&mut self, now: Instant, readings: Option<&Readings>, lux: Option<u32>, bluetooth_connected: bool, measuring_heart: bool, log: &mut Log) {
        let Some(mut pull) = self.pull.take() else {
            return;
        };
        let gives = matches!(pull.motion, Motion::Give { .. });
        if pull.shown.is_none() && gives {
            // The page stays the one it is; nothing is drawn.
            pull.shown = Some(0);
        }
        if pull.shown.is_none() {
            let began = Instant::now();
            // Bring the picture of the page coming up to date, in a frame
            // of its own: only what changed since that page was last
            // shown is drawn.
            self.page = pull.target;
            self.drawn_for = Some(now.as_secs());
            self.panel.settle().await;
            let _ = self.draw(now, true, readings, lux, bluetooth_connected, measuring_heart, log);
            pull.shown = Some(0);
            pull.prepared = began.elapsed();
        }
        let shown = pull.shown.unwrap_or(0);
        let Some(finish) = pull.release else {
            // Under the finger: one picture, where the finger is now.
            if pull.wanted != shown {
                pull.good &= self.move_to(&pull, pull.wanted).await;
                pull.shown = Some(pull.wanted);
                pull.pictures += 1;
            }
            self.pull = Some(pull);
            return;
        };
        // Let go: run to the end or back to the start, in one go without
        // going back to the rest of the firmware in between (that round
        // trip takes longer than a picture).
        let end = if finish { pull.motion.extent() } else { 0 };
        let distance = end.abs_diff(shown);
        let steps = (distance * SLIDE_STEPS / panel::WIDTH).max(2);
        let run_began = Instant::now();
        for step in 1..=steps {
            // Ease out: fast first, slowing into place.
            let t = step * 1024 / steps;
            let eased = 1024 - (1024 - t) * (1024 - t) / 1024;
            let offset = if step == steps { end } else if finish { shown + distance * eased / 1024 } else { shown - distance * eased / 1024 };
            pull.good &= self.move_to(&pull, offset).await;
            watchdog::feed();
        }
        // The screen shows one of the two pages whole, from its own
        // frame; the other page keeps its picture for the next time.
        if !finish {
            self.page = pull.from;
        }
        self.on_screen = Some(self.front_frame(self.page));
        let _ = writeln!(
            log.stamp(),
            "display: {:?} {}{}: {} ms to draw the other page, {} pictures under the finger in {} ms, then {} pictures in {} ms; {} frames starved",
            pull.motion,
            if finish { "finished" } else { "fell back" },
            if pull.good { "" } else { " (with an ERROR or a missed pulse)" },
            pull.prepared.as_millis(),
            pull.pictures,
            (run_began - pull.began).as_millis().saturating_sub(pull.prepared.as_millis()),
            steps,
            run_began.elapsed().as_millis(),
            crate::hal::dsi::starved_ever().wrapping_sub(pull.starved)
        );
    }

    /// Show the picture of a change of page that has got `offset` pixels
    /// on its way: pieces of the two pages' pictures, which the display
    /// controller shows from the frames they are in (`Motion::pieces`).
    /// False if the panel's pulse was missed.
    pub(super) async fn move_to(&mut self, pull: &Pull, offset: usize) -> bool {
        let pieces = pull.motion.pieces(offset).map(|piece| {
            piece.map(|p| panel::Piece {
                coming: p.coming,
                from: (p.from_x as u32, p.from_y as u32),
                to: (p.to_x as u32, p.to_y as u32),
                size: (p.width as u32, p.height as u32),
            })
        });
        let (leaving, coming) = (self.front_frame(pull.from), self.front_frame(pull.target));
        self.panel.present_move(pieces, leaving, coming).await.in_step
    }

    /// Present the picture that was just drawn (drawing began at
    /// `started` and repainted `pixels` pixels), and keep the statistics.
    pub(super) async fn present(&mut self, started: Instant, pixels: u32, uptime_s: u64, log: &mut Log) {
        let drawing = started.elapsed();
        self.pictures += 1;
        self.drawing_us += drawing.as_micros();
        self.drawing_max_us = self.drawing_max_us.max(drawing.as_micros());
        self.pixels += pixels as u64;

        let started = Instant::now();
        let frame = self.front_frame(self.page);
        let r = self.panel.present(frame).await;
        self.on_screen = Some(frame);
        // The first picture and every failure go to the log.
        if !r.done || !r.in_step || !self.refresh_logged {
            self.refresh_logged = true;
            let _ = writeln!(
                log.stamp(),
                "display: picture presented after {} ms{}{}; WISR={:#010x} ISR0={:#010x} ISR1={:#010x} PSR={:#010x}",
                started.elapsed().as_millis(),
                if r.done { "" } else { ", the frame before had NOT gone out" },
                if r.in_step { ", in step with the panel" } else { ", NO tearing-effect pulse" },
                r.wisr,
                r.isr0,
                r.isr1,
                r.psr
            );
        }
        // Diagnosis: what drawing costs, twice a minute.
        if uptime_s >= self.stats_due {
            self.stats_due = uptime_s + 30;
            let _ = writeln!(
                log.stamp(),
                "display: a picture every {} ms ({} in 30 s); {} us of each is drawing, {} us at most; a picture on average: {} pixels in {} rectangles",
                30_000 / self.pictures.max(1),
                self.pictures,
                self.drawing_us / self.pictures.max(1) as u64,
                self.drawing_max_us,
                self.pixels / self.pictures.max(1) as u64,
                self.areas / self.pictures.max(1)
            );
            let _ = writeln!(log.stamp(), "stack: {} of {} bytes used at most", crate::boot::stack::most_used(), crate::boot::stack::SIZE);
            let _ = writeln!(log.stamp(), "display: {} frames in which the display controller ran short of pixels", crate::hal::dsi::take_starved());
            let (shortest, longest) = crate::hal::dsi::take_travel_us();
            let _ = writeln!(log.stamp(), "display: a frame took {} to {} us from its start to the end of refresh", shortest, longest);
            if !crate::drivers::canvas::blitter_usable() {
                let _ = writeln!(log.stamp(), "display: the blitter did NOT finish an operation once; the processor draws everything now");
            }
            // Processor cycles at 120 a microsecond.
            let us = |cycles: u64| cycles / 120 / self.pictures.max(1) as u64;
            let _ = writeln!(log.stamp(), "display: the watch face, us a picture: finding what changed {}, drawing it {}", us(self.stages[0]), us(self.stages[1]));
            self.stages = [0; 2];
            (self.pictures, self.drawing_us, self.drawing_max_us, self.pixels, self.areas) = (0, 0, 0, 0, 0);
        }
    }
}
