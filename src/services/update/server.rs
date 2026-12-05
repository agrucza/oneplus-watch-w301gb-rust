//! Firmware update over Bluetooth, speaking the stock firmware's protocol.
//!
//! The PC-side tool (`opw_bt.py`, and `tools/ota.sh` on top of it) works
//! unchanged against this app and against the stock app:
//!
//!   "00AT^BLUETOOTH"                 -> "W301RUST OK\r\n"  (handshake after
//!                                       connecting; the stock app answers
//!                                       "OK\r\n", so the PC can tell which
//!                                       firmware it is talking to)
//!   "300\r"                          -> "300"     (start of a file push)
//!   "33<ext>,<path>,<size>\r"        -> "330"     (open the receive channel)
//!   chunks of up to 47996 bytes, each followed by its CRC32 (little-endian)
//!                                    -> "310" accepted / "311" send again
//!   "01FI^SETUNCOMPFLAG"             -> "OK\r\n"
//!   "01FI^OTAUPDATE"                 -> "OK\r\n", then install and reboot
//!
//! Only one file is accepted: the update package `1:B280STM32_ota.bin`
//! (see `tools/mkota.py`): a 0xB4-byte header, the app image, and the
//! image's CRC32. The image is written straight to
//! `1:ota/stm32/stm32_app.bin`, the file the bootloader installs when the
//! flag record says so (`ticket::Source::Ota`).
//!
//! Files can also be fetched from the watch, as with the stock firmware:
//!
//!   "061<volume>:<path>\r"           -> frames of 0x40, length (u32 big-endian),
//!                                       data; the PC answers each with "062\r"
//!   after the last frame             -> "AT^FILE_EXPORT_OVER"
//!
//! Here a file is sent only after a yes on the watch to that very file:
//! "AT^W301OFFER=GET,<volume>:<path>" puts the question with the name
//! on it, and only a request by exactly that name is served. The two
//! files that hold the keys of the paired devices are asked about by a
//! question of their own (`logic::transfer::holds_keys`).
//!
//! Staying in Rust: every boot first books the return to the stock firmware
//! (see `boot::ticket`). Once a PC has completed the handshake - proof that this
//! image can be reached and replaced - the booking is changed to "install
//! the image file again", so a reset of any kind comes back to this app.
//! The build is then marked as reached, and from its next start on it
//! books itself again without a PC, unless three of its starts in a row
//! did not settle (`logic::stay`, `stay_if_reached`).
//! The file is `1:ota/stm32/stm32_app.bin`, which is what the bootloader
//! flashed us from. As soon as a new package starts to overwrite that file,
//! the booking goes back to the stock firmware until the new image is
//! complete and verified.
//!
//! Music: after a yes to "AT^W301OFFER=MUSIC" one file may be pushed the
//! same way to `3:music/<title>`, `<title>` being what the file is called
//! on the PC, ending in .mp3 or .aac. It is stored in the music folder
//! under a short name of our own, and the title in the folder's list of
//! titles (`logic::playlist`). A file of a title that is there
//! already takes that file's place.
//!
//! "AT^W301MUSIC?", after a yes to "AT^W301OFFER=LIST", is answered with
//! a line for each music file, its name and its size with a tab
//! between, and "OK". "AT^W301MUSICRM=<name>", after a yes to
//! "AT^W301OFFER=MUSICRM", deletes the file of that name.
//!
//! One extra command: "00AT^W301STOCK" -> "OK\r\n", then reset. With the
//! return ticket booked at boot, that brings the stock firmware back.
//! And one for trying what a fault leads to: "00AT^W301PANIC" -> "OK\r\n",
//! then a panic; and "00AT^W301HANG" -> "OK\r\n", then a loop without
//! end, which the watchdog ends. "AT^W301TIME=<time>" sets the clock.
//! Each of these needs a yes on the watch first, as a file does:
//! "AT^W301OFFER=STOCK", "=TEST" (for the panic and the hang) and
//! "=TIME"; without one the answer is "ERROR\r\n".

use core::fmt::Write;

use embassy_time::{Duration, Instant, Timer};

use crate::drivers::cypress::{self, Link};
use crate::services::clock;
use crate::log::Log;
use crate::{logic::transfer::{holds_keys, Transfer, NAME_MAX}, services::progress};
use crate::logic::stay::{self, Mark};
use crate::boot::ticket;
use crate::services::update::package::{crc32_update, Package, PACKAGE_HEADER};
use crate::logic::playlist;
use crate::services::storage::{self, FileReader, FileWriter, Partition};

// Serial-port (SPP) packets of the Cypress chip, group 0x04.
/// Event: a peer connected. Payload: address (6, reversed), handle (u16), 1 byte.
const EVT_SPP_CONNECTED: u16 = 0x0401;
/// Event: the connection is gone. Payload: handle (u16).
const EVT_SPP_DISCONNECTED: u16 = 0x0404;
/// Event: received data. Payload: handle (u16), data.
const EVT_SPP_RX_DATA: u16 = 0x0406;
/// Event: the chip has sent our data on. Payload: handle (u16), status.
const EVT_SPP_TX_COMPLETE: u16 = 0x0405;
/// Command: send data. Payload: handle (u16), data (stock: 0x080A7720).
const CMD_SPP_DATA: u16 = 0x0403;

/// How long a freshly booted image waits for a PC before giving up.
const FIRST_CONTACT_LIMIT: Duration = Duration::from_secs(30 * 60);
const CHUNK_DATA: usize = 47996;
/// Data bytes per frame when sending a file (the stock firmware uses the same).
const EXPORT_FRAME: usize = 0xA000;
/// Largest data part of one serial-port packet (stock limit at 0x080A7748).
const SPP_MAX_DATA: usize = 960;
const PACKAGE_PATH: &str = "1:B280STM32_ota.bin";
#[derive(Clone, Copy)]
enum State {
    Commands,
    Receiving { total: usize, received: usize },
    /// A package was ended on the watch: what the sender still sends is
    /// dropped and answered with "311" (once every `answer_at` at most),
    /// at which it gives up after three tries; over when it disconnects
    /// or has been silent for `REFUSE_FOR`.
    Refusing { since: Instant, answer_at: Instant },
    /// A PC has offered a package ("AT^W301OFFER") and waits for the
    /// answer, which the wearer gives on the display, until `until`.
    Offered { handle: [u8; 2], until: Instant, what: Transfer },
}

