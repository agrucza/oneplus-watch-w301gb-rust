//! What a command of the PC leads to once its answer is sent: the
//! things that need the link again or end in a reset (see the opening
//! comment of `server`).

use core::fmt::Write;

use embassy_time::Timer;

use super::Server;
use crate::boot::{kept, ticket};
use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::logic::text::Cursor;
use crate::system::bluetooth::pc::files::export_file;
use crate::system::bluetooth::pc::serial::{spp_send, PC_GONE};
use crate::system::bluetooth::pc::streams::Streams;
use crate::system::bluetooth::playlist;
use crate::system::stay::settle;

/// What is to be done after the answer to a command.
pub(super) enum After {
    Nothing,
    /// The music files are listed for the PC.
    ListMusic,
    /// The music file of this name (and its length) is deleted.
    RemoveMusic([u8; playlist::NAME_MAX], usize),
    /// The file "<volume>:<path>" (and its length) goes to the PC.
    Export([u8; 128], usize),
    /// A panic and a hang, to try what they lead to.
    Panic,
    Hang,
    /// The image that was received is installed.
    Install,
    /// The watch returns to the stock firmware.
    ToStock,
}

impl Server {
    /// Do `after`, for the PC connected as `handle`. An install and a
    /// return to the stock firmware end in a reset from in here.
    pub(super) async fn after_answer(&mut self, after: After, link: &mut Link, handle: [u8; 2], log: &mut Log) {
        match after {
            After::Nothing => {}
            After::ListMusic => {
                // A line a file: what the player calls it, a tab, its size.
                let mut sent = Ok(false);
                for n in 0..self.music.count() {
                    let Some(track) = self.music.track(n) else {
                        break;
                    };
                    let mut line = [0u8; playlist::NAME_MAX + 16];
                    let name = track.shown().as_bytes();
                    line[..name.len()].copy_from_slice(name);
                    let mut rest = Cursor::new(&mut line[name.len()..]);
                    let _ = write!(rest, "\t{}\r\n", track.size);
                    let len = name.len() + rest.len();
                    let mut streams = Streams { music: &mut self.music, tone: &mut self.tone, image: self.image_partition };
                    sent = spp_send(link, handle, &line[..len], &mut streams, log).await;
                    if sent.is_err() {
                        break;
                    }
                }
                if sent.is_ok() {
                    let mut streams = Streams { music: &mut self.music, tone: &mut self.tone, image: self.image_partition };
                    sent = spp_send(link, handle, b"OK\r\n", &mut streams, log).await;
                }
                let _ = writeln!(log.stamp(), "music: the list of {} files was sent to the PC: {:?}", self.music.count(), sent.map(|_| ()));
                if sent == Err(PC_GONE) {
                    self.peer_gone(log);
                }
            }
            After::RemoveMusic(name, n) => {
                let name = core::str::from_utf8(&name[..n]).unwrap_or("");
                let removed = match crate::system::storage::files() {
                    Some(files) => self.music.remove_title(name, link, self.image_partition, files, log).await,
                    None => false,
                };
                let answer: &[u8] = if removed { b"OK\r\n" } else { b"ERROR\r\n" };
                let mut streams = Streams { music: &mut self.music, tone: &mut self.tone, image: self.image_partition };
                let sent = spp_send(link, handle, answer, &mut streams, log).await;
                if sent.is_err() {
                    let _ = writeln!(log.stamp(), "bluetooth: answer could not be sent");
                }
                if sent == Err(PC_GONE) {
                    self.peer_gone(log);
                }
            }
            After::Export(name, n) => {
                let what = core::str::from_utf8(&name[..n]).unwrap_or("");
                // Write out what is still in RAM first, so a pulled log is complete.
                let _ = log.flush();
                let mut streams = Streams { music: &mut self.music, tone: &mut self.tone, image: self.image_partition };
                let sent = export_file(link, handle, what, self.chunk, &mut streams, log).await;
                match sent {
                    Ok(bytes) => {
                        let _ = writeln!(log.stamp(), "export: sent {} ({} bytes)", what, bytes);
                    }
                    Err(reason) => {
                        let _ = writeln!(log.stamp(), "export of {} failed: {}", what, reason);
                        if reason == PC_GONE {
                            self.peer_gone(log);
                        }
                    }
                }
            }
            After::Panic => {
                Timer::after_millis(300).await; // let the answer reach the PC
                let _ = writeln!(log.stamp(), "bluetooth: a panic was asked for");
                let _ = log.flush();
                panic!("asked for by the PC");
            }
            After::Hang => {
                Timer::after_millis(300).await; // let the answer reach the PC
                let _ = writeln!(log.stamp(), "bluetooth: a hang was asked for; the watchdog ends it in about 20 s");
                let _ = log.flush();
                #[allow(clippy::empty_loop)]
                loop {
                    core::hint::spin_loop();
                }
            }
            After::Install => {
                Timer::after_millis(300).await; // let the answer reach the PC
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
                crate::hal::rtc::reset_on_the_second();
            }
            After::ToStock => {
                Timer::after_millis(300).await; // let the answer reach the PC
                let _ = writeln!(log.stamp(), "bluetooth: return to the stock firmware requested");
                let _ = log.flush();
                if ticket::request_install(ticket::Source::PacketA, 0x8C).is_err() {
                    let _ = writeln!(log.stamp(), "bluetooth: could not book the stock firmware; staying");
                    let _ = log.flush();
                    return;
                }
                kept::clear_token();
                crate::hal::rtc::reset_on_the_second();
            }
        }
    }
}
