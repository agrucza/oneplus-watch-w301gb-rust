//! The Bluetooth chip's packets that belong to the music: its requests
//! for the next piece of the file, which are answered here, what it
//! says of the stream, and the headphones' buttons (see the opening
//! comment of `music`).

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::{current, say, set_state, state, Music, State};
use crate::bus::bluetooth::{MusicRequest, MUSIC};
use crate::drivers::cypress::{self, Link};
use crate::log::Log;
use crate::system::bluetooth::playlist::{self, PIECE};
use crate::system::storage::Partition;

/// The piece being sent: its number in two bytes, then the file's bytes.
pub(super) fn piece() -> &'static mut [u8; 2 + PIECE as usize] {
    static mut BUFFER: [u8; 2 + PIECE as usize] = [0; 2 + PIECE as usize];
    // Safety: only the main task runs this, one use at a time.
    unsafe { &mut *(&raw mut BUFFER) }
}

impl Music {
    /// Take a packet from the chip if it belongs to the music; `start`
    /// is the beginning of its payload. Requests are answered here.
    pub async fn event(&mut self, opcode: u16, start: &[u8], link: &mut Link, image: Partition, files: Partition, log: &mut Log) -> bool {
        self.settle(opcode);
        match opcode {
            cypress::EVT_AUDIO_STATUS => self.playing.is_some() && start == [0],
            cypress::EVT_AUDIO_DATA_REQUEST => {
                let Some(playing) = self.playing.as_mut() else {
                    return self.pending.is_some();
                };
                if start.len() < 6 || playing.paused {
                    return true;
                }
                let want = u16::from_le_bytes([start[2], start[3]]) as u32;
                let waited = playing.last_request.elapsed().as_millis() as u32;
                playing.last_request = Instant::now();
                playing.requests += 1;
                if playing.requests > 1 {
                    playing.slowest_ms = playing.slowest_ms.max(waited);
                }
                if playing.requests <= 6 {
                    let _ = writeln!(log.stamp(), "music: request {}: wants piece {}, has {}, {} ms after the one before", playing.requests, want, u16::from_le_bytes([start[4], start[5]]), waited);
                }
                if state() == State::Starting {
                    set_state(State::Playing);
                }
                // Whatever the chip asks for first is the place it was
                // started at, and its piece 0 always is.
                if want == 0 {
                    playing.origin = playing.from as i64;
                } else if playing.fresh {
                    playing.origin = playing.from as i64 - want as i64 * PIECE as i64;
                    let _ = writeln!(log.stamp(), "music: the chip begins with piece {}", want);
                }
                playing.fresh = false;
                let mut sent = true;
                let mut last = true;
                if let Some((at, len)) = playlist::piece(playing.size, playing.origin, want) {
                    if at != playing.position {
                        playing.jumps += 1;
                        if playing.jumps <= 6 {
                            let _ = writeln!(log.stamp(), "music: on to byte {} of the file, from byte {}; the chip asked for piece {}", at, playing.position, want);
                        }
                        sent = playing.file.seek(at).is_ok();
                    }
                    let buffer = piece();
                    buffer[..2].copy_from_slice(&(want as u16).to_le_bytes());
                    let read = if sent { playing.file.read(&mut buffer[2..2 + len]).unwrap_or(0) } else { 0 };
                    playing.position = at + read as u32;
                    sent = read == len && link.send(cypress::CMD_AUDIO_DATA, &buffer[..2 + len]).await;
                    last = at + len as u32 >= playing.size;
                    let percent = (playing.position as u64 * 100 / playing.size.max(1) as u64) as u8;
                    if MUSIC.get().percent != percent {
                        say(|now| now.percent = percent);
                        crate::hal::wake::nudge();
                    }
                }
                if sent && last && !playing.ended {
                    playing.ended = true;
                    sent = if playing.codec == 0 { link.send(cypress::CMD_AUDIO_NO_MORE, &[1, 0]).await } else { link.send(cypress::CMD_PLAYER_STATUS, &[0; 9]).await && link.send(cypress::CMD_AUDIO_STOP, &[1, 0]).await };
                    let _ = writeln!(log.stamp(), "music: the last piece is out, the chip is told; {} requests", playing.requests);
                }
                if !sent {
                    let _ = writeln!(log.stamp(), "music: a piece could NOT be read or sent");
                    self.close();
                    self.pending = None;
                    let _ = self.send_stop(link).await;
                    set_state(State::Failed);
                }
                true
            }
            cypress::EVT_AUDIO_STARTED if self.playing.is_some() => {
                let sent = link.send(cypress::CMD_AUDIO_VOLUME, &[crate::system::bluetooth::tone::FULL]).await;
                let _ = writeln!(log.stamp(), "music: the chip says it has started; its full level {}", if sent { "sent" } else { "NOT sent" });
                self.ask_headphones(link, log).await;
                true
            }
            cypress::EVT_AUDIO_PLAYED_OUT if self.active() => {
                let _ = writeln!(log.stamp(), "music: the chip says it has played out what it was given ({:?})", start.first());
                // A sound's own "played out" (2) is not the music's, and
                // in a pause nothing follows by itself.
                let in_pause = self.pending.is_none() && self.playing.as_ref().is_some_and(|p| p.paused);
                if start.first() != Some(&2) && !in_pause {
                    self.refused = 0;
                    self.finished(link, image, files, log).await;
                }
                true
            }
            // The stream has stopped. Measured: this follows a pause
            // half a second later, so by itself it does not say that
            // the file is through.
            cypress::EVT_AUDIO_ENDED if self.active() => {
                let (paused, ended) = self.playing.as_ref().map_or((false, false), |p| (p.paused, p.ended));
                let _ = writeln!(log.stamp(), "music: the chip says the stream has stopped; paused {}, end told {}, a track waiting {}", paused, ended, self.pending.is_some());
                if self.pending.is_some() || ended {
                    // Stopped for the next file, or after the last piece.
                    self.refused = 0;
                    self.finished(link, image, files, log).await;
                } else if self.playing.as_ref().is_some_and(|p| p.started.elapsed() < Duration::from_millis(1500)) {
                    // About the file stopped just before this one.
                } else if !paused {
                    // Not asked for from here: the chip gave up.
                    self.close();
                    say(|now| now.percent = 0);
                    set_state(State::Stopped);
                }
                true
            }
            cypress::EVT_AUDIO_FILE_ERROR if self.playing.is_some() => {
                self.refused += 1;
                let _ = writeln!(log.stamp(), "music: the chip cannot play track {} ({} in a row)", current() + 1, self.refused);
                let _ = link.send(cypress::CMD_AUDIO_DROP, &[]).await;
                if self.refused as usize >= self.count() {
                    self.close();
                    self.pending = None;
                    set_state(State::Failed);
                } else {
                    self.finished(link, image, files, log).await;
                }
                true
            }
            cypress::EVT_AUDIO_DROP_ASKED if self.playing.is_some() => {
                let _ = writeln!(log.stamp(), "music: the chip asks whether to drop what it holds: told to");
                let _ = link.send(cypress::CMD_AUDIO_DROP, &[]).await;
                true
            }
            // The headphones' buttons.
            cypress::EVT_BUTTON_PLAY | cypress::EVT_BUTTON_PAUSE | cypress::EVT_BUTTON_NEXT | cypress::EVT_BUTTON_PREVIOUS => {
                let _ = writeln!(log.stamp(), "music: a button on the headphones ({:#06x}, {} bytes)", opcode, start.len());
                // Asked as the page asks, so the last request counts.
                crate::bus::bluetooth::ask_music(match opcode {
                    cypress::EVT_BUTTON_NEXT => MusicRequest::Next,
                    cypress::EVT_BUTTON_PREVIOUS => MusicRequest::Previous,
                    _ => MusicRequest::Toggle,
                });
                true
            }
            _ => false,
        }
    }
}
