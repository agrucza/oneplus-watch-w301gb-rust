//! What is going over Bluetooth right now, for the page that shows it:
//! set by the update server, shown by the display task, which can also
//! answer a question and ask for a transfer to be ended.
//!
//! What is under way is a state on the bus, so the display task is
//! woken when it begins, moves on and ends. The wearer's answer and
//! the request to end are flags the server looks up on its next step.

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::bus;
use crate::logic::transfer::{Progress, Transfer, NAME_MAX};

static NOW: bus::State<Option<Progress>, 1> = bus::State::new(None);
static CANCEL: AtomicBool = AtomicBool::new(false);
/// The answer to an offer: 0 none yet, 1 accepted, 2 denied.
static DECISION: AtomicU8 = AtomicU8::new(0);

/// Something has begun; it has no answer and no request to end it yet.
fn begun(progress: Progress) {
    CANCEL.store(false, Ordering::Relaxed);
    DECISION.store(0, Ordering::Relaxed);
    NOW.set(Some(progress));
}

/// Say that `transfer` has begun.
pub fn begin(transfer: Transfer) {
    begun(Progress::begun(transfer));
}

/// Ask the wearer about a file named `name`, of which `NAME_MAX`
/// characters are shown.
pub fn begin_named(transfer: Transfer, name: &[u8]) {
    begun(Progress::named(transfer, name));
}

/// Ask the wearer about a pairing whose number is `number`.
pub fn begin_pairing(number: u32) {
    begun(Progress::pairing(number));
}

/// Say how far it is: `done` of `total` bytes.
pub fn at(done: usize, total: usize) {
    if let Some(progress) = NOW.get() {
        NOW.set(Some(progress.at(done, total)));
    }
}

/// Say that it is over, however it went.
pub fn end() {
    NOW.set(None);
}

/// The transfer under way and how many percent of it are through.
pub fn now() -> Option<(Transfer, u8)> {
    NOW.get().map(|progress| (progress.what, progress.percent))
}

/// The name of the file asked about; empty if none is.
pub fn name() -> ([u8; NAME_MAX], u8) {
    NOW.get().map_or(([0; NAME_MAX], 0), |progress| progress.name())
}

/// The number of the pairing asked about.
pub fn number() -> u32 {
    NOW.get().map_or(0, |progress| progress.number)
}

/// For the task that shows it: a reader that is woken when what is
/// under way changes.
pub fn watch() -> Option<bus::Watcher<Option<Progress>, 1>> {
    NOW.watch()
}

/// Answer the offer on the display: accept it or deny it.
pub fn decide(accept: bool) {
    DECISION.store(if accept { 1 } else { 2 }, Ordering::Relaxed);
}

/// The answer to the offer, once there is one.
pub fn decision() -> Option<bool> {
    match DECISION.load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Ask for the transfer under way to be ended.
pub fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

/// Whether ending was asked for since the transfer began.
pub fn cancelled() -> bool {
    CANCEL.load(Ordering::Relaxed)
}
