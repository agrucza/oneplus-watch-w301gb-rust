//! What the screens ask for, carried out (`ui::screen::Wish`), and the
//! changes of page.

use super::*;

impl Display {
    /// Show `page`, lighting the display if it is dark. False if the
    /// panel did not take the command to light up.
    pub(super) async fn open(&mut self, page: Page, log: &mut Log) -> bool {
        self.pull = None;
        self.go_to(page, log);
        if self.visible {
            return true;
        }
        self.visible = true;
        self.visible_since = Instant::now();
        let _ = writeln!(log.stamp(), "display: shown");
        self.panel_visible(true, log).await
    }

    /// Do what a screen asks of the system (`screen::Wish`).
    pub(super) fn grant(&mut self, wish: Wish, log: &mut Log) {
        use crate::bus::bluetooth::{ask_music, MusicRequest};
        match wish {
            Wish::Player(PlayerWish::Play(n)) => ask_music(MusicRequest::Play(n as u8)),
            Wish::Player(PlayerWish::Stop) => ask_music(MusicRequest::Stop),
            Wish::Player(PlayerWish::Previous) => ask_music(MusicRequest::Previous),
            Wish::Player(PlayerWish::Toggle) => ask_music(MusicRequest::Toggle),
            Wish::Player(PlayerWish::Next) => ask_music(MusicRequest::Next),
            Wish::Player(PlayerWish::Delete(n)) => {
                let _ = writeln!(log.stamp(), "music: deleting track {} was asked for by a tap", n + 1);
                ask_music(MusicRequest::Delete(n as u8));
            }
            Wish::Volume(step) => self.set(settings::Tap::Volume(step), log),
            // The main task plays it, or ends what plays.
            Wish::Sound(n) => shared::request_sound(n),
            Wish::Call(CallWish::Answer) => {
                let _ = writeln!(log.stamp(), "call: answered by a tap");
                crate::bus::bluetooth::ask_call(crate::bus::bluetooth::CallRequest::Answer);
            }
            Wish::Call(CallWish::HangUp) => {
                let _ = writeln!(log.stamp(), "call: ended by a tap");
                crate::bus::bluetooth::ask_call(crate::bus::bluetooth::CallRequest::HangUp);
            }
            Wish::Search(SearchWish::Sound) => {
                let _ = writeln!(log.stamp(), "search: a sound for the headphones was asked for by a tap");
                crate::bus::bluetooth::ask_tone(crate::bus::bluetooth::ToneRequest::Play);
            }
            Wish::Search(SearchWish::Again) => crate::bus::bluetooth::ask_search(crate::bus::bluetooth::SearchRequest::Again),
            Wish::Search(SearchWish::Connect(n)) => {
                let _ = writeln!(log.stamp(), "search: place {} of the list was tapped", n + 1);
                crate::bus::bluetooth::ask_search(crate::bus::bluetooth::SearchRequest::Connect(n as u8));
            }
            Wish::Devices(DeviceWish::Connect(slot)) => {
                let _ = writeln!(log.stamp(), "devices: connecting to the device in slot {} was asked for by a tap", slot);
                crate::bus::bluetooth::ask_search(crate::bus::bluetooth::SearchRequest::ConnectPaired(slot as u8));
            }
            Wish::Devices(DeviceWish::Disconnect) => {
                let _ = writeln!(log.stamp(), "devices: ending the audio connection was asked for by a tap");
                crate::bus::bluetooth::ask_search(crate::bus::bluetooth::SearchRequest::Disconnect);
            }
            // The main task does it (`system::bluetooth::pairing`).
            Wish::Devices(DeviceWish::Remove(slot)) => {
                let _ = writeln!(log.stamp(), "devices: removing the device in slot {} was asked for by a tap", slot);
                crate::bus::bluetooth::ask_remove_paired(slot as u8);
            }
            // Done by the display task on its next pass.
            Wish::Power(choice) => self.power_do = Some(choice),
            Wish::Setting(settings::Tap::PickQuietTime) => self.pick(PickFor::QuietFrom, log),
            Wish::Setting(settings::Tap::PickMoveTime) => self.pick(PickFor::MoveFrom, log),
            Wish::Setting(settings::Tap::PickBorn) => self.pick(PickFor::Born, log),
            Wish::Setting(settings::Tap::PickWeight) => self.pick(PickFor::Weight, log),
            Wish::Setting(settings::Tap::PickHeight) => self.pick(PickFor::Height, log),
            Wish::Setting(tap) => self.set(tap, log),
            Wish::Menu(screens::settings::Hit::Quick) => self.go_to(Page::Above, log),
            Wish::Menu(screens::settings::Hit::Pair) => self.go_to(Page::Pair, log),
            Wish::Menu(screens::settings::Hit::Setting(tap)) => self.grant(Wish::Setting(tap), log),
            Wish::Launch(app) => {
                let _ = writeln!(log.stamp(), "launcher: {:?} opened", app);
                if self.launcher.recent() != self.settings.recent {
                    // The shelf changed: it is kept in the settings file.
                    self.settings.recent = self.launcher.recent();
                    shared::change_settings(self.settings);
                    // Neither of the two shows the shelf: they take the
                    // settings, and their pictures stay as they are.
                    self.quick.on(Message::Told(Told::Settings(self.settings)));
                    self.quick.changed(&mut |_| {});
                    self.list.on(Message::Told(Told::Settings(self.settings)));
                    self.list.changed(&mut |_| {});
                }
                let page = match app {
                    launcher::App::Settings => Page::Settings,
                    launcher::App::Alerts => Page::Below,
                    launcher::App::Status => Page::Status,
                    launcher::App::Activity => Page::Activity,
                    launcher::App::Compass => Page::Compass,
                    launcher::App::Gps => Page::Gps,
                    launcher::App::Sound => Page::Sounds,
                    launcher::App::Music => {
                        // Files may have come since it was last open.
                        ask_music(MusicRequest::Rescan);
                        Page::Music
                    }
                    launcher::App::Power => Page::Power,
                };
                self.go_to(page, log);
                self.from_launcher = true;
            }
            Wish::Picked(None) => self.go_to(self.picker_from, log),
            Wish::Picked(Some(seconds)) => {
                let Some(what) = self.picker.as_ref().map(|&(_, what)| what) else {
                    return;
                };
                // These are times of day in minutes; the first of a pair
                // leads on to the second.
                let minutes = (seconds / 60) as u16;
                match what {
                    PickFor::QuietFrom => self.pick(PickFor::QuietTo(minutes), log),
                    PickFor::MoveFrom => self.pick(PickFor::MoveTo(minutes), log),
                    PickFor::QuietTo(from) => {
                        self.set(settings::Tap::QuietTime((from, minutes)), log);
                        self.go_to(self.picker_from, log);
                    }
                    PickFor::MoveTo(from) => {
                        self.set(settings::Tap::MoveTime((from, minutes)), log);
                        self.go_to(self.picker_from, log);
                    }
                    PickFor::Born | PickFor::Weight | PickFor::Height => {
                        // For these the page gives the number itself.
                        let number = Some(seconds as u16);
                        let body = match what {
                            PickFor::Born => settings::Body { born: number, ..self.settings.body },
                            PickFor::Weight => settings::Body { weight_kg: number, ..self.settings.body },
                            _ => settings::Body { height_cm: number, ..self.settings.body },
                        };
                        self.set(settings::Tap::Body(body), log);
                        self.go_to(self.picker_from, log);
                    }
                }
            }
            Wish::Answer(accept) => crate::bus::bluetooth::ask_transfer(crate::bus::bluetooth::TransferRequest::Answer(accept)),
            Wish::CancelTransfer => {
                let _ = writeln!(log.stamp(), "transfer: ended by a tap on the watch");
                crate::bus::bluetooth::ask_transfer(crate::bus::bluetooth::TransferRequest::End);
            }
            Wish::Open(page) => {
                if page == Page::Devices {
                    self.devices.on(Message::Shown);
                }
                self.go_to(page, log);
            }
        }
    }

