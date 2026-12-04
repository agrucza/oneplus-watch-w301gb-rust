//! The Apollo co-processor (the watch's sensor hub).
//!
//! The Apollo pulls the STM32's reset line when it is unhappy with us, which
//! it is after a few minutes of silence. Everything here mirrors the stock
//! app (factory build, addresses from its disassembly):
//!
//! * SPI1 with the STM32 as *slave* (0x0808FA84): 8-bit, mode 0, no hardware
//!   chip select; SCK PA5, MISO PA6, MOSI PA7 (alternate function 5); DMA1
//!   channel 3 receives (request 10), channel 6 transmits (request 11).
//! * Every transfer is a fixed block of 256 bytes, announced on handshake
//!   pins (task at 0x080B58FC, pins set up at 0x0805D806):
//!     PG1   input   Apollo: "I have a block for you"
//!     PA15  output  STM32:  "ready, clock it in"   (while receiving)
//!     PF10  output  STM32:  "I have a block for you" (while sending)
//!     PG12  output  Apollo reset, low = held in reset
//!     PF7   output  open-drain, left high (purpose unknown)
//! * A block carries frames (builder at 0x0806C682):
//!     0x7E, 0x00, body length, flags, two u32, body, crc8 over bytes 1..
//!   The body is a protobuf message (nanopb; descriptor at 0x081AC324):
//!   field 1 is a sequence number, followed by exactly one sub-message.
//!   Sub-message 20 is the heartbeat; the stock app sends it empty.
//!
//! Observed on the watch: after its reset the Apollo sends a heartbeat
//! (sub-message 20 with field 2 = 0xA5A5A5A5) about once a second until it
//! receives a heartbeat from us; then it starts streaming sensor messages.
//! As long as its blocks are taken and its heartbeat is answered it leaves
//! our reset line alone.
//!
//! Frames with flag bit 1 set want an acknowledgement: sub-message 3 with
//! the acknowledged frame's sequence number and kind. The Apollo repeats
//! such a frame every two seconds, about ten times, until it gets one (seen
//! on the watch; it acknowledges our heartbeats the same way).
//!
//! This driver answers the heartbeat, acknowledges, and takes every block. The messages
//! themselves are only counted for now: the first one of each kind is
//! logged in full, the rest show up in a summary line once a minute.

use core::fmt::Write;
use core::ptr::{read_volatile, write_volatile};

use embassy_stm32::gpio::{Input, Level, Output, OutputOpenDrain, Pull, Speed};
use embassy_stm32::{interrupt, peripherals, Peri};
use embassy_time::{Duration, Instant, Timer};

use crate::hal::reg::{RCC_AHB1ENR, RCC_APB2ENR, modify};
use crate::hal::rtc;
use crate::drivers::apollo::messages::{self as messages, Fields, Readings, Value};
use crate::log::Log;
use crate::logic::crc8::crc8;

const BLOCK: usize = 256;
/// Sub-message numbers go up to 142 in the stock descriptor.
const KINDS: usize = 160;
const HEARTBEAT: u32 = messages::HEARTBEAT;
const ACK: u32 = messages::ACK;
/// Frame flag: the sender wants an acknowledgement.
const FLAG_WANTS_ACK: u8 = 0x02;
/// The setup status is tried this often with the short pause between
/// tries, and from then on with the long one, for as long as it takes.
const SETUP_TRIES: u32 = 10;
const SETUP_RETRY: Duration = Duration::from_secs(3);
const SETUP_RETRY_SLOW: Duration = Duration::from_secs(30);
/// The settings the Apollo acknowledges, and in what kind of message
/// they go. Measured at eight starts: it acknowledged the setup status
/// (140), wrist-raise detection (121), do-not-disturb (122) and the
/// heart-rate monitoring (123), each within 40 ms, and none of the
/// screen state (130), the day's goal (137), the body (128) and the
/// sedentary reminder (125). Only for these three is there anything to
/// go by when a message is lost on the way.
const ACKED: [u32; 3] = [messages::RAISE_TO_WAKE, messages::DO_NOT_DISTURB, messages::HEART_RATE_SET];
const RAISE: usize = 0;
const QUIET: usize = 1;
const MONITOR: usize = 2;
/// One of them that is not acknowledged within this time is sent
/// again, this often at most.
const ACK_WAIT: Duration = Duration::from_secs(3);
/// This many heart reports go to the log in full from the start and
/// from each start of a measurement by hand; after them only those in
/// which the report's word on itself changes.
const HEART_REPORTS_LOGGED: u32 = 20;
const RESENDS: u8 = 3;
// Parts of the stock start-up exchange that are written but switched off:
// each is sent by the stock app, but what the Apollo does with it has not
// been read through yet. One is switched on at a time, once it has been.

/// The time (kind 5) after the Apollo's announcement.
const SEND_TIME: bool = true;
/// Our version text (kind 6) after the time.
const SEND_VERSION: bool = true;
/// The screen status (kind 130) after the setup status and on every change.
const SEND_SCREEN_STATUS: bool = true;
/// Wrist-raise detection (kind 121) switched on after the screen status.
const SEND_RAISE_TO_WAKE: bool = true;
/// Diagnosis: have the Apollo send its own log text during this window of
/// seconds after start, with its start level and module mask.
const APOLLO_LOG_WINDOW: Option<(u64, u64)> = None;
const APOLLO_LOG_LEVEL: u8 = 4;
const APOLLO_LOG_MODULES: u32 = 0x0018_01CF;
/// Diagnosis: tell the Apollo this goal in steps in place of the
/// wearer's, to have it say "reached" without the steps being walked.
const GOAL_FOR_TEST: Option<u32> = None;
/// Do-not-disturb, sedentary and heart-monitoring settings after the
/// setup status.
const SEND_SETTINGS: bool = true;
/// With heart-rate monitoring on, the Apollo is asked for a result this
/// often while its light is on: three in a periodic measurement of 30 s.
const HEART_REPORT_S: u16 = 10;
/// Diagnosis: while the compass is on, one of its reports is written to
/// the log this often.
const COMPASS_LOG_EVERY: Duration = Duration::from_secs(10);
/// The answer to the Apollo's question for the board revision.
const ANSWER_REVISION: bool = true;
/// How this firmware names itself to the Apollo.
const VERSION_TEXT: &str = "W301_RUST";
/// The stock app's own heartbeat period.
const HEARTBEAT_PERIOD: Duration = Duration::from_secs(30 * 60);

const GPIOA: usize = 0x4800_0000;

const SPI1: usize = 0x4001_3000;
const SPI_CR1: *mut u32 = SPI1 as *mut u32;
const SPI_CR2: *mut u32 = (SPI1 + 0x04) as *mut u32;
const SPI_SR: *const u32 = (SPI1 + 0x08) as *const u32;
const SPI_DR: *mut u8 = (SPI1 + 0x0C) as *mut u8;
/// Software slave management with the slave permanently selected.
const CR1_SLAVE: u32 = 1 << 9;
const CR1_SPE: u32 = 1 << 6;
/// 8-bit frames, receive threshold of one byte.
const CR2_8BIT: u32 = 0b0111 << 8 | 1 << 12;
const CR2_RXDMAEN: u32 = 1 << 0;
const CR2_TXDMAEN: u32 = 1 << 1;

const DMA1: usize = 0x4002_0000;
const DMA_IFCR: *mut u32 = (DMA1 + 0x04) as *mut u32;
const DMAMUX1: usize = 0x4002_0800;
const RX_CHANNEL: usize = 3;
const TX_CHANNEL: usize = 6;
const REQUEST_SPI1_RX: u32 = 10;
const REQUEST_SPI1_TX: u32 = 11;