/// How long an offer waits for the wearer, and how long after a yes the
/// package may begin.
const OFFER_FOR: Duration = Duration::from_secs(30);
const ACCEPTED_FOR: Duration = Duration::from_secs(60);
/// How long an accepted transfer is shown while the PC has not begun it.
const AWAITED_FOR: Duration = Duration::from_secs(20);

/// How long after the last data of a refused package the sender counts
/// as gone.
const REFUSE_FOR: Duration = Duration::from_secs(15);

/// Text written into a buffer.
struct Cursor<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl core::fmt::Write for Cursor<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let n = text.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// A music file on its way in.
struct MusicIn {
    writer: FileWriter,
    /// The name it is stored under, and what it is called on the PC.
    short: [u8; 12],
    title: [u8; playlist::NAME_MAX],
    title_len: usize,
    /// The list of titles does not know the file yet.
    new: bool,
    /// A piece of it could not be written.
    failed: bool,
}

/// The music folder as the filesystem code names it.
const MUSIC_DIR: &str = "MUSIC";

/// What one `Server::step` did.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// Nothing arrived within the waiting time.
    Idle,
    /// A packet from the Bluetooth chip was dealt with.
    Handled,
    /// A packet arrived that asks nothing of the watch
    /// (`cypress::EVT_HID_DATA`, and the chip's answer to the question
    /// whether it is there).
    Nothing,
}

/// The update protocol's state between packets.
pub struct Server {
    chunk: &'static mut [u8; CHUNK_DATA + 4],
    chunk_len: usize,
    state: State,
    /// When the package under way began.
    receiving_since: Instant,
    /// What the wearer accepted, and until when it may begin.
    accepted: Option<(Transfer, Instant)>,
    /// The file an offer names ("<volume>:<path>") and its length: the
    /// one the wearer is asked about, and after a yes the only one that
    /// is sent.
    offered_name: ([u8; NAME_MAX], usize),
    /// An accepted transfer is on the display and has not begun: until
    /// when it stays there.
    awaited: Option<Instant>,
    package: Option<Package>,
    music_in: Option<MusicIn>,
    /// Length of a complete, verified image.
    ready_image: Option<usize>,
    rx_errors_logged: u32,
    /// The last packet that asked nothing, so that only a new kind of
    /// it goes to the log, and how many came.
    nothing_last: ([u8; 4], u8),
    pub nothing_packets: u32,
    // Does the image file still hold the image we are running, and is the
    // bootloader booked to reinstall it after a reset?
    image_file_is_ours: bool,
    staying: bool,
    /// The mark that a PC has reached this build was written or found
    /// in this start.
    marked: bool,
    handshaken: bool,
    /// The chip said that it has started; the main loop has not acted
    /// on it yet.
    chip_started: bool,
    first_contact_deadline: Instant,
    /// Volume 1: the package and the image file.
    image_partition: Partition,
    /// A peer is connected to the serial port.
    pub connected: bool,
    /// Pairing a new device: it gets the chip's packets that are its own.
    pub pairing: crate::services::bluetooth::pairing::Pairing,
    pub search: crate::services::bluetooth::search::Search,
    pub calls: crate::services::bluetooth::calls::Calls,
    pub reconnect: crate::services::bluetooth::reconnect::Reconnect,
    pub tone: crate::services::bluetooth::tone::Tone,
    pub music: crate::services::bluetooth::music::Music,
}

use crate::boot::{kept, BUILD};

/// The file with the mark that a PC has reached a build
/// (`logic::stay`), beside the settings.
const MARK_DIR: &str = "LOG";
const MARK_FILE: &str = "RUST.OK";

fn mark_read(files: Partition) -> Option<Mark> {
    let mut text = [0u8; stay::FILE_SIZE];
    let (_, n) = storage::read_tail(files, MARK_DIR, MARK_FILE, &mut text).ok()?;
    Mark::parse(&text[..n])
}

/// Write the mark and read it back. True if the file holds it.
fn mark_write(files: Partition, mark: Mark) -> bool {
    let mut text = [0u8; stay::FILE_SIZE];
    let n = mark.text(&mut text);
    let written = (|| {
        // The file has to exist before it can be rewritten.
        storage::append(files, MARK_DIR, MARK_FILE, &[]).map_err(|_| ())?;
        let mut writer = storage::FileWriter::rewrite(files, &[MARK_DIR], MARK_FILE).map_err(|_| ())?;
        writer.write(&text[..n])?;
        writer.finish()
    })();
    written.is_ok() && mark_read(files) == Some(mark)
}

/// This start has settled, or the firmware is left in an orderly way:
/// it no longer counts among the starts in a row that did not
/// (`logic::stay`). The clock's time is saved at the same moments.
pub fn settle(log: &mut Log) {
    kept::settle_token();
    clock::save(log);
    let Some(files) = crate::services::storage::files() else {
        return;
    };
    if let Some(mark) = mark_read(files).filter(|mark| mark.build == BUILD && mark.unsettled != 0) {
        let written = mark_write(files, Mark { unsettled: 0, ..mark });
        let _ = writeln!(log.stamp(), "ota: this start counts as settled: {}", if written { "written" } else { "NOT written" });
    }
}

impl Server {
    /// `None` on the second call.
    pub fn new(image_partition: Partition) -> Option<Self> {
        let chunk = cortex_m::singleton!(: [u8; CHUNK_DATA + 4] = [0; CHUNK_DATA + 4])?;
        Some(Self {
            chunk,
            chunk_len: 0,
            state: State::Commands,
            receiving_since: Instant::now(),
            accepted: None,
            offered_name: ([0; NAME_MAX], 0),
            awaited: None,
            package: None,
            ready_image: None,
            rx_errors_logged: 0,
            nothing_last: ([0; 4], 0xFF),
            nothing_packets: 0,
            image_file_is_ours: true,
            staying: false,
            marked: false,
            handshaken: false,
            chip_started: false,
            first_contact_deadline: Instant::now() + FIRST_CONTACT_LIMIT,
            image_partition,
            connected: false,
            pairing: crate::services::bluetooth::pairing::Pairing::new(),
            search: crate::services::bluetooth::search::Search::new(),
            calls: crate::services::bluetooth::calls::Calls::new(),
            reconnect: crate::services::bluetooth::reconnect::Reconnect::new(),
            tone: crate::services::bluetooth::tone::Tone::new(),
            music_in: None,
            music: crate::services::bluetooth::music::Music::new(),
        })
    }

