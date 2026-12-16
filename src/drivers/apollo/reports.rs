//! What the Apollo reports: the blocks taken apart into frames, the
//! frames into messages, and what each kind of message changes or says
//! in the log.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::blocks::BLOCK;
use super::messages::{self, varint, Fields, Value, ACK, HEARTBEAT};
use super::settings::ACKED;
use super::{Apollo, KINDS};
use crate::log::Log;
use crate::logic::checksum::crc8;
use crate::logic::readings::WristGesture;

/// Frame flag: the sender wants an acknowledgement.
const FLAG_WANTS_ACK: u8 = 0x02;
/// This many heart reports go to the log in full from the start and
/// from each start of a measurement by hand; after them only those in
/// which the report's word on itself changes.
const HEART_REPORTS_LOGGED: u32 = 20;
/// Diagnosis: while the compass is on, one of its reports is written to
/// the log this often.
const COMPASS_LOG_EVERY: Duration = Duration::from_secs(10);

/// A block of the Apollo's log text: 0x7F, type, length, text.
fn log_text(block: &[u8; BLOCK], log: &mut Log) {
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
}

impl Apollo {
    /// Go through the frames of the block just received: acknowledge and
    /// count them, act on them, and log the first of every kind in full.
    pub(super) fn digest_block(&mut self, log: &mut Log) {
        let block = self.blocks.received();
        if block[0] == 0x7F && block[1] <= 1 && block[2] < 0xFE {
            log_text(&block, log);
            return;
        }
        let mut frames = 0;
        let mut i = 0;
        // The Apollo announced itself a second time in this block.
        let mut again = false;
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
                if let Some((value, used)) = varint(tail).filter(|&(value, _)| value <= u32::MAX as u64) {
                    sequence = Some(value as u32);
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
                again |= self.take(kind, payload, log);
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

    /// Act on one message. True if by it the Apollo says that it has
    /// started again.
    fn take(&mut self, kind: u32, payload: &[u8], log: &mut Log) -> bool {
        self.readings.update(kind, payload);
        match kind {
            messages::RESET_INFO => {
                if let Some((shutdown, reason)) = self.readings.apollo_reset {
                    let _ = writeln!(log.stamp(), "apollo: its start: shutdown type {}, reset reason {}", shutdown, reason);
                }
            }
            messages::KEY => self.take_button(payload, log),
            messages::PIN => self.take_question(payload, log),
            messages::SENSOR_NAMES => return self.take_announcement(log),
            messages::WEAR => self.take_wear(log),
            messages::DATA_BLOCK => {
                // A 200-byte binary block the Apollo sends in pairs after
                // its start; not text. The first one is logged in full by
                // the "first message of kind" line, the rest only counted.
            }
            messages::VERSION => log_version(payload, log),
            messages::WRIST_GESTURE => self.take_wrist_gesture(payload, log),
            messages::DAILY if self.readings.steps != self.steps_logged => self.log_day(log),
            messages::SENSOR_USERS => log_sensor_users(payload, log),
            messages::GPS_READY => self.take_gps_ready(payload, log),
            messages::GPS_WANTS => log_gps_wants(payload, log),
            messages::GPS_REPORT if self.gps_logged_at.elapsed() >= Duration::from_secs(5) => self.log_gps(payload, log),
            messages::COMPASS if self.compass_logged_at.elapsed() >= COMPASS_LOG_EVERY => self.log_compass(log),
            messages::LIGHT => log_light(payload, log),
            messages::GOAL_REACHED => self.take_goal(payload, log),
            messages::HEART_WARNING => self.take_warning(payload, log),
            messages::MOVE_REMINDER => {
                self.move_reminder_pending = true;
                let _ = writeln!(log.stamp(), "apollo: reminder to move");
            }
            messages::OFF_WRIST => {
                if let Some(long) = self.readings.off_wrist_long {
                    let _ = writeln!(log.stamp(), "apollo: off the wrist for longer than the timeout: {}", long);
                }
            }
            messages::HEART => self.log_heart(payload, log),
            HEARTBEAT => {
                self.heartbeat_wanted = true;
                self.started = true;
            }
            ACK => self.take_acknowledgement(payload, log),
            _ => {}
        }
        false
    }

    /// The lower side button.
    fn take_button(&mut self, payload: &[u8], log: &mut Log) {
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

    /// Kind 7: the question for the board revision, or something else.
    fn take_question(&mut self, payload: &[u8], log: &mut Log) {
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

    /// The list of sensor chips: the Apollo has announced itself. True if
    /// it did so before, and has started again.
    fn take_announcement(&mut self, log: &mut Log) -> bool {
        let mut again = false;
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
        again
    }

    /// Put on or taken off.
    fn take_wear(&mut self, log: &mut Log) {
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

    /// The wrist raised or lowered.
    fn take_wrist_gesture(&mut self, payload: &[u8], log: &mut Log) {
        let gesture = messages::wrist_gesture(payload);
        self.gesture_pending = Some(gesture);
        let _ = writeln!(
            log.stamp(),
            "apollo: wrist {}",
            match gesture {
                WristGesture::Raised => "raised",
                WristGesture::Lowered => "lowered",
                WristGesture::Other(_) => "gesture with an unknown value",
            }
        );
    }

    /// The satellite receiver is up, or not.
    fn take_gps_ready(&mut self, payload: &[u8], log: &mut Log) {
        let up = Fields(payload).find(|&(tag, _)| tag == 1).and_then(|(_, v)| v.as_u32()) == Some(1);
        self.gps_time_due = up;
        if !up {
            let _ = writeln!(log.stamp(), "apollo: gps: a readiness report that does not say the chip is up");
        }
    }

    /// A goal of the day is reached.
    fn take_goal(&mut self, payload: &[u8], log: &mut Log) {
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

    /// The heart rate is high at rest.
    fn take_warning(&mut self, payload: &[u8], log: &mut Log) {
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

    /// An acknowledgement of something sent from here.
    fn take_acknowledgement(&mut self, payload: &[u8], log: &mut Log) {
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

    /// The day so far, when the steps have changed.
    fn log_day(&mut self, log: &mut Log) {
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

    /// A report of the satellite receiver, one in some seconds.
    fn log_gps(&mut self, payload: &[u8], log: &mut Log) {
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

    /// A report of the compass, one in some seconds.
    fn log_compass(&mut self, log: &mut Log) {
        // One every ten seconds of some 46 a second, to see
        // afterwards that the compass ran.
        self.compass_logged_at = Instant::now();
        if let Some(c) = self.readings.compass {
            let _ = writeln!(log.stamp(), "apollo: compass: heading {:.1}, sure {}, others {:.2} {:.2} {:.2}", c.heading, c.accuracy, c.other[0], c.other[1], c.other[2]);
        }
    }

    /// A report of the heart rate.
    fn log_heart(&mut self, payload: &[u8], log: &mut Log) {
        let status = Fields(payload).find(|&(tag, _)| tag == 25).and_then(|(_, v)| v.as_u32());
        if self.heart_logged < HEART_REPORTS_LOGGED || self.heart_status_logged != Some(status) {
            // In full, the first of a measurement and every one in
            // which what the report says of itself changes.
            self.heart_logged += 1;
            self.heart_status_logged = Some(status);
            let _ = write!(log.stamp(), "apollo: heart report:");
            for (tag, value) in Fields(payload) {
                if let Some(v) = value.as_u32() {
                    let _ = write!(log, " {}={}", tag, v);
                }
            }
            let _ = writeln!(log);
        }
    }
}

/// The Apollo's own version.
fn log_version(payload: &[u8], log: &mut Log) {
    // The Apollo's answer to our version text: its own.
    if let Some((_, Value::Bytes(text))) = Fields(payload).find(|&(tag, _)| tag == 2) {
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        let _ = writeln!(log.stamp(), "apollo: its firmware version is {:?}", core::str::from_utf8(&text[..end]).unwrap_or("?"));
    }
}

/// How many use each sensor chip.
fn log_sensor_users(payload: &[u8], log: &mut Log) {
    // Sent when the number of users of a chip changes: what
    // is really switched on.
    let n = |i| Fields(payload).find(|&(tag, _)| tag == i).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
    let _ = writeln!(
        log.stamp(),
        "apollo: users of compass {}, barometer {}, accelerometer {}, gyroscope {}, GPS {}, capacitive {}, optical {}",
        n(2), n(3), n(4), n(5), n(6), n(7), n(8)
    );
}

/// What the satellite receiver asks for.
fn log_gps_wants(payload: &[u8], log: &mut Log) {
    // The chip asks for orbit data, a place or the time; there
    // is no orbit data on the watch to give.
    let n = |i| Fields(payload).find(|&(tag, _)| tag == i).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
    let _ = writeln!(log.stamp(), "apollo: gps asks for aiding: system {}, orbit data {}, place {}, time {}", n(1), n(2), n(3), n(4));
}

/// The optical sensor's lights.
fn log_light(payload: &[u8], log: &mut Log) {
    let what = match Fields(payload).find(|&(tag, _)| tag == 1).and_then(|(_, v)| v.as_u32()) {
        Some(4) => "green light on",
        Some(5) => "green light off",
        Some(6) => "red light on",
        Some(7) => "red light off",
        _ => "a light report with an unknown value",
    };
    let _ = writeln!(log.stamp(), "apollo: {}", what);
}