fn dma(channel: usize, register: usize) -> *mut u32 {
    (DMA1 + 0x08 + 0x14 * (channel - 1) + register) as *mut u32
}
const CCR: usize = 0x0;
const CNDTR: usize = 0x4;
const CPAR: usize = 0x8;
const CMAR: usize = 0xC;
/// A channel's "all bytes moved" interrupt (CCR), and its flag in the
/// DMA's status and clear registers.
const CCR_TCIE: u32 = 1 << 1;
const DMA_ISR: *const u32 = DMA1 as *const u32;
const fn moved(channel: usize) -> u32 {
    1 << (4 * (channel - 1) + 1)
}
/// The two lines that say an exchange is on, as their "low" bits in
/// their ports' set/reset registers: `ready` is PA15, `have_data` PF10.
const GPIOA_BSRR: *mut u32 = (GPIOA + 0x18) as *mut u32;
const GPIOF_BSRR: *mut u32 = (0x4800_1400 + 0x18) as *mut u32;
const READY_LOW: u32 = 1 << (15 + 16);
const HAVE_DATA_LOW: u32 = 1 << (10 + 16);

// An exchange ends with its line dropping, and that must follow the
// last byte at once: a line left up for milliseconds the Apollo takes
// for the next block (seen on the watch as button reports arriving
// twice). A task cannot promise that, since the other task may be at
// work for a long stretch; so the line is dropped here, in the
// interrupt that says the block has moved. The task tidies up
// afterwards in its own time.

/// The block from the Apollo is in: `ready` goes low.
#[interrupt]
unsafe fn DMA1_CHANNEL3() {
    unsafe {
        if read_volatile(DMA_ISR) & moved(RX_CHANNEL) != 0 {
            write_volatile(DMA_IFCR, moved(RX_CHANNEL));
            write_volatile(GPIOA_BSRR, READY_LOW);
        }
    }
}

/// The block to the Apollo has left memory: once the last bytes have
/// left the SPI too (its FIFO empty, the bus idle), `have_data` goes
/// low. The Apollo is clocking them out at that moment, so the wait is
/// short; it is bounded all the same, and the task waits for the same
/// thing afterwards.
#[interrupt]
unsafe fn DMA1_CHANNEL6() {
    unsafe {
        if read_volatile(DMA_ISR) & moved(TX_CHANNEL) != 0 {
            write_volatile(DMA_IFCR, moved(TX_CHANNEL));
            for _ in 0..20_000 {
                if read_volatile(SPI_SR) & (0b11 << 11 | 1 << 7) == 0 {
                    write_volatile(GPIOF_BSRR, HAVE_DATA_LOW);
                    break;
                }
            }
        }
    }
}

/// Pins of the Apollo link.
pub struct Resources {
    pub request: Peri<'static, peripherals::PG1>,
    pub ready: Peri<'static, peripherals::PA15>,
    pub have_data: Peri<'static, peripherals::PF10>,
    pub reset: Peri<'static, peripherals::PG12>,
    pub pf7: Peri<'static, peripherals::PF7>,
    // PA5, PA6 and PA7 are set up for SPI1 directly on the registers.
    pub _sck: Peri<'static, peripherals::PA5>,
    pub _miso: Peri<'static, peripherals::PA6>,
    pub _mosi: Peri<'static, peripherals::PA7>,
}

/// A lock the owner hands in: an exchange of a block is not begun while
/// somebody else holds it, and nobody else gets it while one is under way.
pub type Gate = &'static embassy_sync::mutex::Mutex<embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex, ()>;

pub struct Apollo {
    /// Held for each exchange of a block (see `Gate`).
    gate: Gate,
    request: Input<'static>,
    ready: Output<'static>,
    have_data: Output<'static>,
    _reset: Output<'static>,
    _pf7: OutputOpenDrain<'static>,
    rx: &'static mut [u8; BLOCK],
    tx: &'static mut [u8; BLOCK],
    sequence: u32,
    next_heartbeat: Instant,
    /// The Apollo asked for a heartbeat and has not had one yet.
    heartbeat_wanted: bool,
    /// Heart reports written to the log since the last start.
    heart_logged: u32,
    /// What the heart report last written to the log said of itself
    /// (its field 25, which may be missing).
    heart_status_logged: Option<Option<u32>>,
    /// The board revision to answer the Apollo's question with, and
    /// whether the question is waiting for its answer.
    revision: u8,
    revision_asked: bool,
    revision_answers: u32,
    pin_logged: u32,
    /// Setup status: when to send it next, the sequence number it went
    /// out with, how often it was tried, and whether the Apollo has
    /// acknowledged it.
    setup_due: Option<Instant>,
    setup_sequence: u32,
    setup_tries: u32,
    setup_acknowledged: bool,
    /// The Apollo asked for a heartbeat as it does at its start, and has
    /// not announced itself since.
    started: bool,
    /// How often the Apollo started again while this firmware ran, and
    /// whether the main task is still to hear of the last time.
    restarts: u32,
    restarted_pending: bool,
    /// The frames taken last of those to be acknowledged.
    taken: messages::Taken,
    repeats: u32,
    /// For each setting of `ACKED`: the sequence number it was last
    /// sent under and when, while its acknowledgement is waited for;
    /// and how often it has been sent again for want of one.
    awaited: [Option<(u32, Instant)>; ACKED.len()],
    resent: [u8; ACKED.len()],
    /// A measurement by hand runs, as far as the Apollo was told.
    measuring: bool,
    /// The two daily windows the user has set (`None`: off), and what the
    /// Apollo was last told about each.
    quiet: Option<(u16, u16)>,
    quiet_told: Option<Option<(u16, u16)>>,
    move_reminder: Option<(u16, u16)>,
    move_reminder_told: Option<Option<(u16, u16)>>,
    /// The heart-rate monitoring the user has set (`messages::heart_monitor`:
    /// 0 none, 1 periodic, 2 continuous) and what the Apollo was last told.
    heart_monitor: u8,
    /// The limit of the warning for a high heart rate at rest, if the
    /// user wants one.
    heart_alert: Option<u8>,
    heart_monitor_told: Option<(u8, Option<u8>)>,
    /// The Apollo's warning has come: the lowest and the highest rate.
    heart_warning_pending: Option<(u8, u8)>,
    /// The wearer's body as the Apollo is to have it (male, age, kg,
    /// cm; 0 for what is not set), if anything is set, and as it was
    /// last told.
    body: Option<(bool, u8, u16, u16)>,
    body_told: Option<(bool, u8, u16, u16)>,
    /// Whether the compass is wanted, and what the Apollo was last told.
    /// Its start state is off, so nothing is sent until it is wanted.
    compass: bool,
    compass_told: bool,
    /// The same for the satellite receiver; `gps_time_due` once the
    /// Apollo has said that the chip is up and the time of day is to be
    /// given to it.
    gps: bool,
    gps_told: bool,
    gps_time_due: bool,
    gps_logged_at: Instant,
    /// The Apollo reminded the wearer to move.
    move_reminder_pending: bool,
    /// The day's goal in steps as the Apollo is to have it, and as it
    /// was last told; and whether it said since that the goal is reached.
    step_goal: u32,
    step_goal_told: Option<u32>,
    goal_reached_pending: bool,
    /// The step count last written to the log.
    steps_logged: Option<u32>,
    /// When a compass report was last written to the log.
    compass_logged_at: Instant,
    /// The screen state the Apollo should know, and the one it was last
    /// told (`None`: not told since its start).
    screen_on: bool,
    screen_told: Option<bool>,
    /// Whether raising the wrist is to be reported, and what the Apollo
    /// was last told about it.
    raise_to_wake: bool,
    raise_to_wake_told: Option<bool>,
    /// The clock was set while running; the Apollo has to be told.
    time_changed: bool,
    /// Wear statistics, kept as the stock app keeps them (0x08033566,
    /// 0x08034816): how often the watch was put on and taken off since
    /// start, since when it has been worn, and the worn time so far.
    pub put_on_count: u32,
    pub taken_off_count: u32,
    worn_since: Option<Instant>,
    worn_total: Duration,
    /// 0 = Apollo log not asked for yet, 1 = on, 2 = switched off again.
    apollo_log: u8,
    /// The latest wrist gesture not yet taken by `take_gesture`.
    gesture_pending: Option<messages::WristGesture>,
    /// Frames to acknowledge: (sequence, kind).
    acks: [(u32, u32); 8],
    acks_pending: usize,
    blocks_received: u32,
    /// Messages received per kind since the last summary, and kinds already
    /// logged in full.
    counts: [u16; KINDS],
    seen: [bool; KINDS],
    next_summary: Instant,
    /// Latest sensor values taken from the messages.
    pub readings: Readings,
    /// The lower button's latest event (it is wired to the Apollo).
    pub last_key: Option<messages::KeyEvent>,
    /// Lower-button events not yet fetched with `take_key`.
    key_pending: Option<messages::KeyEvent>,
    /// The Apollo's time of the lower button's last `Pressed`, until its
    /// release.
    key_down_at: Option<u32>,
    /// Short presses of the lower button not yet fetched with
    /// `take_short_presses`.
    short_presses: u8,
}

