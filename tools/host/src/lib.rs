//! The firmware's pure logic, built for the PC so it can be tested there.
//!
//! Each module below is the firmware's own source file. What such a file
//! needs from the rest of the firmware is stood in for here by the least
//! that will do.

pub mod boot;
pub mod drivers;
pub mod ui;
pub mod logic;
pub mod system;

/// `ui::gestures`: what the finger's reports are turned into.
#[cfg(test)]
mod gestures {
    use crate::logic::touch::TouchEvent::{Down, Up};
    use crate::ui::gestures::{Direction, Gesture, Gestures};
    use embassy_time::{Duration, Instant};

    fn at(ms: u64) -> Instant {
        Instant::from_ticks(0) + Duration::from_millis(1_000_000 + ms)
    }

    #[test]
    fn tap() {
        let mut g = Gestures::new();
        assert_eq!(g.feed(Some(Down { x: 100, y: 200 }), at(0)), None);
        assert_eq!(g.feed(None, at(50)), None);
        // A finger that wobbles is still no drag.
        assert_eq!(g.feed(Some(Down { x: 105, y: 196 }), at(80)), None);
        assert_eq!(g.feed(Some(Up), at(120)), Some(Gesture::Tap { x: 100, y: 200 }));
        assert_eq!(g.feed(None, at(2000)), None);
    }

    /// As the watch logged it: one touch reported as two, the second
    /// lifting 54 ms after the first.
    #[test]
    fn a_tap_reported_twice_counts_once() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 324, y: 126 }), at(0));
        assert_eq!(g.feed(Some(Up), at(60)), Some(Gesture::Tap { x: 324, y: 126 }));
        assert_eq!(g.feed(Some(Down { x: 328, y: 106 }), at(90)), None);
        assert_eq!(g.feed(Some(Up), at(114)), None);
        // A second tap by a finger, however quick, still counts.
        assert_eq!(g.feed(Some(Down { x: 326, y: 120 }), at(260)), None);
        assert_eq!(g.feed(Some(Up), at(320)), Some(Gesture::Tap { x: 326, y: 120 }));
        // And a drag that begins right after a tap is a drag.
        assert_eq!(g.feed(Some(Down { x: 100, y: 100 }), at(350)), None);
        assert!(matches!(g.feed(Some(Down { x: 160, y: 100 }), at(380)), Some(Gesture::DragStart { .. })));
    }

    #[test]
    fn up_without_down_is_nothing() {
        let mut g = Gestures::new();
        assert_eq!(g.feed(Some(Up), at(0)), None);
        assert_eq!(g.feed(None, at(5000)), None);
    }

    #[test]
    fn long_press_once_and_no_tap_after() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 10, y: 10 }), at(0));
        assert_eq!(g.feed(None, at(599)), None);
        assert_eq!(g.feed(None, at(600)), Some(Gesture::LongPress { x: 10, y: 10 }));
        assert_eq!(g.feed(None, at(1300)), None);
        assert_eq!(g.feed(Some(Down { x: 11, y: 10 }), at(1350)), None);
        assert_eq!(g.feed(Some(Up), at(1400)), None);
        // The next touch starts clean.
        g.feed(Some(Down { x: 10, y: 10 }), at(2000));
        assert_eq!(g.feed(Some(Up), at(2050)), Some(Gesture::Tap { x: 10, y: 10 }));
    }

    #[test]
    fn no_drag_after_long_press() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 200, y: 200 }), at(0));
        assert!(matches!(g.feed(None, at(1100)), Some(Gesture::LongPress { .. })));
        assert_eq!(g.feed(Some(Down { x: 100, y: 200 }), at(1200)), None);
        assert_eq!(g.feed(Some(Up), at(1300)), None);
    }

    /// The direction a touch from (200, 200) to (x, y) starts a drag in.
    fn start(x: u16, y: u16) -> Option<Direction> {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 200, y: 200 }), at(0));
        match g.feed(Some(Down { x, y }), at(20)) {
            Some(Gesture::DragStart { x: 200, y: 200, direction, dx, dy }) => {
                assert_eq!((dx, dy), (x as i32 - 200, y as i32 - 200));
                Some(direction)
            }
            None => None,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn drag_left() {
        assert_eq!(start(185, 200), Some(Direction::Left));
        assert_eq!(start(150, 240), Some(Direction::Left));
    }

    #[test]
    fn drag_right() {
        assert_eq!(start(215, 200), Some(Direction::Right));
        assert_eq!(start(250, 160), Some(Direction::Right));
    }

    #[test]
    fn drag_up() {
        assert_eq!(start(200, 185), Some(Direction::Up));
        assert_eq!(start(240, 150), Some(Direction::Up));
    }

    #[test]
    fn drag_down() {
        assert_eq!(start(200, 215), Some(Direction::Down));
        assert_eq!(start(160, 250), Some(Direction::Down));
    }

    /// Fifteen pixels in x or in y start a drag, fourteen do not; as far
    /// in x as in y is vertical, as in the stock app.
    #[test]
    fn where_a_drag_begins() {
        assert_eq!(start(214, 214), None);
        assert_eq!(start(186, 186), None);
        assert_eq!(start(215, 214), Some(Direction::Right));
        assert_eq!(start(215, 215), Some(Direction::Down));
        assert_eq!(start(185, 185), Some(Direction::Up));
        assert_eq!(start(215, 185), Some(Direction::Up));
    }

    /// The direction is decided once: a drag that began to the left stays
    /// one drag when the finger wanders up or comes back.
    #[test]
    fn direction_is_kept() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 300, y: 200 }), at(0));
        assert_eq!(
            g.feed(Some(Down { x: 280, y: 200 }), at(20)),
            Some(Gesture::DragStart { x: 300, y: 200, direction: Direction::Left, dx: -20, dy: 0 })
        );
        assert_eq!(g.feed(Some(Down { x: 270, y: 120 }), at(40)), Some(Gesture::Drag { dx: -30, dy: -80 }));
        assert_eq!(g.feed(Some(Down { x: 340, y: 120 }), at(60)), Some(Gesture::Drag { dx: 40, dy: -80 }));
    }

    #[test]
    fn drag_and_flick() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 300, y: 200 }), at(0));
        assert_eq!(g.feed(Some(Down { x: 290, y: 200 }), at(20)), None);
        assert_eq!(
            g.feed(Some(Down { x: 280, y: 202 }), at(40)),
            Some(Gesture::DragStart { x: 300, y: 200, direction: Direction::Left, dx: -20, dy: 2 })
        );
        assert_eq!(g.feed(None, at(50)), None);
        assert_eq!(g.feed(Some(Down { x: 260, y: 202 }), at(60)), Some(Gesture::Drag { dx: -40, dy: 2 }));
        assert_eq!(g.feed(Some(Down { x: 240, y: 202 }), at(80)), Some(Gesture::Drag { dx: -60, dy: 2 }));
        // 60 px in 80 ms = 750 px/s leftwards
        match g.feed(Some(Up), at(85)) {
            Some(Gesture::DragEnd { dx: -60, dy: 2, speed_x, speed_y }) => {
                assert_eq!(speed_x, -750);
                assert!(speed_y.abs() < 50, "{speed_y}");
            }
            other => panic!("{other:?}"),
        }
        // No long press while dragging, and none after.
        assert_eq!(g.feed(None, at(5000)), None);
    }

    /// Speed is told along y as along x.
    #[test]
    fn flick_down() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 200, y: 100 }), at(0));
        assert!(matches!(g.feed(Some(Down { x: 200, y: 130 }), at(30)), Some(Gesture::DragStart { direction: Direction::Down, .. })));
        g.feed(Some(Down { x: 200, y: 160 }), at(60));
        assert_eq!(g.feed(Some(Up), at(65)), Some(Gesture::DragEnd { dx: 0, dy: 60, speed_x: 0, speed_y: 1000 }));
    }

    #[test]
    fn slow_pull_that_rests_has_no_speed() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 300, y: 200 }), at(0));
        assert!(matches!(g.feed(Some(Down { x: 200, y: 200 }), at(100)), Some(Gesture::DragStart { .. })));
        assert_eq!(g.feed(None, at(1500)), None); // dragging: no long press
        assert_eq!(g.feed(Some(Up), at(2000)), Some(Gesture::DragEnd { dx: -100, dy: 0, speed_x: 0, speed_y: 0 }));
    }

    #[test]
    fn many_moves_do_not_overrun_the_trail() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 0, y: 0 }), at(0));
        for i in 1..200u16 {
            g.feed(Some(Down { x: i * 2, y: 0 }), at(i as u64 * 10));
        }
        // 2 px every 10 ms = 200 px/s
        match g.feed(Some(Up), at(1995)) {
            Some(Gesture::DragEnd { dx: 398, speed_x, .. }) => assert_eq!(speed_x, 200),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn two_samples_at_the_same_instant() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 0, y: 0 }), at(0));
        g.feed(Some(Down { x: 100, y: 0 }), at(0));
        assert_eq!(g.feed(Some(Up), at(0)), Some(Gesture::DragEnd { dx: 100, dy: 0, speed_x: 0, speed_y: 0 }));
    }

    /// As logged on the watch: a swipe of 233 ms of which only the start
    /// and one late place were seen.
    #[test]
    fn quick_swipe_seen_sparsely() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 127, y: 305 }), at(0));
        assert!(matches!(g.feed(Some(Down { x: 274, y: 305 }), at(225)), Some(Gesture::DragStart { .. })));
        match g.feed(Some(Up), at(233)) {
            Some(Gesture::DragEnd { dx: 147, speed_x, .. }) => assert_eq!(speed_x, 147 * 1000 / 225),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn long_touch_seen_sparsely_has_no_speed() {
        let mut g = Gestures::new();
        g.feed(Some(Down { x: 100, y: 100 }), at(0));
        g.feed(Some(Down { x: 300, y: 100 }), at(450));
        assert_eq!(g.feed(Some(Up), at(455)), Some(Gesture::DragEnd { dx: 200, dy: 0, speed_x: 0, speed_y: 0 }));
    }
}

/// `ui::motion`: how far a finger's movement carries a change of page.
#[cfg(test)]
mod motion {
    use crate::ui::motion::Motion;

    #[test]
    fn pages_go_by_x() {
        let left = Motion::Pages { leftwards: true };
        let right = Motion::Pages { leftwards: false };
        assert_eq!(left.along(-100, 30), 100);
        assert_eq!(left.along(100, 30), -100);
        assert_eq!(right.along(100, -30), 100);
        assert_eq!(right.along(-100, -30), -100);
        assert_eq!(left.extent(), 454);
    }

    #[test]
    fn panels_go_by_y() {
        // In from the top and out over the bottom: downwards.
        assert_eq!(Motion::PanelIn { from_top: true }.along(30, 100), 100);
        assert_eq!(Motion::PanelOut { to_top: false }.along(30, 100), 100);
        assert_eq!(Motion::PanelIn { from_top: true }.along(30, -100), -100);
        // In from the bottom and out over the top: upwards.
        assert_eq!(Motion::PanelIn { from_top: false }.along(30, -100), 100);
        assert_eq!(Motion::PanelOut { to_top: true }.along(30, -100), 100);
        assert_eq!(Motion::PanelOut { to_top: true }.along(30, 100), -100);
        assert_eq!(Motion::PanelIn { from_top: true }.extent(), 454);
    }

    /// Pages change past a third of the width, panels past half the
    /// height, both also with a flick.
    #[test]
    fn what_finishes_a_change() {
        let page = Motion::Pages { leftwards: true };
        assert!(!page.finishes(151, 400));
        assert!(page.finishes(152, 0));
        assert!(page.finishes(20, 401));
        for panel in [Motion::PanelIn { from_top: true }, Motion::PanelIn { from_top: false }, Motion::PanelOut { to_top: true }, Motion::PanelOut { to_top: false }] {
            assert!(!panel.finishes(227, 400));
            assert!(panel.finishes(228, 0));
            assert!(panel.finishes(20, 401));
        }
    }

    /// A page with nothing beside it gives 50 pixels the way the finger
    /// goes, and always goes back.
    #[test]
    fn give_at_the_ends() {
        let right = Motion::Give { leftwards: false };
        let left = Motion::Give { leftwards: true };
        assert_eq!(right.extent(), 50);
        assert_eq!(right.along(30, 80), 30);
        assert_eq!(left.along(-30, 80), 30);
        assert_eq!(left.along(30, 80), -30);
        assert!(!right.finishes(50, 5000));
        assert!(!left.finishes(400, 5000));
    }
}

/// `ui::motion`, the pictures of a move: what the screen shows, built
/// from the pieces as the display controller would show them.
#[cfg(test)]
mod pieces {
    use crate::ui::motion::{Motion, Piece};

    const S: i32 = 454;
    const MOTIONS: [Motion; 8] = [
        Motion::Pages { leftwards: true },
        Motion::Pages { leftwards: false },
        Motion::PanelIn { from_top: true },
        Motion::PanelIn { from_top: false },
        Motion::PanelOut { to_top: true },
        Motion::PanelOut { to_top: false },
        Motion::Give { leftwards: true },
        Motion::Give { leftwards: false },
    ];

    /// What a screen pixel shows: which page's picture and which pixel
    /// of it; `None` is black. Panics if two pieces claim one pixel or a
    /// piece reaches outside the screen or the picture.
    fn screen(pieces: [Option<Piece>; 2]) -> Vec<Option<(bool, i32, i32)>> {
        let mut out = vec![None; (S * S) as usize];
        for p in pieces.into_iter().flatten() {
            assert!(p.width > 0 && p.height > 0, "{p:?}");
            for (start, size) in [(p.from_x, p.width), (p.from_y, p.height), (p.to_x, p.width), (p.to_y, p.height)] {
                assert!(start >= 0 && start + size <= S, "{p:?}");
            }
            for y in 0..p.height {
                for x in 0..p.width {
                    let at = &mut out[((p.to_y + y) * S + p.to_x + x) as usize];
                    assert!(at.is_none(), "overlap in {p:?}");
                    *at = Some((p.coming, p.from_x + x, p.from_y + y));
                }
            }
        }
        out
    }

    /// At the start all of the page being left, at the end all of the
    /// page coming (a page that gives only ever shows itself).
    #[test]
    fn start_and_end() {
        for motion in MOTIONS {
            let start = screen(motion.pieces(0));
            let end = screen(motion.pieces(motion.extent()));
            for y in 0..S {
                for x in 0..S {
                    assert_eq!(start[(y * S + x) as usize], Some((false, x, y)), "{motion:?}");
                    if !matches!(motion, Motion::Give { .. }) {
                        assert_eq!(end[(y * S + x) as usize], Some((true, x, y)), "{motion:?}");
                    }
                }
            }
        }
    }

    /// Every pixel of every picture on the way, against what the move is
    /// meant to look like.
    #[test]
    fn on_the_way() {
        for motion in MOTIONS {
            for o in [1, 7, 50, 151, 227, 300, 453].into_iter().filter(|&o| o as usize <= motion.extent()) {
                let got = screen(motion.pieces(o as usize));
                for y in 0..S {
                    for x in 0..S {
                        let expected = match motion {
                            // Two pages side by side, moved o pixels.
                            Motion::Pages { leftwards: true } => Some(if x + o < S { (false, x + o, y) } else { (true, x + o - S, y) }),
                            Motion::Pages { leftwards: false } => Some(if x >= o { (false, x - o, y) } else { (true, x - o + S, y) }),
                            // A panel o rows in, its far end first, over a
                            // face that does not move.
                            Motion::PanelIn { from_top: true } => Some(if y < o { (true, x, y + S - o) } else { (false, x, y) }),
                            Motion::PanelIn { from_top: false } => Some(if y >= S - o { (true, x, y - (S - o)) } else { (false, x, y) }),
                            // A panel o rows out, over a face that does
                            // not move.
                            Motion::PanelOut { to_top: true } => Some(if y < S - o { (false, x, y + o) } else { (true, x, y) }),
                            Motion::PanelOut { to_top: false } => Some(if y >= o { (false, x, y - o) } else { (true, x, y) }),
                            // One page moved aside, black behind it.
                            Motion::Give { leftwards: true } => (x + o < S).then_some((false, x + o, y)),
                            Motion::Give { leftwards: false } => (x >= o).then_some((false, x - o, y)),
                        };
                        assert_eq!(got[(y * S + x) as usize], expected, "{motion:?} at {o}: pixel {x}, {y}");
                    }
                }
            }
        }
    }

    /// Asking for more than the whole way is the whole way.
    #[test]
    fn beyond_the_end() {
        for motion in MOTIONS {
            assert_eq!(motion.pieces(motion.extent() + 100), motion.pieces(motion.extent()), "{motion:?}");
        }
    }
}

/// `ui::pages`: which gesture leads from which page to which.
#[cfg(test)]
mod pages {
    use crate::ui::motion::Motion;
    use crate::ui::pages::{drag, long_press, tap, Page};
    use crate::ui::gestures::Direction::{self, Down, Left, Right, Up};

    const PAGES: [Page; 20] = [Page::Activity, Page::Music, Page::Search, Page::Devices, Page::Pair, Page::Gps, Page::Transfer, Page::Face, Page::Launcher, Page::Status, Page::Above, Page::Below, Page::Faces, Page::Cards, Page::Power, Page::Picker, Page::Settings, Page::Compass, Page::Sounds, Page::Call];
    const DIRECTIONS: [Direction; 4] = [Left, Right, Up, Down];

    /// Every page with every direction: the whole table.
    #[test]
    fn drags() {
        for page in PAGES {
            for direction in DIRECTIONS {
                let expected = match (page, direction) {
                    (Page::Face, Left) => Some((Page::Launcher, Motion::Pages { leftwards: true })),
                    (Page::Face, Right) => Some((Page::Face, Motion::Give { leftwards: false })),
                    (Page::Face, Down) => Some((Page::Above, Motion::PanelIn { from_top: true })),
                    (Page::Face, Up) => Some((Page::Below, Motion::PanelIn { from_top: false })),
                    (Page::Launcher, Right) => Some((Page::Face, Motion::Pages { leftwards: false })),
                    (Page::Launcher, Left) => Some((Page::Launcher, Motion::Give { leftwards: true })),
                    (Page::Above, Up) => Some((Page::Face, Motion::PanelOut { to_top: true })),
                    (Page::Below, Down) => Some((Page::Face, Motion::PanelOut { to_top: false })),
                    _ => None,
                };
                assert_eq!(drag(page, direction), expected, "{page:?} {direction:?}");
            }
        }
    }

    /// A drag carries the picture the way the finger went when it began.
    #[test]
    fn a_drag_moves_with_the_finger() {
        for page in PAGES {
            for direction in DIRECTIONS {
                if let Some((_, motion)) = drag(page, direction) {
                    let (x, y) = match direction {
                        Left => (-10, 0),
                        Right => (10, 0),
                        Up => (0, -10),
                        Down => (0, 10),
                    };
                    assert_eq!(motion.along(x, y), 10, "{page:?} {direction:?}");
                }
            }
        }
    }

    /// Every page has frames of its own, except those that say they share
    /// one, and together they are exactly the frames there are.
    #[test]
    fn frames_are_shared_out() {
        use crate::ui::pages::FRAMES;
        let mut owner = [None; FRAMES];
        let mut numbers = [false; Page::COUNT];
        for page in PAGES {
            assert!(!numbers[page.index()], "{page:?}");
            numbers[page.index()] = true;
            let (first, count) = page.frames();
            assert!(count == 1 || count == 2, "{page:?}");
            for frame in first..first + count {
                if let Some(other) = owner[frame] {
                    let other: Page = other;
                    assert!(page.shared_frame() && other.shared_frame() && count == 1, "{page:?} and {other:?} both use frame {frame}");
                }
                owner[frame] = Some(page);
            }
        }
        assert!(owner.iter().all(Option::is_some));
        assert_eq!(PAGES.len(), Page::COUNT);
    }

    #[test]
    fn long_press_and_back() {
        assert_eq!(long_press(Page::Face), Some(Page::Faces));
        assert_eq!(long_press(Page::Status), Some(Page::Cards));
        for page in [Page::Launcher, Page::Above, Page::Below, Page::Faces, Page::Cards, Page::Power, Page::Picker, Page::Settings, Page::Compass, Page::Sounds, Page::Transfer, Page::Gps, Page::Pair, Page::Devices, Page::Search, Page::Music, Page::Activity] {
            assert_eq!(long_press(page), None);
        }
        // A tap leaves what a long press opened, back to where it came from.
        for page in PAGES {
            match long_press(page) {
                Some(opened) => assert_eq!(tap(opened), Some(page)),
                None => {}
            }
        }
        for page in [Page::Face, Page::Launcher, Page::Status, Page::Above, Page::Below, Page::Power, Page::Picker, Page::Settings, Page::Compass, Page::Sounds, Page::Transfer, Page::Gps, Page::Pair, Page::Devices, Page::Search, Page::Music, Page::Activity] {
            assert_eq!(tap(page), None);
        }
    }
}

/// `drivers::touch_report`: what the touch controller's reports say.
#[cfg(test)]
mod touch_report {
    use crate::drivers::touch_report::{parse, TouchReport};

    /// A report as the watch logged it: one finger at 216, 56.
    const FINGER: [u8; 17] = [0x11, 0x00, 0x01, 0x43, 0x0f, 0x01, 0x40, 0x00, 0xa0, 0xd8, 0x00, 0x38, 0x00, 0x19, 0x00, 0x00, 0x00];

    #[test]
    fn finger() {
        assert_eq!(parse(&FINGER), Some(TouchReport { large_object: false, finger: Some((216, 56)) }));
    }

    #[test]
    fn lift() {
        // The touch's event says "lifted".
        let mut report = FINGER;
        report[8] = 0x60;
        assert_eq!(parse(&report), Some(TouchReport { large_object: false, finger: None }));
        // No touches at all.
        let mut report = FINGER;
        report[5] = 0x00;
        assert_eq!(parse(&report), Some(TouchReport { large_object: false, finger: None }));
        // A touch report without a touch in it.
        assert_eq!(parse(&FINGER[..7]), Some(TouchReport { large_object: false, finger: None }));
    }

    /// Bit 5 of the count byte, with a finger and without.
    #[test]
    fn large_object() {
        let mut report = FINGER;
        report[5] = 0x21;
        assert_eq!(parse(&report), Some(TouchReport { large_object: true, finger: Some((216, 56)) }));
        report[5] = 0x20;
        assert_eq!(parse(&report), Some(TouchReport { large_object: true, finger: None }));
    }

    #[test]
    fn other_reports() {
        let mut report = FINGER;
        report[2] = 0x04;
        assert_eq!(parse(&report), None);
        assert_eq!(parse(&FINGER[..6]), None);
        assert_eq!(parse(&[]), None);
    }
}

/// `system::input`: what the buttons do.
#[cfg(test)]
mod input {
    use crate::logic::action::Action;
    use crate::system::input::bindings::Bindings;
    use crate::system::input::presses::{Button, Hold, Press, Taps, DOUBLE_MS, LONG_MS, VERY_LONG_MS};
    use crate::ui::pages::Page;

    #[test]
    fn the_table_at_start() {
        let b = Bindings::new();
        assert_eq!(b.action(Button::Upper, Press::Click), Action::HomeOrSleep);
        assert_eq!(b.action(Button::Upper, Press::DoubleClick), Action::Nothing);
        assert_eq!(b.action(Button::Upper, Press::Long), Action::PowerMenu);
        assert_eq!(b.action(Button::Upper, Press::VeryLong), Action::Restart);
        assert_eq!(b.action(Button::Lower, Press::Click), Action::Open(Page::Status));
        assert_eq!(b.action(Button::Lower, Press::DoubleClick), Action::StepBrightness);
        assert_eq!(b.action(Button::Lower, Press::Long), Action::ToggleHeartRate);
        assert_eq!(b.action(Button::Lower, Press::VeryLong), Action::Nothing);
    }

