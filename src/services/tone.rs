//! A sound file played to connected headphones.
//!
//! The Bluetooth chip takes the samples over the serial line, as the
//! stock firmware sends them (B.70: start 0x0806769E, what is sent
//! 0x080678FC, the answer to a request 0x080642D6 and 0x08067B02):
//!
//! - 0x050C with 1, the volume (0x051B, 0 to 15), then 0x050D with the
//!   bytes 44 AC (44100). The level sent is always the full one, and
//!   the headphones are asked for their own volume (0x1113).
//! - The chip asks for data (event 0x050A; bytes 2..3 the piece it
//!   wants, 4..5 the piece it has). Each request is answered with one
//!   piece: 0x0508, the piece's number, up to 0x1400 bytes. The piece
//!   wanted again is sent again; the one after the last, or 0 while the
//!   chip has 0, is the next.
//! - What is sent is 100 ms of silence, the file's samples, 300 ms of
//!   silence; no header. After the last piece 0x0509 with 02 00.
//! - The chip says when it has played everything (event 0x0512 with 2).
//!
//! The stock firmware answers a request from its interrupt handler;
//! here the main loop does, a pass later.

use core::fmt::Write;
use core::sync::atomic::{AtomicU8, Ordering};

use embassy_time::{Duration, Instant};

use crate::drivers::cypress::{self, Link};
use crate::services::log::Log;
use crate::services::storage::{FileReader, Partition};
use crate::services::wav;

/// The most bytes of sound in one piece.
const PIECE: usize = 0x1400;
/// The chip's own level for what goes to headphones, of 15: always
/// full. How loud it is in the ears is the headphones' own volume.
pub const FULL: u8 = 15;
/// The headphones' own volume, in hundredths, for the four steps of
/// the watch's volume setting (the user's decision, who found 100 too
/// loud; measured: the chip takes the command and the headphones
/// answer with what they took).
pub const HEADPHONES: [u8; 4] = [40, 55, 70, 85];
/// Without a request for this long the sound is given up; the stock
/// firmware's watchdog allows about as much.
const QUIET: Duration = Duration::from_millis(3000);

/// How far a sound is, for the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Idle,
    Playing,
    /// The chip said it has played everything.
    Played,
    /// The file could not be used, the chip could not be told, or it
    /// stopped asking.
    Failed,
}

static STATE: AtomicU8 = AtomicU8::new(0);
/// A sound asked for: its number in the list of sounds plus 1.
static ASKED: AtomicU8 = AtomicU8::new(0);

pub fn state() -> State {
    match STATE.load(Ordering::Relaxed) {
        1 => State::Playing,
        2 => State::Played,
        3 => State::Failed,
        _ => State::Idle,
    }
}