impl Apollo {
    /// Set up the link and let the Apollo run (reset pulse, then released).
    pub async fn start(r: Resources, gate: Gate) -> Option<Self> {
        let rx = cortex_m::singleton!(: [u8; BLOCK] = [0; BLOCK])?;
        let tx = cortex_m::singleton!(: [u8; BLOCK] = [0; BLOCK])?;
        unsafe {
            modify(RCC_AHB1ENR, 0, 1 << 0 | 1 << 2); // DMA1, DMAMUX1
            modify(RCC_APB2ENR, 0, 1 << 12); // SPI1
            let _ = read_volatile(RCC_APB2ENR);
            for n in 5..=7u32 {
                modify(GPIOA as *mut u32, 0b11 << (2 * n), 0b10 << (2 * n)); // alternate function
                modify((GPIOA + 0x08) as *mut u32, 0, 0b11 << (2 * n)); // very high speed
                modify((GPIOA + 0x0C) as *mut u32, 0b11 << (2 * n), 0); // no pull
                modify((GPIOA + 0x20) as *mut u32, 0xF << (4 * n), 5 << (4 * n)); // AF5 = SPI1
            }
            write_volatile(SPI_CR1, CR1_SLAVE);
            write_volatile(SPI_CR2, CR2_8BIT);
        }
        // The interrupts that end an exchange (see `DMA1_CHANNEL3`).
        unsafe {
            cortex_m::peripheral::NVIC::unmask(interrupt::DMA1_CHANNEL3);
            cortex_m::peripheral::NVIC::unmask(interrupt::DMA1_CHANNEL6);
        }
        let request = Input::new(r.request, Pull::None);
        let ready = Output::new(r.ready, Level::Low, Speed::VeryHigh);
        let have_data = Output::new(r.have_data, Level::Low, Speed::VeryHigh);
        let pf7 = OutputOpenDrain::new(r.pf7, Level::High, Speed::Low);
        // Reset pulse as in the stock app (0x0805D9B8), then let it run.
        let mut reset = Output::new(r.reset, Level::Low, Speed::Low);
        Timer::after_millis(2).await;
        reset.set_high();
        Some(Self {
            gate,
            request,
            ready,
            have_data,
            _reset: reset,
            _pf7: pf7,
            rx,
            tx,
            sequence: 0,
            next_heartbeat: Instant::now() + HEARTBEAT_PERIOD,
            heartbeat_wanted: false,
            heart_logged: 0,
            heart_status_logged: None,
            revision: 0,
            revision_asked: false,
            revision_answers: 0,
            pin_logged: 0,
            setup_due: None,
            setup_sequence: 0,
            setup_tries: 0,
            setup_acknowledged: false,
            started: false,
            restarts: 0,
            restarted_pending: false,
            taken: messages::Taken::new(),
            repeats: 0,
            awaited: [None; ACKED.len()],
            resent: [0; ACKED.len()],
            measuring: false,
            quiet: None,
            quiet_told: None,
            move_reminder: None,
            move_reminder_told: None,
            heart_monitor: 0,
            heart_alert: None,
            heart_monitor_told: None,
            heart_warning_pending: None,
            body: None,
            body_told: None,
            compass: false,
            compass_told: false,
            gps: false,
            gps_told: false,
            gps_time_due: false,
            gps_logged_at: Instant::now(),
            move_reminder_pending: false,
            step_goal: 0,
            step_goal_told: None,
            goal_reached_pending: false,
            steps_logged: None,
            compass_logged_at: Instant::now(),
            screen_on: true,
            screen_told: None,
            raise_to_wake: true,
            raise_to_wake_told: None,
            time_changed: false,
            put_on_count: 0,
            taken_off_count: 0,
            worn_since: None,
            worn_total: Duration::from_secs(0),
            apollo_log: 0,
            gesture_pending: None,
            acks: [(0, 0); 8],
            acks_pending: 0,
            blocks_received: 0,
            counts: [0; KINDS],
            seen: [false; KINDS],
            next_summary: Instant::now() + Duration::from_secs(60),
            readings: Readings::default(),
            last_key: None,
            key_pending: None,
            key_down_at: None,
            short_presses: 0,
        })
    }

    /// Stop the SPI and both DMA channels and empty the receive FIFO.
    fn idle(&mut self) {
        unsafe {
            write_volatile(dma(RX_CHANNEL, CCR), 0);
            write_volatile(dma(TX_CHANNEL, CCR), 0);
            write_volatile(SPI_CR2, CR2_8BIT);
            write_volatile(SPI_CR1, CR1_SLAVE);
            for _ in 0..8 {
                let _ = read_volatile(SPI_DR);
            }
            let _ = read_volatile(SPI_SR);
            write_volatile(DMA_IFCR, 0xF << (4 * (RX_CHANNEL - 1)) | 0xF << (4 * (TX_CHANNEL - 1)));
        }
    }

    /// Wait until a DMA channel has moved all its bytes. False on timeout.
    async fn wait_done(channel: usize, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while unsafe { read_volatile(dma(channel, CNDTR)) } != 0 {
            if Instant::now() > end {
                return false;
            }
            Timer::after_micros(200).await;
        }
        true
    }

    /// Receive one block the Apollo has announced. False on timeout.
    async fn receive_block(&mut self) -> bool {
        // Not while the owner's other work holds the gate (drawing).
        let gate = self.gate;
        let _turn = gate.lock().await;
        self.idle();
        unsafe {
            write_volatile((DMAMUX1 + 4 * (RX_CHANNEL - 1)) as *mut u32, REQUEST_SPI1_RX);
            write_volatile(dma(RX_CHANNEL, CPAR), SPI_DR as u32);
            write_volatile(dma(RX_CHANNEL, CMAR), self.rx.as_mut_ptr() as u32);
            write_volatile(dma(RX_CHANNEL, CNDTR), BLOCK as u32);
            write_volatile(dma(RX_CHANNEL, CCR), 1 << 7 | CCR_TCIE | 1); // memory increment, interrupt when done, enable
            write_volatile(SPI_CR2, CR2_8BIT | CR2_RXDMAEN);
            write_volatile(SPI_CR1, CR1_SLAVE | CR1_SPE);
        }
        self.ready.set_high();
        let done = Self::wait_done(RX_CHANNEL, Duration::from_secs(1)).await;
        // Low already if the block came (`DMA1_CHANNEL3`); after a
        // time-out this is what ends the exchange.
        self.ready.set_low();
        self.idle();
        done
    }

    /// Send the block in `self.tx`. False on timeout.
    async fn send_block(&mut self) -> bool {
        let gate = self.gate;
        let _turn = gate.lock().await;
        self.idle();
        unsafe {
            write_volatile((DMAMUX1 + 4 * (TX_CHANNEL - 1)) as *mut u32, REQUEST_SPI1_TX);
            write_volatile(dma(TX_CHANNEL, CPAR), SPI_DR as u32);
            write_volatile(dma(TX_CHANNEL, CMAR), self.tx.as_ptr() as u32);
            write_volatile(dma(TX_CHANNEL, CNDTR), BLOCK as u32);
            write_volatile(dma(TX_CHANNEL, CCR), 1 << 7 | 1 << 4 | CCR_TCIE | 1); // increment, memory -> SPI, interrupt when done, enable
            write_volatile(SPI_CR2, CR2_8BIT | CR2_TXDMAEN);
            write_volatile(SPI_CR1, CR1_SLAVE | CR1_SPE);
        }
        self.have_data.set_high();
        let mut done = Self::wait_done(TX_CHANNEL, Duration::from_secs(1)).await;
        if done {
            // The last bytes are still in the SPI's FIFO: wait until it is
            // empty (FTLVL, bits 12:11) and the bus is idle (BSY, bit 7).
            let end = Instant::now() + Duration::from_millis(100);
            while unsafe { read_volatile(SPI_SR) } & (0b11 << 11 | 1 << 7) != 0 {
                if Instant::now() > end {
                    done = false;
                    break;
                }
                Timer::after_micros(200).await;
            }
        }
        self.have_data.set_low();
        self.idle();
        done
    }

