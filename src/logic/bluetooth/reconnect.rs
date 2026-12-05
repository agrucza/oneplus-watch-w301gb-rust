//! The link to the phone: when the watch asks the phone for its
//! hands-free connection again, and when it leaves it alone.
//!
//! The phone does not come back by itself after the connection was
//! lost (seen by the user), and the stock firmware leaves the way back
//! to the phone's companion app. So the phone is asked from the watch,
//! again and again at growing distances (`ASK_AFTER_S`): after the
//! question at the chip's set-up, after a link lost by a timeout (the
//! phone out of reach), and after Bluetooth was switched off on the
//! phone; while that goes on, also when the display comes on, at most
//! once in `ASK_LIT_APART_S`. A connection ended in the phone's
//! settings stays ended until the phone connects or the watch starts
//! again (the user's decisions).
//!
//! Measured, in rows: out of reach gives the chip's 0x0011 with reason
//! 0x08. The other two both give reason 0x13; what tells them apart is
//! the packet 0x0604 after the hands-free connection's close: `00`
//! within 16 ms for an ending in the settings, `13` about 2 s later
//! for Bluetooth switched off (seven of seven). A question to a phone
//! that is not there keeps the chip trying for about 10 s.
//!
//! Times are milliseconds since the start.

/// The chip says that a link to a device has come or gone: the
/// device's address first byte first, 1 for come, and a reason.
pub const EVT_LINK: u16 = 0x0011;
/// The reason of a link that was lost by a timeout.
const REASON_TIMEOUT: u8 = 0x08;
/// Comes after the hands-free connection's close with one byte: by
/// the WICED names the end of the input-device connection, and why.
pub const EVT_INPUT_CLOSED: u16 = 0x0604;
/// That byte when Bluetooth was switched off on the phone.
const CLOSED_BY_SWITCH: u8 = 0x13;
/// Only within this long of the close of the phone's connection is
/// that packet taken to be about the phone: it names no device.
const CLOSED_WITHIN_MS: u64 = 5_000;

/// A connection that is opened comes up within 40 ms when it does
/// (measured, every time). One that has not after this long is taken
/// to be stuck and is closed, so that the next question begins anew:
/// a question sent again to a connection that stays open is not
/// answered by the chip at all (measured, twice).
const STUCK_AFTER_MS: u64 = 5_000;

/// The phone is asked again after these many seconds, each counted
/// from the question before (the first from the loss); the last one
/// holds for as long as the phone stays away.
pub const ASK_AFTER_S: [u64; 5] = [30, 60, 120, 300, 900];
/// A display that comes on asks too, but not within this long of the
/// question before.
pub const ASK_LIT_APART_S: u64 = 60;

/// The address of a device whose link has gone, last byte first as
/// the hands-free packets carry it, and the reason; none for a link
/// that has come or a packet too short.
pub fn gone(payload: &[u8]) -> Option<([u8; 6], u8)> {
    match payload {
        &[a, b, c, d, e, f, 0, reason, ..] => Some(([f, e, d, c, b, a], reason)),
        _ => None,
    }
}

/// What a question to the phone is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// The chip has been set up, at a start or after it started again.
    SetUp,
    /// The time since the question before is up.
    Lost,
    /// The display came on.
    Lit,
}

/// What the word that the phone's link has gone means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gone {
    /// Lost by a timeout: the phone is asked again from now on.
    Lost,
    /// The phone is being asked already.
    Asked,
    /// Not a loss: the phone is not asked.
    Ended,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PhoneLink {
    /// The hands-free connection's handle, from its opening on.
    handle: Option<[u8; 2]>,
    /// When it was opened, until it is up or has been closed as stuck.
    opened_at: Option<u64>,
    /// That connection is up, not only opened: the phone has answered
    /// on it. Only then is the phone connected, as in the stock
    /// firmware, which asks again as long as its state is not
    /// "connected" (0x08064D10). Seen on the watch: a connection
    /// opened while the phone's Bluetooth was just coming on, which
    /// never came up.
    up: bool,
    /// The phone is asked again and again: how many questions have
    /// gone out since the loss, and when the last one did (or the
    /// loss was).
    asking: Option<(usize, u64)>,
    /// When the phone's hands-free connection closed.
    closed_at: Option<u64>,
    /// The display was lit when last looked at.
    lit: bool,
}

impl PhoneLink {
    pub const fn new() -> Self {
        Self { handle: None, opened_at: None, up: false, asking: None, closed_at: None, lit: false }
    }