    #[test]
    fn changing_the_table() {
        let mut b = Bindings::new();
        assert!(b.set(Button::Lower, Press::Click, Action::StepBrightness));
        assert_eq!(b.action(Button::Lower, Press::Click), Action::StepBrightness);
        // The rest is as it was.
        assert_eq!(b.action(Button::Upper, Press::Click), Action::HomeOrSleep);
        assert_eq!(b.action(Button::Lower, Press::Long), Action::ToggleHeartRate);
        // The way out stays where it is, and nowhere else.
        assert!(!b.set(Button::Upper, Press::VeryLong, Action::Nothing));
        assert_eq!(b.action(Button::Upper, Press::VeryLong), Action::Restart);
        assert!(!b.set(Button::Lower, Press::Click, Action::Restart));
        assert_eq!(b.action(Button::Lower, Press::Click), Action::StepBrightness);
    }

    #[test]
    fn double_clicks_are_waited_for_only_if_they_do_something() {
        let mut b = Bindings::new();
        assert!(!b.waits_for_double(Button::Upper));
        assert!(b.waits_for_double(Button::Lower));
        assert!(b.set(Button::Lower, Press::DoubleClick, Action::Nothing));
        assert!(!b.waits_for_double(Button::Lower));
    }

    #[test]
    fn upper_click() {
        let mut h = Hold::new();
        assert_eq!(h.feed(false, 0), None);
        assert_eq!(h.feed(true, 100), None);
        assert_eq!(h.feed(true, 100 + LONG_MS - 1), None);
        assert_eq!(h.feed(false, 100 + LONG_MS - 1), Some(Press::Click));
        assert_eq!(h.feed(false, 5000), None);
    }

    /// A long press comes while the button is down, once, and no click
    /// when it comes up.
    #[test]
    fn upper_long() {
        let mut h = Hold::new();
        h.feed(true, 0);
        assert_eq!(h.feed(true, LONG_MS - 1), None);
        assert_eq!(h.feed(true, LONG_MS), Some(Press::Long));
        assert_eq!(h.feed(true, LONG_MS + 500), None);
        assert_eq!(h.feed(false, LONG_MS + 600), None);
        // The next press starts clean.
        h.feed(true, 20_000);
        assert_eq!(h.feed(false, 20_100), Some(Press::Click));
    }

    #[test]
    fn upper_very_long() {
        let mut h = Hold::new();
        h.feed(true, 0);
        assert_eq!(h.feed(true, LONG_MS), Some(Press::Long));
        assert_eq!(h.feed(true, VERY_LONG_MS - 1), None);
        assert_eq!(h.feed(true, VERY_LONG_MS), Some(Press::VeryLong));
        assert_eq!(h.feed(true, VERY_LONG_MS + 5000), None);
        assert_eq!(h.feed(false, VERY_LONG_MS + 6000), None);
        // Seen only after ten seconds (the firmware was busy): the very
        // long press, not the long one after it.
        let mut h = Hold::new();
        h.feed(true, 0);
        assert_eq!(h.feed(true, VERY_LONG_MS + 1), Some(Press::VeryLong));
        assert_eq!(h.feed(true, VERY_LONG_MS + 2), None);
    }

    #[test]
    fn lower_clicks_without_waiting() {
        let mut t = Taps::new();
        assert_eq!(t.pressed(0, false), Some(Press::Click));
        assert_eq!(t.pressed(100, false), Some(Press::Click));
        assert_eq!(t.tick(1000), None);
    }

    #[test]
    fn lower_click_and_double_click() {
        let mut t = Taps::new();
        // One press: a click once the time for a second has passed.
        assert_eq!(t.pressed(0, true), None);
        assert_eq!(t.tick(DOUBLE_MS), None);
        assert_eq!(t.tick(DOUBLE_MS + 1), Some(Press::Click));
        assert_eq!(t.tick(DOUBLE_MS + 500), None);
        // Two presses in time: a double click and no click.
        assert_eq!(t.pressed(1000, true), None);
        assert_eq!(t.pressed(1000 + DOUBLE_MS, true), Some(Press::DoubleClick));
        assert_eq!(t.tick(5000), None);
        // Two presses too far apart, with nothing looking in between:
        // the first one's click is lost to nobody, it comes with the
        // tick; the second starts over.
        assert_eq!(t.pressed(6000, true), None);
        assert_eq!(t.tick(6000 + DOUBLE_MS + 1), Some(Press::Click));
        assert_eq!(t.pressed(6000 + DOUBLE_MS + 50, true), None);
        assert_eq!(t.tick(6000 + 2 * DOUBLE_MS + 60), Some(Press::Click));
        // Three quick presses: a double click, then a click.
        assert_eq!(t.pressed(9000, true), None);
        assert_eq!(t.pressed(9100, true), Some(Press::DoubleClick));
        assert_eq!(t.pressed(9200, true), None);
        assert_eq!(t.tick(9200 + DOUBLE_MS + 1), Some(Press::Click));
    }
}

/// `ui::power`: the rows of the power page.
#[cfg(test)]
mod power {
    use crate::ui::screens::power::{choice_at, row_rect, Choice, CHOICES};
    use embedded_graphics::prelude::*;

    #[test]
    fn a_tap_finds_its_row() {
        for (n, &choice) in CHOICES.iter().enumerate() {
            let middle = row_rect(n).center();
            assert_eq!(choice_at(middle.x, middle.y), Some(choice));
        }
        // Between and beside the rows: nothing.
        assert_eq!(choice_at(227, 20), None);
        assert_eq!(choice_at(227, 400), None);
        assert_eq!(choice_at(10, row_rect(0).center().y), None);
        let gap = row_rect(0).top_left.y + row_rect(0).size.height as i32 + 2;
        assert_eq!(choice_at(227, gap), None);
    }

    /// The rows lie inside the round screen and do not overlap.
    #[test]
    fn rows_fit() {
        for n in 0..CHOICES.len() {
            let r = row_rect(n);
            for corner in [r.top_left, r.top_left + Point::new(r.size.width as i32 - 1, 0), r.top_left + Point::new(0, r.size.height as i32 - 1), r.top_left + Point::new(r.size.width as i32 - 1, r.size.height as i32 - 1)] {
                let (dx, dy) = (corner.x - 227, corner.y - 227);
                assert!(dx * dx + dy * dy <= 227 * 227, "row {n} corner {corner:?}");
            }
            if n > 0 {
                assert!(row_rect(n - 1).intersection(&r).is_zero_sized());
            }
        }
    }

    #[test]
    fn every_choice_has_a_row() {
        for (n, &choice) in CHOICES.iter().enumerate() {
            let centre = row_rect(n).center();
            assert_eq!(choice_at(centre.x, centre.y), Some(choice));
        }
        assert!(CHOICES.contains(&Choice::PowerOff));
    }
}

#[cfg(test)]
mod face {
    use crate::ui::screens::face::{draw, overlap, rect, whole, Face, State, ELEMENTS, SIZE};
    use crate::logic::date_time::DateTime;
    use crate::logic::font::Paint;
    use embedded_graphics::pixelcolor::Rgb565;
    use embedded_graphics::prelude::*;
    use embedded_graphics::primitives::Rectangle;

    /// A picture that only remembers which pixels were drawn to.
    struct Touched(Vec<bool>);

    impl OriginDimensions for Touched {
        fn size(&self) -> Size {
            Size::new(SIZE as u32, SIZE as u32)
        }
    }

    impl DrawTarget for Touched {
        type Color = Rgb565;
        type Error = core::convert::Infallible;
        fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(&mut self, pixels: I) -> Result<(), Self::Error> {
            for Pixel(p, _) in pixels {
                assert!((0..SIZE).contains(&p.x) && (0..SIZE).contains(&p.y), "drawn outside the picture at {p:?}");
                self.0[(p.y * SIZE + p.x) as usize] = true;
            }
            Ok(())
        }
    }

    impl Paint for Touched {}

    /// A picture with its colours.
    #[derive(PartialEq)]
    struct Picture(Vec<Rgb565>);

    impl OriginDimensions for Picture {
        fn size(&self) -> Size {
            Size::new(SIZE as u32, SIZE as u32)
        }
    }

    impl DrawTarget for Picture {
        type Color = Rgb565;
        type Error = core::convert::Infallible;
        fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(&mut self, pixels: I) -> Result<(), Self::Error> {
            for Pixel(p, color) in pixels {
                self.0[(p.y * SIZE + p.x) as usize] = color;
            }
            Ok(())
        }
    }

    impl Paint for Picture {}

    fn states() -> Vec<State> {
        let mut all = Vec::new();
        for (hour, minute, second, weekday, day, month) in [(23, 42, 37, 2, 24, 11), (0, 0, 0, 1, 1, 1), (8, 8, 59, 3, 31, 5), (19, 51, 15, 7, 9, 9)] {
            for (battery, heart) in [(Some((62, false)), Some(62)), (Some((100, true)), Some(188)), (Some((0, false)), None), (None, None)] {
                all.push(State {
                    time: Some(DateTime { year: 2026, month, day, weekday, hour, minute, second }),
                    battery,
                    heart,
                    steps: battery.map(|(percent, _)| percent as u32 * 123),
                    step_goal: 10_000,
                    // The phone alone, all three, an audio device alone
                    // with a name longer than the row, and nobody.
                    links: {
                        use crate::ui::screen::Links;
                        let mut name = [0u8; crate::logic::bluetooth::inquiry::NAME_MAX];
                        name[..22].copy_from_slice(b"Headphones of the test");
                        match (battery, heart) {
                            (Some(_), Some(62)) => Links { phone: true, ..Links::NONE },
                            (Some(_), Some(_)) => Links { phone: true, pc: true, audio: true, audio_name: (name, 22) },
                            (Some(_), None) => Links { audio: true, audio_name: (name, 22), ..Links::NONE },
                            _ => Links::NONE,
                        }
                    },
                });
            }
        }
        // A clock that was never set.
        all.push(State { time: None, ..all[0] });
        all
    }

