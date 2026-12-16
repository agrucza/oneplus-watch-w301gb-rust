//! The audio port's side of a sound: the task that sends a sound's
//! samples to the codec, or records from the microphone.
//!
//! SAI1 block A (PA8 clock, PA9 frame, PA10 data) is a slave
//! transmitter, the codec gives the clocks; 16-bit samples in two slots
//! of 16, frame sync low for the first, one bit early; a one-channel
//! sound goes out on both (stock app, B.70: 0x080901D4).

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_stm32::sai::{self, Sai};
use embassy_stm32::{bind_interrupts, dma, peripherals, Peri};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{with_timeout, Duration};

use crate::boot::watchdog;
use crate::drivers::psram;
use crate::logic::audio::wav::Wav;
use crate::system::storage::{self, Partition};

bind_interrupts!(struct Irqs {
    DMA2_CHANNEL1 => dma::InterruptHandler<peripherals::DMA2_CH1>;
    DMA2_CHANNEL2 => dma::InterruptHandler<peripherals::DMA2_CH2>;
});

/// The audio port, which the task that sends the samples has.
pub struct Port {
    pub port: Peri<'static, peripherals::SAI1>,
    pub clock: Peri<'static, peripherals::PA8>,
    pub frame: Peri<'static, peripherals::PA9>,
    pub data: Peri<'static, peripherals::PA10>,
    pub dma: Peri<'static, peripherals::DMA2_CH1>,
    /// The microphone's samples from the codec (block B of the port).
    pub input: Peri<'static, peripherals::PB5>,
    pub input_dma: Peri<'static, peripherals::DMA2_CH2>,
}

/// Work for the player task.
#[derive(Clone, Copy)]
pub(super) enum Job {
    /// A file's samples, at the place the head names.
    File(Partition, &'static str, Wav),
    /// The recording in memory.
    Recording(Wav),
    /// Record from the microphone.
    Record,
}

/// A recording: 48 kHz, one channel, as the stock app's own microphone
/// test records (0x080BE402), and two seconds as there (0x080BE61C). The
/// first fifth of a second is left out: the microphone's supply and the
/// input's high-pass filter settle in it (the stock app keeps it).
pub(super) const RECORD_RATE: u32 = 48_000;
const RECORD_SAMPLES: usize = 2 * RECORD_RATE as usize;
const RECORD_SKIP: usize = RECORD_RATE as usize / 5;
const _: () = assert!(RECORD_SAMPLES * 2 <= psram::RECORDING_SIZE);
/// How many samples the recording in memory has.
static RECORDED: AtomicU32 = AtomicU32::new(0);
/// Its largest sample, by which it is made louder when played.
static RECORDED_PEAK: AtomicU32 = AtomicU32::new(0);
/// Played back, a recording is made louder until its largest sample is
/// at this (9 dB below full), by this factor at most. At 3 dB below
/// full, speech sounded overdriven from the speaker at the loudest
/// volume, though the recording was far from full (heard 2026-11-26).
const REPLAY_PEAK: u32 = 11_500;
const REPLAY_MOST: u32 = 8;

/// The factor a recording is played back with.
pub(super) fn replay_gain() -> u32 {
    (REPLAY_PEAK / RECORDED_PEAK.load(Ordering::Relaxed).max(1)).clamp(1, REPLAY_MOST)
}

/// The recording's place in memory.
///
/// Safety: for the player task alone, one use at a time.
unsafe fn recording() -> &'static mut [i16] {
    core::slice::from_raw_parts_mut(psram::RECORDING as *mut i16, RECORD_SAMPLES)
}

/// How a sound went.
#[derive(Clone, Copy)]
pub struct Outcome {
    /// Samples sent, both channels counted.
    pub sent: u32,
    /// How often the port ran dry: gaps in the sound.
    pub dry: u32,
    /// It ended before its time: no clock from the codec, or the file.
    pub failed: bool,
    /// It was cut short on request.
    pub cut: bool,
    /// It was a recording, of `sent` samples; `dry` then counts the times
    /// samples were lost.
    pub recorded: bool,
    /// A recording's largest sample and the mean of all (without sign).
    pub peak: u16,
    pub level: u16,
}

static JOB: Signal<CriticalSectionRawMutex, Job> = Signal::new();
static DONE: Signal<CriticalSectionRawMutex, Outcome> = Signal::new();
static CUT: AtomicBool = AtomicBool::new(false);

/// How many samples the recording in memory has; 0 if there is none.
pub(super) fn recorded() -> u32 {
    RECORDED.load(Ordering::Relaxed)
}

/// Give the player task its work; codec and amplifier are up.
pub(super) fn begin(job: Job) {
    CUT.store(false, Ordering::Relaxed);
    DONE.reset();
    JOB.signal(job);
}

