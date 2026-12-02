//! What is going over Bluetooth right now, for the page that shows it:
//! set by the update server, read by the display task, which can also
//! ask for the transfer to be ended.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

/// A transfer over Bluetooth.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transfer {
    /// A firmware package arrives.
    Receiving,
    /// A file from the watch's storage goes to the PC.
    Sending,
    /// A PC asks to send a firmware package: the wearer is to say yes
    /// or no (`decide`).
    Offered,
    /// A PC asks for a file from the watch, the same way; the file is
    /// named (`name`).
    OfferedGet,
    /// A PC asks to write a small file to the watch, the same way.
    OfferedPut,
    /// The wearer said yes, and the PC has not begun yet.
    Waiting,
    /// A device asks to be paired and shows a number (`number`): the
    /// wearer is to say whether the watch shows the same.
    OfferedPairing,
    /// A PC asks to send a music file, as with a package.
    OfferedMusic,
    /// A music file arrives.
    ReceivingMusic,
    /// A PC asks to delete a music file, the same way.
    OfferedMusicDelete,
    /// A PC asks for a file that holds the keys of the paired devices
    /// (`name`).
    OfferedKeys,
    /// A PC asks for the list of the music files.
    OfferedList,
    /// A PC asks the watch to return to the stock firmware.
    OfferedStock,
    /// A PC asks for a panic or a hang, to try what follows.
    OfferedTest,
    /// A PC asks to set the clock.
    OfferedTime,
}

impl Transfer {
    /// Whether this is a question to the wearer.
    pub fn is_offer(self) -> bool {
        matches!(
            self,
            Transfer::Offered | Transfer::OfferedGet | Transfer::OfferedPut | Transfer::OfferedPairing | Transfer::OfferedMusic | Transfer::OfferedMusicDelete | Transfer::OfferedKeys | Transfer::OfferedList | Transfer::OfferedStock | Transfer::OfferedTest | Transfer::OfferedTime
        )
    }
}

static KIND: AtomicU8 = AtomicU8::new(0);
static PERCENT: AtomicU8 = AtomicU8::new(0);
static CANCEL: AtomicBool = AtomicBool::new(false);
/// The answer to an offer: 0 none yet, 1 accepted, 2 denied.
static DECISION: AtomicU8 = AtomicU8::new(0);
/// The number of the pairing asked about.
static NUMBER: AtomicU32 = AtomicU32::new(0);
/// The most characters of a file's name that a question shows; a file
/// with a longer one cannot be asked for.
pub const NAME_MAX: usize = 36;
/// The name of the file asked about, and its length.
static NAME: [AtomicU8; NAME_MAX] = [const { AtomicU8::new(0) }; NAME_MAX];
static NAME_LEN: AtomicU8 = AtomicU8::new(0);

/// Say that `transfer` has begun; it has no request to end it yet.
pub fn begin(transfer: Transfer) {
    PERCENT.store(0, Ordering::Relaxed);
    CANCEL.store(false, Ordering::Relaxed);
    DECISION.store(0, Ordering::Relaxed);
    NAME_LEN.store(0, Ordering::Relaxed);
    KIND.store(transfer as u8 + 1, Ordering::Relaxed);
}

/// Ask the wearer about a file named `name`, of which `NAME_MAX`
/// characters are shown.
pub fn begin_named(transfer: Transfer, name: &[u8]) {
    let length = name.len().min(NAME_MAX);
    for (place, byte) in NAME.iter().zip(&name[..length]) {
        place.store(*byte, Ordering::Relaxed);
    }
    begin(transfer);
    NAME_LEN.store(length as u8, Ordering::Relaxed);
}

/// The name of the file asked about; empty if none is.
pub fn name() -> ([u8; NAME_MAX], u8) {
    let length = (NAME_LEN.load(Ordering::Relaxed) as usize).min(NAME_MAX);
    let mut name = [0u8; NAME_MAX];
    for (byte, place) in name[..length].iter_mut().zip(&NAME) {
        *byte = place.load(Ordering::Relaxed);
    }
    (name, length as u8)
}

/// Ask the wearer about a pairing whose number is `number`.
pub fn begin_pairing(number: u32) {
    NUMBER.store(number, Ordering::Relaxed);
    begin(Transfer::OfferedPairing);
}

/// The number of the pairing asked about.
pub fn number() -> u32 {
    NUMBER.load(Ordering::Relaxed)
}

/// Say how far it is: `done` of `total` bytes.
pub fn at(done: usize, total: usize) {
    PERCENT.store((done as u64 * 100 / total.max(1) as u64).min(100) as u8, Ordering::Relaxed);
}

/// Say that it is over, however it went.
pub fn end() {
    KIND.store(0, Ordering::Relaxed);
}

/// The transfer under way and how many percent of it are through.
pub fn now() -> Option<(Transfer, u8)> {
    let transfer = match KIND.load(Ordering::Relaxed) {
        1 => Transfer::Receiving,
        2 => Transfer::Sending,
        3 => Transfer::Offered,
        4 => Transfer::OfferedGet,
        5 => Transfer::OfferedPut,
        6 => Transfer::Waiting,
        7 => Transfer::OfferedPairing,
        8 => Transfer::OfferedMusic,
        9 => Transfer::ReceivingMusic,
        10 => Transfer::OfferedMusicDelete,
        11 => Transfer::OfferedKeys,
        12 => Transfer::OfferedList,
        13 => Transfer::OfferedStock,
        14 => Transfer::OfferedTest,
        15 => Transfer::OfferedTime,
        _ => return None,
    };
    Some((transfer, PERCENT.load(Ordering::Relaxed)))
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

/// Whether the file named by `what` ("<volume>:<path>") is one of the
/// two that hold the keys of the paired devices: the stock firmware's
/// pairing file and the second copy (`services::pairing`). Told by how
/// the file's own name begins, whatever the folder and the case, so
/// that no other spelling of the path gets them asked about as an
/// ordinary file.
pub fn holds_keys(what: &str) -> bool {
    let name = what.rsplit(['/', '\\', ':']).next().unwrap_or(what);
    let begins = |with: &str| name.len() >= with.len() && name.as_bytes()[..with.len()].eq_ignore_ascii_case(with.as_bytes());
    begins("blueth") || begins("pairs.")
}