    /// Append one frame with protobuf `body` to the transmit block at
    /// `offset`; returns the offset after it. Flags and the two u32 stay
    /// zero, as in the stock heartbeat.
    fn push_frame(&mut self, offset: usize, body: &[u8]) -> usize {
        let n = body.len();
        let f = &mut self.tx[offset..offset + 13 + n];
        f.fill(0);
        f[0] = 0x7E;
        f[2] = n as u8;
        f[12..12 + n].copy_from_slice(body);
        f[12 + n] = crc8(&f[1..12 + n]);
        offset + 13 + n
    }

    /// Start a message body: field 1 = our next sequence number.
    fn start_body(&mut self, body: &mut [u8; 24]) -> usize {
        self.sequence += 1;
        body[0] = 0x08;
        1 + put_varint(&mut body[1..], self.sequence)
    }

    /// Call often. Takes a block if the Apollo announces one, answers its
    /// heartbeat, and sends our own when it is due.
    pub async fn service(&mut self, log: &mut Log) {
        if self.request.is_high() {
            if self.receive_block().await {
                self.blocks_received += 1;
                self.digest_block(log);
            } else {
                let _ = writeln!(log.stamp(), "apollo: announced a block but did not clock it");
            }
        }
        if self.acks_pending > 0 {
            // One block with an acknowledgement frame per pending entry:
            // sub-message 3 { 1: sequence, 2: kind }.
            self.tx.fill(0);
            let mut offset = 0;
            for i in 0..self.acks_pending {
                let (sequence, kind) = self.acks[i];
                let mut body = [0u8; 24];
                let mut n = self.start_body(&mut body);
                let mut inner = [0u8; 12];
                inner[0] = 0x08;
                let mut m = 1 + put_varint(&mut inner[1..], sequence);
                inner[m] = 0x10;
                m += 1;
                m += put_varint(&mut inner[m..], kind);
                body[n] = (ACK << 3 | 2) as u8;
                body[n + 1] = m as u8;
                body[n + 2..n + 2 + m].copy_from_slice(&inner[..m]);
                n += 2 + m;
                offset = self.push_frame(offset, &body[..n]);
            }
            self.acks_pending = 0;
            if !self.send_block().await {
                let _ = writeln!(log.stamp(), "apollo: acknowledgement not taken within 1 s");
            }
        }
        if self.heartbeat_wanted || Instant::now() >= self.next_heartbeat {
            // field 20 (heartbeat sub-message), empty
            let mut body = [0u8; 24];
            let n = self.start_body(&mut body);
            body[n..n + 3].copy_from_slice(&[0xA2, 0x01, 0x00]);
            self.tx.fill(0);
            self.push_frame(0, &body[..n + 3]);
            self.heartbeat_wanted = false;
            if self.send_block().await {
                self.next_heartbeat = Instant::now() + HEARTBEAT_PERIOD;
                let _ = writeln!(log.stamp(), "apollo: heartbeat sent (sequence {})", self.sequence);
            } else {
                // Try again on a later call, but not in a tight loop.
                self.next_heartbeat = Instant::now() + Duration::from_secs(1);
                let _ = writeln!(log.stamp(), "apollo: heartbeat not taken within 1 s");
            }
        }
        if self.revision_asked {
            self.revision_asked = false;
            self.revision_answers += 1;
            if ANSWER_REVISION {
                if self.revision_answers <= 5 {
                    let _ = writeln!(log.stamp(), "apollo: asked for the board revision; answering {}", self.revision);
                }
                self.send(messages::PIN, messages::revision_answer(self.revision).as_bytes(), log).await;
            } else if self.revision_answers == 1 {
                let _ = writeln!(log.stamp(), "apollo: asked for the board revision (not answered yet)");
            }
        }
        // What the stock app sends when the Apollo has announced itself
        // (see `messages::time`): the time and our version once, then the
        // setup status. Without the setup status the Apollo's wear
        // detection stays off. Measured: sent right after the first
        // heartbeat, before the Apollo's announcement, the Apollo takes
        // the setup status but does not act on it; so it is repeated until
        // the Apollo acknowledges it.
        let announced = self.setup_tries == 0 && self.setup_due.is_some_and(|due| Instant::now() >= due);
        if announced && self.apollo_log == 0 && APOLLO_LOG_WINDOW.is_some_and(|(from, _)| from == 0) {
            // Diagnosis from the very start: before our first message.
            if self.send(messages::LOG_SETTING, messages::log_setting(true, APOLLO_LOG_LEVEL, APOLLO_LOG_MODULES).as_bytes(), log).await {
                self.apollo_log = 1;
            }
        }
        if SEND_TIME && announced {
            match rtc::gmt_and_zone() {
                Some((gmt, zone)) => {
                    let _ = writeln!(log.stamp(), "apollo: sending the time: {} s GMT, zone {} min", gmt, zone);
                    self.send(messages::TIME, messages::time(gmt, zone).as_bytes(), log).await;
                }
                None => {
                    let _ = writeln!(log.stamp(), "apollo: no time to send, the clock is not set");
                }
            }
        }
        if SEND_TIME && self.time_changed && self.setup_tries > 0 {
            if let Some((gmt, zone)) = rtc::gmt_and_zone() {
                let _ = writeln!(log.stamp(), "apollo: the clock was set; sending the time: {} s GMT, zone {} min", gmt, zone);
                if self.send(messages::TIME, messages::time(gmt, zone).as_bytes(), log).await {
                    self.time_changed = false;
                }
            }
        }
        if SEND_VERSION && announced {
            self.send(messages::VERSION, messages::version(VERSION_TEXT).as_bytes(), log).await;
        }
        if !self.setup_acknowledged && self.setup_due.is_some_and(|due| Instant::now() >= due) {
            self.setup_tries += 1;
            self.setup_due = Some(Instant::now() + if self.setup_tries < SETUP_TRIES { SETUP_RETRY } else { SETUP_RETRY_SLOW });
            if self.send(messages::SETUP_STATUS, messages::setup_finished().as_bytes(), log).await {
                self.setup_sequence = self.sequence;
            }
            if self.setup_tries == SETUP_TRIES {
                let _ = writeln!(log.stamp(), "apollo: setup status not acknowledged in {} tries; tried on every {} s (no wear detection and no settings until then)", SETUP_TRIES, SETUP_RETRY_SLOW.as_secs());
            }
        }
        // A setting the Apollo did not acknowledge is sent again: it
        // counts as not told, and the lines below send it.
        for which in 0..ACKED.len() {
            let Some((sequence, at)) = self.awaited[which] else {
                continue;
            };
            if at.elapsed() < ACK_WAIT {
                continue;
            }
            self.awaited[which] = None;
            // The monitoring is not sent into a measurement by hand,
            // which the same kind of message started; it is sent anyway
            // when that ends.
            if which == MONITOR && self.measuring {
                continue;
            }
            if self.resent[which] >= RESENDS {
                self.resent[which] = 0;
                let _ = writeln!(log.stamp(), "apollo: kind {} (sequence {}) was not acknowledged after {} more tries either; left at that until it changes", ACKED[which], sequence, RESENDS);
                continue;
            }
            self.resent[which] += 1;
            let _ = writeln!(log.stamp(), "apollo: kind {} (sequence {}) was not acknowledged within {} s; sent again (time {})", ACKED[which], sequence, ACK_WAIT.as_secs(), self.resent[which]);
            match which {
                RAISE => self.raise_to_wake_told = None,
                QUIET => self.quiet_told = None,
                _ => self.heart_monitor_told = None,
            }
        }
        // The screen state: once after the setup status (the stock app
        // sends it last of its settings), then whenever it changes.
        if SEND_SCREEN_STATUS && self.setup_acknowledged && self.screen_told != Some(self.screen_on) {
            let on = self.screen_on;
            if self.send(messages::SCREEN, messages::screen_status(on).as_bytes(), log).await {
                self.screen_told = Some(on);
            }
        }
        // Wrist-raise detection, all day or not at all, as the stock app
        // sends it: without "on" the Apollo reports "lowered" but never
        // "raised". Once after the screen status, then on every change.
        if SEND_RAISE_TO_WAKE && self.screen_told.is_some() && self.raise_to_wake_told != Some(self.raise_to_wake) {
            let on = self.raise_to_wake;
            if self.send(messages::RAISE_TO_WAKE, messages::raise_to_wake(on, (0, 1439)).as_bytes(), log).await {
                self.raise_to_wake_told = Some(on);
                self.awaited[RAISE] = Some((self.sequence, Instant::now()));
            }
        }
        if let Some((from, to)) = APOLLO_LOG_WINDOW {
            let now = Instant::now().as_secs();
            if self.apollo_log == 0 && now >= from && self.setup_acknowledged {
                if self.send(messages::LOG_SETTING, messages::log_setting(true, APOLLO_LOG_LEVEL, APOLLO_LOG_MODULES).as_bytes(), log).await {
                    self.apollo_log = 1;
                }
            } else if self.apollo_log == 1 && now >= to {
                if self.send(messages::LOG_SETTING, messages::log_setting(false, 0, 0).as_bytes(), log).await {
                    self.apollo_log = 2;
                }
            }
        }
        // Do-not-disturb and the sedentary reminder follow the setup
        // status, as in the stock app: once at start, also when they are
        // off, then on every change. "Off" is sent with the stock app's
        // values for it.
        if SEND_SETTINGS && self.setup_acknowledged && self.quiet_told != Some(self.quiet) {
            let quiet = self.quiet;
            if self.send(messages::DO_NOT_DISTURB, messages::do_not_disturb(quiet.is_some(), quiet.unwrap_or((0, 1439)), None).as_bytes(), log).await {
                self.quiet_told = Some(quiet);
                self.awaited[QUIET] = Some((self.sequence, Instant::now()));
            }
        }
        // The compass, on while its page is shown: the stock compass
        // page's own two messages.
        if self.setup_acknowledged && self.compass_told != self.compass {
            let on = self.compass;
            if self.send(messages::SENSOR_SWITCH, messages::compass(on).as_bytes(), log).await {
                self.compass_told = on;
                if !on {
                    self.readings.compass = None;
                }
            }
        }
        // The satellite receiver, on while its page is shown: the stock
        // app's own two messages, and when the Apollo says the chip is
        // up, the one that has it give the chip the time of day.
        if self.setup_acknowledged && self.gps_told != self.gps {
            let on = self.gps;
            if self.send(messages::SENSOR_SWITCH, messages::gps(on).as_bytes(), log).await {
                self.gps_told = on;
                self.gps_time_due = false;
                self.readings.gps = None;
                let _ = writeln!(log.stamp(), "apollo: gps switched {}", if on { "on" } else { "off" });
            }
        }
        if self.gps_time_due && self.gps_told {
            self.gps_time_due = false;
            let sent = self.send(messages::GPS_REFERENCE, messages::gps_time().as_bytes(), log).await;
            let _ = writeln!(log.stamp(), "apollo: gps: the chip is up; time of day {}", if sent { "given" } else { "NOT given" });
        }
        // Heart-rate monitoring, as the stock app sends it at start (there
        // always "none") and when the setting changes.
        if SEND_SETTINGS && self.setup_acknowledged && self.heart_monitor_told != Some((self.heart_monitor, self.heart_alert)) {
            let (mode, alert) = (self.heart_monitor, self.heart_alert);
            if self.send(messages::HEART_RATE_SET, messages::heart_monitor(mode, HEART_REPORT_S, alert).as_bytes(), log).await {
                self.heart_monitor_told = Some((mode, alert));
                self.awaited[MONITOR] = Some((self.sequence, Instant::now()));
            }
        }
        // The day's goal in steps, at every start and whenever it
        // changes: the Apollo then says when it is reached.
        if SEND_SETTINGS && self.setup_acknowledged && self.step_goal != 0 && self.step_goal_told != Some(self.step_goal) {
            let goal = self.step_goal;
            if self.send(messages::DAILY_GOALS, messages::daily_goals(goal).as_bytes(), log).await {
                self.step_goal_told = Some(goal);
            }
        }
        // The wearer's body, once anything of it is set and whenever it
        // changes (the stock app: when the phone sets a profile). The
        // values stay out of the log.
        if let (true, Some((male, age, kg, cm))) = (SEND_SETTINGS && self.setup_acknowledged && self.body != self.body_told, self.body) {
            let sent = self.send(messages::BODY, messages::body(male, age, kg, cm).as_bytes(), log).await;
            let _ = writeln!(log.stamp(), "apollo: the wearer's body: {}", if sent { "given" } else { "NOT given" });
            if sent {
                self.body_told = self.body;
            }
        }
        if SEND_SETTINGS && self.setup_acknowledged && self.move_reminder_told != Some(self.move_reminder) {
            let window = self.move_reminder;
            // The Apollo does not acknowledge this one.
            if self.send(messages::SEDENTARY, messages::sedentary(window, false).as_bytes(), log).await {
                self.move_reminder_told = Some(window);
            }
        }
        if Instant::now() >= self.next_summary {
            self.next_summary = Instant::now() + Duration::from_secs(60);
            if self.counts.iter().any(|&c| c != 0) {
                let _ = write!(log.stamp(), "apollo: last minute, messages by kind:");
                for (kind, count) in self.counts.iter_mut().enumerate() {
                    if *count != 0 {
                        let _ = write!(log, " {}x{}", kind, count);
                        *count = 0;
                    }
                }
                let _ = writeln!(log);
                let _ = writeln!(
                    log.stamp(),
                    "apollo: put on {} times, taken off {} times, worn for {} s since start",
                    self.put_on_count,
                    self.taken_off_count,
                    self.worn_time().as_secs()
                );
            }
            self.log_readings(log);
        }
    }

