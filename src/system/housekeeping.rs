//! What is kept in order while the watch runs: the log written out to
//! its file, the mark that this start has settled, and the lines the
//! log gets about the storage chip's trouble, events the display did not
//! take, how often the main loop went round, and how much of the stack
//! was used.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::boot::stack;
use crate::bus::shared;
use crate::log::Log;
use crate::system::{clock, storage};

/// The clock's time is saved this often while the watch runs.
const CLOCK_SAVE_EVERY: Duration = Duration::from_secs(600);

pub(crate) struct Housekeeping {
    /// When the log was last written out.
    pub(crate) last_save: Instant,
    /// When the clock's time was last saved by the ten minutes' rule.
    clock_saved: Instant,
    /// This start has run long enough to count as settled.
    pub(crate) settled: bool,
    /// The storage chip's trouble as last written to the log.
    card_trouble: ((u32, u32, u32), (u32, u32)),
    /// How often the loop went round, for the log.
    passes: u32,
    passes_since: Instant,
}

impl Housekeeping {
    pub(crate) fn new() -> Self {
        Self { last_save: Instant::now(), clock_saved: Instant::now(), settled: false, card_trouble: ((0, 0, 0), (0, 0)), passes: 0, passes_since: Instant::now() }
    }

    /// Save the clock's time when ten minutes have passed since it was
    /// last saved here (`clock::save`). Looked at on every pass, awake
    /// or with the link asleep, but not while a package streams in,
    /// where the sender is waiting for us.
    pub(crate) fn save_clock_when_due(&mut self, log: &mut Log) {
        if self.clock_saved.elapsed() >= CLOCK_SAVE_EVERY {
            self.clock_saved = Instant::now();
            clock::save(log);
        }
    }

    /// On every pass that did not end in a wait for the link to wake.
    pub(crate) fn tend(&mut self, log: &mut Log) {
        // Ten minutes up: this start has settled (`logic::stay`).
        if !self.settled && Instant::now().as_secs() >= crate::logic::stay::SETTLED_AFTER_S {
            self.settled = true;
            crate::system::stay::settle(log);
        }
        // Trouble with the storage chip is said when there is more of it.
        let (trouble, restarts) = (storage::card_trouble(), storage::card_restarts());
        if (trouble, restarts) != self.card_trouble {
            self.card_trouble = (trouble, restarts);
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
        self.passes += 1;
        if self.passes_since.elapsed() >= Duration::from_secs(30) {
            let (button, apollo_edges, bluetooth) = crate::hal::wake::take_counts();
            let _ = writeln!(log.stamp(), "main loop: {} passes in 30 s; line changes: button {}, Apollo {}, Bluetooth {}", self.passes, button, apollo_edges, bluetooth);
            let _ = writeln!(log.stamp(), "stack: {} of {} bytes used at most", stack::most_used(), stack::SIZE);
            self.passes = 0;
            self.passes_since = Instant::now();
        }
    }

    /// At the end of a pass. `idle` says that nothing arrived and no
    /// transfer is under way: a good moment to save what was logged, so
    /// that it survives if the firmware dies. Not during a transfer,
    /// where the sender is waiting for us.
    pub(crate) fn save_log_when_idle(&mut self, idle: bool, log: &mut Log) {
        if idle && log.pending() && self.last_save.elapsed() > Duration::from_secs(2) {
            let _ = log.flush();
            self.last_save = Instant::now();
        }
    }
}
