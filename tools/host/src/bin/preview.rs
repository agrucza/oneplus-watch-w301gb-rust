//! Draw the watch face with the firmware's own drawing code into a picture
//! file (PPM), to look at a design without the watch.
//!
//!   cargo run --bin preview -- OUT.ppm [MILLISECONDS] [boxes]
//!   cargo run --bin preview -- OUT.ppm above|above-set|below|below-set|sounds|compass|compass-waiting|menu|menu-moved|menu-body|menu-body-set|picker-born|picker-weight|activity|activity-none|activity-full|launcher|launcher-shelf|launcher-moved|launcher-between|launcher-end|picker|picker-turning|picker-seconds|faces|cards|power|power-chosen|status|status-restored|status-phone|status-idle|face-no-link|face-all-links|face-audio|face-audio-long
//!
//! MILLISECONDS moves the animation; a third argument outlines every
//! element's rectangle. Text is blended in software here, on black; on the
//! watch the blitter does it.

use w301_host::ui::screens::face;
use w301_host::ui::pages::Page;
use w301_host::ui::screens::placeholders;
use w301_host::logic;

use embedded_graphics::pixelcolor::raw::RawU16;
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

const N: usize = 454;
struct Frame(Vec<u16>);
impl OriginDimensions for Frame {
    fn size(&self) -> Size { Size::new(N as u32, N as u32) }
}
impl DrawTarget for Frame {
    type Color = Rgb565;
    type Error = core::convert::Infallible;
    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(&mut self, pixels: I) -> Result<(), Self::Error> {
        for Pixel(p, c) in pixels {
            if (0..N as i32).contains(&p.x) && (0..N as i32).contains(&p.y) {
                self.0[p.y as usize * N + p.x as usize] = RawU16::from(c).into_inner();
            }
        }
        Ok(())
    }
}

