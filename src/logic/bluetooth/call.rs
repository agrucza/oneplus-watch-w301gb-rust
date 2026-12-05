//! A phone call as the Bluetooth chip reports it over the hands-free
//! connection (its packets of group 0x03): what each packet means and
//! what follows from it for the one call the watch follows.
//!
//! Read in the stock firmware (handler 0x08065798 in B.70) and measured
//! with a phone: a call dialled on the phone gives 0x0318, a second
//! later 0x0311 (twice), and at its end the indicators "2,0", "4,0",
//! "3,0" and 0x0312. If the phone hands the call's sound to the watch,
//! 0x0308 and 0x0304 come, and 0x0305 when it takes the sound back.
//! A call that comes in gives the indicator "3,1", 0x0323 and the
//! phone's number message (0x0329), the last two again every 5 s; as
//! in the stock firmware the number message is what starts the
//! ringing. 0x0311 says the call was answered (measured) and, by the
//! stock firmware's code, 0x0310 that it is gone (not seen).

/// The hands-free connection to a phone is being opened: its handle
/// (u16), the phone's address, a status.
pub const EVT_OPEN: u16 = 0x0301;
/// A hands-free connection is closed: its handle (u16). Measured: one
/// with handle 0 comes whenever the PC's serial connection ends, while
/// the phone's connection (handle 2) stays up; the stock firmware acts
/// only on its own handle too (0x0806582A).
pub const EVT_CLOSE: u16 = 0x0302;
/// It is up: its handle (u16) first.
pub const EVT_CONNECTED: u16 = 0x0303;
/// The call's sound comes to the watch, or no longer does.
pub const EVT_SOUND_OPEN: u16 = 0x0304;
pub const EVT_SOUND_CLOSE: u16 = 0x0305;
/// One byte: 1 for sound at 16 kHz, as the stock firmware uses it.
pub const EVT_WIDE_BAND: u16 = 0x0308;
/// There is no call: one being set up has ended.
pub const EVT_NO_CALL: u16 = 0x0310;
/// A call is on.
pub const EVT_ACTIVE: u16 = 0x0311;
/// The call has ended.
pub const EVT_ENDED: u16 = 0x0312;
/// Comes a second before `EVT_ACTIVE` when a call is dialled on the
/// phone; the stock firmware only notes that it came.
pub const EVT_DIALLED: u16 = 0x0318;
/// The number of a second call that waits. Not to be logged.
pub const EVT_WAITING: u16 = 0x0326;
/// The number of the caller. Not to be logged.
pub const EVT_NUMBER: u16 = 0x0329;
/// The phone sets the call's volume: handle (u16), the step (u16),
/// 0 to 15.
pub const EVT_VOLUME: u16 = 0x0324;
/// One of the phone's indicators changed: handle (u16), a number (u16),
/// then text "i,v" with one digit each.
pub const EVT_INDICATOR: u16 = 0x032A;

/// Ask a device for the hands-free connection: its address, last byte
/// first (the stock firmware's 0x08064D10, which sends it once the
/// phone's companion app has connected).
pub const CMD_CONNECT: u16 = 0x0301;

/// End a hands-free connection: its handle (u16). The stock firmware
/// sends it for a connection that is up (0x08064D52).
pub const CMD_DISCONNECT: u16 = 0x0302;

/// The address of the device a hands-free connection is being opened
/// to, as `EVT_OPEN` carries it and `CMD_CONNECT` takes it (last byte
/// first); none if the connection was not opened.
pub fn opened_to(payload: &[u8]) -> Option<[u8; 6]> {
    match payload {
        [_, _, a, b, c, d, e, f, 0, ..] => Some([*a, *b, *c, *d, *e, *f]),
        _ => None,
    }
}

/// Answer the call that comes in: handle (u16), 0 (u16).
pub const CMD_ANSWER: u16 = 0x0322;
/// End the call, or turn down the one that comes in: the same.
pub const CMD_HANG_UP: u16 = 0x0327;

/// Tell the phone the call's volume step: handle (u16), step (u16).
pub const CMD_VOLUME: u16 = 0x0320;
/// Sent by the stock firmware when the call's sound comes to the
/// watch: handle (u16), 1 (u16).
pub const CMD_SOUND_HERE: u16 = 0x032B;

/// The volume step a call's sound starts with on the watch until the
/// phone names one: what the phone named when it first handed a call
/// over (measured).
pub const LEVEL_AT_START: u8 = 7;

/// The longest number kept; the stock firmware dials none longer.
pub const NUMBER_MAX: usize = 20;

/// Where the call is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    None,
    /// The phone rings.
    Incoming,
    /// The call is on.
    Active,
}