fn set_state(state: State) {
    STATE.store(state as u8, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// Ask for the test sound to be played (the display task).
pub fn play() {
    ASKED.store(1, Ordering::Relaxed);
    crate::hal::wake::nudge();
}

/// Whether the test sound was asked for; taken by the main loop.
pub fn take_asked() -> bool {
    ASKED.swap(0, Ordering::Relaxed) != 0
}

/// Forget how the last sound went (the display task, on leaving the page).
pub fn clear() {
    if matches!(state(), State::Played | State::Failed) {
        STATE.store(0, Ordering::Relaxed);
    }
}

/// The piece being sent: its number in two bytes, then the sound.
fn piece() -> &'static mut [u8; 2 + PIECE] {
    static mut BUFFER: [u8; 2 + PIECE] = [0; 2 + PIECE];
    // Safety: only the main task runs this, one use at a time.
    unsafe { &mut *(&raw mut BUFFER) }
}

/// A sound on its way.
struct Playing {
    file: FileReader,
    /// Bytes still to send: silence, samples, silence.
    lead: u32,
    samples: u32,
    tail: u32,
    /// The number of the piece in the buffer; 0xFFFF before the first.
    current: u32,
    /// How many bytes of sound the buffer holds.
    filled: usize,
    /// The end was told to the chip.
    ended: bool,
    last_request: Instant,
    started: Instant,
    requests: u16,
    repeats: u16,
    slowest_ms: u32,
    /// Answers of the chip to the pieces, which are not logged one by one.
    statuses: u16,
}

pub struct Tone {
    playing: Option<Playing>,
}

impl Tone {
    pub const fn new() -> Self {
        Self { playing: None }
    }

    /// True while a sound is on its way.
    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// End the sound early: nothing more is sent, and the chip is told
    /// so at its next request.
    pub fn cut(&mut self) {
        if let Some(playing) = self.playing.as_mut() {
            playing.lead = 0;
            playing.samples = 0;
            playing.tail = 0;
        }
    }

    fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            playing.file.close();
        }
    }

    /// Fill the buffer with the next piece; false if nothing is left.
    fn next_piece(playing: &mut Playing) -> bool {
        let buffer = &mut piece()[2..];
        let mut filled = 0;
        while filled < PIECE {
            let room = PIECE - filled;
            if playing.lead > 0 {
                let n = room.min(playing.lead as usize);
                buffer[filled..filled + n].fill(0);
                playing.lead -= n as u32;
                filled += n;
            } else if playing.samples > 0 {
                let n = room.min(playing.samples as usize);
                let read = playing.file.read(&mut buffer[filled..filled + n]).unwrap_or(0);
                if read == 0 {
                    // Shorter than its head says: the rest is left out.
                    playing.samples = 0;
                    continue;
                }
                playing.samples -= read as u32;
                filled += read;
            } else if playing.tail > 0 {
                let n = room.min(playing.tail as usize);
                buffer[filled..filled + n].fill(0);
                playing.tail -= n as u32;
                filled += n;
            } else {
                break;
            }
        }
        playing.filled = filled;
        filled > 0
    }

    /// Take a packet from the chip if it belongs to a sound. Requests
    /// are answered here, so that nothing else comes in between.
    pub async fn event(&mut self, opcode: u16, payload: &[u8], link: &mut Link, log: &mut Log) -> bool {
        match opcode {
            // The chip's "taken" to every piece: counted, not logged.
            cypress::EVT_AUDIO_STATUS => match self.playing.as_mut() {
                Some(playing) if payload == [0] => {
                    playing.statuses += 1;
                    true
                }
                _ => false,
            },
            cypress::EVT_AUDIO_DATA_REQUEST => {
                let Some(playing) = self.playing.as_mut() else {
                    let _ = writeln!(log.stamp(), "tone: the chip asks for data and nothing is playing, {} bytes", payload.len());
                    return true;
                };
                if payload.len() < 6 {
                    let _ = writeln!(log.stamp(), "tone: a request of {} bytes, too short", payload.len());
                    return true;
                }
                let want = u16::from_le_bytes([payload[2], payload[3]]) as u32;
                let got = u16::from_le_bytes([payload[4], payload[5]]) as u32;
                let waited = playing.last_request.elapsed().as_millis() as u32;
                playing.last_request = Instant::now();
                playing.requests += 1;
                if playing.requests > 1 {
                    playing.slowest_ms = playing.slowest_ms.max(waited);
                }
                // The first requests in full, to see what the chip sends.
                if playing.requests <= 6 {
                    let _ = writeln!(log.stamp(), "tone: request {}: {} bytes, first two {:02x} {:02x}, wants piece {}, has {}, {} ms after the one before", playing.requests, payload.len(), payload[0], payload[1], want, got, waited);
                }
                let send = if want == playing.current {
                    playing.repeats += 1;
                    playing.filled > 0
                } else if want == playing.current.wrapping_add(1) || (want == 0 && got == 0) {
                    playing.current = want;
                    Self::next_piece(playing)
                } else {
                    let _ = writeln!(log.stamp(), "tone: the chip wants piece {} and has {}; ours is {}: not answered", want, got, playing.current);
                    return true;
                };
                let mut sent = true;
                if send {
                    let buffer = piece();
                    buffer[..2].copy_from_slice(&(playing.current as u16).to_le_bytes());
                    sent = link.send(cypress::CMD_AUDIO_DATA, &buffer[..2 + playing.filled]).await;
                }
                // Nothing more after this piece: the chip is told.
                let left = playing.lead + playing.samples + playing.tail;
                if sent && !playing.ended && (!send || left == 0) {
                    playing.ended = true;
                    sent = link.send(cypress::CMD_AUDIO_NO_MORE, &[2, 0]).await;
                    let _ = writeln!(log.stamp(), "tone: the last piece is out ({}), the chip is told; {} requests, {} repeats, {} pieces taken, slowest {} ms apart, {} ms since the start", playing.current, playing.requests, playing.repeats, playing.statuses, playing.slowest_ms, playing.started.elapsed().as_millis());
                }
                if !sent {
                    let _ = writeln!(log.stamp(), "tone: a piece could NOT be sent");
                    self.stop();
                    set_state(State::Failed);
                }
                true
            }
            cypress::EVT_AUDIO_PLAYED_OUT => {
                let _ = writeln!(log.stamp(), "tone: the chip says a source has played out: {:?}", payload.first());
                if self.playing.is_some() && payload.first() == Some(&2) {
                    self.stop();
                    set_state(State::Played);
                }
                true
            }
            _ => false,
        }
    }

    /// Give up a sound the chip no longer asks for. Called by the main
    /// loop every pass.
    pub fn poll(&mut self, log: &mut Log) {
        if let Some(playing) = self.playing.as_ref() {
            if playing.last_request.elapsed() > QUIET {
                let _ = writeln!(log.stamp(), "tone: no request for {} ms: given up after {} requests, piece {}, end told: {}", QUIET.as_millis(), playing.requests, playing.current, playing.ended);
                let ended = playing.ended;
                self.stop();
                // After the end was told the chip need not ask again.
                set_state(if ended { State::Played } else { State::Failed });
            }
        }
    }

    /// Send the sound file `path` on the volume `image` to the connected
    /// headphones, whose own volume is set to `volume` hundredths over
    /// the remote-control connection `remote`. False if it is not on its way: one
    /// is playing, the file is not one the chip can be given (44.1 kHz,
    /// two channels, 16 bits, as the stock firmware's stream is), or the
    /// chip could not be told.
    pub async fn start(&mut self, link: &mut Link, image: Partition, path: &str, volume: u8, remote: [u8; 2], log: &mut Log) -> bool {
        if self.playing.is_some() || !link.is_open() {
            return false;
        }
        // The head, then the file again from its start up to the samples.
        let mut head = [0u8; 1024];
        let opened = FileReader::open(image, path).ok().and_then(|mut file| {
            let n = file.read(&mut head).unwrap_or(0);
            file.close();
            let wav = wav::parse(&head[..n]).filter(|w| w.rate == 44_100 && w.channels == 2 && w.bits == 16)?;
            let mut file = FileReader::open(image, path).ok()?;
            if file.read(&mut head[..wav.data_at as usize]).ok()? != wav.data_at as usize {
                file.close();
                return None;
            }
            Some((file, wav))
        });
        let Some((file, wav)) = opened else {
            let _ = writeln!(log.stamp(), "tone: {} is not a sound file for the headphones", path);
            set_state(State::Failed);
            return false;
        };
        // The stock firmware's lengths of silence: a tenth of a second
        // before, three after, the first rounded down to 8 bytes.
        let bytes_a_second = wav.rate * wav.channels as u32 * (wav.bits as u32 / 8);
        let lead = bytes_a_second / 10 / 8 * 8;
        let tail = bytes_a_second / 10 * 3;
        let samples = wav.data_len.min(file.len().saturating_sub(wav.data_at));
        let _ = writeln!(log.stamp(), "tone: {} to the headphones, asked for volume {} of 100: {} bytes of samples; {} + {} bytes of silence", path, volume, samples, lead, tail);
        let sent = link.send(cypress::CMD_AUDIO_OUTPUT, &[1]).await
            && link.send(cypress::CMD_AUDIO_VOLUME, &[FULL]).await
            && link.send(cypress::CMD_HEADPHONE_VOLUME, &[remote[0], remote[1], volume.min(100)]).await
            && link.send(cypress::CMD_AUDIO_TONE_START, &[0x44, 0xAC]).await;
        if !sent {
            let _ = writeln!(log.stamp(), "tone: the chip could NOT be told to start");
            file.close();
            set_state(State::Failed);
            return false;
        }
        let now = Instant::now();
        self.playing = Some(Playing { file, lead, samples, tail, current: 0xFFFF, filled: 0, ended: false, last_request: now, started: now, requests: 0, repeats: 0, slowest_ms: 0, statuses: 0 });
        set_state(State::Playing);
        let _ = log.flush();
        true
    }
}
