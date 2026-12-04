//! A list that follows the finger and runs on when it is let go: how
//! far it is moved, and how the finger moves it. Used by the settings
//! list and by the launcher's.

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

/// A touch that moved less than this is a tap and moves nothing.
const TAP: i32 = 15;
/// The finger's speed is taken over this long before it lifts.
const SPEED_MS: u64 = 90;
/// A list let go runs on, losing this share of its speed every
/// millisecond (in thousandths), and stops below this speed.
const SLOWING: i64 = 4;
const SLOWEST: i32 = 40;

/// How far a list is moved up, and how the finger moves it.
pub struct Scroll {
    /// Where a finger takes hold of the list.
    window: Rectangle,
    /// How far the list can be moved up at most.
    longest: i32,
    /// With a value other than 0, a list let go comes to rest on a
    /// multiple of it.
    rest: i32,
    /// Pixels the list is moved up, in thousandths (the running on needs
    /// the fraction).
    moved: i64,
    hold: Option<Hold>,
    /// Running on after being let go: pixels a second, and when it was
    /// last carried on.
    run: Option<(i32, u64)>,
}

struct Hold {
    /// Where the finger came down and where the list stood then.
    start_y: i32,
    start_moved: i32,
    furthest: i32,
    samples: [(u64, i32); 4],
}

impl Scroll {
    pub const fn new(window: Rectangle, longest: i32, rest: i32) -> Self {
        Self { window, longest, rest, moved: 0, hold: None, run: None }
    }

    /// The list has got longer or shorter.
    pub fn set_longest(&mut self, longest: i32) {
        self.longest = longest;
        self.moved = self.moved.clamp(0, longest as i64 * 1000);
    }

    /// Move the list by this much, held or not (rows came or went
    /// above what is shown).
    pub fn shift(&mut self, by: i32) {
        self.moved = (self.moved + by as i64 * 1000).clamp(0, self.longest as i64 * 1000);
        if let Some(hold) = self.hold.as_mut() {
            hold.start_moved += by;
        }
    }

    /// The finger turned out to be doing something else: the list goes
    /// back to where it stood when the finger came down.
    pub fn let_go(&mut self) -> bool {
        match self.hold.take() {
            Some(hold) => self.set(hold.start_moved),
            None => false,
        }
    }

    /// How far the list is moved up, in pixels.
    pub fn moved(&self) -> i32 {
        (self.moved / 1000) as i32
    }

    fn set(&mut self, moved: i32) -> bool {
        let before = self.moved();
        self.moved = moved.clamp(0, self.longest) as i64 * 1000;
        self.moved() != before
    }

    /// Where the finger is at `now_ms` (`None`: it lifted). True if the
    /// list has moved and is to be drawn again.
    pub fn touch(&mut self, at: Option<(i32, i32)>, now_ms: u64) -> bool {
        match (at, self.hold.as_mut()) {
            (Some((x, y)), None) => {
                // Catching a running list stops it.
                self.run = None;
                if self.window.contains(Point::new(x, y)) {
                    self.hold = Some(Hold { start_y: y, start_moved: self.moved(), furthest: 0, samples: [(now_ms, y); 4] });
                }
                false
            }
            (Some((_, y)), Some(hold)) => {
                hold.furthest = hold.furthest.max((y - hold.start_y).abs());
                hold.samples.rotate_left(1);
                hold.samples[3] = (now_ms, y);
                // Not before it is clearly no tap: a tap would nudge the
                // list otherwise.
                if hold.furthest < TAP {
                    return false;
                }
                let moved = hold.start_moved - (y - hold.start_y);
                self.set(moved)
            }
            (None, Some(hold)) => {
                let (last_at, last_y) = hold.samples[3];
                let (first_at, first_y) = hold.samples.iter().copied().find(|&(at, _)| last_at - at <= SPEED_MS).unwrap_or((last_at, last_y));
                // The list moves up as the finger does.
                let speed = if last_at > first_at { (first_y - last_y) * 1000 / (last_at - first_at) as i32 } else { 0 };
                let dragged = hold.furthest >= TAP;
                self.hold = None;
                if dragged && speed.abs() >= SLOWEST {
                    self.run = Some((speed, now_ms));
                }
                false
            }
            (None, None) => false,
        }
    }

    /// Carry a list that is running on to where it is at `now_ms`. True
    /// if it has moved and is to be drawn again.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let Some((speed, last)) = self.run else {
            return self.come_to_rest();
        };
        let passed = now_ms.saturating_sub(last).min(100) as i64;
        if passed == 0 {
            return false;
        }
        let before = self.moved();
        let longest = self.longest as i64 * 1000;
        self.moved = (self.moved + speed as i64 * passed).clamp(0, longest);
        let slower = (speed as i64 * (1000 - SLOWING * passed).max(0) / 1000) as i32;
        let at_an_end = self.moved == 0 || self.moved == longest;
        self.run = (slower.abs() >= SLOWEST && !at_an_end).then_some((slower, now_ms));
        self.moved() != before
    }

    /// A list that is neither held nor running goes the rest of the way
    /// to the nearest place of rest, a quarter of what is left at a
    /// time. True if it has moved.
    fn come_to_rest(&mut self) -> bool {
        if self.rest == 0 || self.hold.is_some() {
            return false;
        }
        let moved = self.moved();
        let off = (moved + self.rest / 2).rem_euclid(self.rest) - self.rest / 2;
        if off == 0 {
            return false;
        }
        let step = (off.abs() / 4).max(1) * off.signum();
        self.set(moved - step)
    }
}