/// What a packet was, for the log. Nothing here carries a number or an
/// address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seen {
    /// The connection is opened or up, with this handle.
    Connection([u8; 2]),
    /// The connection could not be opened: the status.
    NotOpened(u8),
    Closed,
    /// A close for another handle than the phone's connection.
    OtherClosed([u8; 2]),
    SoundOpen,
    SoundClosed,
    WideBand(u8),
    /// The phone set the call's volume step.
    Volume(u8),
    NoCall,
    Active,
    Ended,
    Dialled,
    /// A second call waits; nothing is done about it.
    Waiting,
    /// The caller's number came, of this many characters.
    Number(u8),
    /// An indicator and its value.
    Indicator(u8, u8),
    /// One of these packets, too short to be read.
    Short,
}

/// The call the watch follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Call {
    pub stage: Stage,
    /// The caller's number, where the phone gave one.
    pub number: [u8; NUMBER_MAX],
    pub number_len: u8,
    /// The phone sends the call's sound to the watch.
    pub sound_here: bool,
    /// That sound is at 16 kHz, not 8.
    pub wide: bool,
    /// The call's volume step, 0 to 15.
    pub level: u8,
    /// The hands-free connection's handle, while there is one.
    pub handle: Option<[u8; 2]>,
}

/// The number in the text of a number message: the first run of digits
/// (with `+`, `*` and `#`), whatever stands around it. The stock
/// firmware takes the text from a fixed place; the message has not been
/// seen from a phone yet, so nothing is taken for granted about quotes
/// or what follows the number.
pub fn number_in(text: &[u8]) -> ([u8; NUMBER_MAX], u8) {
    let digit = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'*' | b'#');
    let mut number = [0u8; NUMBER_MAX];
    let mut len = 0;
    for &b in text.iter().skip_while(|&&b| !digit(b)).take_while(|&&b| digit(b)).take(NUMBER_MAX) {
        number[len] = b;
        len += 1;
    }
    (number, len as u8)
}

impl Call {
    pub const fn new() -> Self {
        Self { stage: Stage::None, number: [0; NUMBER_MAX], number_len: 0, sound_here: false, wide: false, level: LEVEL_AT_START, handle: None }
    }

    fn no_call(&mut self) {
        self.stage = Stage::None;
        self.number = [0; NUMBER_MAX];
        self.number_len = 0;
    }

    /// Take a packet of the hands-free group; none if it is not one of
    /// those known here.
    pub fn event(&mut self, opcode: u16, payload: &[u8]) -> Option<Seen> {
        Some(match opcode {
            EVT_OPEN => match payload {
                [low, high, _, _, _, _, _, _, 0, ..] => {
                    self.handle = Some([*low, *high]);
                    Seen::Connection([*low, *high])
                }
                [_, _, _, _, _, _, _, _, status, ..] => Seen::NotOpened(*status),
                _ => Seen::Short,
            },
            EVT_CONNECTED => match payload {
                [low, high, ..] => {
                    self.handle = Some([*low, *high]);
                    Seen::Connection([*low, *high])
                }
                _ => Seen::Short,
            },
            EVT_CLOSE if payload.get(..2) != self.handle.as_ref().map(|handle| &handle[..]) => match payload {
                [low, high, ..] => Seen::OtherClosed([*low, *high]),
                _ => Seen::Short,
            },
            EVT_CLOSE => {
                // The volume step outlasts the connection.
                self.handle = None;
                self.sound_here = false;
                self.wide = false;
                self.no_call();
                Seen::Closed
            }
            EVT_SOUND_OPEN => {
                self.sound_here = true;
                Seen::SoundOpen
            }
            EVT_SOUND_CLOSE => {
                self.sound_here = false;
                Seen::SoundClosed
            }
            EVT_WIDE_BAND => {
                let wide = payload.first().copied().unwrap_or(0);
                self.wide = wide == 1;
                Seen::WideBand(wide)
            }
            EVT_VOLUME => match payload {
                [_, _, level, ..] => {
                    self.level = *level & 15;
                    Seen::Volume(self.level)
                }
                _ => Seen::Short,
            },
            EVT_DIALLED => Seen::Dialled,
            EVT_ACTIVE => {
                self.stage = Stage::Active;
                Seen::Active
            }
            EVT_NO_CALL => {
                self.no_call();
                Seen::NoCall
            }
            EVT_ENDED => {
                self.no_call();
                Seen::Ended
            }
            EVT_WAITING => Seen::Waiting,
            EVT_NUMBER => {
                let (number, len) = number_in(payload.get(4..).unwrap_or(&[]));
                // A call that is on keeps what it has.
                if self.stage == Stage::None {
                    self.stage = Stage::Incoming;
                    self.number = number;
                    self.number_len = len;
                }
                Seen::Number(len)
            }
            EVT_INDICATOR => match payload {
                [_, _, _, _, indicator, _, value, ..] => Seen::Indicator(indicator.wrapping_sub(b'0'), value.wrapping_sub(b'0')),
                _ => Seen::Short,
            },
            _ => return None,
        })
    }
}