    /// The phone's hands-free connection is up.
    pub fn connected(&self) -> bool {
        self.up
    }

    /// The chip has been set up afresh: it has no connection, and
    /// nobody is being asked.
    pub fn chip_fresh(&mut self) {
        *self = Self { lit: self.lit, ..Self::new() };
    }

    /// The hands-free connection is opened, with this handle. It is
    /// not up yet.
    pub fn opened(&mut self, handle: [u8; 2], now_ms: u64) {
        self.handle = Some(handle);
        self.opened_at = Some(now_ms);
        self.up = false;
    }

    /// The handle of a connection that was opened and has not come up
    /// in its time: it is to be closed. Said once for each opening.
    pub fn stuck(&mut self, now_ms: u64) -> Option<[u8; 2]> {
        let handle = self.handle.filter(|_| self.stuck_now(now_ms))?;
        self.opened_at = None;
        Some(handle)
    }

    fn stuck_now(&self, now_ms: u64) -> bool {
        !self.up && self.opened_at.is_some_and(|at| now_ms.saturating_sub(at) >= STUCK_AFTER_MS)
    }

    /// It is up. True if the phone was being asked, which ends here.
    pub fn up(&mut self, handle: [u8; 2]) -> bool {
        self.handle = Some(handle);
        self.opened_at = None;
        self.up = true;
        self.asking.take().is_some()
    }

    /// A hands-free connection has closed. True if it was the phone's.
    pub fn closed(&mut self, handle: [u8; 2], now_ms: u64) -> bool {
        if self.handle != Some(handle) {
            return false;
        }
        self.handle = None;
        self.opened_at = None;
        self.up = false;
        self.closed_at = Some(now_ms);
        true
    }

    /// The chip's word that the phone's link has gone, with its reason.
    pub fn link_gone(&mut self, reason: u8, now_ms: u64) -> Gone {
        if self.asking.is_some() {
            Gone::Asked
        } else if reason == REASON_TIMEOUT {
            self.asking = Some((0, now_ms));
            Gone::Lost
        } else {
            Gone::Ended
        }
    }

    /// The packet that follows the close. True if it says that
    /// Bluetooth was switched off on the phone, from which on the
    /// phone is asked again.
    pub fn input_closed(&mut self, payload: &[u8], now_ms: u64) -> bool {
        if payload != [CLOSED_BY_SWITCH] {
            return false;
        }
        let ours = self.closed_at.take().is_some_and(|at| now_ms.saturating_sub(at) <= CLOSED_WITHIN_MS);
        if !ours || self.asking.is_some() {
            return false;
        }
        self.asking = Some((0, now_ms));
        true
    }

    /// True when there is something to send: a connection to close as
    /// stuck, or the next question in the row.
    pub fn due(&self, now_ms: u64) -> bool {
        self.stuck_now(now_ms) || self.question_due(now_ms)
    }

    fn question_due(&self, now_ms: u64) -> bool {
        !self.connected() && self.asking.is_some_and(|(asked, last)| now_ms.saturating_sub(last) >= 1000 * ASK_AFTER_S[asked.min(ASK_AFTER_S.len() - 1)])
    }

    /// The question to send now, if one is due; `lit` says whether
    /// the display is on. Call on every pass.
    pub fn question(&mut self, lit: bool, now_ms: u64) -> Option<Why> {
        let was_lit = core::mem::replace(&mut self.lit, lit);
        let came_on = lit && !was_lit;
        let (_, last) = self.asking.filter(|_| !self.connected())?;
        if self.question_due(now_ms) {
            Some(Why::Lost)
        } else {
            (came_on && now_ms.saturating_sub(last) >= 1000 * ASK_LIT_APART_S).then_some(Why::Lit)
        }
    }

    /// A question went out, or was to: the next one comes in its
    /// time, counted from now. With `go_on` false (no device is the
    /// phone any more, or the question at the set-up was not sent)
    /// nobody is asked on. A question for the display does not move
    /// the row on.
    pub fn asked(&mut self, why: Why, go_on: bool, now_ms: u64) {
        let asked = match (why, self.asking) {
            (Why::SetUp, _) => 0,
            (Why::Lost, Some((asked, _))) => asked + 1,
            (_, Some((asked, _))) => asked,
            (_, None) => 0,
        };
        self.asking = go_on.then_some((asked, now_ms));
    }
}