    /// Send one message of `kind` with the given sub-message. False if the
    /// Apollo did not take the block within a second. The Apollo answers
    /// with an acknowledgement, which `digest_block` logs.
    pub async fn send(&mut self, kind: u32, payload: &[u8], log: &mut Log) -> bool {
        let mut body = [0u8; 80];
        if payload.len() > body.len() - 16 {
            return false;
        }
        self.sequence += 1;
        body[0] = 0x08;
        let mut n = 1 + put_varint(&mut body[1..], self.sequence);
        n += put_varint(&mut body[n..], kind << 3 | 2);
        n += put_varint(&mut body[n..], payload.len() as u32);
        body[n..n + payload.len()].copy_from_slice(payload);
        n += payload.len();
        self.tx.fill(0);
        self.push_frame(0, &body[..n]);
        let taken = self.send_block().await;
        // Which message and whether it was taken; its bytes are not
        // written.
        let _ = writeln!(log.stamp(), "apollo: kind {} {} (sequence {}), {} bytes", kind, if taken { "sent" } else { "NOT taken within 1 s" }, self.sequence, n);
        taken
    }

    /// Vibrate: `count` pulses of `on_ms`, `off_ms` apart.
    pub async fn vibrate(&mut self, on_ms: u16, off_ms: u16, count: u8, log: &mut Log) -> bool {
        self.send(messages::MOTOR, messages::motor_pulses(on_ms, off_ms, count).as_bytes(), log).await
    }

    /// How long the watch has been on the wrist since start.
    pub fn worn_time(&self) -> Duration {
        self.worn_total + self.worn_since.map_or(Duration::from_secs(0), |since| since.elapsed())
    }

    /// The latest wrist gesture since the last call.
    pub fn take_gesture(&mut self) -> Option<messages::WristGesture> {
        self.gesture_pending.take()
    }

