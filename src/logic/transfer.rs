//! What goes over Bluetooth for the wearer to see or to answer: the
//! kinds of transfer and question, and how far one is.

use core::fmt::Write;

use super::text::Line;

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

/// The most characters of a file's name that a question shows; a file
/// with a longer one cannot be asked for.
pub const NAME_MAX: usize = 36;

/// A transfer or question under way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Progress {
    pub what: Transfer,
    /// How many percent of it are through.
    pub percent: u8,
    /// The number of the pairing asked about (`Transfer::OfferedPairing`).
    pub number: u32,
    /// How many bytes the whole of it has; 0 where that is not said.
    pub bytes: u32,
    name: [u8; NAME_MAX],
    name_len: u8,
}

impl Progress {
    /// `what` has begun.
    pub fn begun(what: Transfer) -> Self {
        Self { what, percent: 0, number: 0, bytes: 0, name: [0; NAME_MAX], name_len: 0 }
    }

    /// A question about a file named `name`, of which `NAME_MAX`
    /// characters are kept.
    pub fn named(what: Transfer, name: &[u8]) -> Self {
        let length = name.len().min(NAME_MAX);
        let mut kept = [0; NAME_MAX];
        kept[..length].copy_from_slice(&name[..length]);
        Self { name: kept, name_len: length as u8, ..Self::begun(what) }
    }

    /// `what` has begun, and the whole of it has `bytes` bytes.
    pub fn sized(what: Transfer, bytes: usize) -> Self {
        Self { bytes: bytes.min(u32::MAX as usize) as u32, ..Self::begun(what) }
    }

    /// A question about a pairing whose number is `number`.
    pub fn pairing(number: u32) -> Self {
        Self { number, ..Self::begun(Transfer::OfferedPairing) }
    }

    /// The same with `done` of `total` bytes through.
    pub fn at(self, done: usize, total: usize) -> Self {
        Self { percent: (done as u64 * 100 / total.max(1) as u64).min(100) as u8, ..self }
    }

    /// The name of the file asked about and its length; empty if none is.
    pub fn name(&self) -> ([u8; NAME_MAX], u8) {
        (self.name, self.name_len)
    }
}

/// A size of `bytes` bytes for the wearer to read: in megabytes with
/// one place after the point from one megabyte on, in whole kilobytes
/// from one kilobyte on, else in bytes; a kilobyte is 1024 bytes, a
/// megabyte 1024 kilobytes, and what is left over is cut off.
pub fn size_text(bytes: u32) -> Line<12> {
    let mut text = Line::new();
    let _ = if bytes >= 1 << 20 {
        let tenths = (bytes as u64 * 10 >> 20) as u32;
        write!(text, "{}.{} MB", tenths / 10, tenths % 10)
    } else if bytes >= 1 << 10 {
        write!(text, "{} KB", bytes >> 10)
    } else {
        write!(text, "{} B", bytes)
    };
    text
}

/// Whether the file named by `what` ("<volume>:<path>") is one of the
/// two that hold the keys of the paired devices: the stock firmware's
/// pairing file and the second copy (`system::bluetooth::pairing`). Told by how
/// the file's own name begins, whatever the folder and the case, so
/// that no other spelling of the path gets them asked about as an
/// ordinary file.
pub fn holds_keys(what: &str) -> bool {
    let name = what.rsplit(['/', '\\', ':']).next().unwrap_or(what);
    let begins = |with: &str| name.len() >= with.len() && name.as_bytes()[..with.len()].eq_ignore_ascii_case(with.as_bytes());
    begins("blueth") || begins("pairs.")
}