    /// The list of changes repaints an element's rectangle when its key
    /// changes, and nothing else: whatever an element draws outside its
    /// rectangle would be left behind.
    #[test]
    fn every_element_draws_inside_its_rectangle() {
        for state in states() {
            for n in 0..ELEMENTS {
                let mut picture = Touched(vec![false; (SIZE * SIZE) as usize]);
                draw(&mut picture, &whole(), n, &state);
                let r = rect(n, &state);
                for y in 0..SIZE {
                    for x in 0..SIZE {
                        if picture.0[(y * SIZE + x) as usize] {
                            assert!(r.contains(Point::new(x, y)), "element {n} drew at ({x}, {y}), outside {r:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_rectangle_is_inside_the_picture() {
        for state in states() {
            for n in 0..ELEMENTS {
                let r = rect(n, &state);
                assert_eq!(r.intersection(&whole()), r, "element {n}: {r:?}");
            }
        }
    }

    /// Drawing with a clip touches nothing outside the clip.
    #[test]
    fn a_clip_is_kept() {
        let state = states()[0];
        let clip = Rectangle::new(Point::new(150, 120), Size::new(160, 130));
        let mut picture = Touched(vec![false; (SIZE * SIZE) as usize]);
        for n in 0..ELEMENTS {
            draw(&mut picture, &clip, n, &state);
        }
        for y in 0..SIZE {
            for x in 0..SIZE {
                if picture.0[(y * SIZE + x) as usize] {
                    assert!(clip.contains(Point::new(x, y)), "drawn at ({x}, {y}), outside the clip");
                }
            }
        }
    }

    /// The face as a screen (`ui::screen`): told a state, it names the
    /// parts of its picture that changed, once.
    fn told(face: &mut Face, state: &State) -> Vec<Rectangle> {
        use crate::ui::screen::{Body, Message, Screen, Told};
        assert!(face.on(Message::Told(Told::Clock(state.time))).is_none());
        face.on(Message::Told(Told::Body(Body { battery: state.battery, heart: state.heart, steps: state.steps })));
        face.on(Message::Told(Told::StepGoal(state.step_goal)));
        face.on(Message::Told(Told::Links(state.links)));
        let mut parts = Vec::new();
        face.changed(&mut |part| parts.push(part));
        parts
    }

    #[test]
    fn the_screen_names_what_changed_and_only_that() {
        let first = states()[0];
        let mut face = Face::new();
        // At first everything is new: every element's rectangle.
        let parts = told(&mut face, &first);
        assert_eq!(parts.len(), ELEMENTS);
        for n in 0..ELEMENTS {
            assert!(parts.contains(&rect(n, &first)), "element {n}");
        }
        // Told the same again, nothing has changed.
        assert!(told(&mut face, &first).is_empty());
        // The next second: one more tick lit, and the dot moved on. Not
        // the digits, the arcs or the texts.
        let time = first.time.unwrap();
        let next = State { time: Some(DateTime { second: time.second + 1, ..time }), ..first };
        let parts = told(&mut face, &next);
        assert!((1..=3).contains(&parts.len()), "{} parts", parts.len());
        let digits = Rectangle::new(Point::new(120, 130), Size::new(214, 170));
        assert!(parts.iter().all(|part| !overlap(part, &digits)), "{parts:?}");
        assert!(told(&mut face, &next).is_empty());
        // More steps: the count beside the time, and the arc if its
        // share of the goal moved.
        let more = State { steps: next.steps.map(|steps| steps + 2_000), ..next };
        let parts = told(&mut face, &more);
        assert!((1..=2).contains(&parts.len()), "{} parts", parts.len());
        // A goal that changes what share the steps are moves the arc.
        let goal = State { step_goal: 6_000, ..more };
        assert_eq!(told(&mut face, &goal).len(), 1);
        // A tap asks for nothing.
        use crate::ui::screen::{Message, Screen};
        assert!(face.on(Message::Tap { x: 227, y: 227 }).is_none());
        assert!(face.on(Message::Hidden).is_none());
    }

    /// The screen's whole picture is the elements' pictures, one over the
    /// other in their order, on black: what the watch showed before the
    /// face was a screen.
    #[test]
    fn the_screen_draws_what_its_elements_draw() {
        use crate::ui::screen::Screen;
        for state in states() {
            let mut face = Face::new();
            told(&mut face, &state);
            let mut by_screen = Picture(vec![Rgb565::RED; (SIZE * SIZE) as usize]);
            face.draw(&mut by_screen, &whole());
            let mut by_elements = Picture(vec![Rgb565::BLACK; (SIZE * SIZE) as usize]);
            for n in 0..ELEMENTS {
                draw(&mut by_elements, &whole(), n, &state);
            }
            assert!(by_screen == by_elements);
        }
    }

    /// What the screen draws into a part is what the elements that reach
    /// into it draw, on a cleared background: nothing outside the part.
    #[test]
    fn the_screen_draws_inside_the_part_it_is_given() {
        use crate::ui::screen::Screen;
        let mut face = Face::new();
        told(&mut face, &states()[0]);
        for part in [Rectangle::new(Point::new(100, 100), Size::new(60, 40)), Rectangle::new(Point::new(0, 200), Size::new(454, 30)), whole()] {
            let mut touched = Touched(vec![false; (SIZE * SIZE) as usize]);
            face.draw(&mut touched, &part);
            for (i, &hit) in touched.0.iter().enumerate() {
                let p = Point::new(i as i32 % SIZE, i as i32 / SIZE);
                assert!(!hit || part.contains(p), "drawn at {p:?}, outside {part:?}");
            }
            assert!(touched.0.iter().any(|&hit| hit));
        }
    }
}

/// The screen is round: what a page puts into the corners of the square
/// picture is not seen.
#[cfg(test)]
mod round {
    use crate::ui::theme::{C, SIZE};
    use crate::ui::screens::{power, status};
    use embedded_graphics::primitives::Rectangle;

    fn on_the_glass(r: &Rectangle) -> bool {
        let (x0, y0) = (r.top_left.x, r.top_left.y);
        let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().all(|&(x, y)| (x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2))
    }

    #[test]
    fn status_rows_are_on_the_glass() {
        for row in 0..status::LINES {
            assert!(on_the_glass(&status::line_rect(row)), "row {row}: {:?}", status::line_rect(row));
        }
    }

    #[test]
    fn power_rows_are_on_the_glass() {
        for n in 0..power::CHOICES.len() {
            assert!(on_the_glass(&power::row_rect(n)), "row {n}");
        }
    }
}

#[cfg(test)]
mod settings {
    use crate::logic::settings::{within, HeartMonitor, Settings, Tap, FILE_SIZE, LEVELS, TIMEOUTS};
    use crate::ui::screens::quick::{brightness_rect, display_off_rect, switch_rect, tap_at, SWITCHES};
    use crate::ui::theme::{C, SIZE};

    fn r_right(r: embedded_graphics::primitives::Rectangle) -> i32 {
        r.top_left.x + r.size.width as i32
    }

    fn every() -> Vec<Settings> {
        let mut all = Vec::new();
        for brightness in std::iter::once(None).chain((0..LEVELS).map(Some)) {
            for &display_off_s in &TIMEOUTS {
                for switches in 0..16 {
                    all.push(Settings {
                        brightness,
                        display_off_s,
                        raise_to_wake: switches & 1 != 0,
                        quiet: switches & 2 != 0,
                        quiet_time: (23 * 60 + 59, 5),
                        move_reminder: switches & 4 != 0,
                        move_time: (8 * 60 + 30, 18 * 60),
                        step_goal: 12_000,
                        heart_monitor: HeartMonitor::ALL[switches as usize % 3],
                        heart_alert: crate::logic::settings::HEART_ALERTS[switches as usize % 7],
                        volume: switches % 4,
                        event_sounds: switches & 8 != 0,
                        body: {
                            use crate::logic::settings::Body;
                            [Body::NOT_SET, Body { male: Some(true), born: Some(1984), weight_kg: Some(82), height_cm: Some(181) }, Body { male: Some(false), born: None, weight_kg: None, height_cm: Some(100) }][(switches as usize / 3) % 3]
                        },
                        recent: {
                            use crate::ui::screens::launcher::APPS;
                            [[None; 3], [Some(APPS[3]), None, None], [Some(APPS[7]), Some(APPS[0]), Some(APPS[5])]][switches as usize % 3]
                        },
                    });
                }
            }
        }
        all
    }

    #[test]
    fn the_file_gives_back_what_was_written() {
        for settings in every() {
            let mut text = [0u8; FILE_SIZE];
            let n = settings.text(&mut text);
            assert!(n < text.len(), "the text of {settings:?} fills the buffer");
            assert_eq!(Settings::parse(&text[..n]), settings);
        }
    }

    #[test]
    fn a_file_that_makes_no_sense_gives_the_start_values() {
        assert_eq!(Settings::parse(b""), Settings::START);
        assert_eq!(Settings::parse(&[0xFF; 64]), Settings::START);
        let text = b"brightness=9\ndisplay_off=7\nraise_to_wake=maybe\nnonsense\n=\nquiet_time=25:00-07:00\nmove_time=9-21\nquiet=1\n";
        assert_eq!(Settings::parse(text), Settings::START);
    }

    #[test]
    fn a_file_written_by_hand_is_understood() {
        let text = b"  display_off = 60 \r\nraise_to_wake=off\r\nsomething_new=1\r\nquiet = on\r\nquiet_time = 21:30 - 06:15\r\nbrightness=3";
        let expected = Settings { brightness: Some(2), display_off_s: 60, raise_to_wake: false, quiet: true, quiet_time: (21 * 60 + 30, 6 * 60 + 15), ..Settings::START };
        assert_eq!(Settings::parse(text), expected);
    }

    /// The file written before the quiet hours existed (three lines).
    #[test]
    fn an_older_file_keeps_the_new_settings_at_their_start_values() {
        let text = b"brightness=1\ndisplay_off=15\nraise_to_wake=on\n";
        assert_eq!(Settings::parse(text), Settings { brightness: Some(0), ..Settings::START });
    }

    /// The Apollo's rule for a daily window, which the firmware keeps for
    /// its own quiet hours.
    #[test]
    fn a_window_is_the_apollos() {
        // From before to: both minutes belong to it.
        assert!(within((540, 1260), 540) && within((540, 1260), 1260) && !within((540, 1260), 539) && !within((540, 1260), 1261));
        // Over midnight: from belongs to it, to does not.
        assert!(within((1320, 420), 1320) && within((1320, 420), 0) && within((1320, 420), 419) && !within((1320, 420), 420) && !within((1320, 420), 1319));
        // Equal: the whole day.
        assert!(within((600, 600), 0) && within((600, 600), 600) && within((600, 600), 1439));
        let quiet = Settings { quiet: true, ..Settings::START };
        assert!(quiet.quiet_at(23 * 60) && !quiet.quiet_at(12 * 60) && !Settings::START.quiet_at(23 * 60));
    }

    #[test]
    fn a_tap_in_the_middle_of_a_button_sets_what_it_says() {
        let middle = |r: embedded_graphics::primitives::Rectangle| r.center();
        let at = middle(brightness_rect(0));
        assert_eq!(tap_at(at.x, at.y), Some(Tap::Brightness(None)));
        for step in 0..LEVELS {
            let at = middle(brightness_rect(step as usize + 1));
            assert_eq!(tap_at(at.x, at.y), Some(Tap::Brightness(Some(step))));
        }
        for (n, &seconds) in TIMEOUTS.iter().enumerate() {
            let at = middle(display_off_rect(n));
            assert_eq!(tap_at(at.x, at.y), Some(Tap::DisplayOff(seconds)));
        }
        for (n, &tap) in SWITCHES.iter().enumerate() {
            let at = middle(switch_rect(n));
            // On the switch; the rest of a row with a time leads to setting it.
            let on_switch = r_right(switch_rect(n)) - 20;
            assert_eq!(tap_at(on_switch, at.y), Some(tap));
            let beside = switch_rect(n).top_left.x + 10;
            let expected = match tap {
                Tap::Quiet => Some(Tap::PickQuietTime),
                Tap::MoveReminder => Some(Tap::PickMoveTime),
                _ => None,
            };
            assert_eq!(tap_at(beside, at.y), expected);
        }
        // The title and the handle set nothing.
        for y in [40, 425] {
            assert_eq!(tap_at(C, y), None, "y = {y}");
        }
    }

    #[test]
    fn a_tap_changes_one_thing() {
        let start = Settings::START;
        assert_eq!(start.after(Tap::Brightness(Some(1))), Settings { brightness: Some(1), ..start });
        assert_eq!(start.after(Tap::DisplayOff(60)), Settings { display_off_s: 60, ..start });
        assert_eq!(start.after(Tap::Quiet), Settings { quiet: true, ..start });
        assert_eq!(start.after(Tap::MoveReminder), Settings { move_reminder: true, ..start });
        assert_eq!(start.after(Tap::RaiseToWake).after(Tap::RaiseToWake), start);
        assert_eq!(start.after(Tap::PickQuietTime), start);
        // The choices of a row go round and round.
        let mut s = start;
        for _ in 0..=LEVELS {
            s = s.after(Tap::NextBrightness);
        }
        assert_eq!(s, start);
        assert_eq!(start.after(Tap::NextDisplayOff).display_off_s, 30);
        assert_eq!(Settings { display_off_s: 60, ..start }.after(Tap::NextDisplayOff).display_off_s, 10);
        assert_eq!(start.after(Tap::NextStepGoal).step_goal, 12_000);
        assert_eq!(Settings { step_goal: 15_000, ..start }.after(Tap::NextStepGoal).step_goal, 6_000);
        let monitors: Vec<_> = (0..3).scan(start, |s, _| { *s = s.after(Tap::NextHeartMonitor); Some(s.heart_monitor) }).collect();
        assert_eq!(monitors, [HeartMonitor::Periodic, HeartMonitor::Always, HeartMonitor::Off]);
        let alerts: Vec<_> = (0..7).scan(start, |s, _| { *s = s.after(Tap::NextHeartAlert); Some(s.heart_alert) }).collect();
        assert_eq!(alerts, [Some(100), Some(110), Some(120), Some(130), Some(140), Some(150), None]);
        let volumes: Vec<_> = (0..4).scan(start, |s, _| { *s = s.after(Tap::NextVolume); Some(s.volume) }).collect();
        assert_eq!(volumes, [1, 2, 3, 0]);
        assert_eq!(start.after(Tap::QuietTime((60, 120))), Settings { quiet_time: (60, 120), ..start });
        assert_eq!(start.after(Tap::MoveTime((600, 660))), Settings { move_time: (600, 660), ..start });
    }

    #[test]
    fn everything_to_tap_is_on_the_glass() {
        let mut rects: Vec<_> = (0..SWITCHES.len()).map(switch_rect).collect();
        rects.extend((0..=LEVELS as usize).map(brightness_rect));
        rects.extend((0..TIMEOUTS.len()).map(display_off_rect));
        for r in rects {
            let (x0, y0) = (r.top_left.x, r.top_left.y);
            let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "{r:?}");
            }
        }
    }
}

#[cfg(test)]
mod alerts {
    use crate::ui::screens::alerts::{card_rect, Alert, Alerts, Kind, SHOWN};
    use crate::ui::theme::{C, SIZE};

    #[test]
    fn the_newest_alert_is_first_and_the_oldest_drops_out() {
        let mut alerts = Alerts::new();
        assert_eq!(alerts.count(), 0);
        for minute in 0..SHOWN as u8 + 2 {
            alerts.add(Alert { kind: Kind::Move, at: Some((10, minute)) });
        }
        assert_eq!(alerts.count(), SHOWN);
    }

    #[test]
    fn the_cards_are_on_the_glass() {
        for n in 0..SHOWN {
            let r = card_rect(n);
            let (x0, y0) = (r.top_left.x, r.top_left.y);
            let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "card {n}: {r:?}");
            }
        }
    }
}

#[cfg(test)]
mod heart {
    use crate::drivers::apollo_messages::{heart_warning, HEART};
    use crate::logic::readings::Readings;
    use crate::logic::heart::{stop_due, Stop, FAILED, LONGEST_S, NOT_WORN, VALID};

    #[test]
    fn a_measurement_ends_when_not_worn_and_after_two_minutes() {
        assert_eq!(stop_due(0, None), None);
        assert_eq!(stop_due(30, Some(0)), None);
        assert_eq!(stop_due(30, Some(VALID)), None);
        // A failed report is shown, it does not end the measurement.
        assert_eq!(stop_due(30, Some(FAILED)), None);
        assert_eq!(stop_due(1, Some(NOT_WORN)), Some(Stop::NotWorn));
        assert_eq!(stop_due(LONGEST_S - 1, Some(VALID)), None);
        assert_eq!(stop_due(LONGEST_S, Some(VALID)), Some(Stop::TimeUp));
        assert_eq!(stop_due(LONGEST_S, None), Some(Stop::TimeUp));
        assert_eq!(stop_due(LONGEST_S + 5, Some(NOT_WORN)), Some(Stop::NotWorn));
    }

    #[test]
    fn a_report_says_what_it_is() {
        let mut readings = Readings::default();
        assert_eq!(readings.heart_status, None);
        // Heart rate (field 8 = 3), 72 a minute, quality 5, valid.
        readings.update(HEART, &[0x10, 72, 0x20, 5, 0x40, 3, 0xC8, 0x01, 1]);
        assert_eq!((readings.heart_bpm, readings.heart_status), (Some(72), Some(1)));
        // Not worn: no rate.
        readings.update(HEART, &[0x40, 3, 0xC8, 0x01, 3]);
        assert_eq!((readings.heart_bpm, readings.heart_status), (Some(0), Some(NOT_WORN)));
        // A stress report leaves both alone.
        readings.update(HEART, &[0x38, 40, 0x40, 1, 0xC8, 0x01, 1]);
        assert_eq!((readings.heart_bpm, readings.heart_status), (Some(0), Some(NOT_WORN)));
    }

    #[test]
    fn failed_is_shown_only_when_it_lasts() {
        use crate::logic::heart::{shown, FAILED_SHOWN_AFTER};
        let failed: &[u8] = &[0x40, 3, 0xC8, 0x01, 2];
        let valid: &[u8] = &[0x10, 72, 0x20, 5, 0x40, 3, 0xC8, 0x01, 1];
        let mut readings = Readings::default();
        let mut see = |report: &[u8]| {
            readings.update(HEART, report);
            shown(readings.heart_status, readings.heart_failed)
        };
        // One or two in a row say nothing; the third is shown.
        assert_eq!(FAILED_SHOWN_AFTER, 3);
        assert_eq!(see(failed), None);
        assert_eq!(see(failed), None);
        assert_eq!(see(failed), Some(FAILED));
        assert_eq!(see(failed), Some(FAILED));
        // A good report between them starts the count again.
        assert_eq!(see(valid), Some(VALID));
        assert_eq!(see(failed), None);
        // A stress report is none of the heart rate's and leaves it.
        assert_eq!(see(&[0x38, 40, 0x40, 1, 0xC8, 0x01, 2]), None);
        assert_eq!(see(failed), None);
        assert_eq!(see(failed), Some(FAILED));
        // "Not worn" is shown at once.
        assert_eq!(see(&[0x40, 3, 0xC8, 0x01, 3]), Some(NOT_WORN));
    }

    /// The status page's HEART row (row 7), as text.
    fn row(measuring: bool, status: Option<u32>, bpm: Option<u32>, stopped: Option<Stop>, last: Option<u32>) -> String {
        use crate::ui::screens::status::{compose, text_of, Status};
        let lines = compose(&Status {
            time: None,
            time_restored: false,
            uptime_s: 0,
            battery: None,
            minutes_left: None,
            charge_fault: false,
            temperatures: None,
            barometer: None,
            heart_bpm: bpm,
            heart_last: last,
            lux: None,
            pc_connected: false,
            phone_connected: false,
            worn: None,
            measuring_heart: measuring,
            heart_status: status,
            heart_stopped: stopped,
            brightness_step: None,
            brightness: 0,
        });
        text_of(&lines[7]).trim_end().to_string()
    }

    #[test]
    fn the_status_page_has_a_row_for_the_heart() {
        // Nothing runs: the monitoring's latest rate, or nothing.
        assert_eq!(row(false, None, None, None, None), "--");
        assert_eq!(row(false, Some(VALID), Some(0), None, Some(64)), "64 BPM");
        // A measurement by hand: what it says of itself, or its rate.
        assert_eq!(row(true, None, None, None, Some(64)), "MEASURING");
        assert_eq!(row(true, Some(0), Some(0), None, None), "MEASURING");
        assert_eq!(row(true, Some(VALID), Some(72), None, Some(64)), "72 BPM");
        assert_eq!(row(true, Some(NOT_WORN), Some(0), None, None), "NOT WORN");
        assert_eq!(row(true, Some(FAILED), Some(0), None, None), "FAILED");
        // One that ended by itself: why, for as long as the main task says so.
        assert_eq!(row(false, None, None, Some(Stop::NotWorn), Some(64)), "OFF: NOT WORN");
        assert_eq!(row(false, None, None, Some(Stop::TimeUp), None), "OFF AFTER 2 MIN");
    }

    #[test]
    fn a_frame_that_comes_again_is_known() {
        use crate::drivers::apollo_messages::Taken;
        let mut taken = Taken::new();
        assert!(!taken.repeated(6, 52));
        assert!(taken.repeated(6, 52));
        // The same number with another kind is another frame.
        assert!(!taken.repeated(6, 59));
        // Sixteen are kept; the oldest gives way.
        for sequence in 100..115 {
            assert!(!taken.repeated(sequence, 81));
        }
        assert!(!taken.repeated(6, 52));
        assert!(taken.repeated(114, 81));
        // After the Apollo's start its numbers begin again.
        taken.clear();
        assert!(!taken.repeated(114, 81));
    }

    #[test]
    fn the_warning_gives_the_lowest_and_the_highest_rate() {
        // Field 1 the time the count began, 2 the lowest, 3 the highest.
        assert_eq!(heart_warning(&[0x08, 0x80, 0x01, 0x10, 104, 0x18, 131, 0x01]), Some((104, 131)));
        assert_eq!(heart_warning(&[0x08, 5]), None);
        assert_eq!(heart_warning(&[]), None);
    }
}

#[cfg(test)]
mod stay {
    use crate::boot::fault_record::{Fault, HARD_FAULT, LEN, PANIC};
    use crate::logic::stay::{at_start, Mark, Start, FILE_SIZE, UNSETTLED_MOST};

    #[test]
    fn only_a_build_a_pc_has_reached_stays() {
        assert_eq!(at_start(None, 7), Start::Unreached);
        // Another build's mark is not this build's.
        assert_eq!(at_start(Some(Mark { build: 6, unsettled: 0 }), 7), Start::Unreached);
        assert_eq!(at_start(Some(Mark { build: 7, unsettled: 0 }), 7), Start::Stay(Mark { build: 7, unsettled: 1 }));
    }

    #[test]
    fn three_starts_in_a_row_that_did_not_settle_give_the_image_up() {
        // Reached, then start after start without settling.
        let mut mark = Mark { build: 7, unsettled: 0 };
        for start in 1..=UNSETTLED_MOST {
            match at_start(Some(mark), 7) {
                Start::Stay(next) => {
                    assert_eq!(next.unsettled, start);
                    mark = next;
                }
                other => panic!("start {start}: {other:?}"),
            }
        }
        assert_eq!(at_start(Some(mark), 7), Start::GiveUp);
        // One that settled in between starts the count afresh.
        assert_eq!(at_start(Some(Mark { unsettled: 0, ..mark }), 7), Start::Stay(Mark { build: 7, unsettled: 1 }));
    }

    #[test]
    fn the_mark_is_read_back_from_its_file() {
        let mark = Mark { build: 1_796_000_123, unsettled: 2 };
        let mut text = [0u8; FILE_SIZE];
        let n = mark.text(&mut text);
        assert_eq!(std::str::from_utf8(&text[..n]).unwrap(), "build=1796000123\nunsettled=2\n");
        assert_eq!(Mark::parse(&text[..n]), Some(mark));
        // The largest values fit the file.
        let most = Mark { build: u32::MAX, unsettled: u8::MAX };
        let n = most.text(&mut text);
        assert_eq!(Mark::parse(&text[..n]), Some(most));
        // Half a file, or none, is no mark.
        assert_eq!(Mark::parse(b"build=5\n"), None);
        assert_eq!(Mark::parse(b""), None);
        assert_eq!(Mark::parse(b"build=x\nunsettled=1\n"), None);
    }

    #[test]
    fn the_first_moments_of_a_start_stay_only_with_this_builds_token() {
        use crate::logic::stay::{early, Token, TOKEN_LEN};
        // No token, or another build's: the stock firmware, as always.
        assert_eq!(early(None, 7), (false, None));
        assert_eq!(early(Some(Token { build: 6, early: 0 }), 7), (false, None));
        // This build's: stay, and the start is counted.
        let mut token = Token { build: 7, early: 0 };
        for start in 1..=UNSETTLED_MOST {
            let (stay, next) = early(Some(token), 7);
            assert!(stay, "start {start}");
            token = next.unwrap();
            assert_eq!(token.early, start);
        }
        // Three in a row that did not settle: the next one does not.
        assert_eq!(early(Some(token), 7), (false, None));
        // In memory: found again as written, and nothing else is one.
        assert_eq!(Token::decode(&token.encode()), Some(token));
        assert_eq!(Token::decode(&[0; TOKEN_LEN]), None);
        assert_eq!(Token::decode(&[0xFF; TOKEN_LEN]), None);
        let mut bytes = token.encode();
        bytes[8] ^= 1;
        assert_eq!(Token::decode(&bytes), None);
    }

    #[test]
    fn a_fault_is_kept_and_found_again() {
        let panic = Fault::new(PANIC).at("src/system/bluetooth/pc/server.rs", 912);
        assert_eq!(Fault::decode(&panic.encode()), Some(panic));
        assert_eq!((panic.file(), panic.line), ("src/system/bluetooth/pc/server.rs", 912));
        // Of a long name the end is kept.
        let long = Fault::new(PANIC).at("/home/someone/.cargo/registry/src/index/some-crate-1.2.3/src/lib.rs", 5);
        assert_eq!(long.file().len(), 40);
        assert!("/home/someone/.cargo/registry/src/index/some-crate-1.2.3/src/lib.rs".ends_with(long.file()));
        let mut hard = Fault::new(HARD_FAULT);
        (hard.pc, hard.lr) = (0x0802_1234, 0x0803_5679);
        assert_eq!(Fault::decode(&hard.encode()), Some(hard));
        // The note of a hang: where, and how long unfed.
        let mut hung = Fault::new(crate::boot::fault_record::WATCHDOG);
        (hung.pc, hung.lr, hung.line) = (0x0804_4321, 0x0804_0001, 15);
        assert_eq!(Fault::decode(&hung.encode()), Some(hung));
        // Memory that holds something else, or a record with a bit
        // turned, is no record.
        assert_eq!(Fault::decode(&[0; LEN]), None);
        assert_eq!(Fault::decode(&[0xFF; LEN]), None);
        let mut bytes = hard.encode();
        bytes[13] ^= 0x10;
        assert_eq!(Fault::decode(&bytes), None);
    }
}

#[cfg(test)]
mod picker {
    use crate::ui::dialogs::picker::{button_rect, wheels_rect, Outcome, Picker, PITCH};
    use crate::ui::theme::{C, SIZE};

    /// Turn a wheel `dy` pixels down in steps of 20 ms, the last
    /// `fast` pixels of the way within the final 40 ms, and let go.
    /// Returns when the finger lifted, in milliseconds.
    fn turn(picker: &mut Picker, wheel: usize, dy: i32, slow_ms: u64) -> u64 {
        let at = picker.wheel_rect(wheel).center();
        assert!(picker.touch(Some((at.x, at.y)), 0));
        let steps = 10;
        for i in 1..=steps {
            picker.touch(Some((at.x, at.y + dy * i / steps)), i as u64 * slow_ms);
        }
        let lifted = steps as u64 * slow_ms + 1;
        assert!(picker.touch(None, lifted));
        lifted
    }

    /// Let the wheel run out, however long it takes.
    fn rest(picker: &mut Picker, lifted: u64) {
        let mut moved = 0;
        for ms in (lifted..lifted + 2000).step_by(16) {
            moved += picker.tick(ms) as u32;
        }
        assert!(!picker.tick(lifted + 3000), "still running after 3 s");
        let _ = moved;
    }

    #[test]
    fn a_wheel_moved_slowly_rests_on_the_nearest_value() {
        let mut picker = Picker::new("T", 10 * 60 + 30);
        // Down by one value and a little, slowly (100 ms a step, so the
        // speed adds next to nothing): the value before comes to the middle.
        let lifted = turn(&mut picker, 1, PITCH + 4, 100);
        assert_eq!(picker.seconds() / 60, 10 * 60 + 29);
        rest(&mut picker, lifted);
        // Up by three values.
        let lifted = turn(&mut picker, 0, -3 * PITCH, 100);
        assert_eq!(picker.seconds() / 60, 13 * 60 + 29);
        rest(&mut picker, lifted);
        assert_eq!(picker.seconds() / 60, 13 * 60 + 29);
    }

    #[test]
    fn a_flick_carries_further() {
        let mut picker = Picker::new("T", 12 * 60);
        // 100 pixels up in 50 ms: 2000 pixels a second, taken to last
        // 150 ms, is another 300 pixels; 400 in all, seven values.
        turn(&mut picker, 1, -100, 5);
        assert_eq!(picker.seconds() / 60, 12 * 60 + 7);
    }

    #[test]
    fn a_wheel_let_go_runs_out_and_stops() {
        let mut picker = Picker::new("T", 12 * 60);
        let lifted = turn(&mut picker, 1, -100, 5);
        // It moves for a while, by less and less, and then no more.
        let mut moves = Vec::new();
        for ms in (lifted..lifted + 1000).step_by(16) {
            moves.push(picker.tick(ms));
        }
        assert!(moves[1] && moves[5], "the wheel does not run");
        assert!(!moves[moves.len() - 1], "the wheel does not stop");
        assert_eq!(picker.seconds() / 60, 12 * 60 + 7);
    }

    #[test]
    fn a_touch_that_hardly_moves_turns_nothing() {
        let mut picker = Picker::new("T", 8 * 60);
        let lifted = turn(&mut picker, 0, 10, 2);
        assert_eq!(picker.seconds() / 60, 8 * 60);
        rest(&mut picker, lifted);
        assert_eq!(picker.seconds() / 60, 8 * 60);
    }

    #[test]
    fn the_wheels_go_round() {
        let mut picker = Picker::new("T", 0);
        turn(&mut picker, 0, PITCH, 100);
        turn(&mut picker, 1, PITCH, 100);
        assert_eq!(picker.seconds() / 60, 23 * 60 + 59);
        turn(&mut picker, 0, -PITCH, 100);
        turn(&mut picker, 1, -PITCH, 100);
        assert_eq!(picker.seconds() / 60, 0);
    }

    #[test]
    fn a_tap_above_or_below_the_middle_steps_by_one() {
        let mut picker = Picker::new("T", 6 * 60 + 15);
        let hours = picker.wheel_rect(0);
        let (x, top) = (hours.center().x, hours.top_left.y);
        assert_eq!(picker.tap(x, top + 5), Outcome::Stepped);
        assert_eq!(picker.seconds() / 60, 5 * 60 + 15);
        assert_eq!(picker.tap(x, top + 3 * PITCH - 5), Outcome::Stepped);
        assert_eq!(picker.tap(x, top + 3 * PITCH - 5), Outcome::Stepped);
        assert_eq!(picker.seconds() / 60, 7 * 60 + 15);
        // The middle row itself does nothing.
        assert_eq!(picker.tap(x, top + PITCH + PITCH / 2), Outcome::Nothing);
    }

    #[test]
    fn the_buttons_give_the_time_back_or_not() {
        let mut picker = Picker::new("T", 22 * 60);
        let (cancel, save) = (button_rect(0).center(), button_rect(1).center());
        assert_eq!(picker.tap(cancel.x, cancel.y), Outcome::Cancel);
        assert_eq!(picker.tap(save.x, save.y), Outcome::Save(22 * 3600));
        // A finger that comes down beside the wheels takes hold of nothing.
        assert!(!picker.touch(Some((save.x, save.y)), 0));
        assert!(!picker.touch(Some((save.x, save.y + 60)), 20) && !picker.touch(None, 40));
        assert_eq!(picker.seconds() / 60, 22 * 60);
    }

    #[test]
    fn everything_is_on_the_glass() {
        let (two, three) = (Picker::new("T", 0), Picker::with_seconds("T", 0));
        let wheels = [two.wheel_rect(0), two.wheel_rect(1), three.wheel_rect(0), three.wheel_rect(1), three.wheel_rect(2), wheels_rect()];
        for r in wheels.into_iter().chain([button_rect(0), button_rect(1)]) {
            let (x0, y0) = (r.top_left.x, r.top_left.y);
            let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "{r:?}");
            }
        }
    }

    #[test]
    fn three_wheels_set_seconds_too() {
        let mut picker = Picker::with_seconds("T", 25 * 60 + 30);
        assert_eq!(picker.seconds(), 25 * 60 + 30);
        turn(&mut picker, 2, -2 * PITCH, 100);
        turn(&mut picker, 0, -PITCH, 100);
        assert_eq!(picker.seconds(), 3600 + 25 * 60 + 32);
        // With two wheels there are no seconds, whatever was asked for.
        let picker = Picker::new("T", 61);
        assert_eq!(picker.seconds(), 3660);
    }

    /// What is drawn again when a wheel turns covers every wheel.
    #[test]
    fn a_turn_repaints_every_wheel() {
        let all = wheels_rect();
        for (picker, wheels) in [(Picker::new("T", 0), 2), (Picker::with_seconds("T", 0), 3)] {
            for n in 0..wheels {
                assert_eq!(picker.wheel_rect(n).intersection(&all), picker.wheel_rect(n));
            }
        }
    }
}

#[cfg(test)]
mod apollo_messages {
    use crate::ui::screens::compass::{follow, name, whole_degrees};
    use crate::drivers::apollo_messages::{compass, heart_monitor, heart_rate, off_wrist_timeout, COMPASS, DAILY, HEART};
    use crate::logic::readings::{Day, Readings};

    #[test]
    fn the_off_wrist_timeout_in_minutes() {
        // Field 1 = 0 is left out: the setting, not the notification.
        assert_eq!(off_wrist_timeout(10).as_bytes(), &[0x10, 10]);
    }

    /// The summary of the day's activity as it arrived on the watch
    /// (2026-11-24, 12 s after a start): time, 42, and 180 bytes that
    /// begin with the step count.
    #[test]
    fn the_step_count_is_the_first_four_bytes_of_the_summary() {
        let mut payload = vec![0x08, 0xd9, 0xcd, 0x94, 0xd8, 0x06, 0x10, 0x2a, 0x1a, 0xb4, 0x01];
        let mut bytes = [0u8; 180];
        let mut readings = Readings::default();
        readings.update(DAILY, &[payload.clone(), bytes.to_vec()].concat());
        assert_eq!(readings.steps, Some(0));
        bytes[..4].copy_from_slice(&8_412u32.to_le_bytes());
        payload.extend_from_slice(&bytes);
        readings.update(DAILY, &payload);
        assert_eq!(readings.steps, Some(8_412));
        // A summary cut short changes nothing.
        readings.update(DAILY, &[0x1a, 0x02, 0x01, 0x02]);
        assert_eq!(readings.steps, Some(8_412));
    }

    /// The messages byte for byte: a field is its number times eight
    /// and then its value; fields that are zero are left out.
    #[test]
    fn heart_monitoring_is_sent_as_read() {
        // None: what the stock app sends at its start.
        assert_eq!(heart_monitor(0, 10, None).as_bytes(), [0x18, 40, 0x20, 100, 0x38, 1]);
        // Periodic, results every 10 s.
        assert_eq!(heart_monitor(1, 10, None).as_bytes(), [0x08, 1, 0x18, 40, 0x20, 100, 0x38, 10, 0x40, 1]);
        assert_eq!(heart_monitor(2, 10, None).as_bytes(), [0x08, 1, 0x18, 40, 0x20, 100, 0x38, 10, 0x40, 2]);
        // With the warning for a high rate at rest: its switch in field
        // 2, its limit in field 4.
        assert_eq!(heart_monitor(2, 10, Some(130)).as_bytes(), [0x08, 1, 0x10, 1, 0x18, 40, 0x20, 130, 0x01, 0x38, 10, 0x40, 2]);
        assert_eq!(heart_monitor(0, 10, Some(100)).as_bytes(), [0x10, 1, 0x18, 40, 0x20, 100, 0x38, 1]);
        // A measurement by hand, as it has been sent all along.
        assert_eq!(heart_rate(true).as_bytes(), [0x08, 1, 0x18, 40, 0x38, 1, 0x40, 3]);
        assert_eq!(heart_rate(false).as_bytes(), [0x18, 40, 0x38, 1, 0x40, 3]);
    }

