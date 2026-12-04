//! Whether a reset of any kind comes back to this firmware.
//!
//! Every start first books the stock firmware (`boot::ticket`), so that
//! an image nobody can reach is not kept. Once a PC has shaken hands
//! with an image, that image is marked as reached, in a small file
//! beside the settings, and from its next start on it books itself
//! again without a PC: a fault, the watchdog or any other reset then
//! comes back here (the user's decision).
//!
//! The mark also counts the starts in a row that did not settle: a
//! start counts until the firmware has run for ten minutes, or is left
//! in an orderly way (a restart or switching off that was asked for).
//! Three in a row, and the image gives itself up: the mark goes and the
//! watch returns to the stock firmware, as an image that was never
//! reached would (the user's number).
//!
//! The mark names the build it is for; another build is not reached
//! by it.
//!
//! The mark is a file, and the storage chip is not up in the first two
//! seconds of a start. Those are covered by `Token`, further down.

use core::fmt::Write;

/// The most the mark's file takes.
pub const FILE_SIZE: usize = 48;
/// This many starts in a row that did not settle, and the image is
/// given up.
pub const UNSETTLED_MOST: u8 = 3;
/// After this long a start counts as settled, in seconds.
pub const SETTLED_AFTER_S: u64 = 600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mark {
    /// The build a PC has reached.
    pub build: u32,
    /// Starts of it in a row that have not settled, this one included.
    pub unsettled: u8,
}

/// What a start does about staying.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Start {
    /// No PC has reached this build: the stock firmware stays booked
    /// until one does.
    Unreached,
    /// Book this image again; the mark to write first.
    Stay(Mark),
    /// Too many starts in a row did not settle: back to stock.
    GiveUp,
}

/// What a start of build `build` does, the mark's file holding `mark`.
pub fn at_start(mark: Option<Mark>, build: u32) -> Start {
    match mark {
        Some(mark) if mark.build == build => {
            if mark.unsettled >= UNSETTLED_MOST {
                Start::GiveUp
            } else {
                Start::Stay(Mark { build, unsettled: mark.unsettled + 1 })
            }
        }
        _ => Start::Unreached,
    }
}

impl Mark {
    /// The mark a file's text holds: "build=<number>" and
    /// "unsettled=<number>", a line each.
    pub fn parse(text: &[u8]) -> Option<Mark> {
        let text = core::str::from_utf8(text).ok()?;
        let (mut build, mut unsettled) = (None, None);
        for line in text.lines() {
            match line.trim().split_once('=') {
                Some(("build", value)) => build = value.trim().parse::<u32>().ok(),
                Some(("unsettled", value)) => unsettled = value.trim().parse::<u8>().ok(),
                _ => {}
            }
        }
        Some(Mark { build: build?, unsettled: unsettled? })
    }

    /// The file's text, written into `out`. Returns its length.
    pub fn text(&self, out: &mut [u8; FILE_SIZE]) -> usize {
        struct Into<'a>(&'a mut [u8; FILE_SIZE], usize);
        impl Write for Into<'_> {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                let n = s.len().min(self.0.len() - self.1);
                self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
                self.1 += n;
                Ok(())
            }
        }
        let mut into = Into(out, 0);
        let _ = writeln!(into, "build={}", self.build);
        let _ = writeln!(into, "unsettled={}", self.unsettled);
        into.1
    }
}

/// The token that this build stays, kept in memory across a reset
/// (`boot::kept`) for the first moments of a start, when the mark's file
/// cannot be read yet: without it a fault in those moments would lead to
/// the stock firmware. It is set when the image books itself again, and
/// taken away whenever the stock firmware is booked on purpose.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Token {
    pub build: u32,
    /// Starts in a row that have not settled, counted at the very
    /// beginning of each.
    pub early: u8,
}

pub const TOKEN_LEN: usize = 16;
const TOKEN_MAGIC: [u8; 4] = *b"W3ST";

/// What the very beginning of a start of build `build` does: whether it
/// books this image again, and the token to keep. With no token, or
/// another build's, or after `UNSETTLED_MOST` starts in a row that did
/// not settle, the stock firmware is booked, as it always was.
pub fn early(token: Option<Token>, build: u32) -> (bool, Option<Token>) {
    match token {
        Some(token) if token.build == build && token.early < UNSETTLED_MOST => (true, Some(Token { build, early: token.early + 1 })),
        _ => (false, None),
    }
}

impl Token {
    pub fn encode(&self) -> [u8; TOKEN_LEN] {
        let mut out = [0u8; TOKEN_LEN];
        out[..4].copy_from_slice(&TOKEN_MAGIC);
        out[4..8].copy_from_slice(&self.build.to_le_bytes());
        out[8] = self.early;
        let sum = token_check(&out[..12]);
        out[12..].copy_from_slice(&sum.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8; TOKEN_LEN]) -> Option<Token> {
        let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        (bytes[..4] == TOKEN_MAGIC && word(12) == token_check(&bytes[..12])).then(|| Token { build: word(4), early: bytes[8] })
    }
}

/// A check sum over the token (FNV-1a).
fn token_check(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5u32, |sum, &b| (sum ^ b as u32).wrapping_mul(0x0100_0193))
}
