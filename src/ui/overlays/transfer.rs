//! The transfer page: what is going over Bluetooth, how far it is, and a
//! way to end it; before that, the question whether it may happen at
//! all, on the confirmation screen. It comes up by itself whenever a firmware package
//! arrives or a file is sent to the PC, so that neither happens behind
//! the wearer's back.

use core::fmt::Write;

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::dialogs::confirm::{self, Question};
use crate::ui::screen::{Message, Screen, Told, Wish};
use crate::ui::theme::{self, BLACK, BONE, CHROME, CYAN, GREEN, SIGNAL, STEEL, YELLOW};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_MONO, NW_NUMBER, NW_TITLE};
use crate::logic::text::Line;
use crate::logic::transfer::{size_text, Progress, Transfer};

/// The screen itself (`ui::screen`): a transfer under way, or a question
/// to the wearer.
pub struct TransferScreen {
    now: Option<Progress>,
    changed: bool,
}

impl TransferScreen {
    pub const fn new() -> Self {
        Self { now: None, changed: false }
    }
}

impl Screen for TransferScreen {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Told(Told::Transfer(now)) => {
                self.changed |= now != self.now;
                self.now = now;
                None
            }
            // A question is answered by its two buttons; a transfer can
            // be ended.
            Message::Tap { x, y } if self.now.is_some_and(|now| now.what.is_offer()) => confirm::answer_at(x, y).map(Wish::Answer),
            Message::Tap { x, y } if cancel_at(x, y) => Some(Wish::CancelTransfer),
            _ => None,
        }
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    /// One that is over leaves the screen in the same pass; until then
    /// it is drawn as sent in full.
    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        let now = self.now.unwrap_or(Progress::begun(Transfer::Sending).at(1, 1));
        draw(target, clip, now.what, now.percent, now.bytes, now.number, now.name());
    }
}

/// Between the number and its percent sign, and where the sign's cell
/// begins so that it stands on the digits' foot.
const SIGN_GAP: i32 = 6;
const SIGN_Y: i32 = 172;

const BAR: Rectangle = Rectangle::new(Point::new(87, 226), Size::new(280, 14));

/// The button that ends the transfer.
pub fn cancel_rect() -> Rectangle {
    Rectangle::new(Point::new(127, 290), Size::new(200, 62))
}

/// The question an offer puts to the wearer, for the confirmation
/// screen (`crate::ui::dialogs::confirm`); `None` for a transfer under way. `number`
/// is the one a pairing is to be compared by, `name` the file a PC
/// asks for.
pub fn question(transfer: Transfer, number: u32, name: ([u8; confirm::NAME_MAX], u8)) -> Option<Question> {
    let (color, question, detail) = match transfer {
        Transfer::Offered => (YELLOW, "NEW FIRMWARE?", ["A PC ASKS TO SEND", "FIRMWARE TO THIS WATCH"]),
        Transfer::OfferedGet => (CYAN, "TRANSFER FILE?", ["A PC ASKS FOR THIS FILE", "FROM THIS WATCH"]),
        Transfer::OfferedKeys => (SIGNAL, "HAND OUT KEYS?", ["THIS FILE HOLDS THE KEYS", "OF ALL PAIRED DEVICES"]),
        Transfer::OfferedPut => (CYAN, "TRANSFER FILE?", ["A PC ASKS TO WRITE", "A FILE TO THIS WATCH"]),
        Transfer::OfferedPairing => (CYAN, "PAIR DEVICE?", ["ACCEPT ONLY IF THE DEVICE", "SHOWS THIS NUMBER"]),
        Transfer::OfferedMusic => (GREEN, "RECEIVE MUSIC?", ["A PC ASKS TO SEND", "A MUSIC FILE TO THIS WATCH"]),
        Transfer::OfferedMusicDelete => (SIGNAL, "DELETE MUSIC?", ["A PC ASKS TO DELETE", "A MUSIC FILE ON THIS WATCH"]),
        Transfer::OfferedList => (GREEN, "LIST MUSIC?", ["A PC ASKS FOR THE LIST", "OF MUSIC ON THIS WATCH"]),
        Transfer::OfferedStock => (YELLOW, "STOCK FIRMWARE?", ["A PC ASKS THIS WATCH", "TO RETURN TO STOCK"]),
        Transfer::OfferedTest => (YELLOW, "RESET FOR A TEST?", ["A PC ASKS FOR A PANIC", "OR A HANG, THEN A RESET"]),
        Transfer::OfferedTime => (CYAN, "SET THE CLOCK?", ["A PC ASKS TO SET", "THIS WATCH'S CLOCK"]),
        Transfer::Receiving | Transfer::ReceivingMusic | Transfer::Sending | Transfer::Waiting => return None,
    };
    let number = (transfer == Transfer::OfferedPairing).then_some(number);
    let name = if matches!(transfer, Transfer::OfferedGet | Transfer::OfferedKeys) { name } else { ([0; confirm::NAME_MAX], 0) };
    // Handing out the keys is the one yes drawn as a warning.
    let danger = transfer == Transfer::OfferedKeys;
    Some(Question { title: "BLUETOOTH", color, question, detail, no: "DENY", yes: "ACCEPT", hint: "UPPER BUTTON : ACCEPT", number, name, danger })
}