    /// Open the page for setting a time, for `what`, with the wheels on
    /// the time that is set now.
    pub(super) fn pick(&mut self, what: PickFor, log: &mut Log) {
        // A number of the wearer's body: one wheel, on what is set or
        // on a usual value.
        let body = self.settings.body;
        let number = match what {
            PickFor::Born => Some(("BORN IN", settings::BORN, body.born, "")),
            PickFor::Weight => Some(("WEIGHT", settings::WEIGHT_KG, body.weight_kg, "KG")),
            PickFor::Height => Some(("HEIGHT", settings::HEIGHT_CM, body.height_cm, "CM")),
            _ => None,
        };
        if let Some((title, (least, most, usual), set, unit)) = number {
            self.picker = Some((picker::Picker::number(title, least as i32, most as i32, set.unwrap_or(usual) as i32, unit), what));
            self.t.changes[Page::Picker.index()].add(face::whole());
            if self.page != Page::Picker {
                self.picker_from = self.page;
                self.go_to(Page::Picker, log);
            }
            self.changed = true;
            return;
        }
        let (title, minutes) = match what {
            PickFor::QuietFrom => ("QUIET FROM", self.settings.quiet_time.0),
            PickFor::QuietTo(_) => ("QUIET UNTIL", self.settings.quiet_time.1),
            PickFor::MoveFrom => ("MOVE ALERT FROM", self.settings.move_time.0),
            PickFor::MoveTo(_) => ("MOVE ALERT UNTIL", self.settings.move_time.1),
            PickFor::Born | PickFor::Weight | PickFor::Height => return,
        };
        self.picker = Some((picker::Picker::new(title, minutes), what));
        self.t.changes[Page::Picker.index()].add(face::whole());
        if self.page != Page::Picker {
            self.picker_from = self.page;
            self.go_to(Page::Picker, log);
        }
        self.changed = true;
    }

