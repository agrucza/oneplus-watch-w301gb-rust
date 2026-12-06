//! What comes in for the display: a button's action, an alert, the
//! finger's gestures and places.

use super::*;

impl Display {
    /// Do what a press of a button stands for (`controls::Bindings`).
    pub(super) async fn act(&mut self, action: Action, log: &mut Log) {
        self.active_at = Instant::now();

        let taken = match action {
            Action::HomeOrSleep => {
                if self.visible && self.page != Page::Face {
                    // Lit, on another page: back to the launcher if the
                    // page was opened from it, to the watch face otherwise.
                    self.pull = None;
                    let back = if self.from_launcher && self.page != Page::Launcher { Page::Launcher } else { Page::Face };
                    self.go_to(back, log);
                    true
                } else {
                    self.visible = !self.visible;
                    self.visible_since = Instant::now();
                    let _ = writeln!(log.stamp(), "display: {}", if self.visible { "shown" } else { "blanked" });
                    self.panel_visible(self.visible, log).await
                }
            }
            Action::PowerMenu => {
                self.open(Page::Power, log).await
            }
            Action::Open(page) => {
                // On that page already: back to the watch face.
                let page = if self.visible && self.page == page { Page::Face } else { page };
                self.open(page, log).await
            }
            Action::StepBrightness => {
                self.set(settings::Tap::NextBrightness, log);
                true // `fade` takes it from here
            }
            // Done by the main task, never sent here.
            Action::Nothing | Action::ToggleHeartRate | Action::Restart => true,
        };
        if !taken {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None; // show the change at once
    }

    /// Something for the wearer: it goes on the alerts page, and with
    /// `show` that page is brought up, lighting the display if it is dark.
    pub(super) async fn alert(&mut self, alert: alerts::Alert, show: bool, log: &mut Log) {
        let _ = writeln!(log.stamp(), "alert: {:?}{}", alert.kind, if show { "" } else { ", not shown: quiet hours" });
        tell(&mut self.alerts, Told::Alert(alert), &mut self.t.changes[Page::Below.index()]);
        self.changed = true;
        if show {
            self.active_at = Instant::now();
            if !self.open(Page::Below, log).await {
                let _ = writeln!(log.stamp(), "display: the panel did not take the command");
            }
            self.drawn_for = None;
        }
    }

    /// A hand covers the glass: blank the display, as the stock app does
    /// on the touch controller's "large object" (its routine `0x8033DB0`,
    /// which logs "cover off" and suspends the display). Stock does this
    /// once each time the display has been lit, and with one of its
    /// settings on only on one particular screen; that setting was not
    /// read further and is not kept here.
    pub(super) async fn covered(&mut self, log: &mut Log) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: blanked by a covering hand");
        if !self.panel_visible(false, log).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None;
    }

    /// The finger no longer counts: a move it had begun goes back.
    pub(super) fn let_go(&mut self) {
        if let Some(pull) = self.pull.as_mut() {
            pull.release.get_or_insert(false);
        }
    }