/// Whether a tap at (x, y) is on the button.
pub fn cancel_at(x: i32, y: i32) -> bool {
    cancel_rect().contains(Point::new(x, y))
}

/// Draw the part of the page that lies in `clip`: the transfer, how
/// many percent of it are through and, where it is said (`bytes` not
/// 0), how large the whole is; for a pairing, its number; for a file
/// asked for, its name.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, transfer: Transfer, percent: u8, bytes: u32, number: u32, name: ([u8; confirm::NAME_MAX], u8)) {
    theme::clear(target, clip);
    if let Some(question) = question(transfer, number, name) {
        confirm::draw(target, clip, &question);
        return;
    }
    let (color, what, note) = match transfer {
        Transfer::Receiving => (YELLOW, "RECEIVING FIRMWARE", "FROM A PC OVER BLUETOOTH"),
        Transfer::ReceivingMusic => (GREEN, "RECEIVING MUSIC", "FROM A PC OVER BLUETOOTH"),
        Transfer::Waiting => (CYAN, "ACCEPTED", "WAITING FOR THE PC TO BEGIN"),
        _ => (CYAN, "SENDING A FILE", "TO A PC OVER BLUETOOTH"),
    };
    theme::title(target, clip, "BLUETOOTH", color);
    theme::centred(target, clip, 92, &NW_TITLE, what, BONE);
    theme::centred(target, clip, 128, &NW_MONO, note, CHROME);
    // The number font has the digits and the colon only: the percent
    // sign beside it is of the title font, the two centred together.
    // Nothing to count while the PC has not begun.
    if transfer != Transfer::Waiting {
        let percent = percent.min(100);
        let digits = [b'0' + percent / 100, b'0' + percent / 10 % 10, b'0' + percent % 10];
        let from = if percent >= 100 { 0 } else if percent >= 10 { 1 } else { 2 };
        let digits = core::str::from_utf8(&digits[from..]).unwrap_or("");
        let left = theme::C - (NW_NUMBER.measure(digits) + SIGN_GAP + NW_TITLE.measure("%")) / 2;
        target.text(clip, left, 166, &NW_NUMBER, digits, color);
        target.text(clip, left + NW_NUMBER.measure(digits) + SIGN_GAP, SIGN_Y, &NW_TITLE, "%", color);
        theme::frame(target, clip, &BAR, 4, STEEL);
        let done = (BAR.size.width as i32 - 4) * percent as i32 / 100;
        if done > 0 {
            let filled = Rectangle::new(BAR.top_left + Point::new(2, 2), Size::new(done as u32, BAR.size.height - 4));
            let _ = target.fill_solid(&filled.intersection(clip), color);
        }
        if bytes > 0 {
            let mut line: Line<16> = Line::new();
            let _ = write!(line, "OF {}", size_text(bytes).as_str());
            theme::centred(target, clip, 250, &NW_MONO, line.as_str(), CHROME);
        }
    }
    let button = cancel_rect();
    theme::plate(target, clip, &button, 10, SIGNAL);
    let y = button.top_left.y + (button.size.height as i32 - NW_TITLE.height as i32) / 2;
    theme::centred(target, clip, y, &NW_TITLE, "CANCEL", BLACK);
}