impl logic::font::Paint for Frame {
    /// Blended over what is in the picture, as the watch's blitter does.
    fn coverage(&mut self, clip: &Rectangle, x: i32, y: i32, width: u16, height: u16, coverage: &[u8], color: Rgb565) {
        let area = Rectangle::new(Point::new(x, y), Size::new(width as u32, height as u32)).intersection(clip).intersection(&Rectangle::new(Point::zero(), Size::new(N as u32, N as u32)));
        for row in area.rows() {
            for column in area.columns() {
                let c = coverage[(row - y) as usize * width as usize + (column - x) as usize] as u32;
                let at = row as usize * N + column as usize;
                let old = Rgb565::from(RawU16::new(self.0[at]));
                let mix = |new: u8, old: u8| ((new as u32 * c + old as u32 * (255 - c) + 127) / 255) as u8;
                let shade = Rgb565::new(mix(color.r(), old.r()), mix(color.g(), old.g()), mix(color.b(), old.b()));
                self.0[at] = RawU16::from(shade).into_inner();
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut frame = Frame(vec![0; N * N]);
    let ms: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(37_400);
    let state = face::State {
        time: Some(w301_host::logic::date_time::DateTime { year: 2026, month: 11, day: 24, weekday: 2, hour: 23, minute: 42, second: (ms / 1000 % 60) as u8 }),
        battery: Some((62, false)),
        heart: Some(62),
        steps: Some(6_412),
        step_goal: 10_000,
        links: match args.get(2).map(String::as_str) {
            Some("face-no-link") => w301_host::ui::screen::Links::NONE,
            Some(page @ ("face-all-links" | "face-audio" | "face-audio-long")) => {
                let name: &[u8] = if page == "face-audio-long" { b"Headphones with a long name" } else { b"WH-1000XM4" };
                let mut kept = [0u8; logic::bluetooth::inquiry::NAME_MAX];
                kept[..name.len()].copy_from_slice(name);
                w301_host::ui::screen::Links { phone: page == "face-all-links", pc: page == "face-all-links", audio: true, audio_name: (kept, name.len() as u8) }
            }
            _ => w301_host::ui::screen::Links { phone: true, ..w301_host::ui::screen::Links::NONE },
        },
    };
    let whole = face::whole();
    match args.get(2).map(String::as_str) {
        Some("above") => w301_host::ui::screens::quick::draw(&mut frame, &whole, &w301_host::logic::settings::Settings::START),
        Some("above-set") => {
            let set = w301_host::logic::settings::Settings { brightness: Some(2), display_off_s: 30, raise_to_wake: false, quiet: true, move_reminder: true, ..w301_host::logic::settings::Settings::START };
            w301_host::ui::screens::quick::draw(&mut frame, &whole, &set)
        }
        Some("waiting") => w301_host::ui::overlays::transfer::draw(&mut frame, &whole, w301_host::logic::transfer::Transfer::Waiting, 0, 0, 0, ([0; 36], 0)),
        Some("gps") | Some("gps-fix") => {
            use w301_host::logic::readings::Gps;
            let fix = args.get(2).map(|s| s.as_str()) == Some("gps-fix");
            let strongest = [[31, 44], [17, 38], [8, 33], [3, 30], [22, 26], [14, 22], [9, 18], [5, 12], [0, 0], [0, 0], [0, 0], [0, 0]];
            // A made-up place: the middle of the North Sea.
            let report = Gps { fix, used: if fix { 6 } else { 0 }, in_view: 8, strongest, lat_e7: 560_000_000, lon_e7: 30_000_000, speed_dmh: 12, utc: 0, ttff_ms: if fix { 187_000 } else { 0 } };
            w301_host::ui::screens::gps::draw(&mut frame, &whole, &w301_host::ui::screens::gps::View { report: Some(report), seconds: 73, stopped: false });
        }
        Some("pairing") => w301_host::ui::overlays::transfer::draw(&mut frame, &whole, w301_host::logic::transfer::Transfer::OfferedPairing, 0, 0, 482_913, ([0; 36], 0)),
        Some("devices") | Some("devices-ask") => {
            let asking = args.get(2).map(|s| s.as_str()) == Some("devices-ask");
            let mut name = [0u8; 32];
            name[..10].copy_from_slice(b"WH-1000XM4");
            let view = w301_host::ui::screens::bluetooth::devices::View { count: 3, index: 1, kind: 2, address: [0x02, 0x1A, 0x7D, 0x00, 0x3C, 0x5E], serial: false, asking, unsaved: false, name, name_len: 10, audio: w301_host::ui::screens::bluetooth::devices::Audio::Off };
            w301_host::ui::screens::bluetooth::devices::draw(&mut frame, &whole, &view);
        }
        Some("search") | Some("search-ended") | Some("search-connected") => {
            use w301_host::ui::screens::bluetooth::headphones::{Kept, State, View};
            use w301_host::logic::bluetooth::inquiry::{parse, List};
            let mut list = List::new();
            for (n, name) in ["WH-1000XM4", "Kitchen Speaker", "", "Living Room TV", "[TV] Samsung 7 Series (55)"].iter().enumerate() {
                let mut report = vec![n as u8, 0, 0, 0, 0, 0, 0x04, 0x04, 0x24, 0xD0 - 8 * n as u8];
                if !name.is_empty() {
                    report.push(name.len() as u8 + 1);
                    report.push(9);
                    report.extend_from_slice(name.as_bytes());
                }
                list.add(parse(&report).unwrap());
            }
            let (state, kept) = match args.get(2).map(|s| s.as_str()) {
                Some("search") => (State::Searching, Kept::Unknown),
                Some("search-ended") => (State::Ended, Kept::Unknown),
                _ => (State::Connected, Kept::Yes),
            };
            w301_host::ui::screens::bluetooth::headphones::draw(&mut frame, &whole, &View { state, list, chosen: list.items[0], kept, sound: w301_host::ui::screens::bluetooth::headphones::Sound::None });
        }
        Some("music") | Some("music-none") | Some("music-ask") => {
            use w301_host::ui::screens::music::{draw, Row, State, View, ROWS};
            let names = ["Flying freely.mp3", "01 - Opening Night.mp3", "A Very Long Name Of A Song That Goes On.mp3", "podcast-episode-12.aac", "last.mp3"];
            let mut rows = [Row::NONE; ROWS];
            for (row, name) in rows.iter_mut().zip(names) {
                *row = Row::new(name);
            }
            let count = if args.get(2).map(|s| s.as_str()) != Some("music-none") { names.len() as u8 } else { 0 };
            let asking = (args.get(2).map(|s| s.as_str()) == Some("music-ask")).then_some(rows[1]);
            draw(&mut frame, &whole, &View { state: State::Playing, count, current: 1, percent: 37, first: 0, rows, asking, volume: 2, volumes: 4 });
        }
        Some("call") | Some("call-incoming") | Some("call-sound") | Some("call-coming") | Some("call-failed") => {
            use w301_host::ui::overlays::call::{draw, Sound, View, NUMBER_MAX};
            let mut number = [0u8; NUMBER_MAX];
            number[..12].copy_from_slice(b"+15550100123");
            let which = args.get(2).map(|s| s.as_str());
            let incoming = which == Some("call-incoming");
            draw(&mut frame, &whole, &View { incoming, seconds: 754, number, number_len: if incoming { 12 } else { 0 }, sound: match which {
                Some("call-sound") => Sound::Watch,
                Some("call-coming") => Sound::Coming,
                Some("call-failed") => Sound::Failed,
                _ => Sound::Phone,
            } });
        }
        Some("pair") => w301_host::ui::screens::bluetooth::pair::draw(&mut frame, &whole, &w301_host::ui::screens::bluetooth::pair::View { state: w301_host::ui::screens::bluetooth::pair::State::Ready, suffix: *b"1A2B" }),
        Some(which @ ("offer" | "offer-get" | "offer-keys" | "offer-list" | "offer-stock" | "offer-test" | "offer-time")) => {
            use w301_host::logic::transfer::{Transfer, NAME_MAX};
            let (kind, file): (Transfer, &[u8]) = match which {
                "offer-get" => (Transfer::OfferedGet, b"3:log/rust.log"),
                "offer-keys" => (Transfer::OfferedKeys, b"2:bluethooth_pair.cfg"),
                "offer-list" => (Transfer::OfferedList, b""),
                "offer-stock" => (Transfer::OfferedStock, b""),
                "offer-test" => (Transfer::OfferedTest, b""),
                "offer-time" => (Transfer::OfferedTime, b""),
                _ => (Transfer::Offered, b""),
            };
            let mut name = ([0u8; NAME_MAX], file.len() as u8);
            name.0[..file.len()].copy_from_slice(file);
            w301_host::ui::overlays::transfer::draw(&mut frame, &whole, kind, 0, 0, 0, name)
        }
        Some("transfer") => w301_host::ui::overlays::transfer::draw(&mut frame, &whole, w301_host::logic::transfer::Transfer::Receiving, 42, 507_484, 0, ([0; 36], 0)),
        Some("sounds") => w301_host::ui::screens::sounds::draw(&mut frame, &whole, Some(2)),
        Some("compass") => {
            let view = w301_host::ui::screens::compass::View { degrees: 291, calibrated: true };
            w301_host::ui::screens::compass::draw(&mut frame, &whole, Some(view))
        }
        Some("compass-waiting") => w301_host::ui::screens::compass::draw(&mut frame, &whole, None),
        Some("menu") => w301_host::ui::screens::settings::draw(&mut frame, &whole, &w301_host::logic::settings::Settings::START, 0),
        Some("menu-moved") => {
            let set = w301_host::logic::settings::Settings { brightness: Some(2), quiet: true, ..w301_host::logic::settings::Settings::START };
            w301_host::ui::screens::settings::draw(&mut frame, &whole, &set, w301_host::ui::screens::settings::longest())
        }
        Some(name @ ("launcher" | "launcher-shelf" | "launcher-moved" | "launcher-between" | "launcher-end")) => {
            use w301_host::ui::screens::launcher::{Launcher, APPS, UNIT};
            let shelf = if name == "launcher" { [None; 3] } else { [Some(APPS[3]), Some(APPS[2]), Some(APPS[7])] };
            let mut launcher = Launcher::new(shelf);
            let up = match name {
                "launcher-moved" => 4 * UNIT,
                "launcher-between" => 4 * UNIT + 30,
                "launcher-end" => 20 * UNIT,
                _ => 0,
            };
            if up > 0 {
                launcher.touch(Some((227, 400)), 0);
                launcher.touch(Some((227, 400 - 20)), 1);
                launcher.touch(Some((227, 400 - up)), 2);
            }
            w301_host::ui::screens::launcher::draw(&mut frame, &whole, &launcher)
        }
        Some(name @ ("picker-born" | "picker-weight")) => {
            let picker = if name == "picker-born" { w301_host::ui::dialogs::picker::Picker::number("BORN IN", 1920, 2020, 1990, "") } else { w301_host::ui::dialogs::picker::Picker::number("WEIGHT", 30, 250, 104, "KG") };
            w301_host::ui::dialogs::picker::draw(&mut frame, &whole, &picker)
        }
        Some(name @ ("menu-body" | "menu-body-set")) => {
            use w301_host::logic::settings::{Body, Settings};
            let body = if name == "menu-body" { Body::NOT_SET } else { Body { male: Some(true), born: Some(1984), weight_kg: Some(82), height_cm: Some(181) } };
            w301_host::ui::screens::settings::draw(&mut frame, &whole, &Settings { body, ..Settings::START }, 8 * 52 - 20)
        }
        Some(name @ ("activity" | "activity-none" | "activity-full")) => {
            use w301_host::ui::screens::activity::{draw, Day, View};
            let day = match name {
                "activity" => Some(Day { steps: 6_412, distance_m: 4_730, energy: 318, floors: 7, exercise_minutes: 34, active_hours: 0b0000_0011_1011_0111_1100_0000 }),
                "activity-full" => Some(Day { steps: 123_456, distance_m: 98_760, energy: 4_321, floors: 120, exercise_minutes: 599, active_hours: 0x00FF_FFFF }),
                _ => None,
            };
            let past = match name {
                "activity" => [Some((2, 6_480)), None, Some((4, 7_655)), Some((5, 11_204)), Some((6, 4_022)), Some((7, 8_310)), Some((1, 6_412))],
                "activity-full" => [Some((2, 90_000)); 7],
                _ => [None, None, None, None, None, Some((6, 0)), Some((7, 10_000))],
            };
            draw(&mut frame, &whole, &View { day, step_goal: 10_000, past })
        }
        Some("picker") => w301_host::ui::dialogs::picker::draw(&mut frame, &whole, &w301_host::ui::dialogs::picker::Picker::new("QUIET FROM", 22 * 60)),
        Some("picker-seconds") => w301_host::ui::dialogs::picker::draw(&mut frame, &whole, &w301_host::ui::dialogs::picker::Picker::with_seconds("TIMER", 25 * 60 + 30)),
        Some("picker-turning") => {
            // The minutes wheel under the finger, 70 pixels down.
            let mut picker = w301_host::ui::dialogs::picker::Picker::new("QUIET UNTIL", 7 * 60);
            let at = picker.wheel_rect(1).center();
            picker.touch(Some((at.x, at.y)), 0);
            picker.touch(Some((at.x, at.y + 70)), 100);
            w301_host::ui::dialogs::picker::draw(&mut frame, &whole, &picker)
        }
        Some("below") => w301_host::ui::screens::alerts::draw(&mut frame, &whole, &w301_host::ui::screens::alerts::Alerts::new()),
        Some("below-set") => {
            use w301_host::ui::screens::alerts::{Alert, Alerts, Kind};
            let mut alerts = Alerts::new();
            alerts.add(Alert { kind: Kind::Move, at: Some((11, 2)) });
            alerts.add(Alert { kind: Kind::Move, at: Some((15, 40)) });
            alerts.add(Alert { kind: Kind::GoalReached, at: Some((17, 5)) });
            w301_host::ui::screens::alerts::draw(&mut frame, &whole, &alerts)
        }
        Some("alerts-heart") => {
            use w301_host::ui::screens::alerts::{Alert, Alerts, Kind};
            let mut alerts = Alerts::new();
            alerts.add(Alert { kind: Kind::Move, at: Some((15, 40)) });
            alerts.add(Alert { kind: Kind::HighHeart, at: Some((17, 5)) });
            w301_host::ui::screens::alerts::draw(&mut frame, &whole, &alerts)
        }
        Some("alerts-battery") => {
            use w301_host::ui::screens::alerts::{Alert, Alerts, ChargeFault, Kind};
            let mut alerts = Alerts::new();
            alerts.add(Alert { kind: Kind::ChargeFault(ChargeFault::Charger), at: Some((9, 14)) });
            alerts.add(Alert { kind: Kind::ChargeFault(ChargeFault::BatteryCold), at: Some((9, 14)) });
            alerts.add(Alert { kind: Kind::CriticalBattery, at: Some((16, 40)) });
            alerts.add(Alert { kind: Kind::Empty, at: Some((17, 5)) });
            w301_host::ui::screens::alerts::draw(&mut frame, &whole, &alerts)
        }
        Some("faces") => placeholders::draw(&mut frame, &whole, Page::Faces),
        Some("cards") => placeholders::draw(&mut frame, &whole, Page::Cards),
        Some(page @ ("status" | "status-restored" | "status-phone" | "status-idle")) => {
            use w301_host::ui::screens::status;
            let lines = status::compose(&status::Status {
                time: state.time,
                time_restored: page == "status-restored",
                uptime_s: 4_327,
                battery: Some((62, 3_912.0, false)),
                minutes_left: Some(4 * 24 * 60 + 7 * 60),
                charge_fault: false,
                temperatures: Some([26.8, 27.1, 30.2]),
                barometer: Some((101_320.0, 118.0)),
                heart_bpm: None,
                heart_last: Some(64),
                lux: Some(143),
                pc_connected: !matches!(page, "status-phone" | "status-idle"),
                phone_connected: page != "status-idle",
                worn: Some(false),
                measuring_heart: false,
                heart_status: None,
                heart_stopped: None,
                brightness_step: None,
                brightness: 128,
            });
            status::background(&mut frame, &whole);
            for (row, line) in lines.iter().enumerate() {
                status::draw_line(&mut frame, &whole, row, line);
            }
        }
        Some("power") => w301_host::ui::screens::power::draw(&mut frame, &whole, None, true),
        Some("power-chosen") => w301_host::ui::screens::power::draw(&mut frame, &whole, Some(w301_host::ui::screens::power::Choice::Stock), false),
        _ => {
            for n in 0..face::ELEMENTS {
                face::draw(&mut frame, &whole, n, &state);
            }
        }
    }
    if args.get(3).is_some() && args[2].parse::<u32>().is_ok() {
        for n in 0..face::ELEMENTS {
            let r: Rectangle = face::rect(n, &state);
            let _ = r.into_styled(embedded_graphics::primitives::PrimitiveStyle::with_stroke(Rgb565::new(12, 12, 12), 1)).draw(&mut frame);
        }
    }
    let mut out = format!("P6\n{} {}\n255\n", N, N).into_bytes();
    for y in 0..N {
        for x in 0..N {
            let v = frame.0[y * N + x];
            let (r, g, b) = ((v >> 11) as u8 * 8, ((v >> 5) & 63) as u8 * 4, (v & 31) as u8 * 8);
            let (dx, dy) = (x as i32 - 227, y as i32 - 227);
            if dx * dx + dy * dy > 227 * 227 { out.extend([40, 40, 40]); } else { out.extend([r, g, b]); }
        }
    }
    std::fs::write(&args[1], out).unwrap();
}