    #[test]
    fn only_a_valid_heart_rate_is_kept_as_the_latest() {
        let mut readings = Readings::default();
        // Field 2 beats, 4 quality, 8 what it is about, 25 (two bytes
        // of tag) status.
        let report = |bpm: u8, about: u8, status: u8| vec![0x10, bpm, 0x20, 6, 0x40, about, 0xc8, 0x01, status];
        readings.update(HEART, &report(0, 3, 0));
        assert_eq!((readings.heart_bpm, readings.heart_last), (Some(0), None));
        readings.update(HEART, &report(64, 3, 1));
        assert_eq!((readings.heart_bpm, readings.heart_last), (Some(64), Some(64)));
        // Not worn: the live value goes, the latest valid one stays.
        readings.update(HEART, &report(0, 3, 3));
        assert_eq!((readings.heart_bpm, readings.heart_last), (Some(0), Some(64)));
        // A stress or SpO2 report is not a heart rate.
        readings.update(HEART, &report(99, 1, 1));
        readings.update(HEART, &report(99, 2, 1));
        assert_eq!((readings.heart_bpm, readings.heart_last), (Some(0), Some(64)));
        // Nor is a value of low quality: as the watch sent it, the first
        // of a periodic measurement, 100 beats with quality 1.
        readings.update(HEART, &[0x10, 100, 0x20, 1, 0x40, 3, 0xc8, 0x01, 1]);
        assert_eq!((readings.heart_bpm, readings.heart_last), (Some(100), Some(64)));
        // Out of range is not kept either.
        readings.update(HEART, &report(30, 3, 1));
        assert_eq!(readings.heart_last, Some(64));
    }

    /// The compass page's two messages as the stock app sends them:
    /// sensor 0 (a zero, left out), on or off, and always the gap of
    /// 20 ms, without which "on" would set the gap to nothing.
    #[test]
    fn the_compass_switch_always_carries_its_gap() {
        assert_eq!(compass(true).as_bytes(), [0x10, 1, 0x18, 20]);
        assert_eq!(compass(false).as_bytes(), [0x18, 20]);
    }

    #[test]
    fn a_compass_report_is_taken_apart() {
        let mut readings = Readings::default();
        assert!(readings.compass.is_none());
        // The first report as the watch sent it (2026-11-26): the time,
        // then field 2 as a float (291.3 degrees) and three more floats.
        let payload = [0x08, 0xd7, 0xb6, 0xb3, 0xbf, 0xa1, 0x34, 0x15, 0x55, 0xa7, 0x91, 0x43, 0x25, 0x63, 0xd7, 0x0e, 0x3f, 0x2d, 0x35, 0x1a, 0xb6, 0x3f, 0x35, 0x98, 0x81, 0x16, 0x3f];
        readings.update(COMPASS, &payload);
        let c = readings.compass.unwrap();
        assert!((c.heading - 291.307).abs() < 0.01, "{}", c.heading);
        assert_eq!(c.accuracy, 0);
        assert!((c.other[0] - 0.558).abs() < 0.01 && (c.other[1] - 1.423).abs() < 0.01);
        assert_eq!((whole_degrees(c.heading), name(whole_degrees(c.heading))), (291, "WNW"));
        // The dial follows the heading the short way round, a part of
        // the way at a time, and arrives.
        assert_eq!(follow(10.0, 20.0, 300), 20.0);
        assert!((follow(10.0, 20.0, 150) - 15.0).abs() < 0.01);
        assert!((follow(350.0, 10.0, 150) - 0.0).abs() < 0.01);
        assert!((follow(10.0, 350.0, 150) - 0.0).abs() < 0.01 || (follow(10.0, 350.0, 150) - 360.0).abs() < 0.01);
        assert!((follow(5.0, 355.0, 75) - 2.5).abs() < 0.01);
        assert!((0.0..360.0).contains(&follow(359.9, 0.2, 290)));
        // A report without a heading leaves the last one standing.
        readings.update(COMPASS, &[0x18, 3]);
        assert_eq!(readings.compass, Some(c));
        // The names, each for 22.5 degrees around its direction.
        for (at, expected) in [(0, "N"), (11, "N"), (12, "NNE"), (45, "NE"), (90, "E"), (180, "S"), (270, "W"), (348, "NNW"), (349, "N"), (359, "N")] {
            assert_eq!(name(at), expected, "{at} degrees");
        }
    }

    /// A summary as the watch sent it on a working day at 16:18.
    #[test]
    fn the_day_is_taken_apart() {
        let mut bytes = [0u8; 180];
        let sent = [0x44, 0x0d, 0, 0, 0x0c, 0, 0xc9, 0, 0xc0, 0xf3, 0x01, 0, 0xd6, 0x09, 0, 0, 0x02, 0, 0xff, 0xff, 0xff, 0x01, 0x36, 0, 0, 0];
        bytes[..sent.len()].copy_from_slice(&sent);
        let day = Day::parse(&bytes).unwrap();
        assert_eq!((day.steps, day.exercise_minutes, day.calories, day.distance_m, day.floors), (3396, 12, 201, 2518, 2));
        // Hours 6 to 9 and 12 to 16 had steps in them.
        assert_eq!(day.active_hours, 0x1F3C0);
        assert_eq!((6..=9).chain(12..=16).fold(0, |mask, hour| mask | 1 << hour), day.active_hours);
        assert_eq!(day.stress, None);
        assert_eq!(day.heart_zones, [54, 0, 0, 0, 0]);
        assert_eq!(Day::parse(&bytes[..41]), None);
        // Through the report as a whole.
        let mut readings = Readings::default();
        readings.update(DAILY, &[&[0x1a, 0xb4, 0x01][..], &bytes[..]].concat());
        assert_eq!((readings.steps, readings.day), (Some(3396), Some(day)));
    }
}

#[cfg(test)]
mod body {
    use crate::ui::dialogs::picker::{button_rect, Outcome, Picker};
    use crate::logic::settings::{Body, Settings, Tap, FILE_SIZE};
    use crate::drivers::apollo::messages;

    #[test]
    fn the_message_is_the_stock_apps() {
        // Field 1 a byte, 2 the age, 3 and 4 numbers with a fraction.
        let mut expected = vec![0x08, 1, 0x10, 42, 0x1D];
        expected.extend(82.0f32.to_le_bytes());
        expected.push(0x25);
        expected.extend(181.0f32.to_le_bytes());
        assert_eq!(messages::body(true, 42, 82, 181).as_bytes(), &expected[..]);
        // What is not set is left out, for the Apollo to take its own.
        assert_eq!(messages::body(false, 0, 0, 175).as_bytes(), &[&[0x25][..], &175.0f32.to_le_bytes()[..]].concat()[..]);
        assert!(messages::body(false, 0, 0, 0).as_bytes().is_empty());
    }

    #[test]
    fn the_age_follows_the_year() {
        let body = Body { born: Some(1984), ..Body::NOT_SET };
        assert_eq!(body.age(2026), Some(42));
        assert_eq!(body.age(2027), Some(43));
        // A clock that is behind the year of birth gives no age of 0.
        assert_eq!(body.age(1980), Some(1));
        assert_eq!(Body::NOT_SET.age(2026), None);
    }

    #[test]
    fn the_body_stays_out_of_what_is_printed() {
        let body = Body { male: Some(true), born: Some(1984), weight_kg: Some(82), height_cm: Some(181) };
        let settings = Settings { body, ..Settings::START };
        let whole = format!("{:?}", settings);
        assert!(whole.ends_with("body: Body(set) }"), "{whole}");
        let printed = format!("{:?} {:?}", body, Tap::Body(body));
        for secret in ["1984", "82", "181", "male", "true"] {
            assert!(!printed.contains(secret), "{printed}");
        }
        assert!(printed.contains("Body(set)"));
        assert!(format!("{:?}", Settings::START).contains("Body(not set)"));
    }

    #[test]
    fn the_largest_file_fits() {
        use crate::ui::screens::launcher::App;
        let settings = Settings {
            brightness: Some(3),
            display_off_s: 60,
            quiet: true,
            move_reminder: true,
            step_goal: 15_000,
            recent: [App::named("SETTINGS"), App::named("ACTIVITY"), App::named("COMPASS")],
            body: Body { male: Some(false), born: Some(2020), weight_kg: Some(250), height_cm: Some(230) },
            ..Settings::START
        };
        let mut text = [0u8; FILE_SIZE];
        let len = settings.text(&mut text);
        assert!(len + 32 < FILE_SIZE, "{len}");
        assert_eq!(Settings::parse(&text[..len]), settings);
    }

    #[test]
    fn female_and_male_take_turns() {
        let start = Settings::START;
        let once = start.after(Tap::NextSex);
        assert_eq!(once.body.male, Some(true));
        assert_eq!(once.after(Tap::NextSex).body.male, Some(false));
        assert_eq!(once.after(Tap::NextSex).after(Tap::NextSex).body.male, Some(true));
    }

    #[test]
    fn a_number_is_set_on_one_wheel() {
        let save = button_rect(1).center();
        let mut picker = Picker::number("WEIGHT", 30, 250, 70, "KG");
        assert_eq!(picker.tap(save.x, save.y), Outcome::Save(70));
        // A tap below the middle row brings the next number up, one above the one before.
        let wheel = picker.wheel_rect(0);
        let (x, top) = (wheel.center().x, wheel.top_left.y);
        assert_eq!(picker.tap(x, top + 150), Outcome::Stepped);
        assert_eq!(picker.tap(save.x, save.y), Outcome::Save(71));
        assert_eq!(picker.tap(x, top + 10), Outcome::Stepped);
        assert_eq!(picker.tap(x, top + 10), Outcome::Stepped);
        assert_eq!(picker.tap(save.x, save.y), Outcome::Save(69));
        // Past the least comes the most, as the hours go round.
        let mut picker = Picker::number("BORN IN", 1920, 2020, 1920, "");
        assert_eq!(picker.tap(x, top + 10), Outcome::Stepped);
        assert_eq!(picker.tap(save.x, save.y), Outcome::Save(2020));
        // A value outside is brought inside.
        assert_eq!(Picker::number("HEIGHT", 100, 230, 20, "CM").tap(save.x, save.y), Outcome::Save(100));
    }
}

#[cfg(test)]
mod days {
    use crate::ui::screens::activity::past_rect;
    use crate::ui::theme::{C, SIZE};
    use crate::logic::days::{fetch_due, Date, History, Total, FILE_SIZE, KEPT};

    fn date(day: u8) -> Date {
        // November 2026: the 1st is a Sunday.
        Date { year: 2026, month: 11, day, weekday: (day + 5) % 7 + 1 }
    }

    fn total(day: u8, steps: u32) -> Total {
        Total { date: date(day), steps, distance_m: steps * 7 / 10, energy: (steps / 30) as u16, floors: 3, exercise_minutes: 12 }
    }

    const NOON: u16 = 12 * 60;

    #[test]
    fn a_day_keeps_its_highest_count() {
        let mut history = History::new();
        assert!(history.note(total(30, 100), NOON));
        assert!(history.note(total(30, 2_000), NOON));
        // The same again changes nothing.
        assert!(!history.note(total(30, 2_000), NOON));
        // A lower count (the Apollo already at the next day, or started afresh) is not taken.
        assert!(!history.note(total(30, 4), 24 * 60 - 1));
        // Nothing in a day's first two minutes: it may be the day before's.
        let mut next = History::new();
        assert!(!next.note(total(30, 9_000), 0));
        assert!(!next.note(total(30, 9_000), 1));
        assert!(next.note(total(30, 12), 2));
    }

    #[test]
    fn seven_days_before_today_the_latest_last() {
        let mut history = History::new();
        for day in 10..=30 {
            assert!(history.note(total(day, day as u32 * 100), NOON));
        }
        let past = history.before(date(30));
        let days: Vec<_> = past.iter().map(|day| day.map(|day| (day.date.day, day.steps))).collect();
        assert_eq!(days, (23..=29).map(|day| Some((day, day as u32 * 100))).collect::<Vec<_>>());
        // With fewer days kept they stand at the right.
        let mut few = History::new();
        few.note(total(28, 5), NOON);
        few.note(total(29, 6), NOON);
        few.note(total(30, 7), NOON);
        let past = few.before(date(30));
        assert!(past[..5].iter().all(Option::is_none));
        assert_eq!((past[5].unwrap().date.day, past[6].unwrap().date.day), (28, 29));
        // A day that comes late finds its place; one older than all kept is left out.
        let mut history = History::new();
        for day in [20, 22, 23, 24, 25, 26, 27, 28] {
            history.note(total(day, 1), NOON);
        }
        assert!(!history.note(total(19, 1), NOON));
        assert!(history.note(total(21, 1), NOON));
        assert_eq!(history.before(date(29)).map(|day| day.unwrap().date.day), [22, 23, 24, 25, 26, 27, 28]);
        assert_eq!(history.before(date(22)).iter().flatten().map(|day| day.date.day).collect::<Vec<_>>(), [21]);
    }

    #[test]
    fn the_file_gives_the_days_back() {
        let mut history = History::new();
        for day in 22..=30 {
            history.note(Total { date: date(day), steps: 99_999, distance_m: 99_999, energy: 9_999, floors: 999, exercise_minutes: 999 }, NOON);
        }
        let mut text = [0u8; FILE_SIZE];
        let len = history.text(&mut text);
        assert!(len + 32 < FILE_SIZE, "{len}");
        assert_eq!(text[..len].iter().filter(|&&b| b == b'\n').count(), KEPT);
        assert_eq!(History::parse(&text[..len]), history);
        // Lines that cannot be read are left out.
        assert_eq!(History::parse(b"nothing\n2026-13-01 1 5 5 5 5 5\n2026-11-30 1 12 8 1 0 0\n2026-11-29 7 x\n").before(date(31)).iter().flatten().count(), 1);
    }

    #[test]
    fn the_last_count_is_asked_for_shortly_before_midnight() {
        assert!(!fetch_due(23 * 60 + 57, 59));
        assert!(fetch_due(23 * 60 + 58, 0));
        assert!(fetch_due(23 * 60 + 59, 39));
        assert!(!fetch_due(23 * 60 + 59, 40));
        assert!(!fetch_due(0, 0));
    }

    #[test]
    fn the_bars_stand_side_by_side_on_the_glass() {
        let mut right = 0;
        for n in 0..7 {
            for steps in [0, 5_000, 10_000, 50_000] {
                let r = past_rect(n, steps, 10_000);
                assert!(r.top_left.x > right);
                assert!(r.size.height >= 2 && r.size.height <= past_rect(n, 10_000, 10_000).size.height);
                let (x1, y1) = (r.top_left.x + r.size.width as i32 - 1, r.top_left.y + r.size.height as i32 - 1);
                for (x, y) in [(r.top_left.x, r.top_left.y), (x1, y1 + 28)] {
                    assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "{r:?}");
                }
            }
            right = past_rect(n, 0, 1).top_left.x + past_rect(n, 0, 1).size.width as i32 - 1;
        }
        assert_eq!(past_rect(0, 0, 1).top_left.x, SIZE - 1 - right);
    }
}

#[cfg(test)]
mod goal {
    use crate::drivers::apollo::messages;

    #[test]
    fn the_goal_goes_out_as_the_stock_apps_first_field() {
        // 10000 as a varint in field 1; the other goals, being off, are left out.
        assert_eq!(messages::daily_goals(10_000).as_bytes(), &[0x08, 0x90, 0x4E]);
        assert!(messages::daily_goals(0).as_bytes().is_empty());
    }

    #[test]
    fn a_goal_message_says_which_goal_and_the_count() {
        // Field 1 a time, field 2 the length 5, field 3 the goal and the count.
        let mut message = vec![0x08, 0x80, 0x01, 0x10, 5, 0x1A, 5, 1];
        message.extend(10_003.0f32.to_le_bytes());
        assert_eq!(messages::goal_reached(&message), Some((1, 10_003.0)));
        message[7] = 4;
        assert_eq!(messages::goal_reached(&message).map(|(goal, _)| goal), Some(4));
        // Too short, or without field 3: not read.
        assert_eq!(messages::goal_reached(&[0x1A, 2, 1, 0]), None);
        assert_eq!(messages::goal_reached(&[0x08, 1]), None);
    }
}

#[cfg(test)]
mod activity {
    use crate::ui::screens::activity::{hour_rect, Day, View};
    use crate::ui::theme::{C, SIZE};
    use crate::logic::font::Paint;
    use embedded_graphics::pixelcolor::Rgb565;
    use embedded_graphics::prelude::*;

    #[test]
    fn the_hours_stand_side_by_side_on_the_glass() {
        let mut right = 0;
        for h in 0..24 {
            for active in [false, true] {
                let r = hour_rect(h, active);
                assert!(r.top_left.x > right || active, "hour {h}");
                let (x1, y1) = (r.top_left.x + r.size.width as i32 - 1, r.top_left.y + r.size.height as i32 - 1);
                for (x, y) in [(r.top_left.x, r.top_left.y), (x1, y1)] {
                    assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "{r:?}");
                }
                // Tall or low, an hour stands on the same line.
                assert_eq!(y1, hour_rect(0, true).top_left.y + hour_rect(0, true).size.height as i32 - 1);
            }
            right = hour_rect(h, true).top_left.x + hour_rect(h, true).size.width as i32 - 1;
        }
        // The strip is in the middle.
        assert_eq!(hour_rect(0, true).top_left.x - 0, SIZE - 1 - right + 0);
    }

    /// A picture that only checks that nothing is drawn outside it.
    struct Glass;

    impl OriginDimensions for Glass {
        fn size(&self) -> Size {
            Size::new(SIZE as u32, SIZE as u32)
        }
    }

    impl DrawTarget for Glass {
        type Color = Rgb565;
        type Error = core::convert::Infallible;
        fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(&mut self, pixels: I) -> Result<(), Self::Error> {
            for Pixel(p, _) in pixels {
                assert!((0..SIZE).contains(&p.x) && (0..SIZE).contains(&p.y), "drawn outside the picture at {p:?}");
            }
            Ok(())
        }
    }

    impl Paint for Glass {}

    #[test]
    fn any_day_can_be_drawn() {
        let whole = crate::ui::theme::whole();
        for day in [None, Some(Day { steps: 0, distance_m: 0, energy: 0, floors: 0, exercise_minutes: 0, active_hours: 0 }), Some(Day { steps: u32::MAX, distance_m: u32::MAX, energy: u16::MAX, floors: u16::MAX, exercise_minutes: u16::MAX, active_hours: u32::MAX })] {
            for step_goal in [0, 6_000, 15_000] {
                let mut frame = Glass;
                for past in [[None; 7], [Some((7, u32::MAX)); 7], [Some((0, 0)); 7]] {
                    crate::ui::screens::activity::draw(&mut frame, &whole, &View { day, step_goal, past });
                }
            }
        }
    }
}

#[cfg(test)]
mod scaled_text {
    use crate::logic::font::{scaled, scaled_size, SCALED_MAX};
    use crate::logic::font_data::NW_TITLE;

    #[test]
    fn a_smaller_character_keeps_its_weight() {
        let (width, height) = (NW_TITLE.width as usize, NW_TITLE.height as usize);
        for character in b'A'..=b'Z' {
            let glyph = NW_TITLE.glyph(character).unwrap();
            let ink: u64 = glyph.iter().map(|&c| c as u64).sum();
            let mut small = [0u8; SCALED_MAX];
            // Its own size: the same bitmap.
            assert_eq!(scaled(glyph, width, height, 256, &mut small), (width, height));
            assert_eq!(&small[..width * height], glyph);
            for scale in [250, 200, 176, 136, 120] {
                let (w, h) = scaled(glyph, width, height, scale, &mut small);
                assert_eq!((w, h), scaled_size(width, height, scale));
                assert!(w <= width && h <= height);
                // The ink shrinks with the area, give or take a quarter (thin
                // strokes come out a little heavier).
                let got: u64 = small[..w * h].iter().map(|&c| c as u64).sum();
                let want = ink * scale as u64 * scale as u64 / 65536;
                assert!(got <= want + want / 4 + 8 && got + want / 4 + (w * h) as u64 >= want, "{} at {scale}: {got} for {want}", character as char);
            }
        }
    }
}

#[cfg(test)]
mod launcher {
    use crate::ui::screens::launcher::{App, Launcher, APPS, UNIT};
    use crate::ui::theme::{C, SIZE};

    /// Drag the list by `dy` (up is negative), slowly, let go and wait
    /// until it has come to rest.
    fn drag(launcher: &mut Launcher, dy: i32) {
        launcher.touch(Some((C, C)), 0);
        for i in 1..=10 {
            launcher.touch(Some((C, C + dy * i / 10)), i as u64 * 100);
        }
        launcher.touch(None, 1001);
        for i in 0..200 {
            launcher.tick(1100 + i * 16);
        }
    }

    fn mid_y(rect: embedded_graphics::primitives::Rectangle) -> i32 {
        rect.top_left.y + rect.size.height as i32 / 2
    }

    fn middle(launcher: &Launcher) -> Option<App> {
        launcher.tap(C + 60, C)
    }

    #[test]
    fn the_apps_stand_by_name() {
        let names: Vec<_> = APPS.iter().map(|app| app.name()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        for app in APPS {
            assert_eq!(App::named(app.name()), Some(app));
        }
    }

    #[test]
    fn a_tap_on_a_row_opens_its_app() {
        let launcher = Launcher::new([None; 3]);
        // Nothing opened yet: no shelf, the first app is in the middle.
        assert_eq!(middle(&launcher), Some(APPS[0]));
        assert_eq!(launcher.shelf_rect(0), None);
        // The rows in sight below it open theirs.
        for app in [APPS[1], APPS[2]] {
            let at = launcher.row_rect(app).unwrap().center();
            assert_eq!(launcher.tap(at.x, at.y), Some(app));
            assert_eq!(launcher.tap(at.x + 150, at.y), Some(app));
        }
        // Above the first row there is nothing.
        assert_eq!(launcher.tap(C, C - 100), None);
        assert_eq!(launcher.row_rect(APPS[5]), None);
    }

    #[test]
    fn the_list_follows_the_finger_rests_on_a_row_and_stops_at_its_ends() {
        let mut launcher = Launcher::new([None; 3]);
        drag(&mut launcher, -2 * UNIT);
        assert_eq!(middle(&launcher), Some(APPS[2]));
        // Let go between two rows: it goes on to the nearer one.
        drag(&mut launcher, -(UNIT + 20));
        assert_eq!(middle(&launcher), Some(APPS[3]));
        assert_eq!(mid_y(launcher.row_rect(APPS[3]).unwrap()), C);
        drag(&mut launcher, 40);
        assert_eq!(mid_y(launcher.row_rect(APPS[2]).unwrap()), C);
        // The ends: the last app, and the first, in the middle.
        for _ in 0..5 {
            drag(&mut launcher, -200);
        }
        assert_eq!(middle(&launcher), Some(APPS[APPS.len() - 1]));
        for _ in 0..5 {
            drag(&mut launcher, 200);
        }
        assert_eq!(middle(&launcher), Some(APPS[0]));
        // A finger that turns out to pull the page away: the list goes back.
        launcher.touch(Some((C, C)), 0);
        launcher.touch(Some((C + 40, C - 30)), 50);
        assert!(launcher.let_go());
        assert_eq!(middle(&launcher), Some(APPS[0]));
    }

    #[test]
    fn the_shelf_holds_the_three_opened_last() {
        let mut launcher = Launcher::new([None; 3]);
        drag(&mut launcher, -3 * UNIT);
        assert_eq!(middle(&launcher), Some(APPS[3]));
        // The first app opened brings the shelf; the list stays put.
        assert!(launcher.opened(APPS[3]));
        assert_eq!(middle(&launcher), Some(APPS[3]));
        assert_eq!(launcher.recent(), [Some(APPS[3]), None, None]);
        // Opened again: nothing changes.
        assert!(!launcher.opened(APPS[3]));
        assert!(launcher.opened(APPS[0]));
        assert!(launcher.opened(APPS[7]));
        assert_eq!(launcher.recent(), [Some(APPS[7]), Some(APPS[0]), Some(APPS[3])]);
        // One that stands there keeps its place; another pushes the oldest out.
        assert!(!launcher.opened(APPS[0]));
        assert_eq!(launcher.recent(), [Some(APPS[7]), Some(APPS[0]), Some(APPS[3])]);
        assert!(launcher.opened(APPS[5]));
        assert_eq!(launcher.recent(), [Some(APPS[5]), Some(APPS[7]), Some(APPS[0])]);
        // The shelf is the row above the first app; its tiles open theirs.
        for _ in 0..5 {
            drag(&mut launcher, 200);
        }
        for (k, app) in [APPS[5], APPS[7], APPS[0]].into_iter().enumerate() {
            let tile = launcher.shelf_rect(k).unwrap();
            assert_eq!(mid_y(tile), C);
            assert_eq!(launcher.tap(tile.center().x, C), Some(app));
        }
        // An app on the shelf still stands in the list.
        let at = launcher.row_rect(APPS[0]).unwrap().center();
        assert_eq!(launcher.tap(at.x, at.y), Some(APPS[0]));
    }

    #[test]
    fn the_rows_keep_on_the_glass() {
        let mut launcher = Launcher::new([Some(APPS[1]), Some(APPS[2]), Some(APPS[3])]);
        for moved in 0..(APPS.len() as i32 * UNIT) {
            launcher.touch(Some((C, C)), 0);
            launcher.touch(Some((C, C - 20)), 1);
            launcher.touch(Some((C, C - 20 - 1)), 2);
            launcher.touch(None, 2000);
            let _ = moved;
            let rects = APPS.iter().filter_map(|&app| launcher.row_rect(app)).chain((0..3).filter_map(|k| launcher.shelf_rect(k)));
            for r in rects {
                let (x0, y0) = (r.top_left.x, r.top_left.y);
                let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
                for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                    assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "{r:?}");
                }
            }
        }
    }
}

