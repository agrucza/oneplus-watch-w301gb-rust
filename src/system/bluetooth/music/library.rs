//! The music files: the folders read into the list, the list of
//! titles in the music folder, and a file deleted.

use core::fmt::Write;

use super::{current, say, set_state, Music, State, BUILT_IN, FOLDER};
use crate::bus::bluetooth::{MusicTitle, MUSIC_TITLES, MUSIC_TRACKS};
use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::system::bluetooth::playlist::{self, List};
use crate::system::storage::{self, FileReader, Partition};

/// The list of titles as read from the music folder at the last scan;
/// main task only.
fn index() -> &'static mut ([u8; playlist::INDEX_MAX], usize) {
    static mut INDEX: ([u8; playlist::INDEX_MAX], usize) = ([0; playlist::INDEX_MAX], 0);
    // Safety: only the main task runs this, one use at a time.
    unsafe { &mut *(&raw mut INDEX) }
}

/// Read the list of titles from the music folder; empty if there is none.
pub fn read_index(files: Partition) -> &'static [u8] {
    let index = index();
    index.1 = 0;
    if let Ok(mut file) = FileReader::open(files, "music/NAMES.TXT") {
        index.1 = file.read(&mut index.0).unwrap_or(0);
        file.close();
    }
    &index.0[..index.1]
}

impl Music {
    /// Take track `n` off the watch: music that plays is stopped, the
    /// file deleted, its line taken out of the list of titles and the
    /// folders read again. The file that came with the watch stays: it
    /// is on a volume that is not written. True if the file is gone.
    pub(super) async fn remove(&mut self, n: usize, link: &mut Link, image: Partition, files: Partition, log: &mut Log) -> bool {
        let Some(track) = self.track(n) else {
            return false;
        };
        if track.built_in {
            let _ = writeln!(log.stamp(), "music: track {} came with the watch and is not deleted", n + 1);
            return false;
        }
        if self.active() {
            self.close();
            self.pending = None;
            let _ = self.send_stop(link).await;
            say(|now| now.percent = 0);
            set_state(State::Stopped);
        }
        // The name stays out of the log: it is the wearer's music.
        let deleted = storage::delete(files, "MUSIC", track.name());
        let mut listed = true;
        if deleted.is_ok() && playlist::index_title(read_index(files), track.name()).is_some() {
            static mut REST: [u8; playlist::INDEX_MAX] = [0; playlist::INDEX_MAX];
            // Safety: only the main task runs this, one use at a time.
            let rest = unsafe { &mut *(&raw mut REST) };
            let (index, len) = index();
            let kept = playlist::index_without(&index[..*len], track.name(), rest);
            listed = storage::FileWriter::create(files, "MUSIC", playlist::INDEX).is_ok_and(|mut writer| {
                let written = kept == 0 || writer.write(&rest[..kept]).is_ok();
                writer.finish().is_ok() && written
            });
        }
        let _ = writeln!(log.stamp(), "music: track {} of {} deleted: {:?}{}", n + 1, self.count(), deleted, if listed { "" } else { "; the list of titles could NOT be written" });
        // The chosen track keeps its place where it can.
        if n < current() {
            say(|now| now.current -= 1);
        }
        self.scan(image, files, log);
        let _ = log.flush();
        deleted.is_ok()
    }

    /// As `remove`, for the track the page calls `title`.
    pub async fn remove_title(&mut self, title: &str, link: &mut Link, image: Partition, files: Partition, log: &mut Log) -> bool {
        let found = (0..self.count()).find(|&n| self.track(n).is_some_and(|t| t.shown().eq_ignore_ascii_case(title) || t.name().eq_ignore_ascii_case(title)));
        match found {
            Some(n) => self.remove(n, link, image, files, log).await,
            None => {
                let _ = writeln!(log.stamp(), "music: no track of the name asked for");
                false
            }
        }
    }

    /// Read the list of files from the two folders.
    pub(super) fn scan(&mut self, image: Partition, files: Partition, log: &mut Log) {
        // Built in place: the list is too large to be passed around.
        let list = &mut self.list;
        *list = List::new();
        let mut skipped = 0;
        let titles = read_index(files);
        let in_folder = storage::list_files(files, FOLDER, |name, size| {
            if !list.add_titled(name, size, false, playlist::index_title(titles, name)) && !name.eq_ignore_ascii_case(playlist::INDEX) {
                skipped += 1;
            }
        });
        let own = list.len;
        // The file that came with the watch, unless the music folder
        // holds one of the same name (the stock firmware put a copy
        // there).
        let built_in = storage::list_files(image, BUILT_IN, |name, size| {
            if playlist::codec(name).is_some() && !list.holds(name) && !list.add(name, size, true) {
                skipped += 1;
            }
        });
        let _ = writeln!(log.stamp(), "music: {} files in the music folder ({:?}), {} that came with the watch ({:?}); {} others passed over", own, in_folder, list.len - own, built_in, skipped);
        // For the page: what each track is called.
        let mut titles = [MusicTitle::NONE; MUSIC_TRACKS];
        for (title, track) in titles.iter_mut().zip(list.tracks()) {
            let name = track.shown().as_bytes();
            title.name[..name.len()].copy_from_slice(name);
            title.name_len = name.len() as u8;
            title.built_in = track.built_in;
        }
        MUSIC_TITLES.set(titles);
        let count = list.len;
        say(|now| {
            if now.current >= count {
                now.current = 0;
            }
            now.count = count;
            now.list_changes = now.list_changes.wrapping_add(1);
        });
        crate::hal::wake::nudge();
    }
}