    /// React to what the finger did.
    ///
    /// Dragging sideways pulls the next page in: to the left on the watch
    /// face brings the status page, to the right on the status page
    /// brings the face back. Dragging down on the watch face pulls a
    /// panel in over it from the top edge, dragging up one from the
    /// bottom edge; each panel is pushed back out the way it came. The
    /// picture follows the finger; letting go far enough or with a flick
    /// (`Motion::finishes`) finishes the change, anything less lets it
    /// fall back. Where no page lies sideways (to the right on the face,
    /// to the left on the status page) the page gives `motion::GIVE`
    /// pixels and goes back. All of that is laid down in `pages::drag`.
    /// A long press on the face or the status page opens a page of its
    /// own, which a tap leaves again.
    pub(super) fn touch_gesture(&mut self, gesture: Gesture, log: &mut Log) {
        match gesture {
            // The page for setting a time and the settings list follow
            // the finger themselves (`touch_raw`); only taps reach them
            // as gestures.
            Gesture::DragStart { .. } | Gesture::Drag { .. } | Gesture::DragEnd { .. } if matches!(self.page, Page::Picker | Page::Settings) => {}
            Gesture::DragStart { direction, dx, dy, .. } if self.pull.is_none() => {
                let Some((target, motion)) = pages::drag(self.page, direction) else {
                    let _ = writeln!(log.stamp(), "touch: drag {:?}, nothing there", direction);
                    return;
                };
                self.pull = Some(Pull {
                    from: self.page,
                    target,
                    motion,
                    wanted: motion.along(dx, dy).clamp(0, motion.extent() as i32) as usize,
                    shown: None,
                    release: None,
                    began: Instant::now(),
                    prepared: Duration::from_ticks(0),
                    pictures: 0,
                    good: true,
                    starved: crate::hal::dsi::starved_ever(),
                });
            }
            Gesture::Drag { dx, dy } => {
                if let Some(pull) = self.pull.as_mut() {
                    pull.wanted = pull.motion.along(dx, dy).clamp(0, pull.motion.extent() as i32) as usize;
                }
            }
            Gesture::DragEnd { dx, dy, speed_x, speed_y } => {
                if let Some(pull) = self.pull.as_mut() {
                    let (travel, speed) = (pull.motion.along(dx, dy), pull.motion.along(speed_x, speed_y));
                    pull.wanted = travel.clamp(0, pull.motion.extent() as i32) as usize;
                    pull.release = Some(pull.motion.finishes(travel, speed));
                    let _ = writeln!(log.stamp(), "touch: let go after {} px at {} px/s", travel, speed);
                } else {
                    let _ = writeln!(log.stamp(), "touch: drag ended {}, {} from its start", dx, dy);
                }
            }
            Gesture::Tap { x, y } => {
                let _ = writeln!(log.stamp(), "touch: tap at {}, {}", x, y);
                if self.page == Page::Launcher {
                    if self.pull.is_some() {
                        return;
                    }
                    let (wish, changed) = say(&mut self.launcher, Message::Tap { x, y }, &mut self.t.changes[Page::Launcher.index()]);
                    self.changed |= changed;
                    if let Some(wish) = wish {
                        self.grant(wish, log);
                    }
                    // The tap is used up: it is not also a tap on the
                    // page it opened.
                    return;
                }
                if let (Some(page), None) = (pages::tap(self.page), self.pull) {
                    self.go_to(page, log);
                }
                if self.page == Page::Above && self.pull.is_none() {
                    if let Some(wish) = self.quick.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Transfer {
                    if let Some(wish) = self.transfer_screen.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Call {
                    if let Some(wish) = self.call.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Pair {
                    if let Some(wish) = self.pair.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Music {
                    if let Some(wish) = self.music.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Search {
                    if let Some(wish) = self.search.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Devices {
                    if let Some(wish) = self.devices.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Sounds {
                    if let Some(wish) = self.sounds.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Settings {
                    if let Some(wish) = self.list.on(Message::Tap { x, y }) {
                        self.grant(wish, log);
                    }
                } else if self.page == Page::Picker {
                    if let Some((picker, _)) = self.picker.as_mut() {
                        let (wish, changed) = say(picker, Message::Tap { x, y }, &mut self.t.changes[Page::Picker.index()]);
                        self.changed |= changed;
                        if let Some(wish) = wish {
                            self.grant(wish, log);
                        }
                    }
                }
                if self.page == Page::Power {
                    let (wish, changed) = say(&mut self.power, Message::Tap { x, y }, &mut self.t.changes[Page::Power.index()]);
                    self.changed |= changed;
                    if let Some(wish) = wish {
                        self.grant(wish, log);
                    }
                }
            }
            Gesture::LongPress { x, y } => {
                let _ = writeln!(log.stamp(), "touch: long press at {}, {}", x, y);
                if let (Some(page), None) = (pages::long_press(self.page), self.pull) {
                    self.go_to(page, log);
                } else if self.page == Page::Music {
                    self.music.on(Message::LongPress { x, y });
                }
            }
            _ => {}
        }
    }

    /// Where the finger is, as the touch controller reports it (`None`:
    /// lifted), for the page that follows the finger itself.
    pub(super) fn touch_raw(&mut self, at: Option<(i32, i32)>) {
        let now_ms = Instant::now().as_millis();
        if self.page == Page::Settings {
            self.changed |= say(&mut self.list, Message::Finger { at, now_ms }, &mut self.t.changes[Page::Settings.index()]).1;
        }
        // The launcher's list follows the finger unless the finger is
        // pulling the page away to the watch face.
        if self.page == Page::Launcher {
            let message = if self.pull.is_some() { Message::LetGo } else { Message::Finger { at, now_ms } };
            self.changed |= say(&mut self.launcher, message, &mut self.t.changes[Page::Launcher.index()]).1;
        }
        if self.page != Page::Picker {
            return;
        }
        if let Some((picker, _)) = self.picker.as_mut() {
            self.changed |= say(picker, Message::Finger { at, now_ms }, &mut self.t.changes[Page::Picker.index()]).1;
        }
    }
}