#[cfg(test)]
mod menu {
    use crate::ui::screens::settings::{longest, tap_at, window, Hit, Row, ROW, ROWS};
    use crate::ui::widgets::scroll::Scroll;
    use crate::logic::settings::Tap;
    use crate::ui::theme::{C, SIZE};

    /// Drag the list by `dy` (up is negative) in ten steps of `step_ms`
    /// and let go. Returns when the finger lifted.
    fn drag(scroll: &mut Scroll, dy: i32, step_ms: u64) -> u64 {
        let at = window().center();
        scroll.touch(Some((at.x, at.y)), 0);
        for i in 1..=10 {
            scroll.touch(Some((at.x, at.y + dy * i / 10)), i as u64 * step_ms);
        }
        scroll.touch(None, 10 * step_ms + 1);
        10 * step_ms + 1
    }

    #[test]
    fn the_list_is_longer_than_its_window_and_on_the_glass() {
        assert!(longest() > 0, "nothing to scroll: the scrolling is not exercised");
        let r = window();
        let (x0, y0) = (r.top_left.x, r.top_left.y);
        let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "{r:?}");
        }
    }

    #[test]
    fn the_list_follows_the_finger_and_stops_at_its_ends() {
        let mut scroll = Scroll::new(window(), longest(), 0);
        // Slowly up by 40 pixels: the list is 40 further on.
        drag(&mut scroll, -40, 100);
        assert_eq!(scroll.moved(), 40);
        // Down by far more than there is: back at the top, not beyond.
        drag(&mut scroll, 300, 100);
        assert_eq!(scroll.moved(), 0);
        drag(&mut scroll, -1000, 100);
        assert_eq!(scroll.moved(), longest());
    }

    #[test]
    fn a_tap_does_not_nudge_the_list() {
        let mut scroll = Scroll::new(window(), longest(), 0);
        drag(&mut scroll, -40, 100);
        drag(&mut scroll, -8, 5);
        assert_eq!(scroll.moved(), 40);
        assert!(!scroll.tick(2000));
    }

    #[test]
    fn a_flick_runs_on_and_comes_to_rest() {
        let mut scroll = Scroll::new(window(), longest(), 0);
        // 30 pixels up in 50 ms.
        let lifted = drag(&mut scroll, -30, 5);
        let at_lift = scroll.moved();
        let mut moves = 0;
        for ms in (lifted..lifted + 3000).step_by(16) {
            moves += scroll.tick(ms) as u32;
        }
        assert!(scroll.moved() > at_lift, "the list does not run on");
        assert!(moves > 3);
        assert!(!scroll.tick(lifted + 4000), "the list does not come to rest");
        assert!(scroll.moved() <= longest());
    }

    #[test]
    fn a_tap_lands_on_the_row_under_it_wherever_the_list_stands() {
        let r = window();
        let (left, right) = (r.top_left.x + 20, r.top_left.x + r.size.width as i32 - 20);
        for moved in [0, 30, longest()] {
            for (n, &row) in ROWS.iter().enumerate() {
                let y = r.top_left.y + n as i32 * ROW - moved + ROW / 2;
                let hit = tap_at(left, y, moved);
                if y < r.top_left.y || y >= r.top_left.y + r.size.height as i32 {
                    assert_eq!(hit, None, "row {n} is out of the window");
                    continue;
                }
                let expected = match row {
                    Row::Quick => Some(Hit::Quick),
                    Row::Pair => Some(Hit::Pair),
                    Row::Brightness => Some(Hit::Setting(Tap::NextBrightness)),
                    Row::DisplayOff => Some(Hit::Setting(Tap::NextDisplayOff)),
                    Row::StepGoal => Some(Hit::Setting(Tap::NextStepGoal)),
                    Row::Sex => Some(Hit::Setting(Tap::NextSex)),
                    Row::Born => Some(Hit::Setting(Tap::PickBorn)),
                    Row::Weight => Some(Hit::Setting(Tap::PickWeight)),
                    Row::Height => Some(Hit::Setting(Tap::PickHeight)),
                    Row::HeartMonitor => Some(Hit::Setting(Tap::NextHeartMonitor)),
                    Row::HeartAlert => Some(Hit::Setting(Tap::NextHeartAlert)),
                    Row::Volume => Some(Hit::Setting(Tap::NextVolume)),
                    Row::Quiet => Some(Hit::Setting(Tap::PickQuietTime)),
                    Row::MoveAlert => Some(Hit::Setting(Tap::PickMoveTime)),
                    Row::RaiseToWake | Row::EventSounds => None,
                };
                assert_eq!(hit, expected, "row {n}, list moved {moved}");
                // On the switch, the rows that have one switch.
                let switched = match row {
                    Row::RaiseToWake => Some(Hit::Setting(Tap::RaiseToWake)),
                    Row::EventSounds => Some(Hit::Setting(Tap::EventSounds)),
                    Row::Quiet => Some(Hit::Setting(Tap::Quiet)),
                    Row::MoveAlert => Some(Hit::Setting(Tap::MoveReminder)),
                    _ => expected,
                };
                assert_eq!(tap_at(right, y, moved), switched, "row {n}, on the switch");
            }
        }
        // Above the window (the title) nothing is hit.
        assert_eq!(tap_at(C, 40, 0), None);
    }
}

#[cfg(test)]
mod wav {
    use crate::logic::audio::wav::{parse, Wav};

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// The heads of two of the watch's own sound files.
    #[test]
    fn the_watchs_files() {
        // sms.wav: a "fmt " chunk of 18 bytes, so the samples begin at 46.
        let sms = bytes("5249464626f0030057415645666d7420120000000100020044ac000010b102000400100000006461746100f003000000010001000100ffff0000");
        assert_eq!(parse(&sms), Some(Wav { channels: 2, rate: 44_100, bits: 16, data_at: 46, data_len: 0x3F000 }));
        // spkT.wav, the factory's test tone.
        let tone = bytes("524946461e16020057415645666d7420100000000100010080bb0000007701000200100064617461fa15020000000000");
        assert_eq!(parse(&tone), Some(Wav { channels: 1, rate: 48_000, bits: 16, data_at: 44, data_len: 0x215FA }));
    }

    /// As typing_sound.wav has it: a long "bext" chunk first, then
    /// "fmt ", a two-byte chunk of another name, then "data" at 864.
    #[test]
    fn chunks_before_the_samples_are_passed_over() {
        let mut file = b"RIFF\x00\x00\x00\x00WAVEbext".to_vec();
        file.extend_from_slice(&802u32.to_le_bytes());
        file.extend_from_slice(&[0x55; 802]);
        file.extend_from_slice(b"fmt \x10\x00\x00\x00\x01\x00\x02\x00\x44\xac\x00\x00\x10\xb1\x02\x00\x04\x00\x10\x00");
        file.extend_from_slice(b"Fake\x02\x00\x00\x00\x00\x00");
        file.extend_from_slice(b"data");
        file.extend_from_slice(&14936u32.to_le_bytes());
        file.extend_from_slice(&[0; 32]);
        assert_eq!(parse(&file), Some(Wav { channels: 2, rate: 44_100, bits: 16, data_at: 864, data_len: 14936 }));
        // With too little of the file at hand there is no answer.
        assert_eq!(parse(&file[..860]), None);
    }

    #[test]
    fn what_is_no_plain_wav_file_is_refused() {
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"RIFF\x00\x00\x00\x00AVI LIST"), None);
        assert_eq!(parse(&[0xFF; 64]), None);
        // A compressed kind (format 85, MP3) in a WAV wrapper.
        let mp3 = bytes("5249464600000000574156 45666d74201000000055000200".replace(' ', "").as_str());
        assert_eq!(parse(&[mp3, vec![0; 40]].concat()), None);
        // "data" before "fmt ".
        assert_eq!(parse(b"RIFF\x00\x00\x00\x00WAVEdata\x04\x00\x00\x00\x00\x00\x00\x00"), None);
        // A chunk whose length runs past everything.
        assert_eq!(parse(b"RIFF\x00\x00\x00\x00WAVEjunk\xff\xff\xff\xff\x00\x00"), None);
    }
}

#[cfg(test)]
mod sounds {
    use crate::logic::audio::sounds::{RECORD, SOUNDS};
    use crate::ui::screens::sounds::{row_rect, tap_at};
    use crate::ui::theme::{C, SIZE};

    #[test]
    fn a_tap_on_a_row_names_its_sound_and_the_rows_are_on_the_glass() {
        assert_eq!(RECORD, SOUNDS.len());
        for n in 0..=RECORD {
            let r = row_rect(n);
            let middle = r.center();
            assert_eq!(tap_at(middle.x, middle.y), Some(n));
            let (x0, y0) = (r.top_left.x, r.top_left.y);
            let (x1, y1) = (x0 + r.size.width as i32 - 1, y0 + r.size.height as i32 - 1);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                assert!((x - C).pow(2) + (y - C).pow(2) <= (SIZE / 2).pow(2), "row {n}: {r:?}");
            }
        }
        assert_eq!(tap_at(C, 40), None);
    }
}

#[cfg(test)]
mod transfer {
    use crate::ui::dialogs::confirm::{answer_at, no_rect, yes_rect};
    use crate::ui::overlays::transfer::{cancel_at, cancel_rect, question};
    use crate::logic::transfer::{holds_keys, size_text, Progress, Transfer, NAME_MAX};

    #[test]
    fn the_button_is_hit_in_its_middle_and_nowhere_near_the_top() {
        let middle = cancel_rect().center();
        assert!(cancel_at(middle.x, middle.y));
        assert!(!cancel_at(227, 100));
        let (yes, no) = (yes_rect().center(), no_rect().center());
        assert_eq!(answer_at(yes.x, yes.y), Some(true));
        assert_eq!(answer_at(no.x, no.y), Some(false));
        assert_eq!(answer_at(227, 100), None);
        // Every offer has its question, a transfer under way has none.
        let none = ([0u8; NAME_MAX], 0u8);
        for offer in [
            Transfer::Offered,
            Transfer::OfferedGet,
            Transfer::OfferedPut,
            Transfer::OfferedPairing,
            Transfer::OfferedMusic,
            Transfer::OfferedMusicDelete,
            Transfer::OfferedKeys,
            Transfer::OfferedList,
            Transfer::OfferedStock,
            Transfer::OfferedTest,
            Transfer::OfferedTime,
        ] {
            assert!(offer.is_offer() && question(offer, 0, none).is_some());
        }
        for running in [Transfer::Receiving, Transfer::ReceivingMusic, Transfer::Sending, Transfer::Waiting] {
            assert!(!running.is_offer() && question(running, 0, none).is_none());
        }
        // Only a pairing's question carries a number to compare.
        assert_eq!(question(Transfer::OfferedPairing, 482_913, none).and_then(|q| q.number), Some(482_913));
        assert_eq!(question(Transfer::Offered, 482_913, none).and_then(|q| q.number), None);
        // Only a file's question carries a name, and only the keys'
        // has its yes drawn as a warning.
        let mut name = none;
        name.0[..14].copy_from_slice(b"3:log/rust.log");
        name.1 = 14;
        assert_eq!(question(Transfer::OfferedGet, 0, name).map(|q| (q.name, q.danger)), Some((name, false)));
        assert_eq!(question(Transfer::OfferedKeys, 0, name).map(|q| (q.name, q.danger)), Some((name, true)));
        assert_eq!(question(Transfer::OfferedStock, 0, name).map(|q| q.name), Some(none));
        // No question's lines are wider than the display's middle.
        for offer in [Transfer::OfferedKeys, Transfer::OfferedList, Transfer::OfferedStock, Transfer::OfferedTest, Transfer::OfferedTime, Transfer::OfferedGet] {
            let q = question(offer, 0, none).unwrap();
            assert!(q.detail.iter().all(|line| line.len() <= NAME_MAX), "{:?}", offer);
        }
    }

    #[test]
    fn the_files_with_the_keys_are_told_by_their_names() {
        // The stock firmware's pairing file and the second copy,
        // however the path is spelt.
        for keys in ["2:bluethooth_pair.cfg", "2:BLUETHOOTH_PAIR.CFG", "2:/bluethooth_pair.cfg", "2:BLUETH~1.CFG", "3:log/PAIRS.BAK", "3:LOG/pairs.bak", "3:log\\PAIRS.BAK", "0:x/Bluethooth_pair.cfg"] {
            assert!(holds_keys(keys), "{}", keys);
        }
        for other in ["3:log/rust.log", "3:log/rust.old", "3:log/RUST.DAY", "1:ota/stm32/stm32_app.bin", "2:pair.cfg", "3:pairs/rust.log", "", "3:"] {
            assert!(!holds_keys(other), "{}", other);
        }
    }

    #[test]
    fn a_transfer_says_how_far_it_is_and_a_question_keeps_its_name() {
        let receiving = Progress::begun(Transfer::Receiving);
        assert_eq!((receiving.what, receiving.percent), (Transfer::Receiving, 0));
        assert_eq!(receiving.at(335_000, 670_000).percent, 50);
        // Nothing to send counts as through.
        assert_eq!(Progress::begun(Transfer::Sending).at(10, 0).percent, 100);
        // A file's name is kept with its question, cut to what is
        // shown; a question without a file has none.
        let (name, length) = Progress::named(Transfer::OfferedGet, b"3:log/rust.log").name();
        assert_eq!(&name[..length as usize], b"3:log/rust.log");
        assert_eq!(Progress::named(Transfer::OfferedGet, &[b'a'; 60]).name().1 as usize, NAME_MAX);
        assert_eq!(Progress::begun(Transfer::Offered).name().1, 0);
        assert_eq!(Progress::pairing(482_913).number, 482_913);
        assert_eq!(Progress::pairing(482_913).what, Transfer::OfferedPairing);
    }

    #[test]
    fn a_size_is_said_in_the_largest_unit_that_fits() {
        assert_eq!(size_text(0).as_str(), "0 B");
        assert_eq!(size_text(1023).as_str(), "1023 B");
        assert_eq!(size_text(1024).as_str(), "1 KB");
        assert_eq!(size_text(507_484).as_str(), "495 KB");
        assert_eq!(size_text(1_048_575).as_str(), "1023 KB");
        assert_eq!(size_text(1_048_576).as_str(), "1.0 MB");
        assert_eq!(size_text(3_406_505).as_str(), "3.2 MB");
        assert_eq!(size_text(u32::MAX).as_str(), "4095.9 MB");
        assert_eq!(Progress::sized(Transfer::Receiving, 507_484).bytes, 507_484);
        assert_eq!(Progress::sized(Transfer::Receiving, 507_484).at(1, 2).bytes, 507_484);
        assert_eq!(Progress::begun(Transfer::Receiving).bytes, 0);
    }
}

#[cfg(test)]
mod gps {
    use crate::ui::screens::gps::degrees;
    use crate::drivers::apollo::messages::{gps, gps_time};
    use crate::logic::readings::Gps;

    fn varint(field: u8, mut value: u64, into: &mut Vec<u8>) {
        into.push(field << 3);
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            into.push(if value == 0 { byte } else { byte | 0x80 });
            if value == 0 {
                break;
            }
        }
    }

    fn double(field: u8, value: f64, into: &mut Vec<u8>) {
        into.push(field << 3 | 1);
        into.extend_from_slice(&value.to_le_bytes());
    }

    fn bytes(field: u8, value: &[u8], into: &mut Vec<u8>) {
        into.push(field << 3 | 2);
        into.push(value.len() as u8);
        into.extend_from_slice(value);
    }

    /// The switch as the stock app sends it: sensor 4, on, a gap of
    /// 1000; off without the "on" field; and never a sub-command.
    #[test]
    fn the_switch_is_the_stock_apps() {
        assert_eq!(gps(true).as_bytes(), [0x08, 4, 0x10, 1, 0x18, 0xE8, 0x07]);
        assert_eq!(gps(false).as_bytes(), [0x08, 4, 0x18, 0xE8, 0x07]);
        assert!(gps_time().as_bytes().is_empty());
    }

    #[test]
    fn a_report_without_a_position_has_its_satellites_strongest_first() {
        let mut report = Vec::new();
        varint(5, 5, &mut report);
        let mut ids = [0u8; 40];
        let mut signals = [0u8; 40];
        ids[..5].copy_from_slice(&[3, 17, 22, 31, 8]);
        signals[..5].copy_from_slice(&[21, 38, 0, 44, 30]);
        // Beyond the count stands what was there before: not looked at.
        ids[5] = 99;
        signals[5] = 50;
        bytes(6, &ids, &mut report);
        bytes(7, &signals, &mut report);
        varint(12, 0xFF, &mut report);
        let g = Gps::parse(&report);
        assert!(!g.fix);
        assert_eq!((g.in_view, g.used), (5, 0));
        assert_eq!(&g.strongest[..5], &[[31, 44], [17, 38], [8, 30], [3, 21], [0, 0]]);
        assert_eq!(Gps::parse(&[]), Gps::default());
    }

    #[test]
    fn a_position_is_one_with_quality_and_a_time_to_it() {
        let mut report = Vec::new();
        varint(1, 1_795_000_000, &mut report);
        double(2, -0.1276, &mut report);
        double(3, 51.5072, &mut report);
        varint(4, 9, &mut report);
        varint(10, 48_200, &mut report);
        varint(12, 1, &mut report);
        double(14, 4.26, &mut report);
        let g = Gps::parse(&report);
        assert!(g.fix);
        assert_eq!((g.lat_e7, g.lon_e7), (515_072_000, -1_276_000));
        assert_eq!((g.used, g.ttff_ms, g.speed_dmh, g.utc), (9, 48_200, 42, 1_795_000_000));
        // Quality without a time to the first position is none yet.
        let mut early = Vec::new();
        varint(12, 1, &mut early);
        assert!(!Gps::parse(&early).fix);
        // What is no number of degrees is left at nothing.
        let mut odd = Vec::new();
        double(3, f64::NAN, &mut odd);
        double(2, 400.0, &mut odd);
        assert_eq!((Gps::parse(&odd).lat_e7, Gps::parse(&odd).lon_e7), (0, 0));
    }

    #[test]
    fn degrees_are_written_to_five_places() {
        let mut text = String::new();
        degrees(515_072_000, 'N', 'S', &mut text);
        assert_eq!(text, "51.50720 N");
        text.clear();
        degrees(-1_276_000, 'E', 'W', &mut text);
        assert_eq!(text, "0.12760 W");
    }
}

/// `logic::bluetooth::pair_table`: the table of paired devices. Made-up devices
/// throughout.
#[cfg(test)]
mod pair_table {
    use crate::logic::bluetooth::pair_table::*;

    fn made(id: u16, last: u8) -> [u8; RECORD_LEN] {
        let mut r = [0x5A; RECORD_LEN];
        r[..2].copy_from_slice(&id.to_le_bytes());
        r[2..8].copy_from_slice(&[0x02, 0x00, 0x00, 0x00, 0x00, last]);
        r
    }

    /// A table as found on the watch: something in the phone's slot, and
    /// one device twice under one id in slots 1 and 2.
    fn found() -> Table {
        let mut t = [0u8; FILE_LEN];
        for (n, id, last, kind) in [(0, 0x10, 1, 0), (1, 0x11, 2, 2), (2, 0x11, 2, 2)] {
            t[n * SLOT_LEN..n * SLOT_LEN + RECORD_LEN].copy_from_slice(&made(id, last));
            t[n * SLOT_LEN + 0xAD] = kind;
        }
        t
    }

    #[test]
    fn the_table_is_the_stock_files_size() {
        assert_eq!(FILE_LEN, 1575);
        assert_eq!(entries(&found()).count(), 3);
        assert_eq!(entry(&found(), 2).map(|e| (e.id, e.kind, e.address[5])), Some((0x11, 2, 2)));
        assert_eq!(entry(&found(), 3), None);
        assert_eq!(record(&found(), 0), &made(0x10, 1)[..]);
    }

    #[test]
    fn a_new_device_goes_to_the_first_free_slot_of_ours_and_nothing_else_changes() {
        let mut t = found();
        let before = t;
        assert_eq!(store(&mut t, &made(0x12, 9)), Ok(3));
        assert_eq!(t[..3 * SLOT_LEN], before[..3 * SLOT_LEN]);
        assert_eq!(t[4 * SLOT_LEN..], before[4 * SLOT_LEN..]);
        assert_eq!(entry(&t, 3).map(|e| (e.id, e.kind, e.address[5])), Some((0x12, 2, 9)));
        assert_eq!(record(&t, 3), &made(0x12, 9)[..]);
        assert!(holds(&t, [0x02, 0, 0, 0, 0, 9]) && holds(&t, [9, 0, 0, 0, 0, 0x02]));
        assert!(!holds(&t, [0x02, 0, 0, 0, 0, 8]));
    }

    #[test]
    fn nothing_is_pushed_out_and_nothing_stored_twice() {
        let mut t = found();
        assert_eq!(store(&mut t, &made(0x13, 2)), Err(Refused::Held));
        assert_eq!(store(&mut t, &[0u8; RECORD_LEN]), Err(Refused::NotARecord));
        assert_eq!(store(&mut t, &made(0x13, 3)[..100]), Err(Refused::NotARecord));
        for (n, last) in [(3, 3), (4, 4), (5, 5), (6, 6)] {
            assert_eq!(store(&mut t, &made(0x20 + last as u16, last)), Ok(n));
        }
        let full = t;
        assert_eq!(free_slot(&t), None);
        assert_eq!(store(&mut t, &made(0x30, 7)), Err(Refused::Full));
        assert_eq!(t, full);
    }

    #[test]
    fn a_device_that_paired_anew_gets_its_record_renewed_in_place() {
        let mut table = found();
        assert_eq!(store(&mut table, &made(0x0012, 9)), Ok(3));
        table[3 * SLOT_LEN + 0x8C] = b'N';
        let before = table;
        // The same device with a new key under another id.
        let mut again = made(0x0013, 9);
        again[9] = 0xA5;
        assert_eq!(store(&mut table, &again), Err(Refused::Held));
        assert_eq!(renew(&mut table, &again), Some((3, 0x0012)));
        assert_eq!(&table[3 * SLOT_LEN..3 * SLOT_LEN + RECORD_LEN], &again[..]);
        // Name and type stay, and so does every other slot.
        assert_eq!(table[3 * SLOT_LEN + RECORD_LEN..4 * SLOT_LEN], before[3 * SLOT_LEN + RECORD_LEN..4 * SLOT_LEN]);
        assert_eq!(table[..3 * SLOT_LEN], before[..3 * SLOT_LEN]);
        assert_eq!(table[4 * SLOT_LEN..], before[4 * SLOT_LEN..]);
        assert!(uses(&table, 0x0013) && !uses(&table, 0x0012));
        // A device the table does not hold is not put anywhere by this.
        assert_eq!(renew(&mut table, &made(0x0014, 77)), None);
    }

