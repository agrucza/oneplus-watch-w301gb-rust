//! The page of paired devices, opened from the pairing page: one device
//! at a time, with a button to the next and one to remove it. Removing
//! asks first, on the confirmation screen. A device whose name is
//! known is an audio device (it gave the name when it connected as
//! one): it has a button to connect to it, or to end the connection.

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::dialogs::confirm::{self, Question};
use crate::ui::screen::{DeviceWish, Message, Screen, Told, Wish};
use crate::ui::theme::{self, BLACK, BONE, CHROME, CYAN, GREEN, SIGNAL, STEEL, YELLOW};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_LABEL, NW_MONO, NW_TITLE};

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    /// How many devices there are, and which of them is shown (from 0).
    pub count: u8,
    pub index: u8,
    /// The stock firmware's type of the one shown, and its address.
    pub kind: u8,
    pub address: [u8; 6],
    /// It opened the serial port since the start, and no other entry
    /// is the same device: removing it locks that PC out.
    pub serial: bool,
    /// The question whether to remove it is up.
    pub asking: bool,
    /// The table could not be written when it last changed.
    pub unsaved: bool,
    /// Its name, where the table keeps one, and the name's length.
    pub name: [u8; 32],
    pub name_len: u8,
    /// What its audio connection is doing.
    pub audio: Audio,
}

/// A device's audio connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Audio {
    /// Not an audio device as far as is known: no button.
    None,
    /// Not connected: it can be connected to.
    Off,
    Connecting,
    Connected,
    /// Another audio device is connected: no button.
    Busy,
}

pub fn next_rect() -> Rectangle {
    Rectangle::new(Point::new(72, 284), Size::new(146, 60))
}

pub fn remove_rect() -> Rectangle {
    Rectangle::new(Point::new(236, 284), Size::new(146, 60))
}

/// The button that connects to the device, or ends its connection.
pub fn audio_rect() -> Rectangle {
    Rectangle::new(Point::new(102, 222), Size::new(250, 52))
}

/// What a tap does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tap {
    Next,
    /// Ask whether to remove the device shown.
    Ask,
    /// The answer to that question.
    Answer(bool),
    /// Connect to the device shown as an audio device, or end that.
    Connect,
    Disconnect,
}

/// The paired devices as the system has them
/// (`ui::screen::Told::Devices`).
pub struct Paired<'a> {
    /// How many there are.
    pub count: u8,
    /// The table could not be written when it last changed.
    pub unsaved: bool,
    /// Device `n` of them, from 0.
    pub device: &'a dyn Fn(usize) -> Option<Device>,
}

/// One paired device.
#[derive(Clone, Copy)]
pub struct Device {
    /// Its place in the table, which is what a wish names it by.
    pub slot: usize,
    pub kind: u8,
    pub address: [u8; 6],
    pub serial: bool,
    pub name: [u8; 32],
    pub name_len: u8,
    pub audio: Audio,
}

/// The screen itself (`ui::screen`).
pub struct Devices {
    view: View,
    /// Which device is shown, and its place in the table.
    index: usize,
    slot: Option<usize>,
    /// The question whether to remove it is up.
    asking: bool,
    changed: bool,
}

impl Devices {
    pub const fn new() -> Self {
        Self { view: View { count: 0, index: 0, kind: 0, address: [0; 6], serial: false, asking: false, unsaved: false, name: [0; 32], name_len: 0, audio: Audio::None }, index: 0, slot: None, asking: false, changed: false }
    }

    /// Which device is shown and whether its question is up, for the
    /// tests on the PC; and a way to put the screen there.
    #[cfg(test)]
    pub fn shown(&self) -> (usize, bool) {
        (self.index, self.asking)
    }

    #[cfg(test)]
    pub fn show(&mut self, index: usize, asking: bool) {
        (self.index, self.asking) = (index, asking);
    }

    fn told(&mut self, paired: &Paired) {
        if paired.count > 0 {
            self.index %= paired.count as usize;
        }
        let shown = (paired.device)(self.index);
        self.slot = shown.map(|device| device.slot);
        let nobody = Device { slot: 0, kind: 0, address: [0; 6], serial: false, name: [0; 32], name_len: 0, audio: Audio::None };
        let device = shown.unwrap_or(nobody);
        let view = View {
            count: paired.count,
            index: self.index as u8,
            kind: device.kind,
            address: device.address,
            serial: device.serial,
            asking: self.asking && paired.count > 1,
            unsaved: paired.unsaved,
            name: device.name,
            name_len: device.name_len,
            audio: device.audio,
        };
        self.changed |= view != self.view;
        self.view = view;
    }
}

impl Screen for Devices {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            // Opened: from its first device, with no question up.
            Message::Shown => {
                self.index = 0;
                self.asking = false;
                None
            }
            // The question does not wait for the wearer to come back.
            Message::Hidden => {
                self.asking = false;
                None
            }
            Message::Told(Told::Devices(paired)) => {
                self.told(paired);
                None
            }
            Message::Tap { x, y } => match tap_at(x, y, &self.view)? {
                Tap::Next => {
                    self.index += 1;
                    None
                }
                Tap::Ask => {
                    self.asking = true;
                    None
                }
                Tap::Connect => self.slot.map(|slot| Wish::Devices(DeviceWish::Connect(slot))),
                Tap::Disconnect => Some(Wish::Devices(DeviceWish::Disconnect)),
                Tap::Answer(remove) => {
                    self.asking = false;
                    self.slot.filter(|_| remove).map(|slot| Wish::Devices(DeviceWish::Remove(slot)))
                }
            },
            _ => None,
        }
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        draw(target, clip, &self.view);
    }
}

