//! The place in the file at which music goes on after a pause.

use core::fmt::Write;

use super::chip_events::piece;
use super::{frames, Playing};
use crate::log::Log;
use crate::system::bluetooth::playlist::PIECE;

/// How many pieces the chip holds ahead of what it plays (measured: it
/// asks for five in quick succession before it says it has started).
const AHEAD: u32 = 5;
/// How far what is heard lags behind what the chip plays: the sound on
/// its way to the headphones and in them. Not measured; set by ear.
const LAG_US: u32 = 250_000;

impl Playing {
    /// Go back from where the file has been read to what was heard last:
    /// to the frame that begins there, so that the chip is given what
    /// looks like the beginning of a file. (Given bytes from the middle
    /// of a frame, it took two and refused a third: 0x050C.)
    pub(super) fn go_back_to_heard(&mut self, log: &mut Log) {
        let read_to = self.position;
        let decoded = read_to.saturating_sub(AHEAD * PIECE);
        // Not back beyond the place it was started at.
        if decoded > self.from {
            let lag = self.frame_after(decoded).map_or(0, |(_, frame)| LAG_US.div_ceil(frame.us) * frame.len as u32);
            let heard = decoded.saturating_sub(lag).max(self.from);
            self.from = self.frame_after(heard).map_or(heard, |(at, _)| at);
        }
        let there = self.file.seek(self.from).is_ok();
        // Out of reach: tried again with the chip's first request.
        self.position = if there { self.from } else { u32::MAX };
        self.origin = self.from as i64;
        self.fresh = true;
        let _ = writeln!(log.stamp(), "music: read to byte {}, going on at byte {}{}", read_to, self.from, if there { "" } else { ", which could NOT be reached" });
    }

    /// The first frame at byte `at` of the file or after it, and where
    /// it begins.
    fn frame_after(&mut self, at: u32) -> Option<(u32, frames::Frame)> {
        self.file.seek(at).ok()?;
        let buffer = piece();
        let read = self.file.read(buffer).ok()?;
        let frame = frames::first(&buffer[..read], self.codec)?;
        Some((at + frame.at as u32, frame))
    }
}
