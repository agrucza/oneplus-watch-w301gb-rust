//! What comes in as a stream of pieces: the firmware package or a
//! music file, from the command that opens the channel for it to its
//! last piece, and what is done with the pieces a sender goes on
//! sending after the wearer has ended it (see the opening comment of
//! `server`).

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::{Server, State, CHUNK_DATA};
use crate::boot::{kept, ticket};
use crate::log::Log;
use crate::logic::checksum::crc32_update;
use crate::logic::transfer::Transfer;
use crate::system::bluetooth::pc::package::{Package, PACKAGE_HEADER};
use crate::system::bluetooth::pc::progress;
use crate::system::storage::FileWriter;


const PACKAGE_PATH: &str = "1:B280STM32_ota.bin";

/// How long after the last data of a refused package the sender counts
/// as gone.
const REFUSE_FOR: Duration = Duration::from_secs(15);

impl Server {
    /// Before a packet is waited for: what is coming in is given up if
    /// the wearer has ended it on the watch
    /// (`bus::bluetooth::TransferRequest::End`); from then on the sender
    /// is refused (`State::Refusing`).
    pub(super) fn end_if_asked(&mut self, log: &mut Log) {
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
    }

    /// Before a packet is waited for: a sender that was refused and
    /// has been silent for `REFUSE_FOR` counts as gone.
    pub(super) fn refusing_over(&mut self) {
        if let State::Refusing { since, .. } = self.state {
            if since.elapsed() > REFUSE_FOR {
                self.state = State::Commands;
            }
        }
    }

    /// "33<ext>,<path>,<size>", of which `args` is what follows the
    /// "33": the channel for a file is to be opened. It is, for a music
    /// file or the firmware package the wearer said yes to shortly
    /// before. The answer to send: "330" if it is open.
    pub(super) fn open_channel(&mut self, args: &str, log: &mut Log) -> &'static [u8] {
        // "<ext>,<path>,<size>"
        let mut parts = args.split(',');
        let (_ext, path, size) = (parts.next(), parts.next(), parts.next());
        let size = size.and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let mut answer: &'static [u8] = b"ERROR\r\n";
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
                progress::begin_sized(Transfer::ReceivingMusic, size);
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
                    progress::begin_sized(Transfer::Receiving, size);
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
        answer
    }

    /// Data from a sender that was refused: it is dropped. The answer
    /// to send: "311", but not more often than every half second.
    pub(super) fn refuse_more(&mut self, answer_at: Instant) -> &'static [u8] {
        let mut answer: &'static [u8] = b"";
        let now = Instant::now();
        if now >= answer_at {
            answer = b"311";
            self.state = State::Refusing { since: now, answer_at: now + Duration::from_millis(500) };
        } else {
            self.state = State::Refusing { since: now, answer_at };
        }
        answer
    }

    /// `data` of what is coming in, of which `received` of `total`
    /// bytes are there. A piece that is whole is checked and written;
    /// with the last one the file is closed. The answer to send: none
    /// while the piece is not whole, then "310", or "311" for a piece
    /// to send again.
    pub(super) fn piece_in(&mut self, data: &[u8], total: usize, received: usize, log: &mut Log) -> &'static [u8] {
        let mut answer: &'static [u8] = b"";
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
        answer
    }
}