    /// The PC's connection is gone, by its own word or with the chip:
    /// whatever was coming in is given up.
    fn peer_gone(&mut self, log: &mut Log) {
        self.connected = false;
        if let State::Receiving { total, received } = self.state {
            let _ = writeln!(log.stamp(), "ota: transfer aborted at {} of {} bytes", received, total);
            if let Some(p) = self.package.take() {
                let _ = p.finish(total);
            }
            let _ = self.end_music(false, log);
            self.state = State::Commands;
            self.chunk_len = 0;
            progress::end();
        }
        if matches!(self.state, State::Offered { .. }) {
            progress::end();
        }
        if matches!(self.state, State::Refusing { .. } | State::Offered { .. }) {
            self.state = State::Commands;
        }
        let _ = log.flush();
    }

    /// The chip was switched off and on: nobody is connected any more.
    pub fn chip_gone(&mut self, log: &mut Log) {
        self.peer_gone(log);
    }

    /// Whether the chip said since the last call that it has started
    /// (by itself; its start at this firmware's start is not seen here).
    pub fn take_chip_started(&mut self) -> bool {
        core::mem::take(&mut self.chip_started)
    }

    /// Book this image again in place of the stock firmware, if the
    /// file the bootloader would install is this image. True if booked.
    fn book_stay(&mut self, log: &mut Log) -> bool {
        // Our own first 512 bytes, as flashed.
        let own = unsafe { core::slice::from_raw_parts(0x0801_E000 as *const u8, 512) };
        if storage::file_starts_with(self.image_partition, "ota/stm32/stm32_app.bin", own) && ticket::request_install(ticket::Source::Ota, 0x8B).is_ok() {
            self.staying = true;
            // The next start books this image from its first moment.
            if kept::token().is_none_or(|token| token.build != BUILD) {
                kept::set_token(stay::Token { build: BUILD, early: 0 });
            }
            let _ = writeln!(log.stamp(), "ota: a reset now comes back to this image");
        } else {
            self.image_file_is_ours = false;
            let rebooked = self.leave_to_stock();
            let _ = writeln!(log.stamp(), "ota: image file is not this image; a reset returns to stock{}", if rebooked { "" } else { " (the booking could NOT be changed)" });
        }
        self.staying
    }

    /// Book the stock firmware in place of this image, if this image is
    /// what is booked (a start may have booked it from its first
    /// moment), and take the token away. False if the booking could not
    /// be changed.
    fn leave_to_stock(&mut self) -> bool {
        kept::clear_token();
        self.staying = false;
        !ticket::stays() || ticket::request_install(ticket::Source::PacketA, 0x8C).is_ok()
    }

    /// At start: an image a PC has reached before books itself again
    /// without waiting for one, unless too many of its starts in a row
    /// did not settle; then it gives itself up and the watch returns to
    /// the stock firmware, which is what is booked until here
    /// (`logic::stay`).
    pub fn stay_if_reached(&mut self, log: &mut Log) {
        let Some(files) = crate::services::storage::files() else {
            return;
        };
        let _ = writeln!(log.stamp(), "ota: from its first moment this start had booked {}", if ticket::stayed_at_start() { "this image again (the token in memory was this build's)" } else { "the stock firmware (no token of this build in memory)" });
        match stay::at_start(mark_read(files), BUILD) {
            stay::Start::Unreached => {
                let rebooked = self.leave_to_stock();
                let _ = writeln!(log.stamp(), "ota: build {} has not been reached by a PC yet; a reset returns to stock until one shakes hands{}", BUILD, if rebooked { "" } else { " (the booking could NOT be changed)" });
            }
            stay::Start::Stay(mark) => {
                // The count first: a start that is not counted could
                // go round for ever.
                if !mark_write(files, mark) {
                    let rebooked = self.leave_to_stock();
                    let _ = writeln!(log.stamp(), "ota: the mark of this build could not be written; a reset returns to stock{}", if rebooked { "" } else { " (the booking could NOT be changed)" });
                    return;
                }
                self.marked = true;
                let _ = writeln!(log.stamp(), "ota: build {} was reached by a PC before; start {} in a row that has not settled yet (the stock firmware after {})", BUILD, mark.unsettled, stay::UNSETTLED_MOST);
                self.book_stay(log);
            }
            stay::Start::GiveUp => {
                let _ = storage::delete(files, MARK_DIR, MARK_FILE);
                let rebooked = self.leave_to_stock();
                let _ = writeln!(log.stamp(), "ota: {} starts of build {} in a row did not settle; it is given up, returning to stock{}", stay::UNSETTLED_MOST, BUILD, if rebooked { "" } else { " (the booking could NOT be changed)" });
                let _ = log.flush();
                if rebooked {
                    crate::hal::rtc::reset_on_the_second();
                }
            }
        }
    }

    /// True while a package is streaming in: the sender waits for every
    /// answer, so nothing slow should run in between.
    pub fn transferring(&self) -> bool {
        matches!(self.state, State::Receiving { .. })
    }