    #[test]
    fn a_devices_name_is_kept_in_its_slot() {
        let mut table = found();
        assert_eq!(store(&mut table, &made(0x0012, 9)), Ok(3));
        let before = table;
        assert_eq!(name(&table, 3), b"");
        assert!(set_name(&mut table, 3, b"Buds"));
        assert_eq!(name(&table, 3), b"Buds");
        // The same name again changes nothing; a shorter one leaves
        // nothing of the longer behind; a long one is cut.
        assert!(!set_name(&mut table, 3, b"Buds"));
        assert!(set_name(&mut table, 3, b"B"));
        assert_eq!(name(&table, 3), b"B");
        assert!(set_name(&mut table, 3, &[b'x'; 40]));
        assert_eq!(name(&table, 3).len(), NAME_MAX);
        // Only the name's place in that slot differs, and the record
        // and the type are as they were.
        assert_eq!(table[..3 * SLOT_LEN + RECORD_LEN], before[..3 * SLOT_LEN + RECORD_LEN]);
        assert_eq!(table[3 * SLOT_LEN + 0xAD..], before[3 * SLOT_LEN + 0xAD..]);
        // An empty slot takes no name.
        assert!(!set_name(&mut table, 5, b"Nobody"));
        // A device is found by its address either way round.
        assert_eq!(slot_of(&table, [0x02, 0, 0, 0, 0, 9]), Some(3));
        assert_eq!(slot_of(&table, [9, 0, 0, 0, 0, 0x02]), Some(3));
        assert_eq!(slot_of(&table, [1, 2, 3, 4, 5, 6]), None);
    }

    #[test]
    fn removing_clears_the_slot_and_says_whether_the_id_is_still_in_use() {
        let mut t = found();
        assert_eq!(remove(&mut t, 5), None);
        // One of the two with the same id: the chip keeps the record.
        assert_eq!(remove(&mut t, 1), Some((0x11, true)));
        assert!(t[SLOT_LEN..2 * SLOT_LEN].iter().all(|&b| b == 0));
        assert_eq!(remove(&mut t, 2), Some((0x11, false)));
        assert_eq!(remove(&mut t, 0), Some((0x10, false)));
        assert_eq!(entries(&t).count(), 0);
        assert_eq!(free_slot(&t), Some(2));
    }
}

/// `logic::bluetooth::inquiry`: a found device's report and the list of them.
#[cfg(test)]
mod inquiry {
    use crate::logic::bluetooth::inquiry::*;

    fn report(last: u8, class: [u8; 3], fields: &[u8]) -> Vec<u8> {
        let mut r = vec![last, 0, 0, 0, 0, 2];
        r.extend_from_slice(&class);
        r.push(0xC4);
        r.extend_from_slice(fields);
        r
    }

    #[test]
    fn a_report_is_taken_apart() {
        // Flags, a list of services, then the whole name.
        let fields = [2, 1, 6, 3, 3, 0x0B, 0x11, 5, 9, b'B', b'u', b'd', b's'];
        let found = parse(&report(7, [0x04, 0x04, 0x24], &fields)).unwrap();
        assert_eq!(found.address, [7, 0, 0, 0, 0, 2]);
        assert_eq!(found.rssi, -60);
        assert_eq!(found.name(), "Buds");
        assert!(found.is_audio());
        assert_eq!(parse(&[0; 9]), None);
    }

    #[test]
    fn names() {
        // The whole name wins over the one cut short, wherever it stands.
        assert_eq!(announced_name(&[3, 8, b'A', b'B', 4, 9, b'A', b'B', b'C']), Some(&b"ABC"[..]));
        assert_eq!(announced_name(&[3, 8, b'A', b'B']), Some(&b"AB"[..]));
        assert_eq!(announced_name(&[2, 1, 6]), None);
        // A field that says it is longer than what is left ends the row.
        assert_eq!(announced_name(&[2, 1, 6, 9, 9, b'A']), None);
        assert_eq!(announced_name(&[]), None);
        // What the display has no character for becomes a question
        // mark, and a name is cut at the length kept.
        let mut fields = vec![4, 9, b'a', 0xC3, 0xA4];
        assert_eq!(parse(&report(1, [0, 4, 0], &fields)).unwrap().name(), "a??");
        fields = vec![41, 9];
        fields.extend_from_slice(&[b'x'; 40]);
        assert_eq!(parse(&report(1, [0, 4, 0], &fields)).unwrap().name().len(), NAME_MAX);
    }

    #[test]
    fn what_counts_as_audio() {
        let class = |class| parse(&report(1, class, &[])).unwrap().is_audio();
        assert!(class([0x04, 0x04, 0x24]));
        assert!(class([0x18, 0x04, 0x20]));
        assert!(class([0x00, 0x00, 0x24]));
        // A phone and a computer.
        assert!(!class([0x0C, 0x02, 0x5A]));
        assert!(!class([0x04, 0x01, 0x10]));
    }

    #[test]
    fn the_list() {
        let at = |last: u8, rssi: i8, fields: &[u8]| {
            let mut found = parse(&report(last, [0, 4, 0], fields)).unwrap();
            found.rssi = rssi;
            found
        };
        let mut list = List::new();
        assert!(list.add(at(1, -80, &[])));
        assert!(!list.add(at(1, -80, &[])));
        // The same device again, now with its name: one entry still,
        // and a later report without the name does not take it away.
        assert!(list.add(at(1, -80, &[2, 9, b'A'])));
        assert!(!list.add(at(1, -80, &[])));
        assert_eq!(list.found().len(), 1);
        assert_eq!(list.found()[0].name(), "A");
        // The strongest comes first.
        assert!(list.add(at(2, -40, &[])));
        assert!(list.add(at(3, -60, &[])));
        assert_eq!(list.found().iter().map(|f| f.address[0]).collect::<Vec<_>>(), [2, 3, 1]);
        // A device whose signal changed moves.
        assert!(list.add(at(1, -50, &[])));
        assert_eq!(list.found().iter().map(|f| f.address[0]).collect::<Vec<_>>(), [2, 1, 3]);
        assert_eq!(list.found()[1].name(), "A");
        assert!(list.add(at(4, -70, &[])));
        assert!(list.add(at(5, -90, &[])));
        assert_eq!(list.found().len(), MOST);
        // Full: a weaker one is not taken, a stronger one takes the
        // weakest's place.
        assert!(!list.add(at(6, -95, &[])));
        assert!(list.add(at(7, -45, &[])));
        assert_eq!(list.found().iter().map(|f| f.address[0]).collect::<Vec<_>>(), [2, 7, 1, 3, 4]);
    }
}

/// `system::bluetooth::music::frames`: where a music file can be taken up.
#[cfg(test)]
mod music_frames {
    use crate::system::bluetooth::music::frames::{first, Frame};

    /// `count` frames with this header, each `len` bytes.
    fn row(header: &[u8], len: usize, count: usize) -> Vec<u8> {
        let mut frame = vec![0x55; len];
        frame[..header.len()].copy_from_slice(header);
        frame.repeat(count)
    }

    #[test]
    fn mp3_frames() {
        // 320 kbit/s, 44.1 kHz; with the padding byte one more.
        let file = row(&[0xFF, 0xFB, 0xE0, 0x00], 1044, 3);
        assert_eq!(first(&file, 0), Some(Frame { at: 0, len: 1044, us: 26122 }));
        assert_eq!(first(&file[1..], 0), Some(Frame { at: 1043, len: 1044, us: 26122 }));
        let file = row(&[0xFF, 0xFB, 0xE2, 0x00], 1045, 2);
        assert_eq!(first(&file, 0), Some(Frame { at: 0, len: 1045, us: 26122 }));
        // MPEG 2: 64 kbit/s, 22.05 kHz.
        let file = row(&[0xFF, 0xF3, 0x80, 0x00], 208, 2);
        assert_eq!(first(&file, 0), Some(Frame { at: 0, len: 208, us: 26122 }));
        // The last frame has none after it.
        assert_eq!(first(&file[1..], 0), None);
    }

    #[test]
    fn what_only_looks_like_a_header_is_passed_over() {
        let mut file = row(&[0xFF, 0xFB, 0xE0, 0x00], 1044, 4);
        file[500..504].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        assert_eq!(first(&file[400..], 0).map(|f| f.at), Some(644));
        assert_eq!(first(&[0xFF; 3000], 0), None);
        assert_eq!(first(&[], 0), None);
    }

    #[test]
    fn aac_frames() {
        // 44.1 kHz, 371 bytes.
        let file = row(&[0xFF, 0xF1, 0x50, 0x80, 0x2E, 0x7F, 0xFC], 371, 3);
        assert_eq!(first(&file, 1), Some(Frame { at: 0, len: 371, us: 23219 }));
        assert_eq!(first(&file[10..], 1), Some(Frame { at: 361, len: 371, us: 23219 }));
        assert_eq!(first(&file, 0), None);
    }
}

/// `system::bluetooth::playlist`: the music files and the pieces a file is sent in.
#[cfg(test)]
mod playlist {
    use crate::system::bluetooth::playlist::*;

    #[test]
    fn what_is_a_music_file() {
        assert_eq!(codec("Song.mp3"), Some(0));
        assert_eq!(codec("SONG.MP3"), Some(0));
        assert_eq!(codec("talk.aac"), Some(1));
        assert_eq!(codec("a.b.Mp3"), Some(0));
        assert_eq!(codec("cover.jpg"), None);
        assert_eq!(codec("mp3"), None);
        assert!(Track::new("x.mp3", 0, false).is_none());
        assert!(Track::new(&("n".repeat(NAME_MAX - 4) + ".mp3"), 1, false).is_some());
        assert!(Track::new(&("n".repeat(NAME_MAX - 3) + ".mp3"), 1, false).is_none());
    }

    #[test]
    fn pieces() {
        assert_eq!(piece(0x1400 * 2 + 5, 0, 0), Some((0, 0x1400)));
        assert_eq!(piece(0x1400 * 2 + 5, 0, 2), Some((0x2800, 5)));
        assert_eq!(piece(0x1400 * 2 + 5, 0, 3), None);
        assert_eq!(piece(0x1400 * 2, 0, 1), Some((0x1400, 0x1400)));
        assert_eq!(piece(0x1400 * 2, 0, 2), None);
        assert_eq!(piece(0, 0, 0), None);
        assert_eq!(piece(u32::MAX, 0, 0xFFFF), Some((0xFFFF * 0x1400, 0x1400)));
        assert_eq!(Track::new("a.mp3", 0x1400 * 2 + 5, false).unwrap().pieces(), 3);
        // Started in the middle of the file.
        assert_eq!(piece(0x1400 * 2 + 5, 7, 0), Some((7, 0x1400)));
        assert_eq!(piece(0x1400 * 2 + 5, 7, 1), Some((0x1407, 0x13FE)));
        assert_eq!(piece(0x1400 * 2 + 5, -0x1400, 2), Some((0x1400, 0x1400)));
        assert_eq!(piece(0x1400 * 2 + 5, -0x1400, 0), None);
    }

    #[test]
    fn the_list() {
        let mut list = List::new();
        assert!(list.add("one.mp3", 10, false));
        assert!(!list.add("notes.txt", 10, false));
        assert!(list.add("two.aac", 10, false));
        assert!(list.add("three.mp3", 10, true));
        assert_eq!(list.tracks().iter().map(|t| t.name()).collect::<Vec<_>>(), ["one.mp3", "two.aac", "three.mp3"]);
        assert!(list.tracks()[2].built_in);
        assert!(list.holds("ONE.MP3") && !list.holds("four.mp3"));
        for n in 3..MOST {
            assert!(list.add("more.mp3", n as u32, false));
        }
        assert!(!list.add("one too many.mp3", 10, false));
    }
}

/// `system::bluetooth::playlist`: files sent from the PC, their short names and titles.
#[cfg(test)]
mod music_titles {
    use crate::system::bluetooth::playlist::*;

    #[test]
    fn which_titles_are_taken() {
        assert!(title_ok("01 - Opening Night (live).mp3"));
        assert!(title_ok("talk.AAC"));
        assert!(!title_ok("cover.jpg"));
        assert!(!title_ok("a/b.mp3"));
        assert!(!title_ok("a,b.mp3"));
        assert!(!title_ok("a:b.mp3"));
        assert!(!title_ok("back\\slash.mp3"));
        assert!(!title_ok("caf\u{e9}.mp3"));
        assert!(!title_ok("tab\there.mp3"));
        assert!(title_ok(&("n".repeat(NAME_MAX - 4) + ".mp3")));
        assert!(!title_ok(&("n".repeat(NAME_MAX - 3) + ".mp3")));
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name(1, "a.mp3"), Some(*b"TRACK001.MP3"));
        assert_eq!(short_name(999, "a.AAC"), Some(*b"TRACK999.AAC"));
        assert_eq!(short_name(0, "a.mp3"), None);
        assert_eq!(short_name(1000, "a.mp3"), None);
        assert_eq!(short_name(1, "a.txt"), None);
    }

    #[test]
    fn the_list_of_titles() {
        let index = b"TRACK001.MP3\tFirst Song.mp3\nTRACK002.AAC\tA Talk.aac\r\nnot a line\nTRACK001.MP3\tFirst Song (again).mp3\n";
        // The last line for a file counts.
        assert_eq!(index_title(index, "track001.mp3"), Some("First Song (again).mp3"));
        assert_eq!(index_title(index, "TRACK002.AAC"), Some("A Talk.aac"));
        assert_eq!(index_title(index, "TRACK003.MP3"), None);
        assert_eq!(index_short(index, "a talk.AAC"), Some("TRACK002.AAC"));
        assert_eq!(index_short(index, "Unknown.mp3"), None);
        assert_eq!(index_title(b"", "TRACK001.MP3"), None);
        // A title that an earlier line gave a file which has another
        // one since no longer leads to that file.
        assert_eq!(index_short(index, "First Song.mp3"), None);
        assert_eq!(index_short(index, "first song (AGAIN).mp3"), Some("TRACK001.MP3"));
    }

    #[test]
    fn a_deleted_files_lines_leave_the_list_of_titles() {
        let index = b"TRACK001.MP3\tFirst.mp3\nTRACK002.AAC\tA Talk.aac\r\nTRACK001.MP3\tFirst again.mp3\nTRACK003.MP3\tThird.mp3\n";
        let mut out = [0u8; 128];
        let len = index_without(index, "track001.mp3", &mut out);
        assert_eq!(&out[..len], b"TRACK002.AAC\tA Talk.aac\nTRACK003.MP3\tThird.mp3\n");
        let len = index_without(index, "TRACK009.MP3", &mut out);
        assert_eq!(index_title(&out[..len], "TRACK001.MP3"), Some("First again.mp3"));
        assert_eq!(index_without(b"TRACK001.MP3\tOnly.mp3\n", "TRACK001.MP3", &mut out), 0);
        // What does not fit whole is left out, not cut.
        let mut small = [0u8; 30];
        let len = index_without(index, "TRACK001.MP3", &mut small);
        assert_eq!(&small[..len], b"TRACK002.AAC\tA Talk.aac\n");
    }

    #[test]
    fn a_track_is_shown_by_its_title() {
        let mut list = List::new();
        assert!(list.add_titled("TRACK001.MP3", 10, false, Some("First Song.mp3")));
        assert!(list.add_titled("Flying freely.mp3", 10, false, None));
        assert_eq!(list.tracks()[0].shown(), "First Song.mp3");
        assert_eq!(list.tracks()[0].name(), "TRACK001.MP3");
        assert_eq!(list.tracks()[1].shown(), "Flying freely.mp3");
        // Held by title as well as by name.
        assert!(list.holds("first song.mp3") && list.holds("track001.mp3") && !list.holds("other.mp3"));
    }
}

/// `ui::music`: the player's page.
#[cfg(test)]
mod music_page {
    use crate::ui::screens::music::*;

    fn view(count: u8, current: u8) -> View {
        View { state: State::Stopped, count, current, percent: 0, first: first_shown(count as usize, current as usize) as u8, rows: [Row::NONE; ROWS], asking: None, volume: 1, volumes: 4 }
    }

    #[test]
    fn the_chosen_track_is_in_sight() {
        assert_eq!(first_shown(0, 0), 0);
        assert_eq!(first_shown(3, 2), 0);
        assert_eq!(first_shown(10, 0), 0);
        assert_eq!(first_shown(10, 1), 0);
        assert_eq!(first_shown(10, 5), 4);
        assert_eq!(first_shown(10, 9), 10 - ROWS);
    }

    #[test]
    fn taps() {
        let v = view(10, 5);
        let middle = |n: usize| button_rect(n).center();
        assert_eq!(tap_at(middle(0).x, middle(0).y, &v), Some(Tap::Previous));
        assert_eq!(tap_at(middle(1).x, middle(1).y, &v), Some(Tap::Toggle));
        assert_eq!(tap_at(middle(2).x, middle(2).y, &v), Some(Tap::Next));
        // The rows stand for the tracks from the first one shown.
        assert_eq!(tap_at(227, 80, &v), Some(Tap::Track(4)));
        assert_eq!(tap_at(227, 80 + 2 * 42, &v), Some(Tap::Track(6)));
        // Under the list, the volume: quieter on the left, louder on the right.
        let (quieter, louder) = (volume_rect(false).center(), volume_rect(true).center());
        assert_eq!(tap_at(quieter.x, quieter.y, &v), Some(Tap::Quieter));
        assert_eq!(tap_at(louder.x, louder.y, &v), Some(Tap::Louder));
        assert_eq!(tap_at(227, quieter.y, &v), None);
        // A row without a track, and a page without tracks.
        assert_eq!(tap_at(227, 80 + 42, &view(1, 0)), None);
        assert_eq!(tap_at(middle(1).x, middle(1).y, &view(0, 0)), None);
        // While the question whether to delete is up, only its two
        // buttons answer.
        let mut asking = view(10, 5);
        asking.asking = Some(Row::new("Song.mp3"));
        assert_eq!(tap_at(227, 80, &asking), None);
        let (no, yes) = (crate::ui::dialogs::confirm::no_rect().center(), crate::ui::dialogs::confirm::yes_rect().center());
        assert_eq!(tap_at(no.x, no.y, &asking), Some(Tap::Answer(false)));
        assert_eq!(tap_at(yes.x, yes.y, &asking), Some(Tap::Answer(true)));
    }

    #[test]
    fn names() {
        assert_eq!(Row::new("Song.mp3").len, 4);
        let long = Row::new("A Very Long Name Of A Song That Goes On.mp3");
        assert_eq!(long.len as usize, NAME_SHOWN);
        assert_eq!(&Row::new("caf\u{e9}.mp3").name[..5], b"caf??");
    }
}

/// The screens that show what they are told and little else, through
/// `ui::screen`: sounds, pairing, the satellite receiver.
#[cfg(test)]
mod told_screens {
    use crate::logic::readings::Gps;
    use crate::ui::screens::gps::{Position, View as GpsView};
    use crate::ui::pages::Page;
    use crate::ui::screens::bluetooth::pair::{devices_rect, search_rect, Pair, State as PairState, View as PairView};
    use crate::ui::screen::{Message, Screen, Told, Wish};
    use crate::ui::screens::sounds::{row_rect, Sounds};

    /// Whether the screen says its picture changed; asking takes that
    /// away.
    fn changed(screen: &mut impl Screen) -> bool {
        let mut parts = 0;
        screen.changed(&mut |_| parts += 1);
        parts > 0
    }

    #[test]
    fn sounds() {
        let mut sounds = Sounds::new();
        assert!(!changed(&mut sounds));
        // A tap on a row asks for that sound, whether one plays or not.
        let row = row_rect(2).center();
        assert_eq!(sounds.on(Message::Tap { x: row.x, y: row.y }), Some(Wish::Sound(2)));
        assert_eq!(sounds.on(Message::Tap { x: 227, y: 10 }), None);
        // What plays is shown, and that is a change once.
        assert_eq!(sounds.on(Message::Told(Told::Playing(Some(2)))), None);
        assert!(changed(&mut sounds));
        sounds.on(Message::Told(Told::Playing(Some(2))));
        assert!(!changed(&mut sounds));
        sounds.on(Message::Told(Told::Playing(None)));
        assert!(changed(&mut sounds));
    }

    #[test]
    fn pairing() {
        let mut pair = Pair::new();
        let ready = PairView { state: PairState::Ready, suffix: *b"1A2B" };
        pair.on(Message::Told(Told::Pairing(ready)));
        assert!(changed(&mut pair));
        pair.on(Message::Told(Told::Pairing(ready)));
        assert!(!changed(&mut pair));
        // Its two buttons lead to the paired devices and to the search.
        let (devices, search) = (devices_rect().center(), search_rect().center());
        assert_eq!(pair.on(Message::Tap { x: devices.x, y: devices.y }), Some(Wish::Open(Page::Devices)));
        assert_eq!(pair.on(Message::Tap { x: search.x, y: search.y }), Some(Wish::Open(Page::Search)));
        assert_eq!(pair.on(Message::Tap { x: 227, y: 100 }), None);
    }

    #[test]
    fn a_phone_call() {
        use crate::ui::overlays::call::{hang_up_rect, Call, Sound, View, NUMBER_MAX};
        use crate::ui::screen::CallWish;
        let mut call = Call::new();
        // Without a call a tap asks for nothing.
        let button = hang_up_rect().center();
        assert_eq!(call.on(Message::Tap { x: button.x, y: button.y }), None);
        let on = View { incoming: false, seconds: 3, number: [0; NUMBER_MAX], number_len: 0, sound: Sound::Phone };
        call.on(Message::Told(Told::Call(Some(on))));
        assert!(changed(&mut call));
        // A call that is on can be ended.
        assert_eq!(call.on(Message::Tap { x: button.x, y: button.y }), Some(Wish::Call(CallWish::HangUp)));
        // Its time running on is a change; the same told again is none.
        call.on(Message::Told(Told::Call(Some(View { seconds: 4, ..on }))));
        assert!(changed(&mut call));
        call.on(Message::Told(Told::Call(Some(View { seconds: 4, ..on }))));
        assert!(!changed(&mut call));
        call.on(Message::Told(Told::Call(None)));
        assert!(changed(&mut call));
    }

    #[test]
    fn a_transfer_and_a_question() {
        use crate::logic::transfer::{Progress, Transfer};
        use crate::ui::dialogs::confirm::{no_rect, yes_rect};
        use crate::ui::overlays::transfer::{cancel_rect, TransferScreen};
        let mut screen = TransferScreen::new();
        let (yes, no, cancel) = (yes_rect().center(), no_rect().center(), cancel_rect().center());
        // A question is answered by its two buttons.
        screen.on(Message::Told(Told::Transfer(Some(Progress::named(Transfer::OfferedGet, b"3:log/rust.log")))));
        assert!(changed(&mut screen));
        assert_eq!(screen.on(Message::Tap { x: yes.x, y: yes.y }), Some(Wish::Answer(true)));
        assert_eq!(screen.on(Message::Tap { x: no.x, y: no.y }), Some(Wish::Answer(false)));
        // A transfer under way can be ended, and its percent moving on
        // is a change.
        let receiving = Progress::begun(Transfer::Receiving);
        screen.on(Message::Told(Told::Transfer(Some(receiving))));
        assert!(changed(&mut screen));
        assert_eq!(screen.on(Message::Tap { x: cancel.x, y: cancel.y }), Some(Wish::CancelTransfer));
        screen.on(Message::Told(Told::Transfer(Some(receiving.at(1, 2)))));
        assert!(changed(&mut screen));
        screen.on(Message::Told(Told::Transfer(Some(receiving.at(1, 2)))));
        assert!(!changed(&mut screen));
    }