/// How the sound that was playing went, once it is through.
pub fn finished() -> Option<Outcome> {
    DONE.try_take()
}

/// End the sound that is playing; `finished` reports it shortly.
pub fn cut() {
    CUT.store(true, Ordering::Relaxed);
}

/// The task that sends a sound's samples out of SAI1: it waits for a
/// job (`begin`), sends the samples with a little silence before and
/// after, or records, and says how it went.
#[embassy_executor::task]
pub async fn player(port: Port) -> ! {
    static mut RING: [u16; 8192] = [0; 8192];
    // Safety: there is one player task, and nothing else uses this.
    let ring = unsafe { &mut *core::ptr::addr_of_mut!(RING) };
    loop {
        let outcome = match JOB.wait().await {
            Job::File(volume, path, wav) => send(&port, ring, Some((volume, path)), &wav).await,
            Job::Recording(wav) => send(&port, ring, None, &wav).await,
            Job::Record => record(&port, ring).await,
        };
        DONE.signal(outcome);
        // The main task may be waiting for something else.
        crate::hal::wake::nudge();
    }
}

/// The port's frame, the same for both directions: two slots of 16 bits
/// in 32 clocks, the frame signal low first and a bit early, the clocks
/// the codec's.
fn frame(direction: sai::TxRx, stereo_mono: sai::StereoMono, threshold: sai::FifoThreshold) -> sai::Config {
    let mut config = sai::Config::default();
    config.mode = sai::Mode::Slave;
    config.tx_rx = direction;
    config.protocol = sai::Protocol::Free;
    config.slot_size = sai::SlotSize::Channel16;
    config.data_size = sai::DataSize::Data16;
    config.stereo_mono = stereo_mono;
    config.bit_order = sai::BitOrder::MsbFirst;
    config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
    config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
    config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
    config.frame_length = 32;
    // Data changes on the falling edge of the clock and is taken on the
    // rising one.
    config.clock_strobe = sai::ClockStrobe::Rising;
    config.fifo_threshold = threshold;
    config
}

/// Record from the microphone into memory. The codec sends its samples
/// in both slots of the frame; block B of the port, which goes by block
/// A's clock and frame pins, keeps the first (mono mode), as the stock
/// app has it (0x0809025A). Block B is started first and block A, which
/// sends nothing, after it: the order of the stock app's loop test
/// (0x080BE81C); the HAL switches a block on when it is made.
async fn record(port: &Port, ring: &mut [u16]) -> Outcome {
    let mut outcome = Outcome { sent: 0, dry: 0, failed: false, cut: false, recorded: true, peak: 0, level: 0 };
    RECORDED.store(0, Ordering::Relaxed);
    static mut IDLE: [u16; 64] = [0; 64];
    // Safety: the port and these buffers are this task's own, and what is
    // made of them here is gone again when this returns.
    let idle = unsafe { &mut *core::ptr::addr_of_mut!(IDLE) };
    let memory = unsafe { recording() };
    let (sai1, clock, frame_pin, data, channel) = unsafe { (port.port.clone_unchecked(), port.clock.clone_unchecked(), port.frame.clone_unchecked(), port.data.clone_unchecked(), port.dma.clone_unchecked()) };
    let (input, input_channel) = unsafe { (port.input.clone_unchecked(), port.input_dma.clone_unchecked()) };
    let (block_a, block_b) = sai::split_subblocks(sai1);
    let mut receiver: Sai<'_, u16> = Sai::new_synchronous(block_b, input, input_channel, Irqs, ring, frame(sai::TxRx::Receiver, sai::StereoMono::Mono, sai::FifoThreshold::ThreeQuarters));
    receiver.start();
    let _sender: Sai<'_, u16> = Sai::new_asynchronous(block_a, clock, data, frame_pin, channel, Irqs, idle, frame(sai::TxRx::Transmitter, sai::StereoMono::Mono, sai::FifoThreshold::Quarter));

    let mut piece = [0u16; 1024];
    let mut skip = RECORD_SKIP;
    let mut kept = 0usize;
    let mut sum = 0u64;
    while kept < memory.len() {
        if CUT.load(Ordering::Relaxed) {
            outcome.cut = true;
            break;
        }
        // Without the codec's clocks nothing arrives: half a second is
        // the most a piece gets. Samples lost because they were not
        // fetched in time are an error of the read, counted.
        match with_timeout(Duration::from_millis(500), receiver.read(&mut piece)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                outcome.dry += 1;
                if outcome.dry > 20 {
                    outcome.failed = true;
                    break;
                }
                continue;
            }
            Err(_) => {
                outcome.failed = true;
                break;
            }
        }
        let fresh = &piece[skip.min(piece.len())..];
        skip = skip.saturating_sub(piece.len());
        let n = fresh.len().min(memory.len() - kept);
        for (to, from) in memory[kept..kept + n].iter_mut().zip(fresh) {
            let sample = *from as i16;
            *to = sample;
            outcome.peak = outcome.peak.max(sample.unsigned_abs());
            sum += sample.unsigned_abs() as u64;
        }
        kept += n;
        watchdog::feed();
    }
    drop(receiver);
    outcome.sent = kept as u32;
    outcome.level = if kept > 0 { (sum / kept as u64) as u16 } else { 0 };
    if !outcome.failed {
        RECORDED_PEAK.store(outcome.peak as u32, Ordering::Relaxed);
        RECORDED.store(kept as u32, Ordering::Relaxed);
    }
    outcome
}

