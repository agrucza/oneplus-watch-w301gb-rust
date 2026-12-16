//! The music files on the watch, as the player lists them, and the
//! arithmetic of sending one to the Bluetooth chip in pieces.
//!
//! A file sent from the PC is stored under a short name of our own
//! ("TRACK001.MP3"): the filesystem code cannot write long names. What
//! the file is called on the PC, its title, is kept in a list beside
//! the files (`INDEX`): a line for each file, the short name, a tab,
//! the title.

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

/// The list of titles in the music folder.
pub const INDEX: &str = "NAMES.TXT";
/// The most bytes of it that are read.
pub const INDEX_MAX: usize = 4096;

/// Whether a file sent from the PC may be called `title`: a music file
/// by its ending, not longer than a name is kept, in characters the
/// display has, and nothing that means something in a path, in the
/// transfer's command or in the list of titles.
pub fn title_ok(title: &str) -> bool {
    codec(title).is_some() && title.len() <= NAME_MAX && title.bytes().all(|b| (0x20..0x7F).contains(&b) && !matches!(b, b'/' | b'\\' | b',' | b':'))
}

/// The lines of the list of titles: short name and title.
fn index_lines(index: &[u8]) -> impl Iterator<Item = (&str, &str)> {
    index.split(|&b| b == b'\n').filter_map(|line| core::str::from_utf8(line).ok()?.trim_end_matches('\r').split_once('\t'))
}

/// The title of the file with the short name `short`; the last line
/// that names it counts.
pub fn index_title<'a>(index: &'a [u8], short: &str) -> Option<&'a str> {
    index_lines(index).filter(|(name, _)| name.eq_ignore_ascii_case(short)).last().map(|(_, title)| title)
}

/// The short name of the file with this title, if one has it: a line
/// counts only while it is the last one for its file.
pub fn index_short<'a>(index: &'a [u8], title: &str) -> Option<&'a str> {
    index_lines(index).filter(|(name, known)| known.eq_ignore_ascii_case(title) && index_title(index, name).is_some_and(|last| last.eq_ignore_ascii_case(title))).last().map(|(name, _)| name)
}

/// Copy the list of titles to `out` without the lines for the file
/// `short`, each remaining line ended by a line feed. Returns how many
/// bytes that is.
pub fn index_without(index: &[u8], short: &str, out: &mut [u8]) -> usize {
    let mut len = 0;
    for (name, title) in index_lines(index).filter(|(name, _)| !name.eq_ignore_ascii_case(short)) {
        let line = name.len() + 1 + title.len() + 1;
        if len + line > out.len() {
            break;
        }
        out[len..len + name.len()].copy_from_slice(name.as_bytes());
        out[len + name.len()] = b'\t';
        out[len + name.len() + 1..len + line - 1].copy_from_slice(title.as_bytes());
        out[len + line - 1] = b'\n';
        len += line;
    }
    len
}

/// The short name for file number `n` (1 to 999) with the ending of
/// `title`: "TRACK001.MP3".
pub fn short_name(n: u16, title: &str) -> Option<[u8; 12]> {
    let ending: &[u8; 3] = match codec(title)? {
        0 => b"MP3",
        _ => b"AAC",
    };
    if !(1..=999).contains(&n) {
        return None;
    }
    let mut name = *b"TRACK000.XXX";
    name[5] += (n / 100) as u8;
    name[6] += (n / 10 % 10) as u8;
    name[7] += (n % 10) as u8;
    name[9..].copy_from_slice(ending);
    Some(name)
}

/// A music file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Track {
    /// The file that came with the watch (on the image volume, in
    /// `packetA/tone`); the others are in `music` on the log volume.
    pub built_in: bool,
    pub name: [u8; NAME_MAX],
    pub name_len: u8,
    /// What the file is called on the PC it came from; empty for a
    /// file that is on the watch under its own name.
    pub title: [u8; NAME_MAX],
    pub title_len: u8,
    pub size: u32,
}

impl Track {
    pub const NONE: Track = Track { built_in: false, name: [0; NAME_MAX], name_len: 0, title: [0; NAME_MAX], title_len: 0, size: 0 };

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

    /// What the page calls the file: its title, or its name.
    pub fn shown(&self) -> &str {
        if self.title_len == 0 {
            self.name()
        } else {
            core::str::from_utf8(&self.title[..self.title_len as usize]).unwrap_or("")
        }
    }

    /// Give the track the title the list of titles has for it.
    pub fn titled(mut self, title: Option<&str>) -> Track {
        if let Some(title) = title.filter(|t| !t.is_empty() && t.len() <= NAME_MAX) {
            self.title[..title.len()].copy_from_slice(title.as_bytes());
            self.title_len = title.len() as u8;
        }
        self
    }

    /// How many pieces the file makes.
    pub fn pieces(&self) -> u32 {
        self.size.div_ceil(PIECE)
    }
}

/// Where piece `n` of a file of `size` bytes begins and how long it
/// is, with piece 0 at byte `origin`; none if it is not in the file.
pub fn piece(size: u32, origin: i64, n: u32) -> Option<(u32, usize)> {
    let at = u32::try_from(origin + n as i64 * PIECE as i64).ok()?;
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
        self.add_titled(name, size, built_in, None)
    }

    /// As `add`, with the file's title where the list of titles has one.
    pub fn add_titled(&mut self, name: &str, size: u32, built_in: bool, title: Option<&str>) -> bool {
        let Some(track) = Track::new(name, size, built_in).map(|t| t.titled(title)) else {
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
        self.tracks().iter().any(|t| t.name().eq_ignore_ascii_case(name) || t.shown().eq_ignore_ascii_case(name))
    }
}
