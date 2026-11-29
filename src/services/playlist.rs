//! The music files on the watch, as the player lists them, and the
//! arithmetic of sending one to the Bluetooth chip in pieces.

/// The longest file name kept.
pub const NAME_MAX: usize = 64;
/// How many files the list holds.
pub const MOST: usize = 24;
/// The bytes of a file in one piece sent to the chip.
pub const PIECE: u32 = 0x1400;

/// How a file is coded, as the chip is told: by its name's ending, as
/// the stock firmware does (0x08063E66 in B.70).
pub fn codec(name: &str) -> Option<u8> {
    let (_, ending) = name.rsplit_once('.')?;
    if ending.eq_ignore_ascii_case("mp3") {
        Some(0)
    } else if ending.eq_ignore_ascii_case("aac") {
        Some(1)
    } else {
        None
    }
}

/// A music file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Track {
    /// The file that came with the watch (on the image volume, in
    /// `packetA/tone`); the others are in `music` on the log volume.
    pub built_in: bool,
    pub name: [u8; NAME_MAX],
    pub name_len: u8,
    pub size: u32,
}

impl Track {
    pub const NONE: Track = Track { built_in: false, name: [0; NAME_MAX], name_len: 0, size: 0 };

    /// A track for the file `name`, if it is a music file with a name
    /// that can be kept whole.
    pub fn new(name: &str, size: u32, built_in: bool) -> Option<Track> {
        codec(name)?;
        if name.len() > NAME_MAX || size == 0 {
            return None;
        }
        let mut track = Track { built_in, size, ..Track::NONE };
        track.name[..name.len()].copy_from_slice(name.as_bytes());
        track.name_len = name.len() as u8;
        Some(track)
    }

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }

    /// How many pieces the file makes.
    pub fn pieces(&self) -> u32 {
        self.size.div_ceil(PIECE)
    }
}

/// Where piece `n` of a file of `size` bytes begins and how long it
/// is; none if the file ends before it.
pub fn piece(size: u32, n: u32) -> Option<(u32, usize)> {
    let at = n.checked_mul(PIECE)?;
    (at < size).then(|| (at, (size - at).min(PIECE) as usize))
}

/// The music files, in the order they were found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct List {
    pub tracks: [Track; MOST],
    pub len: u8,
}

impl List {
    pub const fn new() -> Self {
        Self { tracks: [Track::NONE; MOST], len: 0 }
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks[..self.len as usize]
    }

    /// Take a file in; false if it is no music file or the list is full.
    pub fn add(&mut self, name: &str, size: u32, built_in: bool) -> bool {
        let Some(track) = Track::new(name, size, built_in) else {
            return false;
        };
        if self.len as usize == MOST {
            return false;
        }
        self.tracks[self.len as usize] = track;
        self.len += 1;
        true
    }

    /// Whether a file of this name is in the list, whatever its case.
    pub fn holds(&self, name: &str) -> bool {
        self.tracks().iter().any(|t| t.name().eq_ignore_ascii_case(name))
    }

    /// The track after `n`, going round at the end; none in an empty list.
    pub fn after(&self, n: usize) -> Option<usize> {
        (self.len > 0).then(|| (n + 1) % self.len as usize)
    }

    /// The track before `n`, going round at the start.
    pub fn before(&self, n: usize) -> Option<usize> {
        (self.len > 0).then(|| (n + self.len as usize - 1) % self.len as usize)
    }
}
