//! What a search for Bluetooth devices brings in: the chip's report of
//! a device taken apart, the rule for what counts as an audio device,
//! and the list of those found.
//!
//! The report (event 0x0006) as the stock firmware reads it
//! (0x0802BD94 in B.70): the address in six bytes, the class of device
//! in three, a signal strength, and from byte 10 the device's
//! announcement, a row of fields each with a length, a type and data.
//! Its name is the field of type 9 (whole) or 8 (cut short).

/// The longest name kept; the stock firmware keeps as many bytes.
pub const NAME_MAX: usize = 32;
/// How many devices the list holds.
pub const MOST: usize = 5;

/// A device a search found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Found {
    /// As the chip's report carries it.
    pub address: [u8; 6],
    /// Bytes 6 to 8 of the report.
    pub class: [u8; 3],
    /// Signal strength in dBm.
    pub rssi: i8,
    pub name: [u8; NAME_MAX],
    pub name_len: u8,
}

impl Found {
    pub const NONE: Found = Found { address: [0; 6], class: [0; 3], rssi: 0, name: [0; NAME_MAX], name_len: 0 };

    /// The name in characters the display has: anything else is "?".
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }

    /// The stock firmware's rule for what it lists as a headset: the
    /// class's last byte is 0x24 (the services "audio" and
    /// "rendering"), or its middle byte is 4 (the kind "audio/video").
    pub fn is_audio(&self) -> bool {
        self.class[2] == 0x24 || self.class[1] == 0x04
    }
}

/// The name in a device's announcement, if it carries one.
pub fn announced_name(mut fields: &[u8]) -> Option<&[u8]> {
    let mut short = None;
    while let Some((&len, rest)) = fields.split_first() {
        let len = len as usize;
        if len == 0 || len > rest.len() {
            break;
        }
        match rest[0] {
            9 => return Some(&rest[1..len]),
            8 => short = Some(&rest[1..len]),
            _ => {}
        }
        fields = &rest[len..];
    }
    short
}

/// Take a report apart; none if it is too short to be one.
pub fn parse(report: &[u8]) -> Option<Found> {
    if report.len() < 10 {
        return None;
    }
    let mut found = Found::NONE;
    found.address.copy_from_slice(&report[..6]);
    found.class.copy_from_slice(&report[6..9]);
    found.rssi = report[9] as i8;
    if let Some(name) = announced_name(&report[10..]) {
        for (to, &from) in found.name.iter_mut().zip(name.iter().take_while(|&&b| b != 0)) {
            // Names are UTF-8; the display has ASCII.
            *to = if (0x20..0x7F).contains(&from) { from } else { b'?' };
            found.name_len += 1;
        }
    }
    Some(found)
}

/// The devices found, the strongest signal first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct List {
    pub items: [Found; MOST],
    pub len: u8,
}

impl List {
    pub const fn new() -> Self {
        Self { items: [Found::NONE; MOST], len: 0 }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    pub fn found(&self) -> &[Found] {
        &self.items[..self.len as usize]
    }

    /// Take a device in. One already there gets the newer signal
    /// strength, and the name if it had none; a full list takes a
    /// device only in place of a weaker one. True if the list changed.
    pub fn add(&mut self, mut found: Found) -> bool {
        let before = *self;
        let len = self.len as usize;
        if let Some(known) = self.items[..len].iter_mut().find(|known| known.address == found.address) {
            if found.name_len == 0 {
                found.name = known.name;
                found.name_len = known.name_len;
            }
            *known = found;
        } else if len < MOST {
            self.items[len] = found;
            self.len += 1;
        } else if found.rssi > self.items[MOST - 1].rssi {
            self.items[MOST - 1] = found;
        }
        // Few enough to sort by hand; equal ones keep their order.
        let len = self.len as usize;
        for i in 1..len {
            let mut j = i;
            while j > 0 && self.items[j].rssi > self.items[j - 1].rssi {
                self.items.swap(j, j - 1);
                j -= 1;
            }
        }
        *self != before
    }
}