    /// Change a setting: it holds from now on, the settings page shows
    /// it, and the main task writes it to the file.
    pub(super) fn set(&mut self, tap: settings::Tap, log: &mut Log) {
        let new = self.settings.after(tap);
        if new == self.settings {
            return;
        }
        let _ = writeln!(log.stamp(), "settings: {:?}", tap);
        self.settings = new;
        shared::change_settings(new);
        tell(&mut self.quick, Told::Settings(new), &mut self.t.changes[Page::Above.index()]);
        tell(&mut self.list, Told::Settings(new), &mut self.t.changes[Page::Settings.index()]);
        self.changed = true;
    }

    /// Show `page` from the next picture on, without a move in between.
    pub(super) fn go_to(&mut self, page: Page, log: &mut Log) {
        let _ = writeln!(log.stamp(), "display: {:?} -> {:?}", self.page, page);
        let (pictures, least, most) = core::mem::replace(&mut self.launcher_drawn, (0, u32::MAX, 0));
        if pictures > 0 {
            let _ = writeln!(log.stamp(), "launcher: {} pictures of the list, each drawn in {} to {} us", pictures, least, most);
        }
        // A row chosen on the power page does not outlast the page.
        say(&mut self.power, Message::Hidden, &mut self.t.changes[Page::Power.index()]);
        // Back at the watch face or the launcher, the next page is not
        // one opened from the launcher until the launcher says so.
        if matches!(page, Page::Face | Page::Launcher) {
            self.from_launcher = false;
        }
        // Two pages share a frame: what it holds may be the other one.
        if page.shared_frame() {
            self.t.changes[page.index()].add(face::whole());
        }
        // A time being set is given up by leaving its page.
        if page != Page::Picker {
            self.picker = None;
        }
        // The page's own frames hold its picture as it was last drawn;
        // the next picture brings it up to date and shows it.
        self.page = page;
        self.changed = true;
    }
}