    #[test]
    fn the_search_for_headphones() {
        use crate::logic::bluetooth::inquiry::{Found, List};
        use crate::ui::screen::SearchWish;
        use crate::ui::screens::bluetooth::headphones::{again_rect, Kept, Now, Search, Sound, State};
        use core::cell::Cell;
        let fetched = Cell::new(0);
        let list = || {
            fetched.set(fetched.get() + 1);
            List::new()
        };
        let chosen = || Found::NONE;
        let mut search = Search::new();
        let told = |search: &mut Search, state: State, changes: u8| {
            let now = Now { state, kept: Kept::Unknown, sound: Sound::None, changes, list: &list, chosen: &chosen };
            assert_eq!(search.on(Message::Told(Told::Search(&now))), None);
        };
        // The list is fetched when something about the search changed,
        // and not again while nothing has.
        told(&mut search, State::Searching, 1);
        assert!(changed(&mut search));
        assert_eq!(fetched.get(), 1);
        told(&mut search, State::Searching, 1);
        assert!(!changed(&mut search));
        assert_eq!(fetched.get(), 1);
        told(&mut search, State::Searching, 2);
        assert!(changed(&mut search));
        assert_eq!(fetched.get(), 2);
        // After the search has ended its button searches once more.
        told(&mut search, State::Ended, 2);
        let again = again_rect().center();
        assert_eq!(search.on(Message::Tap { x: again.x, y: again.y }), Some(Wish::Search(SearchWish::Again)));
    }

    #[test]
    fn the_paired_devices() {
        use crate::ui::dialogs::confirm::yes_rect;
        use crate::ui::screens::bluetooth::devices::{Audio, Device, Devices, Paired};
        use crate::ui::screen::DeviceWish;
        // Three devices, in the table's places 0, 2 and 5.
        let device = |n: usize| [0usize, 2, 5].get(n).map(|&slot| Device { slot, kind: 1, address: [slot as u8; 6], serial: false, name: *b"HEADPHONES                      ", name_len: 10, audio: Audio::Off });
        let mut devices = Devices::new();
        let told = |devices: &mut Devices, count: u8| {
            let paired = Paired { count, unsaved: false, device: &device };
            assert_eq!(devices.on(Message::Told(Told::Devices(&paired))), None);
        };
        told(&mut devices, 3);
        assert!(changed(&mut devices));
        // Whatever is tapped: the wishes name the device by its place
        // in the table, not by its number on the screen. Found by
        // trying every point, since the buttons' places are the
        // drawing's business.
        let wishes = |devices: &mut Devices| {
            let mut found = Vec::new();
            for y in (0..454).step_by(6) {
                for x in (0..454).step_by(6) {
                    // A tap that only changes the screen is taken back.
                    let before = devices.shown();
                    if let Some(wish) = devices.on(Message::Tap { x, y }) {
                        if !found.contains(&wish) {
                            found.push(wish);
                        }
                    }
                    devices.show(before.0, before.1);
                }
            }
            found
        };
        // The first device: it can be connected to, in place 0.
        assert_eq!(wishes(&mut devices), vec![Wish::Devices(DeviceWish::Connect(0))]);
        // The second, in place 2.
        devices.show(1, false);
        told(&mut devices, 3);
        assert_eq!(wishes(&mut devices), vec![Wish::Devices(DeviceWish::Connect(2))]);
        // With its question up, "yes" removes it from place 2.
        devices.show(1, true);
        told(&mut devices, 3);
        let yes = yes_rect().center();
        assert_eq!(devices.on(Message::Tap { x: yes.x, y: yes.y }), Some(Wish::Devices(DeviceWish::Remove(2))));
        // Opened afresh it shows the first again, without a question.
        devices.show(2, true);
        devices.on(Message::Shown);
        assert_eq!(devices.shown(), (0, false));
        // One past the last wraps round to the first.
        devices.show(3, false);
        told(&mut devices, 3);
        assert_eq!(devices.shown().0, 0);
    }

    #[test]
    fn the_compass_follows_with_a_delay() {
        use crate::ui::screens::compass::{Compass, Heading};
        let mut compass = Compass::new();
        let told = |compass: &mut Compass, degrees: f32, now_ms: u64| {
            compass.on(Message::Told(Told::Compass { report: Some(Heading { degrees, calibrated: true }), now_ms }));
        };
        // The first report: the dial starts where it says.
        told(&mut compass, 90.0, 1_000);
        assert!(changed(&mut compass));
        // A report sooner than its step is not taken.
        told(&mut compass, 180.0, 1_100);
        assert!(!changed(&mut compass));
        // Then the dial moves towards it, part of the way each step,
        // and stands when it has got there.
        told(&mut compass, 180.0, 1_150);
        assert!(changed(&mut compass));
        let mut steps = 1;
        for step in 2..40 {
            told(&mut compass, 180.0, 1_000 + step * 150);
            if changed(&mut compass) {
                steps = step;
            }
        }
        assert!((2..39).contains(&steps), "still moving after {steps} steps");
        // Without a report the page says so, once.
        compass.on(Message::Told(Told::Compass { report: None, now_ms: 10_000 }));
        assert!(changed(&mut compass));
        compass.on(Message::Told(Told::Compass { report: None, now_ms: 10_200 }));
        assert!(!changed(&mut compass));
    }

    #[test]
    fn power_is_chosen_first_and_done_by_a_second_tap() {
        use crate::ui::screens::power::{row_rect, Choice, Power};
        let mut power = Power::new();
        let (restart, off) = (row_rect(0).center(), row_rect(1).center());
        // The first tap chooses, and asks for nothing.
        assert_eq!(power.on(Message::Tap { x: off.x, y: off.y }), None);
        assert!(changed(&mut power));
        // A tap on another row chooses that one instead.
        assert_eq!(power.on(Message::Tap { x: restart.x, y: restart.y }), None);
        // The second tap on the same row does it.
        assert_eq!(power.on(Message::Tap { x: restart.x, y: restart.y }), Some(Wish::Power(Choice::Restart)));
        // A tap anywhere else takes the choice back.
        power.on(Message::Tap { x: off.x, y: off.y });
        power.on(Message::Tap { x: 227, y: 20 });
        assert_eq!(power.on(Message::Tap { x: off.x, y: off.y }), None);
        // A row chosen does not outlast the screen.
        changed(&mut power);
        assert_eq!(power.on(Message::Hidden), None);
        assert!(changed(&mut power));
        assert_eq!(power.on(Message::Tap { x: off.x, y: off.y }), None);
        // Where a restart leads is shown, and that changing is a change.
        changed(&mut power);
        power.on(Message::Told(Told::Stays(true)));
        assert!(changed(&mut power));
        power.on(Message::Told(Told::Stays(true)));
        assert!(!changed(&mut power));
    }

    #[test]
    fn the_status_page_names_the_rows_that_changed() {
        use crate::ui::screens::status::{line_rect, Status, StatusScreen, LINES};
        let status = Status {
            time: None,
            time_restored: false,
            uptime_s: 100,
            battery: Some((62, 3900.0, false)),
            minutes_left: None,
            charge_fault: false,
            temperatures: None,
            barometer: None,
            heart_bpm: None,
            heart_last: None,
            lux: Some(40),
            pc_connected: false,
            phone_connected: false,
            worn: Some(true),
            measuring_heart: false,
            heart_status: None,
            heart_stopped: None,
            brightness_step: None,
            brightness: 110,
        };
        let parts = |board: &mut StatusScreen, status: &Status| {
            board.on(Message::Told(Told::Status(status)));
            let mut parts = Vec::new();
            board.changed(&mut |part| parts.push(part));
            parts
        };
        let mut board = StatusScreen::new();
        // Nothing to hand over before it was told anything.
        assert!(!changed(&mut board));
        // At first every row is new.
        assert_eq!(parts(&mut board, &status).len(), LINES);
        assert!(parts(&mut board, &status).is_empty());
        // Another battery reading: its row and no other.
        let lower = Status { battery: Some((61, 3890.0, false)), ..status };
        let rows = parts(&mut board, &lower);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!((0..LINES).any(|row| line_rect(row) == rows[0]));
    }

    #[test]
    fn the_launcher_asks_for_what_a_row_opens() {
        use crate::ui::screens::launcher::{Launcher, APPS};
        let mut launcher = Launcher::new([None; 3]);
        let at = launcher.row_rect(APPS[1]).unwrap().center();
        // The app comes onto the shelf, which changes the picture.
        assert_eq!(launcher.on(Message::Tap { x: at.x, y: at.y }), Some(Wish::Launch(APPS[1])));
        assert!(changed(&mut launcher));
        assert_eq!(launcher.recent(), [Some(APPS[1]), None, None]);
        // The list follows the finger, and that is a change too.
        launcher.on(Message::Finger { at: Some((227, 300)), now_ms: 0 });
        changed(&mut launcher);
        launcher.on(Message::Finger { at: Some((227, 240)), now_ms: 100 });
        assert!(changed(&mut launcher));
        // A finger that is moving the page away lets the list go back.
        launcher.on(Message::LetGo);
        assert!(changed(&mut launcher));
        // Above the list a tap asks for nothing.
        assert_eq!(Launcher::new([None; 3]).on(Message::Tap { x: 227, y: 100 }), None);
    }

    #[test]
    fn the_settings_list_moves_and_names_what_changed() {
        use crate::ui::screens::settings::{moving_rect, window, Hit, List};
        use crate::logic::settings::Tap;
        let settings = crate::logic::settings::Settings::START;
        let mut list = List::new(settings);
        let parts = |list: &mut List| {
            let mut parts = Vec::new();
            list.changed(&mut |part| parts.push(part));
            parts
        };
        // A tap on a row is answered with what the row leads to.
        let top = window().top_left;
        assert_eq!(list.on(Message::Tap { x: top.x + 20, y: top.y + 5 }), Some(Wish::Menu(Hit::Quick)));
        assert!(parts(&mut list).is_empty());
        // The list follows the finger: the part that moves is drawn again.
        list.on(Message::Finger { at: Some((227, 300)), now_ms: 0 });
        list.on(Message::Finger { at: Some((227, 220)), now_ms: 100 });
        assert_eq!(parts(&mut list), [moving_rect()]);
        // Moved, the same place is another row.
        assert_ne!(list.on(Message::Tap { x: top.x + 20, y: top.y + 5 }), Some(Wish::Menu(Hit::Quick)));
        // Told other settings, the rows are drawn again; the same, not.
        list.on(Message::Told(Told::Settings(settings.after(Tap::NextBrightness))));
        assert_eq!(parts(&mut list), [window()]);
        list.on(Message::Told(Told::Settings(settings.after(Tap::NextBrightness))));
        assert!(parts(&mut list).is_empty());
    }

    #[test]
    fn the_picker_gives_its_value_on_save() {
        use crate::ui::dialogs::picker::{button_rect, wheels_rect, Picker};
        let mut picker = Picker::new("T", 7 * 60 + 30);
        let (cancel, save) = (button_rect(0).center(), button_rect(1).center());
        assert_eq!(picker.on(Message::Tap { x: cancel.x, y: cancel.y }), Some(Wish::Picked(None)));
        assert_eq!(picker.on(Message::Tap { x: save.x, y: save.y }), Some(Wish::Picked(Some((7 * 60 + 30) * 60))));
        assert!(!changed(&mut picker));
        // A tap below the middle of the hours steps them by one: the
        // wheels are drawn again, and "save" gives the new time.
        let hours = picker.wheel_rect(0);
        let below = hours.top_left.y + hours.size.height as i32 - 4;
        assert_eq!(picker.on(Message::Tap { x: hours.center().x, y: below }), None);
        let mut parts = Vec::new();
        picker.changed(&mut |part| parts.push(part));
        assert_eq!(parts, [wheels_rect()]);
        assert_eq!(picker.on(Message::Tap { x: save.x, y: save.y }), Some(Wish::Picked(Some((8 * 60 + 30) * 60))));
    }

    #[test]
    fn the_satellite_receiver() {
        let mut position = Position::new();
        // The seconds counting up are a change each time.
        position.on(Message::Told(Told::Gps(GpsView { report: None, seconds: 1, stopped: false })));
        assert!(changed(&mut position));
        position.on(Message::Told(Told::Gps(GpsView { report: None, seconds: 1, stopped: false })));
        assert!(!changed(&mut position));
        position.on(Message::Told(Told::Gps(GpsView { report: Some(Gps::default()), seconds: 1, stopped: false })));
        assert!(changed(&mut position));
        // It has nothing to tap.
        assert_eq!(position.on(Message::Tap { x: 227, y: 227 }), None);
    }
}

/// `ui::music::Music`: the screen in its new shape. It is told things and
/// asked for its wishes through `ui::screen`, with no watch behind it.
#[cfg(test)]
mod music_screen {
    use crate::ui::dialogs::confirm::{no_rect, yes_rect};
    use crate::ui::screens::music::{button_rect, volume_rect, Music, Row, State};
    use crate::ui::screen::{Message, Player, PlayerWish, Screen, Told, Track, Wish};
    use crate::logic::settings::VOLUMES;

    const NAMES: [&str; 5] = ["Stock.wav", "One.mp3", "Two.mp3", "Three.mp3", "Four.mp3"];

    /// The player's list: five tracks, the first of which came with the
    /// watch.
    fn track(n: usize) -> Option<Track> {
        NAMES.get(n).map(|name| Track { name: Row::new(name), built_in: n == 0 })
    }

    fn told(music: &mut Music, state: State, current: u8, percent: u8, volume: u8) {
        let player = Player { state, current, percent, count: NAMES.len() as u8, changes: 1, track: &track };
        assert_eq!(music.on(Message::Told(Told::Player(&player))), None);
        assert_eq!(music.on(Message::Told(Told::Volume(volume))), None);
    }

    /// Whether the screen says its picture changed; asking takes that
    /// away.
    fn changed(music: &mut Music) -> bool {
        let mut parts = 0;
        music.changed(&mut |_| parts += 1);
        parts > 0
    }

    /// A tap on the row `row` of the three shown.
    fn row(row: i32) -> Message<'static> {
        Message::Tap { x: 227, y: 80 + row * 42 }
    }

    #[test]
    fn it_shows_what_it_is_told_and_says_when_that_changed() {
        let mut music = Music::new();
        assert!(!changed(&mut music));
        told(&mut music, State::Stopped, 0, 0, 2);
        assert!(changed(&mut music));
        assert!(!changed(&mut music));
        assert_eq!(music.view().count, 5);
        assert_eq!(music.view().rows, [Row::new("Stock.wav"), Row::new("One.mp3"), Row::new("Two.mp3")]);
        assert_eq!(music.view().volume, 2);
        // Told the same again, nothing has changed.
        told(&mut music, State::Stopped, 0, 0, 2);
        assert!(!changed(&mut music));
        // The track moving on is a change, and so is the volume.
        told(&mut music, State::Playing, 0, 40, 2);
        assert!(changed(&mut music));
        assert_eq!((music.view().state, music.view().percent), (State::Playing, 40));
        told(&mut music, State::Playing, 0, 40, 3);
        assert!(changed(&mut music));
        // Another track chosen: the rows follow, with one before it.
        told(&mut music, State::Playing, 3, 0, 3);
        assert!(changed(&mut music));
        assert_eq!(music.view().first, 2);
        assert_eq!(music.view().rows, [Row::new("Two.mp3"), Row::new("Three.mp3"), Row::new("Four.mp3")]);
    }

    #[test]
    fn taps_become_wishes() {
        let mut music = Music::new();
        told(&mut music, State::Playing, 1, 10, 0);
        // The track that plays is stopped by a tap, another is played.
        assert_eq!(music.on(row(1)), Some(Wish::Player(PlayerWish::Stop)));
        assert_eq!(music.on(row(2)), Some(Wish::Player(PlayerWish::Play(2))));
        let middle = |n: usize| button_rect(n).center();
        assert_eq!(music.on(Message::Tap { x: middle(0).x, y: middle(0).y }), Some(Wish::Player(PlayerWish::Previous)));
        assert_eq!(music.on(Message::Tap { x: middle(1).x, y: middle(1).y }), Some(Wish::Player(PlayerWish::Toggle)));
        assert_eq!(music.on(Message::Tap { x: middle(2).x, y: middle(2).y }), Some(Wish::Player(PlayerWish::Next)));
        // The volume goes a step either way, and not past its ends.
        let (quieter, louder) = (volume_rect(false).center(), volume_rect(true).center());
        assert_eq!(music.on(Message::Tap { x: quieter.x, y: quieter.y }), None);
        assert_eq!(music.on(Message::Tap { x: louder.x, y: louder.y }), Some(Wish::Volume(1)));
        told(&mut music, State::Playing, 1, 10, VOLUMES - 1);
        assert_eq!(music.on(Message::Tap { x: louder.x, y: louder.y }), None);
        assert_eq!(music.on(Message::Tap { x: quieter.x, y: quieter.y }), Some(Wish::Volume(VOLUMES - 2)));
        // A track that is stopped is played by a tap on it.
        told(&mut music, State::Stopped, 1, 0, 0);
        assert_eq!(music.on(row(1)), Some(Wish::Player(PlayerWish::Play(1))));
        // A tap beside everything asks for nothing.
        assert_eq!(music.on(Message::Tap { x: 227, y: 20 }), None);
    }

    #[test]
    fn a_file_is_deleted_only_after_its_question() {
        let (no, yes) = (no_rect().center(), yes_rect().center());
        let mut music = Music::new();
        told(&mut music, State::Stopped, 0, 0, 0);
        changed(&mut music);
        // The track that came with the watch is not asked about.
        assert_eq!(music.on(Message::LongPress { x: 227, y: 80 }), None);
        told(&mut music, State::Stopped, 0, 0, 0);
        assert_eq!(music.view().asking, None);
        assert!(!changed(&mut music));
        // Another one is: the question comes up with its name.
        assert_eq!(music.on(Message::LongPress { x: 227, y: 80 + 42 }), None);
        told(&mut music, State::Stopped, 0, 0, 0);
        assert_eq!(music.view().asking, Some(Row::new("One.mp3")));
        assert!(changed(&mut music));
        // "Keep" asks for nothing and takes the question away.
        assert_eq!(music.on(Message::Tap { x: no.x, y: no.y }), None);
        told(&mut music, State::Stopped, 0, 0, 0);
        assert_eq!(music.view().asking, None);
        // "Delete" asks for that track to be deleted, once.
        music.on(Message::LongPress { x: 227, y: 80 + 2 * 42 });
        told(&mut music, State::Stopped, 0, 0, 0);
        assert_eq!(music.on(Message::Tap { x: yes.x, y: yes.y }), Some(Wish::Player(PlayerWish::Delete(2))));
        told(&mut music, State::Stopped, 0, 0, 0);
        assert_eq!(music.view().asking, None);
        assert_eq!(music.on(Message::Tap { x: yes.x, y: yes.y }), None);
        // A question does not wait for the wearer to come back.
        music.on(Message::LongPress { x: 227, y: 80 + 42 });
        told(&mut music, State::Stopped, 0, 0, 0);
        assert!(music.view().asking.is_some());
        assert_eq!(music.on(Message::Hidden), None);
        told(&mut music, State::Stopped, 0, 0, 0);
        assert_eq!(music.view().asking, None);
        // And goes away if the file it is about is gone.
        music.on(Message::LongPress { x: 227, y: 80 + 42 });
        let nothing = |_: usize| None;
        let gone = Player { state: State::Stopped, current: 0, percent: 0, count: 0, changes: 2, track: &nothing };
        music.on(Message::Told(Told::Player(&gone)));
        assert_eq!(music.view().asking, None);
        assert_eq!(music.on(Message::Tap { x: yes.x, y: yes.y }), None);
    }
}

/// `ui::devices`: the audio button of a paired device.
#[cfg(test)]
mod devices_page {
    use crate::ui::screens::bluetooth::devices::*;

    fn view(audio: Audio) -> View {
        View { count: 3, index: 0, kind: 2, address: [1, 2, 3, 4, 5, 6], serial: false, asking: false, unsaved: false, name: [b'a'; 32], name_len: 4, audio }
    }

    #[test]
    fn the_audio_button() {
        let at = audio_rect().center();
        assert_eq!(tap_at(at.x, at.y, &view(Audio::Off)), Some(Tap::Connect));
        assert_eq!(tap_at(at.x, at.y, &view(Audio::Connected)), Some(Tap::Disconnect));
        for none in [Audio::None, Audio::Connecting, Audio::Busy] {
            assert_eq!(tap_at(at.x, at.y, &view(none)), None);
        }
        // The other buttons are where they were asked for.
        let (next, remove) = (next_rect().center(), remove_rect().center());
        assert_eq!(tap_at(next.x, next.y, &view(Audio::Off)), Some(Tap::Next));
        assert_eq!(tap_at(remove.x, remove.y, &view(Audio::Off)), Some(Tap::Ask));
    }
}

/// `ui::alerts`: the Apollo's charge-fault bits.
#[cfg(test)]
mod charge_fault {
    use crate::ui::screens::alerts::ChargeFault;

    #[test]
    fn each_bit_is_its_cause_and_the_top_bit_none() {
        assert_eq!(ChargeFault::of(0).count(), 0);
        assert_eq!(ChargeFault::of(0x80).count(), 0);
        assert!(ChargeFault::of(0x20).eq([ChargeFault::Charger]));
        assert!(ChargeFault::of(0x48).eq([ChargeFault::BatteryHot, ChargeFault::Voltage]));
        assert_eq!(ChargeFault::of(0x7F).count(), 7);
    }
}

/// `system::battery_life`: how long the battery will last.
#[cfg(test)]
mod battery_life {
    use crate::system::battery_life::{Estimate, Seen};

    const HOUR: u32 = 3600;

    #[test]
    fn two_battery_warnings_each_once() {
        use crate::system::battery_life::{warning, Warning};
        let mut told = None;
        assert_eq!(warning(11, false, &mut told), None);
        assert_eq!(warning(10, false, &mut told), Some(Warning::Low));
        assert_eq!(warning(10, false, &mut told), None);
        // A gauge that wavers does not warn again.
        assert_eq!(warning(11, false, &mut told), None);
        assert_eq!(warning(9, false, &mut told), None);
        assert_eq!(warning(5, false, &mut told), Some(Warning::Critical));
        assert_eq!(warning(3, false, &mut told), None);
        assert_eq!(warning(8, false, &mut told), None);
        // The charger makes both possible again.
        assert_eq!(warning(8, true, &mut told), None);
        assert_eq!(warning(8, false, &mut told), Some(Warning::Low));
        // Found critical: that warning alone.
        let mut told = None;
        assert_eq!(warning(4, false, &mut told), Some(Warning::Critical));
        assert_eq!(warning(15, false, &mut told), None);
        assert_eq!(warning(10, false, &mut told), Some(Warning::Low));
    }

    #[test]
    fn no_figure_before_the_second_step_down() {
        let mut e = Estimate::new();
        assert_eq!(e.update(0, 80, false), Seen::Same);
        assert_eq!(e.update(600, 80, false), Seen::Same);
        // The first step may come at any moment after the first reading.
        assert_eq!(e.update(700, 79, false), Seen::Step);
        assert_eq!(e.minutes_left(700), None);
        assert_eq!(e.update(700 + 2 * HOUR, 78, false), Seen::Step);
        // 1 % in 2 h: 78 % last 156 h.
        assert_eq!(e.fall(), Some((1, 2 * HOUR)));
        assert_eq!(e.minutes_left(700 + 2 * HOUR), Some(156 * 60));
    }

