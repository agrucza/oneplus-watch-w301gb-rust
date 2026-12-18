//! The Apollo co-processor (the watch's sensor hub).
//!
//! The Apollo pulls the STM32's reset line when it is unhappy with us, which
//! it is after a few minutes of silence. Everything here mirrors the stock
//! app (factory build, addresses from its disassembly):
//!
//! * Every transfer is a fixed block of 256 bytes (`blocks`).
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
//! This driver answers the heartbeat, acknowledges, takes every block
//! (`reports`), has the Apollo told what it is to know (`start_up`,
//! `settings`), and keeps its latest word on everything (`readings`).

mod blocks;
pub mod messages;
mod reports;
mod settings;
mod start_up;

pub use blocks::Resources;

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use blocks::Blocks;
use messages::{put_varint, ACK};
use settings::ACKED;

use crate::log::Log;
use crate::logic::readings::{Readings, WristGesture};

/// Sub-message numbers go up to 142 in the stock descriptor.
const KINDS: usize = 160;
/// The stock app's own heartbeat period.
const HEARTBEAT_PERIOD: Duration = Duration::from_secs(30 * 60);

pub struct Apollo {
    blocks: Blocks,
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
    /// The Apollo was told after how long off the wrist it stops that.
    off_wrist_told: bool,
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
    gesture_pending: Option<WristGesture>,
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
    pub async fn start(r: Resources) -> Option<Self> {
        Some(Self {
            blocks: Blocks::start(r).await?,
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
            off_wrist_told: false,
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

    /// Start a message body: field 1 = our next sequence number.
    fn start_body(&mut self, body: &mut [u8; 24]) -> usize {
        self.sequence += 1;
        body[0] = 0x08;
        1 + put_varint(&mut body[1..], self.sequence)
    }

    /// Call often. Takes a block if the Apollo announces one, answers its
    /// heartbeat, and sends our own when it is due.
    pub async fn service(&mut self, log: &mut Log) {
        if self.blocks.announced() {
            if self.blocks.receive().await {
                self.blocks_received += 1;
                self.digest_block(log);
            } else {
                let _ = writeln!(log.stamp(), "apollo: announced a block but did not clock it");
            }
        }
        if self.acks_pending > 0 {
            self.acknowledge(log).await;
        }
        if self.heartbeat_wanted || Instant::now() >= self.next_heartbeat {
            self.send_heartbeat(log).await;
        }
        self.start_up(log).await;
        self.send_again(log);
        self.tell_settings(log).await;
        if Instant::now() >= self.next_summary {
            self.summarize(log);
        }
    }

    /// One block with an acknowledgement frame for each frame that wants
    /// one: sub-message 3 { 1: sequence, 2: kind }.
    async fn acknowledge(&mut self, log: &mut Log) {
        self.blocks.clear();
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
            offset = self.blocks.push_frame(offset, &body[..n]);
        }
        self.acks_pending = 0;
        if !self.blocks.send().await {
            let _ = writeln!(log.stamp(), "apollo: acknowledgement not taken within 1 s");
        }
    }

    /// Our own heartbeat, an empty sub-message 20.
    async fn send_heartbeat(&mut self, log: &mut Log) {
        let mut body = [0u8; 24];
        let n = self.start_body(&mut body);
        body[n..n + 3].copy_from_slice(&[0xA2, 0x01, 0x00]);
        self.blocks.clear();
        self.blocks.push_frame(0, &body[..n + 3]);
        self.heartbeat_wanted = false;
        if self.blocks.send().await {
            self.next_heartbeat = Instant::now() + HEARTBEAT_PERIOD;
            let _ = writeln!(log.stamp(), "apollo: heartbeat sent (sequence {})", self.sequence);
        } else {
            // Try again on a later call, but not in a tight loop.
            self.next_heartbeat = Instant::now() + Duration::from_secs(1);
            let _ = writeln!(log.stamp(), "apollo: heartbeat not taken within 1 s");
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
        self.blocks.clear();
        self.blocks.push_frame(0, &body[..n]);
        let taken = self.blocks.send().await;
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
    pub fn take_gesture(&mut self) -> Option<WristGesture> {
        self.gesture_pending.take()
    }

    /// The lowest and the highest rate of the Apollo's warning for a
    /// high heart rate at rest, if one has come since the last call.
    pub fn take_heart_warning(&mut self) -> Option<(u8, u8)> {
        self.heart_warning_pending.take()
    }

    /// Whether the Apollo started again since the last call. It then
    /// knows nothing of what it was told: the settings are sent again
    /// from here, and a measurement it was running is over.
    pub fn take_restarted(&mut self) -> bool {
        core::mem::take(&mut self.restarted_pending)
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

    /// What came in the last minute, and the latest readings, to the log.
    fn summarize(&mut self, log: &mut Log) {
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
}
