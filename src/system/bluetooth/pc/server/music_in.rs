//! A music file that comes in from the PC: the file it is written to,
//! and its place in the list of titles once it is whole (see the
//! opening comment of `server`, "Music").

use core::fmt::Write;

use super::Server;
use crate::log::Log;
use crate::system::bluetooth::playlist;
use crate::system::storage::{self, FileWriter};

/// A music file on its way in.
pub(super) struct MusicIn {
    pub(super) writer: FileWriter,
    /// The name it is stored under, and what it is called on the PC.
    short: [u8; 12],
    title: [u8; playlist::NAME_MAX],
    title_len: usize,
    /// The list of titles does not know the file yet.
    new: bool,
    /// A piece of it could not be written.
    pub(super) failed: bool,
}

/// The music folder as the filesystem code names it.
const MUSIC_DIR: &str = "MUSIC";

impl Server {
    /// Close a music file that was coming in. Complete and written, its
    /// title goes into the list of titles and the player reads the
    /// folder again; otherwise the file is deleted.
    /// True if the file is stored.
    pub(super) fn end_music(&mut self, complete: bool, log: &mut Log) -> bool {
        let Some(music) = self.music_in.take() else {
            return false;
        };
        let closed = music.writer.finish().is_ok();
        let short = core::str::from_utf8(&music.short).unwrap_or("");
        let Some(files) = crate::system::storage::files() else {
            return false;
        };
        let stored = complete && closed && !music.failed;
        if stored {
            let mut line = [0u8; 12 + 1 + playlist::NAME_MAX + 1];
            line[..12].copy_from_slice(&music.short);
            line[12] = b'\t';
            line[13..13 + music.title_len].copy_from_slice(&music.title[..music.title_len]);
            line[13 + music.title_len] = b'\n';
            let listed = !music.new || storage::append(files, MUSIC_DIR, playlist::INDEX, &line[..14 + music.title_len]).is_ok();
            let _ = writeln!(log.stamp(), "music: the file is stored as {}{}", short, if listed { "" } else { "; its title could NOT be written" });
        } else {
            let deleted = storage::delete(files, MUSIC_DIR, short).is_ok();
            let _ = writeln!(log.stamp(), "music: the file did not arrive whole or could not be written (complete {}, closed {}, write failed {}); {} {}", complete, closed, music.failed, short, if deleted { "is deleted" } else { "could NOT be deleted" });
        }
        crate::bus::bluetooth::ask_music(crate::bus::bluetooth::MusicRequest::Rescan);
        stored
    }

    /// Open the file for a music file called `title` that is to come in:
    /// the one of that title if there is one, else the first free of
    /// our short names. None, with the reason logged, if it cannot be.
    pub(super) fn begin_music(&mut self, title: &str, size: usize, log: &mut Log) -> bool {
        let Some(files) = crate::system::storage::files() else {
            return false;
        };
        if !playlist::title_ok(title) || size == 0 {
            let _ = writeln!(log.stamp(), "music: not a music file's name the watch takes ({} characters), or empty", title.len());
            return false;
        }
        if self.music.active() {
            let _ = writeln!(log.stamp(), "music: no file is taken while music plays");
            return false;
        }
        let known = playlist::index_short(crate::system::bluetooth::music::read_index(files), title).filter(|s| s.len() == 12);
        let mut short = [0u8; 12];
        match known {
            Some(known) => short.copy_from_slice(known.as_bytes()),
            None => {
                // Which of our numbers are taken, whatever the ending.
                let mut taken = [false; 1000];
                let _ = storage::list_files(files, "music", |name, _| {
                    let number = name.get(..8).and_then(|n| n.strip_prefix("TRACK").or(n.strip_prefix("track"))).and_then(|n| n.parse::<usize>().ok());
                    if let Some(number) = number.filter(|&n| n < taken.len()) {
                        taken[number] = true;
                    }
                });
                let Some(name) = (1..1000u16).find(|&n| !taken[n as usize]).and_then(|n| playlist::short_name(n, title)) else {
                    let _ = writeln!(log.stamp(), "music: no name is free for another file");
                    return false;
                };
                short = name;
            }
        }
        match FileWriter::create(files, MUSIC_DIR, core::str::from_utf8(&short).unwrap_or("")) {
            Ok(writer) => {
                let mut kept = [0u8; playlist::NAME_MAX];
                kept[..title.len()].copy_from_slice(title.as_bytes());
                // The title stays out of the log: it is the wearer's music.
                let _ = writeln!(log.stamp(), "music: receiving a file of {} bytes as {}{}", size, core::str::from_utf8(&short).unwrap_or(""), if known.is_some() { ", in place of the one of the same title" } else { "" });
                self.music_in = Some(MusicIn { writer, short, title: kept, title_len: title.len(), new: known.is_none(), failed: false });
                true
            }
            Err(step) => {
                let _ = writeln!(log.stamp(), "music: the file could not be created (step {})", step);
                false
            }
        }
    }
}