    #[test]
    fn the_time_since_the_last_step_counts_for_one_step_at_most() {
        let mut e = Estimate::new();
        e.update(0, 50, false);
        e.update(100, 49, false);
        e.update(100 + HOUR, 48, false);
        assert_eq!(e.minutes_left(100 + HOUR), Some(48 * 60));
        assert_eq!(e.minutes_left(100 + HOUR + 1800), Some(48 * 60 - 30));
        // A step that is late takes off no more than one step's time.
        assert_eq!(e.minutes_left(100 + 20 * HOUR), Some(47 * 60));
    }

    #[test]
    fn the_charger_and_a_rising_percent_begin_it_afresh() {
        let mut e = Estimate::new();
        e.update(0, 50, false);
        e.update(100, 49, false);
        e.update(100 + HOUR, 48, false);
        assert_eq!(e.update(200 + HOUR, 48, true), Seen::Afresh);
        assert_eq!(e.minutes_left(200 + HOUR), None);
        assert_eq!(e.update(300 + HOUR, 49, true), Seen::Same);
        // Off the charger: the first reading is no step.
        assert_eq!(e.update(2 * HOUR, 60, false), Seen::Same);
        assert_eq!(e.update(3 * HOUR, 59, false), Seen::Step);
        assert_eq!(e.update(4 * HOUR, 60, false), Seen::Afresh);
        assert_eq!(e.fall(), None);
    }

    #[test]
    fn steps_of_more_than_one_percent_count_in_full() {
        let mut e = Estimate::new();
        e.update(0, 40, false);
        e.update(0, 39, false);
        e.update(HOUR, 35, false);
        assert_eq!(e.fall(), Some((4, HOUR)));
        assert_eq!(e.minutes_left(HOUR), Some(35 * 60 / 4));
    }
}

/// `logic::bluetooth::call`: a phone call as the Bluetooth chip reports it.
#[cfg(test)]
mod call {
    use crate::logic::bluetooth::call::*;

    const HANDLE: [u8; 2] = [2, 0];
    fn indicator(i: u8, v: u8) -> [u8; 8] {
        [2, 0, 0, 0, b'0' + i, b',', b'0' + v, 0]
    }

    /// As the watch logged it: the phone connects, a call is dialled on
    /// the phone and ended there.
    #[test]
    fn a_call_dialled_on_the_phone() {
        let mut call = Call::new();
        assert_eq!(call.event(EVT_OPEN, &[2, 0, 1, 2, 3, 4, 5, 6, 0]), Some(Seen::Connection(HANDLE)));
        assert_eq!(call.event(0x0307, &[2, 0, 0]), None);
        assert_eq!(call.event(EVT_WIDE_BAND, &[1]), Some(Seen::WideBand(1)));
        assert_eq!(call.event(EVT_CONNECTED, &[2, 0, 0, 0, 0, 0]), Some(Seen::Connection(HANDLE)));
        assert_eq!(call.event(EVT_INDICATOR, &indicator(1, 1)), Some(Seen::Indicator(1, 1)));
        assert_eq!(call.stage, Stage::None);
        assert_eq!(call.event(EVT_DIALLED, &[]), Some(Seen::Dialled));
        assert_eq!(call.stage, Stage::None);
        assert_eq!(call.event(EVT_ACTIVE, &[]), Some(Seen::Active));
        assert_eq!(call.event(EVT_ACTIVE, &[]), Some(Seen::Active));
        assert_eq!(call.stage, Stage::Active);
        assert_eq!(call.number_len, 0);
        for i in [2, 4, 3] {
            assert_eq!(call.event(EVT_INDICATOR, &indicator(i, 0)), Some(Seen::Indicator(i, 0)));
            assert_eq!(call.stage, Stage::Active);
        }
        assert_eq!(call.event(EVT_ENDED, &[]), Some(Seen::Ended));
        assert_eq!(call.stage, Stage::None);
        assert_eq!(call.handle, Some(HANDLE));
    }

    /// As the watch logged it: the phone hands the sound over and
    /// takes it back.
    #[test]
    fn the_sound_comes_and_goes() {
        let mut call = Call::new();
        call.event(EVT_ACTIVE, &[]);
        assert_eq!(call.event(EVT_SOUND_OPEN, &HANDLE), Some(Seen::SoundOpen));
        assert!(call.sound_here);
        assert_eq!(call.event(EVT_SOUND_CLOSE, &HANDLE), Some(Seen::SoundClosed));
        assert!(!call.sound_here);
        assert_eq!(call.stage, Stage::Active);
    }

    /// As the watch logged it when the phone first handed a call over.
    #[test]
    fn the_sound_s_kind_and_volume() {
        let mut call = Call::new();
        assert_eq!((call.wide, call.level), (false, LEVEL_AT_START));
        assert_eq!(call.event(EVT_WIDE_BAND, &[1]), Some(Seen::WideBand(1)));
        assert!(call.wide);
        assert_eq!(call.event(EVT_VOLUME, &[2, 0, 9, 0, 0]), Some(Seen::Volume(9)));
        assert_eq!(call.level, 9);
        assert_eq!(call.event(EVT_VOLUME, &[2, 0]), Some(Seen::Short));
        assert_eq!(call.event(EVT_WIDE_BAND, &[0]), Some(Seen::WideBand(0)));
        assert!(!call.wide);
        // The volume step outlasts the call and the connection.
        call.event(EVT_CONNECTED, &HANDLE);
        call.event(EVT_ENDED, &[]);
        assert_eq!(call.event(EVT_CLOSE, &HANDLE), Some(Seen::Closed));
        assert_eq!((call.level, call.wide), (9, false));
    }

    /// Not seen from a phone yet: by the stock firmware's code.
    #[test]
    fn a_call_that_comes_in() {
        let mut call = Call::new();
        call.event(EVT_CONNECTED, &HANDLE);
        call.event(EVT_INDICATOR, &indicator(3, 1));
        assert_eq!(call.stage, Stage::None);
        let mut message = vec![2, 0, 0, 0];
        message.extend_from_slice(b" \"+15550100123\",145");
        assert_eq!(call.event(EVT_NUMBER, &message), Some(Seen::Number(12)));
        assert_eq!(call.stage, Stage::Incoming);
        assert_eq!(&call.number[..12], b"+15550100123");
        // The phone repeats the number with every ring.
        assert_eq!(call.event(EVT_NUMBER, &[2, 0, 0, 0, b'7']), Some(Seen::Number(1)));
        assert_eq!(call.number_len, 12);
        // Answered: the number stays.
        call.event(EVT_ACTIVE, &[]);
        assert_eq!((call.stage, call.number_len), (Stage::Active, 12));
        call.event(EVT_ENDED, &[]);
        assert_eq!((call.stage, call.number_len), (Stage::None, 0));
        // Turned down or missed.
        call.event(EVT_NUMBER, &message);
        assert_eq!(call.event(EVT_NO_CALL, &[]), Some(Seen::NoCall));
        assert_eq!((call.stage, call.number_len), (Stage::None, 0));
    }

    #[test]
    fn the_number_wherever_it_stands() {
        let text = |t: &[u8]| {
            let (number, len) = number_in(t);
            String::from_utf8(number[..len as usize].to_vec()).unwrap()
        };
        assert_eq!(text(b"\"0301234567\",129"), "0301234567");
        assert_eq!(text(b": \"+15550100123\",145,,,\"A Name 42\""), "+15550100123");
        assert_eq!(text(b"0301234567,129"), "0301234567");
        assert_eq!(text(b"\"\",128"), "128");
        assert_eq!(text(b""), "");
        assert_eq!(text(b"123456789012345678901234567890"), "12345678901234567890");
    }

    #[test]
    fn the_connection_going_takes_the_call_along() {
        let mut call = Call::new();
        call.event(EVT_CONNECTED, &HANDLE);
        call.event(EVT_ACTIVE, &[]);
        call.event(EVT_SOUND_OPEN, &HANDLE);
        // As the watch logged it: a close with handle 0 comes when the
        // PC's serial connection ends, and is not the phone's.
        let before = call;
        assert_eq!(call.event(EVT_CLOSE, &[0, 0]), Some(Seen::OtherClosed([0, 0])));
        assert_eq!(call, before);
        assert_eq!(call.event(EVT_CLOSE, &HANDLE), Some(Seen::Closed));
        assert_eq!(call, Call::new());
        assert_eq!(call.event(EVT_CLOSE, &HANDLE), Some(Seen::OtherClosed(HANDLE)));
        // One that could not be opened leaves no handle.
        assert_eq!(call.event(EVT_OPEN, &[2, 0, 1, 2, 3, 4, 5, 6, 3]), Some(Seen::NotOpened(3)));
        assert_eq!(call.handle, None);
        assert_eq!(call.event(EVT_OPEN, &[2, 0]), Some(Seen::Short));
    }
}

/// `ui::call`: the call page.
#[cfg(test)]
mod call_page {
    use crate::ui::overlays::call::*;
    use crate::ui::dialogs::confirm;

    #[test]
    fn the_time() {
        let mut text = [0u8; 10];
        assert_eq!(time(0, &mut text), "0:00");
        assert_eq!(time(59, &mut text), "0:59");
        assert_eq!(time(754, &mut text), "12:34");
        assert_eq!(time(3600, &mut text), "1:00:00");
        assert_eq!(time(36_000 + 62, &mut text), "10:01:02");
        assert_eq!(time(u32::MAX, &mut text), "99:28:15");
    }

    #[test]
    fn taps() {
        let mut view = View { incoming: true, seconds: 0, number: [0; NUMBER_MAX], number_len: 0, sound: Sound::Phone };
        let (no, yes, end) = (confirm::no_rect().center(), confirm::yes_rect().center(), hang_up_rect().center());
        assert_eq!(tap_at(yes.x, yes.y, &view), Some(Tap::Accept));
        assert_eq!(tap_at(no.x, no.y, &view), Some(Tap::Reject));
        assert_eq!(tap_at(end.x, end.y, &view), None);
        view.incoming = false;
        assert_eq!(tap_at(end.x, end.y, &view), Some(Tap::HangUp));
        assert_eq!(tap_at(yes.x, yes.y, &view), None);
        assert_eq!(tap_at(227, 120, &view), None);
    }
}

/// `system::bluetooth::reconnect::rule`: when the phone is asked for its connection again.
#[cfg(test)]
mod reconnect {
    use crate::system::bluetooth::reconnect::rule::*;

    const HANDLE: [u8; 2] = [1, 0];
    const S: u64 = 1000;

    /// A link with the phone's connection up, then closed at `at`.
    fn closed_at(at: u64) -> PhoneLink {
        let mut link = PhoneLink::new();
        link.opened(HANDLE, 0);
        assert!(!link.up(HANDLE));
        assert!(link.connected());
        assert!(link.closed(HANDLE, at));
        assert!(!link.connected());
        link
    }

    /// As measured out of reach: the close, the link's word with reason
    /// 0x08, and then the questions at their distances for as long as
    /// the phone stays away.
    #[test]
    fn a_lost_phone_is_asked_at_growing_distances() {
        let mut link = closed_at(100 * S);
        assert_eq!(link.link_gone(0x08, 100 * S), Gone::Lost);
        let mut now = 100 * S;
        for after in [30, 60, 120, 300, 900, 900, 900] {
            assert!(!link.due(now + (after - 1) * S));
            assert_eq!(link.question(false, now + (after - 1) * S), None);
            now += after * S;
            assert!(link.due(now));
            assert_eq!(link.question(false, now), Some(Why::Lost));
            link.asked(Why::Lost, true, now);
            assert!(!link.due(now));
        }
        // The phone is back: nobody is asked any more.
        link.opened(HANDLE, 0);
        assert!(link.up(HANDLE));
        assert!(!link.due(now + 10_000 * S));
        assert_eq!(link.question(false, now + 10_000 * S), None);
    }

    /// As measured: ended in the phone's settings, the packet with 00
    /// comes at once and the link's word gives reason 0x13.
    #[test]
    fn a_connection_ended_on_the_phone_stays_ended() {
        let mut link = closed_at(50 * S);
        assert!(!link.input_closed(&[0x00], 50 * S + 15));
        assert_eq!(link.link_gone(0x13, 50 * S + 150), Gone::Ended);
        assert!(!link.due(50 * S + 100_000 * S));
        // Not for a display that comes on either.
        assert_eq!(link.question(true, 60 * S + 100 * S), None);
    }

    /// As measured: Bluetooth switched off, the packet with 13 comes
    /// two seconds after the close, the link's word after it.
    #[test]
    fn bluetooth_switched_off_on_the_phone_is_a_loss() {
        let mut link = closed_at(50 * S);
        assert!(link.input_closed(&[0x13], 52 * S + 100));
        assert_eq!(link.link_gone(0x13, 52 * S + 115), Gone::Asked);
        assert!(!link.due(82 * S));
        assert!(link.due(82 * S + 100));
    }

    /// The packet names no device: it counts only shortly after the
    /// close of the phone's connection, and once.
    #[test]
    fn the_packet_counts_only_after_the_phones_close() {
        // No close at all.
        let mut link = PhoneLink::new();
        assert!(!link.input_closed(&[0x13], 10 * S));
        // Too long after it.
        let mut link = closed_at(50 * S);
        assert!(!link.input_closed(&[0x13], 55 * S + 1));
        assert!(!link.due(1_000 * S));
        // A close of another connection is not the phone's.
        let mut link = PhoneLink::new();
        link.opened(HANDLE, 0);
        assert!(!link.up(HANDLE));
        assert!(!link.closed([0, 0], 50 * S));
        assert!(link.connected());
        assert!(!link.input_closed(&[0x13], 51 * S));
        // Longer packets and other reasons say nothing.
        let mut link = closed_at(50 * S);
        assert!(!link.input_closed(&[0x13, 0], 51 * S));
        assert!(!link.input_closed(&[0x08], 51 * S));
        assert!(!link.input_closed(&[], 51 * S));
    }

    /// While the phone is asked, a display that comes on asks too, but
    /// not within a minute of the question before, and it does not
    /// move the row on.
    #[test]
    fn a_display_that_comes_on_asks_too() {
        let mut link = closed_at(0);
        assert_eq!(link.link_gone(0x08, 0), Gone::Lost);
        for now in [30 * S, 90 * S, 210 * S] {
            assert_eq!(link.question(false, now), Some(Why::Lost));
            link.asked(Why::Lost, true, now);
        }
        // The next in the row would be 300 s on, at 510 s.
        // On within the minute: nothing.
        assert_eq!(link.question(true, 250 * S), None);
        // Still on a minute later: it did not come on then.
        assert_eq!(link.question(true, 280 * S), None);
        // Off and on again: asked, and the row's distance stays 300 s,
        // counted from this question.
        assert_eq!(link.question(false, 281 * S), None);
        assert_eq!(link.question(true, 282 * S), Some(Why::Lit));
        link.asked(Why::Lit, true, 282 * S);
        assert!(!link.due(581 * S));
        assert!(link.due(582 * S));
    }

    /// The question at the chip's set-up starts the row if it went
    /// out; a device that is no longer the phone ends it.
    #[test]
    fn the_row_begins_with_the_question_at_the_set_up() {
        let mut link = PhoneLink::new();
        link.asked(Why::SetUp, false, 2 * S);
        assert!(!link.due(1_000 * S));
        link.asked(Why::SetUp, true, 2 * S);
        assert!(link.due(32 * S));
        assert_eq!(link.question(false, 32 * S), Some(Why::Lost));
        link.asked(Why::Lost, false, 32 * S);
        assert!(!link.due(10_000 * S));
        // A chip set up afresh has no connection and asks nobody.
        let mut link = closed_at(0);
        assert_eq!(link.link_gone(0x08, 0), Gone::Lost);
        link.chip_fresh();
        assert!(!link.connected());
        assert!(!link.due(10_000 * S));
    }

    /// As seen on the watch: a question that went out while the phone's
    /// Bluetooth was coming on opened the connection, which then never
    /// came up. The phone is not connected by that, and the row goes
    /// on until it is.
    #[test]
    fn a_connection_that_is_only_opened_is_not_there() {
        let mut link = closed_at(0);
        assert!(link.input_closed(&[0x13], 2 * S));
        assert_eq!(link.question(false, 32 * S), Some(Why::Lost));
        link.asked(Why::Lost, true, 32 * S);
        link.opened(HANDLE, 38 * S);
        assert!(!link.connected());
        // It has its time to come up; then it is to be closed, which
        // is said once.
        assert!(!link.due(42 * S));
        assert_eq!(link.stuck(42 * S), None);
        assert!(link.due(43 * S));
        assert_eq!(link.stuck(43 * S), Some(HANDLE));
        assert_eq!(link.stuck(44 * S), None);
        assert!(!link.due(44 * S));
        // The chip says it is closed; that is no ending of the phone's.
        assert!(link.closed(HANDLE, 44 * S));
        assert!(!link.input_closed(&[0x00], 44 * S));
        // The row goes on.
        assert!(!link.due(91 * S));
        assert_eq!(link.question(false, 92 * S), Some(Why::Lost));
        link.asked(Why::Lost, true, 92 * S);
        // Opened again and up in its time: connected, nobody is asked
        // any more, and nothing is closed.
        link.opened(HANDLE, 93 * S);
        assert!(link.up(HANDLE));
        assert_eq!(link.stuck(200 * S), None);
        assert!(link.connected());
        assert!(!link.due(10_000 * S));
        // Opened anew, it is not up again until it says so.
        link.opened(HANDLE, 300 * S);
        assert!(!link.connected());
    }

    /// The link's word: the address first byte first, 0 for gone, the
    /// reason. The address comes back the other way round.
    #[test]
    fn the_word_that_a_link_has_gone() {
        assert_eq!(gone(&[1, 2, 3, 4, 5, 6, 0, 0x08]), Some(([6, 5, 4, 3, 2, 1], 0x08)));
        assert_eq!(gone(&[1, 2, 3, 4, 5, 6, 1, 0x00]), None);
        assert_eq!(gone(&[1, 2, 3, 4, 5, 6, 0]), None);
    }
}

/// `ui::screen::Links`: when the face's row shows a name.
#[cfg(test)]
mod link_row {
    use crate::logic::bluetooth::inquiry::NAME_MAX;
    use crate::ui::screen::Links;

    fn named(name: &[u8]) -> ([u8; NAME_MAX], u8) {
        let mut kept = [0u8; NAME_MAX];
        kept[..name.len()].copy_from_slice(name);
        (kept, name.len() as u8)
    }

    #[test]
    fn a_name_only_for_an_audio_device_that_alone_is_connected() {
        let audio = Links { audio: true, audio_name: named(b"WH-1000XM4"), ..Links::NONE };
        assert_eq!(audio.name(), Some("WH-1000XM4"));
        // With the phone or the PC beside it, the three kinds.
        assert_eq!(Links { phone: true, ..audio }.name(), None);
        assert_eq!(Links { pc: true, ..audio }.name(), None);
        // A device that has not said its name, and none connected.
        assert_eq!(Links { audio: true, ..Links::NONE }.name(), None);
        assert_eq!(Links { audio: false, ..audio }.name(), None);
        // The phone alone: the watch knows no name for it.
        assert_eq!(Links { phone: true, ..Links::NONE }.name(), None);
    }
}

/// `system::bluetooth::reconnect::phone_file` and the address in the hands-free connection's
/// opening: which paired device is the phone.
#[cfg(test)]
mod phone_file {
    use crate::logic::bluetooth::call::opened_to;
    use crate::system::bluetooth::reconnect::phone_file::{parse, text, FILE_SIZE};

    const ADDRESS: [u8; 6] = [0xA1, 0xB2, 0xC3, 0x04, 0xE5, 0x0F];

    #[test]
    fn what_is_written_is_read_back() {
        let file = text(ADDRESS);
        assert_eq!(file.len(), FILE_SIZE);
        assert!(file.starts_with(b"A1B2C304E50F "));
        assert!(file.ends_with(b"\n"));
        assert_eq!(parse(&file), Some(ADDRESS));
        assert_eq!(parse(&text([0; 6])), Some([0; 6]));
    }

    #[test]
    fn a_file_that_is_not_whole_is_not_taken() {
        let file = text(ADDRESS);
        assert_eq!(parse(&file[..FILE_SIZE - 4]), None);
        assert_eq!(parse(&[]), None);
        // One character of the address changed.
        let mut changed = file;
        changed[3] = b'3';
        assert_eq!(parse(&changed), None);
        // Not hexadecimal.
        let mut changed = file;
        changed[0] = b'G';
        assert_eq!(parse(&changed), None);
    }

    /// The opening carries the handle, the address and a status; only
    /// one that was opened names a device.
    #[test]
    fn the_address_of_an_opened_connection() {
        assert_eq!(opened_to(&[2, 0, 6, 5, 4, 3, 2, 1, 0]), Some([6, 5, 4, 3, 2, 1]));
        assert_eq!(opened_to(&[2, 0, 6, 5, 4, 3, 2, 1, 4]), None);
        assert_eq!(opened_to(&[2, 0, 6, 5, 4]), None);
    }
}

/// `system::clock_file`: the file the clock's time is saved in.
#[cfg(test)]
mod clock_file {
    use crate::system::clock_file::{parse, text, FILE_SIZE};

    fn file(time: &str, zone: i16) -> Vec<u8> {
        let mut out = [0u8; FILE_SIZE];
        let n = text(time, zone, &mut out);
        out[..n].to_vec()
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let saved = file("2026-12-04 08:56:10", 60);
        assert!(saved.ends_with(b"\n"));
        assert_eq!(parse(&saved), Some(("2026-12-04 08:56:10", 60)));
        // A zone behind GMT, and the widest there are.
        assert_eq!(parse(&file("2031-01-31 23:59:59", -330)), Some(("2031-01-31 23:59:59", -330)));
        assert_eq!(parse(&file("2026-12-04 08:56:10", 840)), Some(("2026-12-04 08:56:10", 840)));
        assert_eq!(parse(&file("2026-12-04 08:56:10", -840)), Some(("2026-12-04 08:56:10", -840)));
    }

    #[test]
    fn a_file_that_is_not_whole_is_not_taken() {
        let saved = file("2026-12-04 08:56:10", 60);
        // Cut short, as by a loss of power while it was written.
        for cut in 0..saved.len() - 1 {
            assert_eq!(parse(&saved[..cut]), None, "cut at {cut}");
        }
        // One character changed, anywhere but the line's end.
        for at in 0..saved.len() - 1 {
            let mut changed = saved.clone();
            changed[at] = if changed[at] == b'1' { b'2' } else { b'1' };
            assert_eq!(parse(&changed), None, "changed at {at}");
        }
        assert_eq!(parse(b""), None);
        // A zone no place on earth has, and a time of the wrong length.
        assert_eq!(parse(&file("2026-12-04 08:56:10", 900)), None);
        assert!(file("2026-12-04 08:56", 60).is_empty());
    }
}

/// The status page's line with date and time.
#[cfg(test)]
mod status_time {
    use crate::logic::date_time::DateTime;
    use crate::ui::screens::status::{compose, text_of, Status};

    fn line(time: Option<DateTime>, time_restored: bool) -> String {
        let lines = compose(&Status {
            time,
            time_restored,
            uptime_s: 0,
            battery: None,
            minutes_left: None,
            charge_fault: false,
            temperatures: None,
            barometer: None,
            heart_bpm: None,
            heart_last: None,
            lux: None,
            pc_connected: false,
            phone_connected: false,
            worn: None,
            measuring_heart: false,
            heart_status: None,
            heart_stopped: None,
            brightness_step: None,
            brightness: 0,
        });
        text_of(&lines[0]).to_string()
    }

    #[test]
    fn a_restored_time_says_so() {
        let time = Some(DateTime { year: 2026, month: 12, day: 4, weekday: 5, hour: 8, minute: 56, second: 10 });
        assert_eq!(line(time, false), "FRI 2026-12-04  08:56:10");
        assert_eq!(line(time, true), "RESTORED 12-04  08:56:10");
        // Without a time there is nothing that could be restored.
        assert_eq!(line(None, true), line(None, false));
    }
}
