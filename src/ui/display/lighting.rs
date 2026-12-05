//! The display's light: on, off, how bright, and what switches it.

use super::*;

impl Display {
    /// Something happened that is worth a look: a dark display comes on
    /// with the face, a lit one stays as it is and lit for its full time.
    pub(super) async fn wake(&mut self, why: &str, log: &mut Log) {
        let _ = writeln!(log.stamp(), "display: woken by {}", why);
        self.active_at = Instant::now();
        if !self.visible {
            if !self.open(Page::Face, log).await {
                let _ = writeln!(log.stamp(), "display: the panel did not take the command");
            }
            self.drawn_for = None;
        }
    }

    /// A call is coming in and its page is shown: the display stays lit
    /// until the call is answered, turned down or gone, or the page is
    /// left (the user's decision). Once the call is on, the usual rules
    /// hold again, counted from the answer.
    fn rings(&self) -> bool {
        self.page == Page::Call && self.call_now.is_some_and(|call| call.incoming)
    }

    /// React to a wrist gesture from the Apollo: raising the wrist shows
    /// a blanked display, lowering it blanks a lit one, however it was
    /// lit, except on the pairing page, a question and a transfer, and
    /// while a call rings. With the setting off neither does anything.
    /// Returns true if the display changed.
    pub(super) async fn gesture(&mut self, gesture: WristGesture, log: &mut Log) -> bool {
        let show = match gesture {
            WristGesture::Raised if !self.visible && self.settings.raise_to_wake => true,
            // What is to be seen through stays: the pairing page, the
            // search for headphones, a question, a transfer.
            WristGesture::Lowered if self.visible && self.settings.raise_to_wake && !matches!(self.page, Page::Pair | Page::Search | Page::Transfer) && !self.rings() => false,
            _ => return false,
        };
        self.visible = show;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: {} by wrist gesture", if show { "shown" } else { "blanked" });
        if !self.panel_visible(show, log).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None;
        true
    }

    /// Switch the panel off or on (`Panel::set_visible`). A panel coming
    /// on has lost its picture: the page's frame is sent again by the
    /// next `update`.
    pub(super) async fn panel_visible(&mut self, visible: bool, log: &mut Log) -> bool {
        if visible {
            self.on_screen = None;
        }
        self.panel.set_visible(visible, log).await
    }

    /// The display's switch-off timer: dark after the time set
    /// (`Settings::display_off_s`) without a finger or a button, counted from the display coming on
    /// if that was later. Not while a page is under the finger, and not
    /// while a call rings.
    pub(super) async fn idle(&mut self, log: &mut Log) {
        if self.rings() {
            return;
        }
        // The compass is looked at without touching it: there the display
        // stays on, for `COMPASS_LIT` at most in case it was forgotten.
        let timeout = match self.page {
            Page::Compass => COMPASS_LIT,
            // A first position takes minutes, to be watched without
            // touching.
            Page::Gps => GPS_LIT,
            // As long as the watch is to be found by new devices.
            Page::Pair | Page::Search => PAIR_LIT,
            _ => Duration::from_secs(self.settings.display_off_s as u64),
        };
        if !self.visible || self.pull.is_some() || self.visible_since.max(self.active_at).elapsed() < timeout {
            return;
        }
        self.visible = false;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: blanked after {} s without a finger or a button", timeout.as_secs());
        if !self.panel_visible(false, log).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take the command");
        }
        self.drawn_for = None;
    }

    /// A new light reading, in lux.
    pub(super) fn ambient(&mut self, lux: u32) {
        self.auto.feed(lux);
    }

    /// Keep the panel at the brightness that is set: a fixed step at
    /// once, and in automatic mode one step at a time towards what the
    /// light asks for. Call on every pass; does nothing most of the time.
    pub(super) async fn fade(&mut self, log: &mut Log) {
        if !self.visible {
            return;
        }
        let wanted = match self.settings.brightness {
            Some(step) => BRIGHTNESS[step as usize % BRIGHTNESS.len()],
            None => self.auto.wanted(),
        };
        if self.level == wanted {
            return;
        }
        if self.settings.brightness.is_some() {
            let _ = writeln!(log.stamp(), "display: brightness fixed at {}", wanted);
            self.level = wanted;
            self.level_logged = wanted;
        } else {
            if self.faded_at.elapsed() < FADE_INTERVAL {
                return;
            }
            self.faded_at = Instant::now();
            let step = self.level.abs_diff(wanted).min(FADE_STEP);
            self.level = if wanted > self.level { self.level + step } else { self.level - step };
        }
        if !self.panel.set_brightness(self.level).await {
            let _ = writeln!(log.stamp(), "display: the panel did not take brightness {}", self.level);
        }
    }

    /// Where automatic brightness has arrived, at most once a second.
    pub(super) fn log_brightness(&mut self, log: &mut Log) {
        if self.settings.brightness.is_none() && self.level == self.auto.wanted() && self.level != self.level_logged {
            let _ = writeln!(
                log.stamp(),
                "display: automatic brightness {} -> {} at {} lux",
                self.level_logged,
                self.level,
                self.auto.lux()
            );
            self.level_logged = self.level;
        }
    }
}