/// Send a sound's samples: a file's, or with no file the recording's.
async fn send(port: &Port, ring: &mut [u16], file: Option<(Partition, &'static str)>, wav: &Wav) -> Outcome {
    let mut outcome = Outcome { sent: 0, dry: 0, failed: false, cut: false, recorded: false, peak: 0, level: 0 };
    // Safety: the port is this task's own, and what is made of it here is
    // gone again when this returns.
    let (sai1, clock, frame_pin, data, channel) = unsafe { (port.port.clone_unchecked(), port.clock.clone_unchecked(), port.frame.clone_unchecked(), port.data.clone_unchecked(), port.dma.clone_unchecked()) };
    let (block, _) = sai::split_subblocks(sai1);
    // A one-channel sound goes out on both slots.
    let config = frame(sai::TxRx::Transmitter, if wav.channels == 1 { sai::StereoMono::Mono } else { sai::StereoMono::Stereo }, sai::FifoThreshold::Quarter);
    let mut out: Sai<'_, u16> = Sai::new_asynchronous(block, clock, data, frame_pin, channel, Irqs, ring, config);

    let mut reader = match file {
        Some((volume, path)) => match storage::FileReader::open(volume, path) {
            Ok(reader) => Some(reader),
            Err(_) => {
                outcome.failed = true;
                return outcome;
            }
        },
        None => None,
    };
    // Safety: the recording is this task's own.
    let memory = unsafe { recording() };
    let mut bytes = [0u8; 4096];
    let mut samples = [0u16; 2048];
    // Past the file's head, to where the samples begin.
    let mut skip = wav.data_at as usize;
    while let Some(reader) = reader.as_mut().filter(|_| skip > 0 && !outcome.failed) {
        let n = skip.min(bytes.len());
        outcome.failed = reader.read(&mut bytes[..n]).unwrap_or(0) != n;
        skip -= n;
    }
    // A piece into the buffer; false if it could not be got in. Without
    // the codec's clocks nothing leaves the buffer, and a write would wait
    // for ever: half a second is the most it gets. The HAL reports a port
    // that ran dry as an error of the next write and starts afresh: a gap
    // in the sound, counted, and no reason to give up.
    async fn push(out: &mut Sai<'_, u16>, piece: &[u16], dry: &mut u32) -> bool {
        for _ in 0..3 {
            match with_timeout(Duration::from_millis(500), out.write(piece)).await {
                Ok(Ok(())) => return true,
                Ok(Err(_)) => *dry += 1,
                Err(_) => return false,
            }
        }
        false
    }
    // The buffer has to hold something before the port is started (the
    // HAL's rule for sending): a little silence.
    outcome.failed |= !push(&mut out, &[0u16; 2048], &mut outcome.dry).await;
    out.start();
    let mut left = wav.data_len as usize;
    while left > 0 && !outcome.failed {
        if CUT.load(Ordering::Relaxed) {
            outcome.cut = true;
            break;
        }
        let want = left.min(bytes.len());
        let n = match reader.as_mut() {
            Some(reader) => {
                let n = reader.read(&mut bytes[..want]).unwrap_or(0) / 2;
                for (sample, pair) in samples.iter_mut().zip(bytes.chunks_exact(2)) {
                    *sample = u16::from_le_bytes([pair[0], pair[1]]);
                }
                n
            }
            None => {
                let at = outcome.sent as usize;
                let n = (want / 2).min(memory.len().saturating_sub(at));
                let gain = replay_gain() as i32;
                for (sample, from) in samples.iter_mut().zip(&memory[at..at + n]) {
                    *sample = (*from as i32 * gain).clamp(-32768, 32767) as i16 as u16;
                }
                n
            }
        };
        if n == 0 {
            break;
        }
        outcome.failed |= !push(&mut out, &samples[..n], &mut outcome.dry).await;
        outcome.sent += n as u32;
        left -= n * 2;
        watchdog::feed();
    }
    if let Some(reader) = reader {
        reader.close();
    }
    // Silence until what was sent has left the buffer.
    for _ in 0..5 {
        if outcome.failed {
            break;
        }
        outcome.failed |= !push(&mut out, &[0u16; 2048], &mut outcome.dry).await;
    }
    drop(out);
    outcome
}
