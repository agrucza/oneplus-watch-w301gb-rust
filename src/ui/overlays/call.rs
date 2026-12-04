//! The call page: it comes up by itself when the phone has a call. A
//! call that comes in can be answered or turned down, one that is on
//! shows how long it has lasted and can be ended.

use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

use crate::ui::dialogs::confirm;
use crate::ui::screen::{CallWish, Message, Screen, Told, Wish};
use crate::ui::theme::{self, BLACK, BONE, CHROME, GREEN, SIGNAL, YELLOW};
use crate::logic::font::Paint;
use crate::logic::font_data::{NW_MONO, NW_NUMBER, NW_TITLE};

/// The longest number shown.
pub const NUMBER_MAX: usize = 20;

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    /// The phone rings; else the call is on.
    pub incoming: bool,
    /// How long the call has been on.
    pub seconds: u32,
    /// The caller's number, where the phone gave one.
    pub number: [u8; NUMBER_MAX],
    pub number_len: u8,
    /// Where the call's sound is.
    pub sound: Sound,
}

/// Where a call's sound is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Phone,
    /// The phone sends it to the watch, which is not ready yet.
    Coming,
    Watch,
    /// The phone sends it to the watch, which could not play it.
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tap {
    Accept,
    Reject,
    HangUp,
}

/// The screen itself (`ui::screen`).
pub struct Call {
    /// The call there is, if any.
    view: Option<View>,
    changed: bool,
}

impl Call {
    pub const fn new() -> Self {
        Self { view: None, changed: false }
    }
}

impl Screen for Call {
    fn on(&mut self, message: Message) -> Option<Wish> {
        match message {
            Message::Told(Told::Call(view)) => {
                self.changed |= view != self.view;
                self.view = view;
                None
            }
            Message::Tap { x, y } => match tap_at(x, y, self.view.as_ref()?)? {
                Tap::Accept => Some(Wish::Call(CallWish::Answer)),
                Tap::Reject | Tap::HangUp => Some(Wish::Call(CallWish::HangUp)),
            },
            _ => None,
        }
    }

    fn changed(&mut self, into: &mut dyn FnMut(Rectangle)) {
        if core::mem::take(&mut self.changed) {
            into(theme::whole());
        }
    }

    /// A call that is gone leaves the screen in the same pass; until
    /// then an ended one is drawn as a call that is on.
    fn draw<D: Paint>(&self, target: &mut D, clip: &Rectangle) {
        let view = self.view.unwrap_or(View { incoming: false, seconds: 0, number: [0; NUMBER_MAX], number_len: 0, sound: Sound::Phone });
        draw(target, clip, &view);
    }
}

/// The button that ends a call.
pub fn hang_up_rect() -> Rectangle {
    Rectangle::new(Point::new(127, 290), Size::new(200, 62))
}

/// What a tap at (x, y) asks for, if it is on a button.
pub fn tap_at(x: i32, y: i32, view: &View) -> Option<Tap> {
    if view.incoming {
        confirm::answer_at(x, y).map(|yes| if yes { Tap::Accept } else { Tap::Reject })
    } else {
        hang_up_rect().contains(Point::new(x, y)).then_some(Tap::HangUp)
    }
}

/// The time as the page writes it into `text`: minutes and seconds,
/// with hours before them from the first hour on. Digits and colons
/// only, which is all the number font has.
pub fn time(seconds: u32, text: &mut [u8; 10]) -> &str {
    let (h, m, s) = ((seconds / 3600).min(99), seconds / 60 % 60, seconds % 60);
    let two = |n: u32| [b'0' + (n / 10) as u8, b'0' + (n % 10) as u8];
    let mut len = 0;
    let mut put = |bytes: &[u8]| {
        text[len..len + bytes.len()].copy_from_slice(bytes);
        len += bytes.len();
    };
    if h > 0 {
        if h >= 10 {
            put(&two(h));
        } else {
            put(&two(h)[1..]);
        }
        put(b":");
        put(&two(m));
    } else if m >= 10 {
        put(&two(m));
    } else {
        put(&two(m)[1..]);
    }
    put(b":");
    put(&two(s));
    core::str::from_utf8(&text[..len]).unwrap_or("")
}

/// Draw the part of the page that lies in `clip`.
pub fn draw<D: Paint>(target: &mut D, clip: &Rectangle, view: &View) {
    theme::clear(target, clip);
    theme::title(target, clip, "CALL", GREEN);
    let number = core::str::from_utf8(&view.number[..(view.number_len as usize).min(NUMBER_MAX)]).unwrap_or("");
    if view.incoming {
        theme::centred(target, clip, 100, &NW_TITLE, "INCOMING CALL", BONE);
        theme::centred(target, clip, 158, &NW_MONO, if number.is_empty() { "NO NUMBER GIVEN" } else { number }, CHROME);
        // The same two buttons as a question has.
        for (rect, word, color, filled) in [(confirm::no_rect(), "REJECT", SIGNAL, false), (confirm::yes_rect(), "ACCEPT", GREEN, true)] {
            let y = rect.top_left.y + (rect.size.height as i32 - NW_TITLE.height as i32) / 2;
            let x = rect.top_left.x + (rect.size.width as i32 - NW_TITLE.measure(word)) / 2;
            if filled {
                theme::plate(target, clip, &rect, 10, color);
            } else {
                theme::frame(target, clip, &rect, 10, color);
            }
            target.text(clip, x, y, &NW_TITLE, word, if filled { BLACK } else { color });
        }
        return;
    }
    theme::centred(target, clip, 92, &NW_TITLE, "CALL IS ON", BONE);
    theme::centred(target, clip, 132, &NW_MONO, number, CHROME);
    let mut text = [0u8; 10];
    theme::centred(target, clip, 166, &NW_NUMBER, time(view.seconds, &mut text), GREEN);
    match view.sound {
        Sound::Phone => {}
        Sound::Coming => theme::centred(target, clip, 226, &NW_MONO, "SOUND COMES TO THE WATCH", CHROME),
        Sound::Watch => theme::centred(target, clip, 226, &NW_MONO, "SOUND ON THE WATCH", GREEN),
        Sound::Failed => {
            theme::centred(target, clip, 214, &NW_MONO, "SOUND IS SENT TO THE WATCH,", YELLOW);
            theme::centred(target, clip, 238, &NW_MONO, "WHICH COULD NOT PLAY IT", YELLOW);
        }
    }
    let button = hang_up_rect();
    theme::plate(target, clip, &button, 10, SIGNAL);
    let y = button.top_left.y + (button.size.height as i32 - NW_TITLE.height as i32) / 2;
    theme::centred(target, clip, y, &NW_TITLE, "HANG UP", BLACK);
}