/// What a tap at (x, y) does. The last device cannot be removed:
/// without any, Bluetooth is not started at all.
pub fn tap_at(x: i32, y: i32, view: &View) -> Option<Tap> {
    let at = Point::new(x, y);
    if view.asking {
        confirm::answer_at(x, y).map(Tap::Answer)
    } else if view.count > 0 && audio_rect().contains(at) {
        match view.audio {
            Audio::Off => Some(Tap::Connect),
            Audio::Connected => Some(Tap::Disconnect),
            _ => None,
        }
    } else if view.count > 1 && next_rect().contains(at) {
        Some(Tap::Next)
    } else if view.count > 1 && remove_rect().contains(at) {
        Some(Tap::Ask)
    } else {
        None
    }
}

/// The question before a device is removed.
pub fn question(view: &View) -> Question {
    let detail = if view.serial { ["THIS IS THE PC THAT SENDS", "FIRMWARE AND FETCHES LOGS"] } else { ["IT WILL HAVE TO BE", "PAIRED AGAIN"] };
    Question { title: "BLUETOOTH", color: SIGNAL, question: "REMOVE DEVICE?", detail, no: "KEEP", yes: "REMOVE", hint: "", number: None, name: ([0; crate::ui::dialogs::confirm::NAME_MAX], 0), danger: true }
}

/// An address as it is written, in capitals.
fn written(address: [u8; 6]) -> [u8; 17] {
    let mut text = [b':'; 17];
    for (i, byte) in address.iter().enumerate() {
        text[3 * i] = b"0123456789ABCDEF"[(byte >> 4) as usize];
        text[3 * i + 1] = b"0123456789ABCDEF"[(byte & 15) as usize];
    }
    text
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, view: &View) {
    theme::clear(target, clip);
    if view.asking {
        confirm::draw(target, clip, &question(view));
        // Which one: its address, where a number to compare would stand.
        let text = written(view.address);
        theme::centred(target, clip, 204, &NW_LABEL, core::str::from_utf8(&text).unwrap_or(""), BONE);
        return;
    }
    theme::title(target, clip, "PAIRED DEVICES", CYAN);
    if view.count == 0 {
        theme::centred(target, clip, 150, &NW_TITLE, "NONE", CHROME);
        return;
    }
    let digit = |n: u8| b'0' + n.min(9);
    let place = [digit(view.index + 1), b' ', b'O', b'F', b' ', digit(view.count)];
    theme::centred(target, clip, 78, &NW_TITLE, core::str::from_utf8(&place).unwrap_or(""), BONE);
    // The stock firmware's types; what is paired here gets the third.
    let kind = match view.kind {
        0 => "PHONE",
        1 => "PHONE, LOW ENERGY",
        _ => "DEVICE",
    };
    // By its name where one is known, with the address under it; else
    // by its type and address.
    let text = written(view.address);
    let address = core::str::from_utf8(&text).unwrap_or("");
    if view.name_len > 0 {
        let mut shown = [b'?'; 32];
        let len = (view.name_len as usize).min(shown.len());
        for (to, &from) in shown.iter_mut().zip(&view.name[..len]) {
            if (0x20..0x7F).contains(&from) {
                *to = from;
            }
        }
        theme::centred(target, clip, 122, &NW_MONO, core::str::from_utf8(&shown[..len]).unwrap_or(""), BONE);
        theme::centred(target, clip, 150, &NW_MONO, address, CHROME);
    } else {
        theme::centred(target, clip, 122, &NW_MONO, kind, CHROME);
        theme::centred(target, clip, 150, &NW_LABEL, address, BONE);
    }
    if view.unsaved {
        theme::centred(target, clip, 186, &NW_MONO, "LAST CHANGE NOT WRITTEN", SIGNAL);
    } else if view.serial {
        theme::centred(target, clip, 186, &NW_MONO, "THE PC THAT SENDS FIRMWARE", YELLOW);
    }
    let audio = match view.audio {
        Audio::Off => Some(("CONNECT", GREEN, true)),
        Audio::Connected => Some(("DISCONNECT", YELLOW, true)),
        Audio::Connecting => Some(("CONNECTING", STEEL, false)),
        Audio::None | Audio::Busy => None,
    };
    if let Some((word, color, filled)) = audio {
        let rect = audio_rect();
        let y = rect.top_left.y + (rect.size.height as i32 - NW_LABEL.height as i32) / 2;
        if filled {
            theme::plate(target, clip, &rect, 10, color);
        } else {
            theme::frame(target, clip, &rect, 10, color);
        }
        theme::centred(target, clip, y, &NW_LABEL, word, if filled { BLACK } else { BONE });
    }
    if view.count < 2 {
        theme::centred(target, clip, 300, &NW_MONO, "THE LAST DEVICE STAYS", CHROME);
        return;
    }
    for (rect, word, color, filled) in [(next_rect(), "NEXT", STEEL, false), (remove_rect(), "REMOVE", SIGNAL, true)] {
        let y = rect.top_left.y + (rect.size.height as i32 - NW_TITLE.height as i32) / 2;
        let x = rect.top_left.x + (rect.size.width as i32 - NW_TITLE.measure(word)) / 2;
        if filled {
            theme::plate(target, clip, &rect, 10, color);
        } else {
            theme::frame(target, clip, &rect, 10, color);
        }
        target.text(clip, x, y, &NW_TITLE, word, if filled { BLACK } else { BONE });
    }
}