    /// The clock or the time zone was set: the Apollo is told on the next
    /// `service` (before its announcement the start-up exchange covers it).
    pub fn time_changed(&mut self) {
        self.time_changed = true;
    }

    /// Tell the driver whether the screen is on; the Apollo is told on the
    /// next `service`.
    pub fn set_screen(&mut self, on: bool) {
        self.screen_on = on;
    }

    /// Whether the Apollo is to report a raised wrist (the user's
    /// setting). The Apollo is told when this changes.
    pub fn set_raise_to_wake(&mut self, on: bool) {
        self.raise_to_wake = on;
    }

    /// The daily quiet hours (the Apollo's do-not-disturb), `None` for
    /// none. The Apollo is told when this changes.
    pub fn set_quiet(&mut self, window: Option<(u16, u16)>) {
        self.quiet = window;
    }

    /// The daily hours in which the Apollo reminds the wearer to move,
    /// `None` for never. The Apollo is told when this changes.
    pub fn set_move_reminder(&mut self, window: Option<(u16, u16)>) {
        self.move_reminder = window;
    }

    /// Whether the compass is to run (while its page is shown). The
    /// Apollo is told when this changes.
    pub fn set_compass(&mut self, on: bool) {
        self.compass = on;
    }

    /// Whether the satellite receiver is to run (while its page is
    /// shown). The Apollo is told when this changes.
    pub fn set_gps(&mut self, on: bool) {
        self.gps = on;
    }

    /// The wearer's body, for distance and energy: male, age, weight in
    /// kg, height in cm, with 0 for what is not set; `None` while
    /// nothing is. The Apollo is told when this changes.
    pub fn set_body(&mut self, body: Option<(bool, u8, u16, u16)>) {
        self.body = body;
    }

    /// The Apollo's own heart-rate monitoring: 0 none, 1 periodic, 2
    /// continuous; and the limit of its warning for a high heart rate
    /// at rest, if one is wanted. The Apollo is told when either
    /// changes.
    pub fn set_heart_monitor(&mut self, mode: u8, alert: Option<u8>) {
        self.heart_monitor = mode;
        self.heart_alert = alert;
    }

    /// The lowest and the highest rate of the Apollo's warning for a
    /// high heart rate at rest, if one has come since the last call.
    pub fn take_heart_warning(&mut self) -> Option<(u8, u8)> {
        self.heart_warning_pending.take()
    }

    /// The steps a day the wearer aims for. The Apollo is told when
    /// this changes.
    pub fn set_step_goal(&mut self, steps: u32) {
        self.step_goal = GOAL_FOR_TEST.unwrap_or(steps);
    }

    /// Whether the Apollo started again since the last call. It then
    /// knows nothing of what it was told: the settings are sent again
    /// from here, and a measurement it was running is over.
    pub fn take_restarted(&mut self) -> bool {
        core::mem::take(&mut self.restarted_pending)
    }

    /// The Apollo has announced itself a second time: it started again
    /// while this firmware ran. It keeps nothing it was told across its
    /// start (`messages`), so the start-up exchange begins anew and
    /// every setting counts as not told.
    fn started_again(&mut self, log: &mut Log) {
        self.restarts += 1;
        self.restarted_pending = true;
        let _ = writeln!(log.stamp(), "apollo: it has started again (time {} since this firmware's start); the time, the setup status and all settings are sent again", self.restarts);
        self.setup_due = Some(Instant::now());
        self.setup_sequence = 0;
        self.setup_tries = 0;
        self.setup_acknowledged = false;
        self.time_changed = false;
        self.screen_told = None;
        self.raise_to_wake_told = None;
        self.quiet_told = None;
        self.move_reminder_told = None;
        self.heart_monitor_told = None;
        self.step_goal_told = None;
        self.body_told = None;
        // Its switches are off again.
        self.compass_told = false;
        self.gps_told = false;
        self.gps_time_due = false;
        self.readings.compass = None;
        self.readings.gps = None;
        self.readings.heart_bpm = None;
        self.readings.heart_status = None;
        self.readings.heart_failed = 0;
        self.key_down_at = None;
        self.apollo_log = 0;
        self.awaited = [None; ACKED.len()];
        self.resent = [0; ACKED.len()];
        self.measuring = false;
    }

    /// Whether the Apollo said since the last call that the day's goal
    /// in steps is reached.
    pub fn take_goal_reached(&mut self) -> bool {
        core::mem::take(&mut self.goal_reached_pending)
    }

    /// Whether the Apollo reminded the wearer to move since the last call.
    pub fn take_move_reminder(&mut self) -> bool {
        core::mem::take(&mut self.move_reminder_pending)
    }

    /// Tell the driver the board revision, for the Apollo's question.
    pub fn set_revision(&mut self, revision: u8) {
        self.revision = revision;
    }

    /// Start or stop a heart-rate measurement. Results arrive in
    /// `readings.heart_bpm`.
    pub async fn measure_heart_rate(&mut self, on: bool, log: &mut Log) -> bool {
        if !on {
            self.readings.heart_bpm = None;
        }
        // What an earlier report said of itself is not this
        // measurement's.
        self.readings.heart_status = None;
        self.readings.heart_failed = 0;
        self.heart_logged = 0;
        // The Apollo keeps the latest heart-rate message whole: this one
        // replaces what the monitoring set (whether and how often it
        // reports). That is wanted while the measurement runs, a result
        // a second; once it is over the monitoring is sent again.
        if !on {
            self.heart_monitor_told = None;
        }
        // An acknowledgement still waited for is that of a message
        // this one replaces.
        self.awaited[MONITOR] = None;
        let sent = self.send(messages::HEART_RATE_SET, messages::heart_rate(on).as_bytes(), log).await;
        if sent {
            self.measuring = on;
        }
        sent
    }

    /// Ask the Apollo to switch the watch off (`messages::power_off`).
    /// True if it took the message; the power goes a moment later.
    pub async fn power_off(&mut self, log: &mut Log) -> bool {
        self.send(messages::SYSTEM, messages::power_off().as_bytes(), log).await
    }

    /// The same because the battery is empty
    /// (`messages::power_off_empty`).
    pub async fn power_off_empty(&mut self, log: &mut Log) -> bool {
        self.send(messages::SYSTEM, messages::power_off_empty().as_bytes(), log).await
    }

    /// Stop a vibration that is still going.
    pub async fn stop_vibration(&mut self, log: &mut Log) -> bool {
        self.send(messages::MOTOR, messages::motor_stop().as_bytes(), log).await
    }

    /// The lower button's most significant event since the last call.
    pub fn take_key(&mut self) -> Option<messages::KeyEvent> {
        self.key_pending.take()
    }

    /// How many short presses of the lower button there were since this
    /// was last asked: a press let go after 10 to 800 ms by the Apollo's
    /// clock, the same limits the Apollo uses for a click. Counted from
    /// the press and release reports, so that every press counts, however
    /// quickly they follow each other (see `messages::KeyEvent`).
    pub fn take_short_presses(&mut self) -> u8 {
        core::mem::take(&mut self.short_presses)
    }

    fn log_readings(&self, log: &mut Log) {
        let r = &self.readings;
        let _ = write!(log.stamp(), "sensors:");
        if let Some((percent, mv, usb)) = r.battery {
            let _ = write!(log, " battery {}% {:.0} mV{}", percent, mv, if usb { " (USB power)" } else { "" });
        }
        if let Some([a, b, c]) = r.temperatures {
            let _ = write!(log, ", temperatures {:.1} {:.1} {:.1} C", a, b, c);
        }
        if let Some((pascal, metres)) = r.barometer {
            let _ = write!(log, ", pressure {:.1} hPa (altitude {:.0} m)", pascal / 100.0, metres);
        }
        if let Some(wear) = r.wear {
            let _ = write!(log, ", {}", if wear.on_wrist { "worn" } else { "not worn" });
        }
        let _ = writeln!(log);
    }