    /// Close a music file that was coming in. Complete and written, its
    /// title goes into the list of titles and the player reads the
    /// folder again; otherwise the file is deleted.
    /// True if the file is stored.
    fn end_music(&mut self, complete: bool, log: &mut Log) -> bool {
        let Some(music) = self.music_in.take() else {
            return false;
        };
        let closed = music.writer.finish().is_ok();
        let short = core::str::from_utf8(&music.short).unwrap_or("");
        let Some(files) = crate::services::storage::files() else {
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
        crate::services::bluetooth::music::rescan();
        stored
    }

    /// Open the file for a music file called `title` that is to come in:
    /// the one of that title if there is one, else the first free of
    /// our short names. None, with the reason logged, if it cannot be.
    fn begin_music(&mut self, title: &str, size: usize, log: &mut Log) -> bool {
        let Some(files) = crate::services::storage::files() else {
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
        let known = playlist::index_short(crate::services::bluetooth::music::read_index(files), title).filter(|s| s.len() == 12);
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

    /// Whether the wearer accepted an offer of `what` shortly before; a
    /// yes is good for one transfer.
    fn take_accepted(&mut self, what: Transfer) -> bool {
        match self.accepted {
            Some((accepted, until)) if accepted == what => {
                self.accepted = None;
                self.awaited = None;
                Instant::now() < until
            }
            _ => false,
        }
    }

    /// Whether the wearer accepted shortly before that the file `what`
    /// goes to the PC: the yes was to a file by exactly this name.
    fn take_accepted_file(&mut self, what: &str) -> bool {
        let kind = if holds_keys(what) { Transfer::OfferedKeys } else { Transfer::OfferedGet };
        let (name, length) = self.offered_name;
        self.take_accepted(kind) && name[..length] == *what.as_bytes()
    }

    /// Whether a reset comes back to this firmware: the bootloader is
    /// booked to install it again, which happens once a PC has been in
    /// touch since the start. Otherwise a reset goes to the stock
    /// firmware.
    pub fn staying(&self) -> bool {
        self.staying
    }

    /// Wait up to 20 ms for a packet from the Bluetooth chip and deal with
    /// it. An install or a return request ends in a reset from in here.
    pub async fn step(&mut self, link: &mut Link, wait: Duration, log: &mut Log) -> Activity {
        // The package was ended on the watch (`progress::cancel`).
        if let State::Receiving { total, received } = self.state {
            if progress::cancelled() {
                let _ = writeln!(log.stamp(), "ota: transfer ended on the watch at {} of {} bytes", received, total);
                if let Some(p) = self.package.take() {
                    let _ = p.finish(total);
                }
                let _ = self.end_music(false, log);
                self.state = State::Refusing { since: Instant::now(), answer_at: Instant::now() };
                self.chunk_len = 0;
                progress::end();
                let _ = log.flush();
            }
        }
        // An offer is answered once the wearer has decided, or with a no
        // when the time is up.
        if let State::Offered { handle, until, what } = self.state {
            let decision = progress::decision().or((Instant::now() > until).then_some(false));
            if let Some(accept) = decision {
                self.state = State::Commands;
                progress::end();
                self.accepted = accept.then(|| (what, Instant::now() + ACCEPTED_FOR));
                // After a yes the display says that the PC is waited
                // for, until it begins: a file is fetched over a new
                // connection, some seconds later.
                self.awaited = None;
                if accept && !matches!(what, Transfer::OfferedPut | Transfer::OfferedStock | Transfer::OfferedTest | Transfer::OfferedTime) {
                    progress::begin(Transfer::Waiting);
                    self.awaited = Some(Instant::now() + AWAITED_FOR);
                }
                let _ = writeln!(log.stamp(), "bluetooth: the offered transfer was {}", if accept { "accepted on the watch" } else if progress::decision().is_some() { "denied on the watch" } else { "not answered in time: denied" });
                let answer: &[u8] = if accept { b"OK\r\n" } else { b"ERROR DENIED\r\n" };
                let mut out = [0u8; 20];
                out[..2].copy_from_slice(&handle);
                out[2..2 + answer.len()].copy_from_slice(answer);
                if !link.send(CMD_SPP_DATA, &out[..2 + answer.len()]).await {
                    let _ = writeln!(log.stamp(), "bluetooth: answer could not be sent");
                }
                let _ = log.flush();
            }
        }
        // An accepted transfer the PC does not begin, or that is ended
        // on the watch before it began, is taken off the display again;
        // ended, it also loses its yes.
        if let Some(until) = self.awaited {
            if progress::cancelled() {
                let _ = writeln!(log.stamp(), "bluetooth: the accepted transfer was ended on the watch before it began");
                self.accepted = None;
            }
            if progress::cancelled() || Instant::now() > until {
                self.awaited = None;
                progress::end();
            }
        }
        if let State::Refusing { since, .. } = self.state {
            if since.elapsed() > REFUSE_FOR {
                self.state = State::Commands;
            }
        }
        let Some(packet) = link.receive_idle(wait).await else {
            if link.rx_errors != self.rx_errors_logged {
                self.rx_errors_logged = link.rx_errors;
                let _ = writeln!(log.stamp(), "cypress: {} UART receive errors so far", self.rx_errors_logged);
            }
            // An image nobody has reached half an hour after boot is of no
            // use and cannot be replaced: give up. No handshake means the
            // booking is still the stock firmware, so this reset goes there.
            // Not an image a PC has reached before, which stays.
            if !self.handshaken && !self.staying && Instant::now() > self.first_contact_deadline {
                let _ = writeln!(log.stamp(), "ota: no PC within 30 minutes of boot, returning to stock");
                let _ = log.flush();
                crate::hal::rtc::reset_on_the_second();
            }
            return Activity::Idle;
        };
        // Music or a sound on its way to headphones: the chip's request
        // is answered at once, with the link (`services::bluetooth::music`,
        // `services::bluetooth::tone`). The music comes first; what neither takes
        // is only logged.
        let streaming = self.tone.playing() || self.music.active();
        if matches!(
            packet.opcode,
            cypress::EVT_AUDIO_DATA_REQUEST | cypress::EVT_AUDIO_PLAYED_OUT | cypress::EVT_AUDIO_STARTED | cypress::EVT_AUDIO_ENDED | cypress::EVT_AUDIO_FILE_ERROR | cypress::EVT_AUDIO_DROP_ASKED | cypress::EVT_BUTTON_PLAY | cypress::EVT_BUTTON_PAUSE | cypress::EVT_BUTTON_NEXT | cypress::EVT_BUTTON_PREVIOUS
        ) || (packet.opcode == cypress::EVT_AUDIO_STATUS && packet.payload == [0] && streaming)
        {
            let opcode = packet.opcode;
            let mut start = [0u8; 8];
            let n = packet.payload.len().min(start.len());
            start[..n].copy_from_slice(&packet.payload[..n]);
            let taken = match crate::services::storage::files() {
                Some(files) => self.music.event(opcode, &start[..n], link, self.image_partition, files, log).await,
                None => false,
            };
            if !taken && !self.tone.event(opcode, &start[..n], link, log).await {
                let _ = writeln!(log.stamp(), "cypress event {:#06x}, {} bytes, first {:02x?}: neither music nor a sound takes it", opcode, n, &start[..n.min(2)]);
            }
            return Activity::Handled;
        }
        let opcode = packet.opcode;
        if opcode == cypress::EVT_HID_DATA {
            let mut start = [0u8; 4];
            let n = packet.payload.len().min(start.len());
            start[..n].copy_from_slice(&packet.payload[..n]);
            let this = (start, packet.payload.len().min(255) as u8);
            if this != self.nothing_last {
                self.nothing_last = this;
                let _ = writeln!(log.stamp(), "cypress: packet 0x0603 (data for an input device, which asks nothing of the watch); further ones like it are only counted");
                cypress::log_packet(log, &packet);
            }
            self.nothing_packets = self.nothing_packets.wrapping_add(1);
            return Activity::Nothing;
        }
        if opcode == cypress::EVT_LOCAL_BDA {
            // The answer to the main loop's question whether the chip
            // is still there: that it came is all there is to it. The
            // address stays out of the log.
            return Activity::Nothing;
        }
        if opcode != EVT_SPP_RX_DATA || packet.payload.len() < 2 {
            match opcode {
                EVT_SPP_CONNECTED => {
                    self.connected = true;
                    // Who it is, for the page of paired devices: the
                    // peer's address comes first, last byte first.
                    if packet.payload.len() >= 6 {
                        crate::services::bluetooth::pairing::serial_peer(&packet.payload[..6]);
                    }
                    let _ = writeln!(log.stamp(), "bluetooth: peer connected");
                }
                EVT_SPP_DISCONNECTED => {
                    let _ = writeln!(log.stamp(), "bluetooth: peer disconnected");
                    self.peer_gone(log);
                }
                cypress::EVT_DEVICE_STARTED => {
                    // Only a chip that has started afresh says this: it
                    // has forgotten the address, the keys and whoever
                    // was connected. The main loop sets it up again.
                    let _ = writeln!(log.stamp(), "cypress: the chip says it has started, while this firmware runs");
                    self.peer_gone(log);
                    self.chip_started = true;
                }
                EVT_SPP_TX_COMPLETE => {} // one per answer we send; not worth a log line
                _ => {
                    self.reconnect.event(opcode, packet.payload, log);
                    if !self.pairing.event(opcode, packet.payload, log) && !self.search.event(opcode, packet.payload, log) && !self.calls.event(opcode, packet.payload, log) {
                        cypress::log_packet(log, &packet);
                    }
                }
            }
            return Activity::Handled;
        }
        let handle = [packet.payload[0], packet.payload[1]];
        let data = &packet.payload[2..];
    
        // What to answer, decided while `packet` (borrowed from the link) is alive.
        let mut answer: &[u8] = b"";
        // An answer that is put together here, where `answer` is fixed text.
        let mut report = [0u8; 96];
        let mut report_len = 0;
        let mut install = false;
        let mut to_stock = false;
        let mut panic_asked = false;
        let mut hang_asked = false;
        let mut export: Option<([u8; 128], usize)> = None; // "<volume>:<path>" to send to the PC
        // The music files are to be listed for the PC, or one deleted:
        // done below, with the link.
        let mut list_music = false;
        let mut remove_music: Option<([u8; playlist::NAME_MAX], usize)> = None;
    
        match self.state {
            State::Commands => {
                let text = core::str::from_utf8(data).unwrap_or("");
                // A music file's title is the wearer's business: the
                // command that carries it is not written out.
                if text.starts_with("33") && text.contains("3:music/") {
                    let _ = writeln!(log.stamp(), "bluetooth rx: the command that opens the channel for a music file");
                } else if text.contains("AT^W301MUSICRM=") {
                    let _ = writeln!(log.stamp(), "bluetooth rx: the command that deletes a music file");
                } else {
                    let _ = writeln!(log.stamp(), "bluetooth rx: {:?}", text);
                }
                if text.contains("AT^W301OFFER") {
                    // Answered when the wearer has decided (see the top).
                    // A file to the PC is named in the offer; the
                    // wearer is shown the name.
                    let name = text.split_once("OFFER=GET,").map(|(_, name)| name.trim_end());
                    let what = if let Some(name) = name {
                        if holds_keys(name) {
                            Transfer::OfferedKeys
                        } else {
                            Transfer::OfferedGet
                        }
                    } else if text.contains("OFFER=LIST") {
                        Transfer::OfferedList
                    } else if text.contains("OFFER=STOCK") {
                        Transfer::OfferedStock
                    } else if text.contains("OFFER=TEST") {
                        Transfer::OfferedTest
                    } else if text.contains("OFFER=TIME") {
                        Transfer::OfferedTime
                    } else if text.contains("OFFER=PUT") {
                        Transfer::OfferedPut
                    } else if text.contains("OFFER=MUSICRM") {
                        Transfer::OfferedMusicDelete
                    } else if text.contains("OFFER=MUSIC") {
                        Transfer::OfferedMusic
                    } else {
                        Transfer::Offered
                    };
                    // A file without a name, or with one too long or
                    // too odd to show, is not asked about.
                    let showable = |name: &str| !name.is_empty() && name.len() <= NAME_MAX && name.bytes().all(|b| (0x21..0x7F).contains(&b));
                    if text.contains("OFFER=GET") && !name.is_some_and(showable) {
                        let _ = writeln!(log.stamp(), "bluetooth: a file is asked for without a name that can be shown: denied");
                        answer = b"ERROR DENIED\r\n";
                    } else {
                        self.offered_name = ([0; NAME_MAX], 0);
                        if let Some(name) = name {
                            self.offered_name.0[..name.len()].copy_from_slice(name.as_bytes());
                            self.offered_name.1 = name.len();
                            progress::begin_named(what, name.as_bytes());
                        } else {
                            progress::begin(what);
                        }
                        self.state = State::Offered { handle, until: Instant::now() + OFFER_FOR, what };
                        let _ = writeln!(log.stamp(), "bluetooth: a transfer is offered ({:?}); waiting for the wearer", what);
                    }
                } else if text.contains("AT^BLUETOOTH") {
                    answer = b"W301RUST OK\r\n";
                    self.handshaken = true;
                    if !self.staying && self.image_file_is_ours {
                        self.book_stay(log);
                    }
                    // A PC has reached this build: from its next start on
                    // it stays without one (`logic::stay`). Written
                    // once a start.
                    if self.staying && !self.marked {
                        self.marked = true;
                        let written = crate::services::storage::files().is_some_and(|files| mark_write(files, Mark { build: BUILD, unsettled: 0 }));
                        let _ = writeln!(log.stamp(), "ota: this build is marked as reached by a PC: {}", if written { "written" } else { "NOT written" });
                    }
                } else if text == "300\r" {
                    answer = b"300";
                } else if let Some(args) = text.strip_prefix("33").and_then(|t| t.strip_suffix('\r')) {
                    // "<ext>,<path>,<size>"
                    let mut parts = args.split(',');
                    let (_ext, path, size) = (parts.next(), parts.next(), parts.next());
                    let size = size.and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    answer = b"ERROR\r\n";
                    // A music file, if the wearer said yes to one.
                    let title = path.and_then(|p| p.strip_prefix("3:music/"));
                    if let Some(title) = title {
                        let accepted = self.take_accepted(Transfer::OfferedMusic);
                        if !accepted {
                            let _ = writeln!(log.stamp(), "music: a file that was not offered and accepted on the watch is refused");
                        } else if self.begin_music(title, size, log) {
                            self.state = State::Receiving { total: size, received: 0 };
                            self.chunk_len = 0;
                            self.receiving_since = Instant::now();
                            progress::begin(Transfer::ReceivingMusic);
                            answer = b"330";
                        } else {
                            // Accepted and shown, but it did not begin.
                            progress::end();
                        }
                    }
                    // Only a package the wearer said yes to, shortly before.
                    let accepted = title.is_none() && self.take_accepted(Transfer::Offered);
                    if !accepted && title.is_none() {
                        let _ = writeln!(log.stamp(), "ota: a package that was not offered and accepted on the watch is refused");
                    }
                    let acceptable = accepted && path == Some(PACKAGE_PATH) && size > PACKAGE_HEADER + 4;
                    let mut rebooked = true;
                    if acceptable {
                        self.ready_image = None;
                        // The image file is about to be overwritten: until the
                        // new one is verified, a reset must go to the stock app.
                        self.image_file_is_ours = false;
                        // No token either: the file it stands for goes.
                        kept::clear_token();
                        if self.staying {
                            self.staying = false;
                            rebooked = ticket::request_install(ticket::Source::PacketA, 0x8C).is_ok();
                            if !rebooked {
                                // Leave the file alone while the bootloader would still install it.
                                let _ = writeln!(log.stamp(), "ota: could not rebook the stock firmware");
                            }
                        }
                    }
                    if acceptable && rebooked {
                        match FileWriter::rewrite(self.image_partition, &["OTA", "STM32"], "stm32_app.bin") {
                            Ok(writer) => {
                                self.package = Some(Package::new(writer));
                                self.state = State::Receiving { total: size, received: 0 };
                                self.chunk_len = 0;
                                self.receiving_since = Instant::now();
                                progress::begin(Transfer::Receiving);
                                answer = b"330";
                                let _ = writeln!(log.stamp(), "ota: receiving package, {} bytes", size);
                            }
                            Err(step) => {
                                let _ = writeln!(log.stamp(), "ota: cannot open the image file (step {})", step);
                            }
                        }
                    } else if accepted && !acceptable {
                        let _ = writeln!(log.stamp(), "ota: only {} can be pushed", PACKAGE_PATH);
                    }
                    // Accepted and shown, but it did not begin.
                    if accepted && !matches!(self.state, State::Receiving { .. }) {
                        progress::end();
                    }
                } else if let Some(what) = text.strip_prefix("061").and_then(|t| t.strip_suffix('\r')) {
                    if self.take_accepted_file(what) {
                        let mut name = [0u8; 128];
                        let n = what.len().min(name.len());
                        name[..n].copy_from_slice(&what.as_bytes()[..n]);
                        export = Some((name, n));
                    } else {
                        let _ = writeln!(log.stamp(), "export: {} was not offered and accepted on the watch: refused", what);
                        answer = b"ERROR\r\n";
                    }
                } else if text.contains("FILE_EXPORT_OVER") {
                    // the PC's closing word after a file export; no answer
                } else if text.contains("FI^SETUNCOMPFLAG") {
                    answer = b"OK\r\n";
                } else if text.contains("FI^OTAUPDATE") {
                    install = self.ready_image.is_some();
                    answer = if install { b"OK\r\n" } else { b"ERROR\r\n" };
                } else if text.contains("AT^W301TIME?") {
                    report_len = clock::report(&mut report);
                } else if let Some((_, time)) = text.split_once("AT^W301TIME=") {
                    let accepted = self.take_accepted(Transfer::OfferedTime);
                    if !accepted {
                        let _ = writeln!(log.stamp(), "clock: setting it was not offered and accepted on the watch: refused");
                    }
                    answer = if accepted && clock::set_from_text(time.trim_end(), log) { b"OK\r\n" } else { b"ERROR\r\n" };
                } else if let Some((_, put)) = text.split_once("AT^W301PUT=") {
                    let accepted = self.take_accepted(Transfer::OfferedPut);
                    if !accepted {
                        let _ = writeln!(log.stamp(), "put: not offered and accepted on the watch: refused");
                    }
                    answer = if accepted && put_small_file(put.trim_end(), log) { b"OK\r\n" } else { b"ERROR\r\n" };
                } else if text.contains("AT^W301MUSIC?") {
                    if self.take_accepted(Transfer::OfferedList) {
                        list_music = true;
                    } else {
                        let _ = writeln!(log.stamp(), "music: the list was not offered and accepted on the watch: refused");
                        answer = b"ERROR\r\n";
                    }
                    progress::end();
                } else if let Some((_, name)) = text.split_once("AT^W301MUSICRM=") {
                    let name = name.trim_end();
                    if self.take_accepted(Transfer::OfferedMusicDelete) && name.len() <= playlist::NAME_MAX {
                        let mut kept = [0u8; playlist::NAME_MAX];
                        kept[..name.len()].copy_from_slice(name.as_bytes());
                        remove_music = Some((kept, name.len()));
                    } else {
                        let _ = writeln!(log.stamp(), "music: deleting was not offered and accepted on the watch: refused");
                        answer = b"ERROR\r\n";
                    }
                    progress::end();
                } else if text.contains("AT^W301STOCK") {
                    to_stock = self.take_accepted(Transfer::OfferedStock);
                    if !to_stock {
                        let _ = writeln!(log.stamp(), "bluetooth: the return to stock was not offered and accepted on the watch: refused");
                    }
                    answer = if to_stock { b"OK\r\n" } else { b"ERROR\r\n" };
                } else if text.contains("AT^W301PANIC") || text.contains("AT^W301HANG") {
                    // For trying what a fault leads to (`boot::faults`)
                    // and what a hang leads to (`boot::hang`).
                    let accepted = self.take_accepted(Transfer::OfferedTest);
                    if !accepted {
                        let _ = writeln!(log.stamp(), "bluetooth: a panic or a hang was not offered and accepted on the watch: refused");
                    }
                    panic_asked = accepted && text.contains("AT^W301PANIC");
                    hang_asked = accepted && text.contains("AT^W301HANG");
                    answer = if accepted { b"OK\r\n" } else { b"ERROR\r\n" };
                } else {
                    answer = b"ERROR\r\n";
                }
            }
            // Nothing is taken while the wearer decides.
            State::Offered { .. } => {}
            State::Refusing { answer_at, .. } => {
                let now = Instant::now();
                if now >= answer_at {
                    answer = b"311";
                    self.state = State::Refusing { since: now, answer_at: now + Duration::from_millis(500) };
                } else {
                    self.state = State::Refusing { since: now, answer_at };
                }
            }
            State::Receiving { total, received } => {
                // Chunks are sent one at a time; the sender waits for 310/311.
                let expect = (total - received).min(CHUNK_DATA) + 4;
                let n = data.len().min(expect - self.chunk_len);
                self.chunk[self.chunk_len..self.chunk_len + n].copy_from_slice(&data[..n]);
                self.chunk_len += n;
                if self.chunk_len == expect {
                    let (body, crc) = self.chunk[..expect].split_at(expect - 4);
                    self.chunk_len = 0;
                    if !crc32_update(0xFFFF_FFFF, body) != u32::from_le_bytes([crc[0], crc[1], crc[2], crc[3]]) {
                        answer = b"311";
                    } else {
                        if let Some(p) = self.package.as_mut() {
                            p.feed(body, total);
                        }
                        if let Some(music) = self.music_in.as_mut() {
                            music.failed |= music.writer.write(body).is_err();
                        }
                        let received = received + body.len();
                        answer = b"310";
                        progress::at(received, total);
                        if received == total {
                            self.state = State::Commands;
                            progress::end();
                            if self.music_in.is_some() {
                                let _ = writeln!(log.stamp(), "music: {} bytes arrived in {} s", total, self.receiving_since.elapsed().as_secs());
                                // Not stored: the sender is told "again",
                                // at which it gives up with an error.
                                if !self.end_music(true, log) {
                                    answer = b"311";
                                    self.state = State::Refusing { since: Instant::now(), answer_at: Instant::now() + Duration::from_millis(500) };
                                }
                            }
                            match self.package.take().map(|p| p.finish(total)) {
                                Some(Ok(len)) => {
                                    self.ready_image = Some(len);
                                    let _ = writeln!(log.stamp(), "ota: package complete after {} s, image of {} bytes verified", self.receiving_since.elapsed().as_secs(), len);
                                }
                                Some(Err(reason)) => {
                                    let _ = writeln!(log.stamp(), "ota: package rejected: {}", reason);
                                }
                                None => {}
                            }
                        } else {
                            self.state = State::Receiving { total, received };
                        }
                    }
                }
            }
        }
    
        if report_len > 0 {
            answer = &report[..report_len];
        }
        if !answer.is_empty() {
            let mut out = [0u8; 100];
            out[..2].copy_from_slice(&handle);
            out[2..2 + answer.len()].copy_from_slice(answer);
            if !link.send(CMD_SPP_DATA, &out[..2 + answer.len()]).await {
                let _ = writeln!(log.stamp(), "bluetooth: answer could not be sent");
            }
        }
    
        if list_music {
            // A line a file: what the player calls it, a tab, its size.
            let mut sent = Ok(false);
            for n in 0..crate::services::bluetooth::music::count() {
                let Some(track) = crate::services::bluetooth::music::track(n) else {
                    break;
                };
                let mut line = [0u8; playlist::NAME_MAX + 16];
                let name = track.shown().as_bytes();
                line[..name.len()].copy_from_slice(name);
                let mut rest = Cursor { bytes: &mut line[name.len()..], len: 0 };
                let _ = write!(rest, "\t{}\r\n", track.size);
                let len = name.len() + rest.len;
                sent = spp_send(link, handle, &line[..len]).await;
                if sent.is_err() {
                    break;
                }
            }
            if sent.is_ok() {
                sent = spp_send(link, handle, b"OK\r\n").await;
            }
            let _ = writeln!(log.stamp(), "music: the list of {} files was sent to the PC: {:?}", crate::services::bluetooth::music::count(), sent.map(|_| ()));
        }
        if let Some((name, n)) = remove_music {
            let name = core::str::from_utf8(&name[..n]).unwrap_or("");
            let removed = match crate::services::storage::files() {
                Some(files) => self.music.remove_title(name, link, self.image_partition, files, log).await,
                None => false,
            };
            let answer: &[u8] = if removed { b"OK\r\n" } else { b"ERROR\r\n" };
            if spp_send(link, handle, answer).await.is_err() {
                let _ = writeln!(log.stamp(), "bluetooth: answer could not be sent");
            }
        }

        if let Some((name, n)) = export {
            let what = core::str::from_utf8(&name[..n]).unwrap_or("");
            // Write out what is still in RAM first, so a pulled log is complete.
            let _ = log.flush();
            let sent = export_file(link, handle, what, self.chunk).await;
            match sent {
                Ok(bytes) => {
                    let _ = writeln!(log.stamp(), "export: sent {} ({} bytes)", what, bytes);
                }
                Err(reason) => {
                    let _ = writeln!(log.stamp(), "export of {} failed: {}", what, reason);
                }
            }
        }
    
        if panic_asked {
            Timer::after_millis(300).await; // let the answer reach the PC
            let _ = writeln!(log.stamp(), "bluetooth: a panic was asked for");
            let _ = log.flush();
            panic!("asked for by the PC");
        }
        if hang_asked {
            Timer::after_millis(300).await; // let the answer reach the PC
            let _ = writeln!(log.stamp(), "bluetooth: a hang was asked for; the watchdog ends it in about 20 s");
            let _ = log.flush();
            #[allow(clippy::empty_loop)]
            loop {
                core::hint::spin_loop();
            }
        }
        if install || to_stock {
            Timer::after_millis(300).await; // let the answer reach the PC
            if install {
                let _ = writeln!(log.stamp(), "ota: installing the received image, rebooting");
                // Asked for, so this start does not count among those
                // that did not settle.
                settle(log);
                let _ = log.flush();
                // The bootloader installs 1:ota/stm32/stm32_app.bin on the next reset.
                let booked = ticket::request_install(ticket::Source::Ota, 0x8A);
                if booked.is_err() {
                    // The earlier ticket (back to the stock app) is still in place.
                    let _ = writeln!(log.stamp(), "ota: could not book the install");
                    let _ = log.flush();
                }
            } else {
                let _ = writeln!(log.stamp(), "bluetooth: return to the stock firmware requested");
                let _ = log.flush();
                if ticket::request_install(ticket::Source::PacketA, 0x8C).is_err() {
                    let _ = writeln!(log.stamp(), "bluetooth: could not book the stock firmware; staying");
                    let _ = log.flush();
                    return Activity::Handled;
                }
                kept::clear_token();
            }
            crate::hal::rtc::reset_on_the_second();
        }
        Activity::Handled
    }
}

/// Send one serial-port packet and wait until the chip has passed it on.
/// Returns true if the PC's frame confirmation ("062") arrived meanwhile:
/// the PC can answer before the chip reports the last packet as sent, and
/// that answer must not get lost.
async fn spp_send(link: &mut Link, handle: [u8; 2], data: &[u8]) -> Result<bool, &'static str> {
    let mut out = [0u8; 2 + SPP_MAX_DATA];
    out[..2].copy_from_slice(&handle);
    out[2..2 + data.len()].copy_from_slice(data);
    if !link.send(CMD_SPP_DATA, &out[..2 + data.len()]).await {
        return Err("the chip does not take data");
    }
    let mut confirmed = false;
    for _ in 0..6 {
        match link.receive(Duration::from_millis(500)).await {
            Some(p) if p.opcode == EVT_SPP_TX_COMPLETE => return Ok(confirmed),
            Some(p) if p.opcode == EVT_SPP_DISCONNECTED => return Err("the PC disconnected"),
            Some(p) if is_frame_confirmation(&p) => confirmed = true,
            _ => {}
        }
    }
    Err("no confirmation from the chip")
}

fn is_frame_confirmation(p: &cypress::Packet<'_>) -> bool {
    p.opcode == EVT_SPP_RX_DATA && p.payload.len() > 2 && p.payload[2..].starts_with(b"062")
}

/// Send the file named by `what` ("<volume>:<path>") to the PC in the stock
/// export format. `buf` is scratch space. Returns the number of bytes sent.
/// A missing file is answered like an empty one, with just the closing word.
async fn export_file(
    link: &mut Link,
    handle: [u8; 2],
    what: &str,
    buf: &mut [u8; CHUNK_DATA + 4],
) -> Result<usize, &'static str> {
    let mut reader = None;
    let mut problem = None;
    match what.split_once(':') {
        Some((volume, path)) => match volume.parse::<usize>() {
            Ok(v) if v < 4 => match storage::inspect(v) {
                Ok(partition) => match FileReader::open(partition, path) {
                    Ok(r) => reader = Some(r),
                    Err(_) => problem = Some("file not found"),
                },
                Err(_) => problem = Some("volume not readable"),
            },
            _ => problem = Some("no such volume"),
        },
        None => problem = Some("name must be <volume>:<path>"),
    }

    let mut total = 0usize;
    let mut result = Ok(());
    if let Some(reader) = reader.as_mut() {
        let mut left = reader.len() as usize;
        let whole = left;
        progress::begin(Transfer::Sending);
        while left > 0 && result.is_ok() {
            if progress::cancelled() {
                result = Err("ended on the watch");
                break;
            }
            let n = left.min(EXPORT_FRAME);
            // Frame: 0x40, length (u32 big-endian), data.
            buf[0] = 0x40;
            buf[1..5].copy_from_slice(&(n as u32).to_be_bytes());
            match reader.read(&mut buf[5..5 + n]) {
                Ok(got) if got == n => {}
                _ => {
                    result = Err("reading the file failed");
                    break;
                }
            }
            let mut confirmed = false;
            for piece in buf[..5 + n].chunks(SPP_MAX_DATA) {
                match spp_send(link, handle, piece).await {
                    Ok(early) => confirmed |= early,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            if result.is_err() {
                break;
            }
            total += n;
            left -= n;
            progress::at(total, whole);
            // The PC confirms every frame with "062\r".
            for _ in 0..40 {
                if confirmed {
                    break;
                }
                match link.receive(Duration::from_millis(500)).await {
                    Some(p) if is_frame_confirmation(&p) => confirmed = true,
                    Some(p) if p.opcode == EVT_SPP_DISCONNECTED => break,
                    _ => {}
                }
            }
            if !confirmed {
                result = Err("the PC did not confirm a frame");
            }
        }
    }
    progress::end();
    if let Some(reader) = reader {
        reader.close();
    }
    result?;
    let _ = spp_send(link, handle, b"AT^FILE_EXPORT_OVER").await?;
    match problem {
        Some(reason) => Err(reason),
        None => Ok(total),
    }
}

/// "AT^W301PUT=<NAME>,<hex>": write a small file into the log folder of
/// the log volume, in place of one of that name. For the few files this
/// firmware reads but does not carry (the amplifier's patch and
/// settings, see `drivers::audio`). The name is a short one of capitals
/// and digits with an extension; the content comes as hex in the same
/// packet, so 440 bytes are the most.
fn put_small_file(put: &str, log: &mut Log) -> bool {
    let Some((name, hex)) = put.split_once(',') else {
        return false;
    };
    let named_well = name.len() <= 12
        && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.')
        && name.split_once('.').is_some_and(|(stem, ext)| (1..=8).contains(&stem.len()) && (1..=3).contains(&ext.len()) && !ext.contains('.'));
    // Not over the log, the settings or what the firmware keeps there.
    let reserved = ["RUST.LOG", "RUST.OLD", "RUST.CFG", "RUST.DAY", MARK_FILE, "PAIRS.BAK"].contains(&name);
    let mut content = [0u8; 440];
    let digits = hex.as_bytes();
    if !named_well || reserved || digits.is_empty() || digits.len() % 2 != 0 || digits.len() / 2 > content.len() {
        let _ = writeln!(log.stamp(), "put: refused (name {:?}, {} hex digits)", name, digits.len());
        return false;
    }
    let length = digits.len() / 2;
    for (byte, pair) in content.iter_mut().zip(digits.chunks_exact(2)) {
        let digit = |d: u8| (d as char).to_digit(16);
        let (Some(high), Some(low)) = (digit(pair[0]), digit(pair[1])) else {
            let _ = writeln!(log.stamp(), "put: refused, {:?} is not hex", name);
            return false;
        };
        *byte = (high << 4 | low) as u8;
    }
    let Some(partition) = crate::services::storage::files() else {
        return false;
    };
    let written = (|| {
        // The file has to exist before it can be rewritten.
        storage::append(partition, "LOG", name, &[]).map_err(|_| 1u8)?;
        let mut writer = FileWriter::rewrite(partition, &["LOG"], name).map_err(|_| 2u8)?;
        writer.write(&content[..length]).map_err(|()| 3u8)?;
        writer.finish().map_err(|()| 4u8)
    })();
    match written {
        Ok(()) => {
            let _ = writeln!(log.stamp(), "put: 3:log/{} written, {} bytes", name, length);
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "put: 3:log/{} could NOT be written (step {})", name, step);
        }
    }
    written.is_ok()
}
