//! What is going over Bluetooth right now, for the page that shows it:
//! set by the PC's server, shown by the display task, which can also
//! answer a question and ask for a transfer to be ended.
//!
//! What is under way is a state on the bus (`bus::bluetooth::TRANSFER`),
//! so the display task is woken when it begins, moves on and ends. The
//! wearer's answer and the request to end come as requests on the bus;
//! they are taken when the server looks for them, and kept in the state
//! until the next thing begins.

use crate::bus::bluetooth::{take_transfer_request, TransferRequest, TransferState, TRANSFER};
use crate::logic::transfer::{Progress, Transfer};

/// Something has begun; it has no answer and no request to end it yet.
/// What was asked before it began is not meant for it.
fn begun(progress: Progress) {
    while take_transfer_request().is_some() {}
    TRANSFER.set(TransferState { now: Some(progress), answer: None, end_asked: false });
}

/// Say that `transfer` has begun.
pub fn begin(transfer: Transfer) {
    begun(Progress::begun(transfer));
}

/// Say that `transfer` has begun, and that the whole of it has `bytes`
/// bytes.
pub fn begin_sized(transfer: Transfer, bytes: usize) {
    begun(Progress::sized(transfer, bytes));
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
    let state = TRANSFER.get();
    if let Some(progress) = state.now {
        TRANSFER.set(TransferState { now: Some(progress.at(done, total)), ..state });
    }
}

/// Say that it is over, however it went.
pub fn end() {
    TRANSFER.set(TransferState { now: None, ..TRANSFER.get() });
}

/// The transfer under way and how many percent of it are through.
pub fn now() -> Option<(Transfer, u8)> {
    TRANSFER.get().now.map(|progress| (progress.what, progress.percent))
}

/// Take what the wearer has asked for since the last look, and return
/// the state with it.
fn heard() -> TransferState {
    let mut state = TRANSFER.get();
    while let Some(request) = take_transfer_request() {
        match request {
            TransferRequest::Answer(accept) => state.answer = Some(accept),
            TransferRequest::End => state.end_asked = true,
        }
    }
    TRANSFER.set(state);
    state
}

/// The answer to the offer, once there is one.
pub fn decision() -> Option<bool> {
    heard().answer
}

/// Whether ending was asked for since the transfer began.
pub fn cancelled() -> bool {
    heard().end_asked
}