    /// Go through the frames of the block just received: count them, note a
    /// heartbeat request, and log the first frame of every kind in full.
    fn digest_block(&mut self, log: &mut Log) {
        let block: &[u8; BLOCK] = self.rx;
        let mut frames = 0;
        let mut i = 0;
        // The Apollo announced itself a second time in this block.
        let mut again = false;
        // A block of the Apollo's log text: 0x7F, type, length, text.
        if block[0] == 0x7F && block[1] <= 1 && block[2] < 0xFE {
            let text = &block[3..3 + (block[2] as usize).min(BLOCK - 3)];
            let _ = log.write_str("A| ");
            for chunk in text.chunks(32) {
                let mut out = [b'.'; 32];
                for (o, &b) in out.iter_mut().zip(chunk) {
                    if b == b'\n' || (0x20..0x7F).contains(&b) {
                        *o = b;
                    }
                }
                let _ = log.write_str(core::str::from_utf8(&out[..chunk.len()]).unwrap_or(""));
            }
            if text.last() != Some(&b'\n') {
                let _ = log.write_str("\n");
            }
            return;
        }
        while i + 13 <= BLOCK {
            if block[i] != 0x7E || block[i + 1] != 0 {
                i += 1;
                continue;
            }
            let n = block[i + 2] as usize;
            let end = i + 12 + n;
            if end >= BLOCK || crc8(&block[i + 1..end]) != block[end] {
                i += 1;
                continue;
            }
            frames += 1;
            let wants_ack = block[i + 3] & FLAG_WANTS_ACK != 0;
            let body = &block[i + 12..end];
            // Body: field 1 = sequence (tag byte 0x08), then one sub-message.
            let mut sequence = None;
            let mut rest = body;
            if let [0x08, tail @ ..] = body {
                if let Some((value, used)) = varint(tail) {
                    sequence = Some(value);
                    rest = &tail[used..];
                }
            }
            // The one sub-message: its field number is the kind.
            let (kind, payload) = match Fields(rest).next() {
                Some((kind, Value::Bytes(payload))) => (Some(kind), payload),
                Some((kind, _)) => (Some(kind), &rest[..0]),
                None => (None, &rest[..0]),
            };
            // The Apollo's heartbeat request comes at its start, when it
            // counts its frames from 1 again.
            if kind == Some(HEARTBEAT) {
                self.taken.clear();
            }
            // A frame it sends again because our acknowledgement did not
            // reach it: acknowledged once more, not acted on twice.
            if let (true, Some(sq), Some(k)) = (wants_ack, sequence, kind) {
                if self.taken.repeated(sq, k) {
                    self.repeats += 1;
                    if self.repeats <= 20 {
                        let _ = writeln!(log.stamp(), "apollo: kind {} (sequence {}) came again; acknowledged again, not acted on twice", k, sq);
                    }
                    if self.acks_pending < self.acks.len() {
                        self.acks[self.acks_pending] = (sq, k);
                        self.acks_pending += 1;
                    }
                    i = end + 1;
                    continue;
                }
            }
            if let Some(kind) = kind {
                self.readings.update(kind, payload);
                if kind == messages::RESET_INFO {
                    if let Some((shutdown, reason)) = self.readings.apollo_reset {
                        let _ = writeln!(log.stamp(), "apollo: its start: shutdown type {}, reset reason {}", shutdown, reason);
                    }
                }
                if kind == messages::KEY {
                    let (event, at) = messages::key_event(payload);
                    self.last_key = Some(event);
                    // A click or long press outranks the press and release around it.
                    use messages::KeyEvent::*;
                    if !matches!(self.key_pending, Some(Clicked | DoubleClicked | LongPressed | VeryLongPressed | Other(_))) {
                        self.key_pending = Some(event);
                    }
                    match event {
                        Pressed => self.key_down_at = Some(at),
                        // A double click is sent in place of the second
                        // press's release, so it ends a press as well.
                        Released | DoubleClicked => {
                            if let Some(down) = self.key_down_at.take() {
                                if (10..800).contains(&at.wrapping_sub(down)) {
                                    self.short_presses = self.short_presses.saturating_add(1);
                                }
                            }
                        }
                        _ => {}
                    }
                    let _ = match event {
                        messages::KeyEvent::Other(value) => writeln!(log.stamp(), "button lower: event {} (Apollo time {} ms)", value, at),
                        _ => writeln!(log.stamp(), "button lower: {} (Apollo time {} ms)", event.name(), at),
                    };
                }
            }
            if kind == Some(messages::PIN) {
                if messages::asks_for_revision(payload) {
                    self.revision_asked = true;
                } else if self.pin_logged < 10 {
                    // Anything else of this kind is rare and worth a line.
                    self.pin_logged += 1;
                    let _ = write!(log.stamp(), "apollo: kind 7:");
                    for (tag, value) in Fields(payload) {
                        if let Some(v) = value.as_u32() {
                            let _ = write!(log, " {}={}", tag, v);
                        }
                    }
                    let _ = writeln!(log);
                }
            }
            if kind == Some(messages::SENSOR_NAMES) {
                // The Apollo has announced itself: the stock app's moment
                // for its start-up messages. Measured at six starts: its
                // heartbeat request, then this, each once. Both a second
                // time say that it started again by itself.
                if self.setup_due.is_none() {
                    self.setup_due = Some(Instant::now());
                } else if self.started {
                    again = true;
                } else {
                    let _ = writeln!(log.stamp(), "apollo: it announced itself again without the heartbeat request of a start; nothing is sent again");
                }
                self.started = false;
            }
            if kind == Some(messages::WEAR) {
                // Rare (only when the state changes), so every one is logged.
                if let Some(wear) = self.readings.wear {
                    if wear.on_wrist {
                        self.put_on_count += 1;
                        self.worn_since = Some(Instant::now());
                    } else {
                        self.taken_off_count += 1;
                        if let Some(since) = self.worn_since.take() {
                            self.worn_total += since.elapsed();
                        }
                    }
                    let _ = writeln!(
                        log.stamp(),
                        "apollo: {}: {} (capacitive status {:#08x})",
                        if wear.on_wrist { "on the wrist" } else { "not on the wrist" },
                        wear.reason.name(),
                        wear.capacitive_status
                    );
                }
            }
            if kind == Some(messages::DATA_BLOCK) {
                // A 200-byte binary block the Apollo sends in pairs after
                // its start; not text. The first one is logged in full by
                // the "first message of kind" line, the rest only counted.
            }
            if kind == Some(messages::VERSION) {
                // The Apollo's answer to our version text: its own.
                if let Some((_, Value::Bytes(text))) = Fields(payload).find(|&(tag, _)| tag == 2) {
                    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                    let _ = writeln!(log.stamp(), "apollo: its firmware version is {:?}", core::str::from_utf8(&text[..end]).unwrap_or("?"));
                }
            }
            if kind == Some(messages::WRIST_GESTURE) {
                let gesture = messages::wrist_gesture(payload);
                self.gesture_pending = Some(gesture);
                let _ = writeln!(
                    log.stamp(),
                    "apollo: wrist {}",
                    match gesture {
                        messages::WristGesture::Raised => "raised",
                        messages::WristGesture::Lowered => "lowered",
                        messages::WristGesture::Other(_) => "gesture with an unknown value",
                    }
                );
            }
            if kind == Some(messages::DAILY) && self.readings.steps != self.steps_logged {
                self.steps_logged = self.readings.steps;
                let _ = write!(log.stamp(), "apollo: {} steps today", self.readings.steps.unwrap_or(0));
                if let Some(day) = self.readings.day {
                    let _ = write!(
                        log,
                        ", {} m, {} kcal, {} floors, {} min of exercise, {} hours active",
                        day.distance_m,
                        day.calories,
                        day.floors,
                        day.exercise_minutes,
                        day.active_hours.count_ones()
                    );
                    match day.stress {
                        Some((average, lowest, highest)) => {
                            let _ = write!(log, ", stress {} ({} to {})", average, lowest, highest);
                        }
                        None => {
                            let _ = write!(log, ", stress none");
                        }
                    }
                    let [a, b, c, d, e] = day.heart_zones;
                    let _ = write!(log, ", heart zones {} {} {} {} {} s", a, b, c, d, e);
                }
                let _ = writeln!(log);
            }
            if kind == Some(messages::SENSOR_USERS) {
                // Sent when the number of users of a chip changes: what
                // is really switched on.
                let n = |i| Fields(payload).find(|&(tag, _)| tag == i).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
                let _ = writeln!(
                    log.stamp(),
                    "apollo: users of compass {}, barometer {}, accelerometer {}, gyroscope {}, GPS {}, capacitive {}, optical {}",
                    n(2), n(3), n(4), n(5), n(6), n(7), n(8)
                );
            }
            if kind == Some(messages::GPS_READY) {
                let up = Fields(payload).find(|&(tag, _)| tag == 1).and_then(|(_, v)| v.as_u32()) == Some(1);
                self.gps_time_due = up;
                if !up {
                    let _ = writeln!(log.stamp(), "apollo: gps: a readiness report that does not say the chip is up");
                }
            }
            if kind == Some(messages::GPS_WANTS) {
                // The chip asks for orbit data, a place or the time; there
                // is no orbit data on the watch to give.
                let n = |i| Fields(payload).find(|&(tag, _)| tag == i).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
                let _ = writeln!(log.stamp(), "apollo: gps asks for aiding: system {}, orbit data {}, place {}, time {}", n(1), n(2), n(3), n(4));
            }
            if kind == Some(messages::GPS_REPORT) && self.gps_logged_at.elapsed() >= Duration::from_secs(5) {
                // One in five or so. The position itself stays out of the
                // log: where the wearer is, is nobody's business.
                self.gps_logged_at = Instant::now();
                if let Some(g) = self.readings.gps {
                    let _ = write!(log.stamp(), "apollo: gps: {}, {} in view, {} used, first position after {} ms, strongest signals", if g.fix { "position" } else { "no position" }, g.in_view, g.used, g.ttff_ms);
                    for [id, signal] in g.strongest.iter().filter(|s| s[1] != 0) {
                        let _ = write!(log, " {}:{}", id, signal);
                    }
                    // Field 12 as it came and whether the chip has a time
                    // of its own yet (field 1), to check the reading of
                    // the report against a first position.
                    let n = |i| Fields(payload).find(|&(tag, _)| tag == i).and_then(|(_, v)| v.as_u32());
                    let _ = writeln!(log, "; quality {:?}, chip time {:?} ({} bytes)", n(12), n(1), payload.len());
                }
            }
            if kind == Some(messages::COMPASS) && self.compass_logged_at.elapsed() >= COMPASS_LOG_EVERY {
                // One every ten seconds of some 46 a second, to see
                // afterwards that the compass ran.
                self.compass_logged_at = Instant::now();
                if let Some(c) = self.readings.compass {
                    let _ = writeln!(log.stamp(), "apollo: compass: heading {:.1}, sure {}, others {:.2} {:.2} {:.2}", c.heading, c.accuracy, c.other[0], c.other[1], c.other[2]);
                }
            }
            if kind == Some(messages::LIGHT) {
                let what = match Fields(payload).find(|&(tag, _)| tag == 1).and_then(|(_, v)| v.as_u32()) {
                    Some(4) => "green light on",
                    Some(5) => "green light off",
                    Some(6) => "red light on",
                    Some(7) => "red light off",
                    _ => "a light report with an unknown value",
                };
                let _ = writeln!(log.stamp(), "apollo: {}", what);
            }
            if kind == Some(messages::GOAL_REACHED) {
                match messages::goal_reached(payload) {
                    Some((goal, count)) => {
                        let _ = writeln!(log.stamp(), "apollo: a goal of the day is reached: goal {} (1 is the steps) at {}", goal, count as u32);
                        self.goal_reached_pending |= goal == 1;
                    }
                    None => {
                        let _ = writeln!(log.stamp(), "apollo: a goal message that cannot be read, {} bytes", payload.len());
                    }
                }
            }
            if kind == Some(messages::HEART_WARNING) {
                match messages::heart_warning(payload) {
                    Some((lowest, highest)) => {
                        let _ = writeln!(log.stamp(), "apollo: the heart rate is high at rest: {} to {} a minute", lowest, highest);
                        self.heart_warning_pending = Some((lowest, highest));
                    }
                    None => {
                        let _ = writeln!(log.stamp(), "apollo: a heart warning that cannot be read, {} bytes", payload.len());
                    }
                }
            }
            if kind == Some(messages::MOVE_REMINDER) {
                self.move_reminder_pending = true;
                let _ = writeln!(log.stamp(), "apollo: reminder to move");
            }
            if kind == Some(messages::OFF_WRIST) {
                if let Some(long) = self.readings.off_wrist_long {
                    let _ = writeln!(log.stamp(), "apollo: off the wrist for longer than the timeout: {}", long);
                }
            }
            let heart_status = (kind == Some(messages::HEART)).then(|| Fields(payload).find(|&(tag, _)| tag == 25).and_then(|(_, v)| v.as_u32()));
            if heart_status.is_some_and(|status| self.heart_logged < HEART_REPORTS_LOGGED || self.heart_status_logged != Some(status)) {
                // In full, the first of a measurement and every one in
                // which what the report says of itself changes.
                self.heart_logged += 1;
                self.heart_status_logged = heart_status;
                let _ = write!(log.stamp(), "apollo: heart report:");
                for (tag, value) in Fields(payload) {
                    if let Some(v) = value.as_u32() {
                        let _ = write!(log, " {}={}", tag, v);
                    }
                }
                let _ = writeln!(log);
            }
            if kind == Some(HEARTBEAT) {
                self.heartbeat_wanted = true;
                self.started = true;
            }
            if kind == Some(ACK) {
                // Acknowledgements of our heartbeats come every few seconds
                // and are not worth a line; the others are.
                let field = |n: u32| Fields(payload).find(|&(tag, _)| tag == n).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
                if field(2) != HEARTBEAT {
                    let _ = writeln!(log.stamp(), "apollo: acknowledged our kind {} (sequence {})", field(2), field(1));
                }
                // Matched by sequence number: the kind the Apollo names is
                // not always the one it answers.
                if self.setup_tries > 0 && field(1) == self.setup_sequence {
                    self.setup_acknowledged = true;
                }
                for which in 0..ACKED.len() {
                    if self.awaited[which].is_some_and(|(sequence, _)| sequence == field(1)) {
                        self.awaited[which] = None;
                        self.resent[which] = 0;
                    }
                }
            }
            if wants_ack && self.acks_pending < self.acks.len() {
                if let (Some(sq), Some(k)) = (sequence, kind) {
                    self.acks[self.acks_pending] = (sq, k);
                    self.acks_pending += 1;
                }
            }
            let slot = kind.map(|k| k as usize).filter(|&k| k < KINDS);
            if let Some(k) = slot {
                self.counts[k] = self.counts[k].saturating_add(1);
            }
            let first = match slot {
                Some(k) => !core::mem::replace(&mut self.seen[k], true),
                None => true,
            };
            if first {
                let _ = writeln!(
                    log.stamp(),
                    "apollo: first message of kind {:?} (sequence {:?}, flags {:#04x}, {} bytes):",
                    kind,
                    sequence,
                    block[i + 3],
                    n
                );
                // Not the receiver's report: it may hold where the wearer is.
                if kind != Some(messages::GPS_REPORT) {
                    log.hex(body);
                }
            }
            i = end + 1;
        }
        if frames == 0 {
            let _ = writeln!(log.stamp(), "apollo: block {} has no valid frame; first 48 bytes:", self.blocks_received);
            log.hex(&block[..48]);
        }
        if again {
            self.started_again(log);
        }
    }
}

/// Write a protobuf varint; returns the number of bytes used.
fn put_varint(out: &mut [u8], mut value: u32) -> usize {
    let mut n = 0;
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out[n] = byte;
            return n + 1;
        }
        out[n] = byte | 0x80;
        n += 1;
    }
}

/// Read a protobuf varint; returns (value, bytes used).
fn varint(data: &[u8]) -> Option<(u32, usize)> {
    let mut value = 0u32;
    for (i, &b) in data.iter().enumerate().take(5) {
        value |= ((b & 0x7F) as u32) << (7 * i);
        if b & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}
