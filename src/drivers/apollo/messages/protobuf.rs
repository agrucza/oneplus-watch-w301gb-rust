//! The encoding the messages are in, protobuf: fields put together to be
//! sent, and taken apart.

/// Builds a sub-message field by field. Fields with the value zero are
/// left out, as the encoding has it.
pub struct Encoder {
    bytes: [u8; 64],
    len: usize,
}

impl Encoder {
    pub fn new() -> Self {
        Self { bytes: [0; 64], len: 0 }
    }

    /// Add a number field (field numbers up to 15).
    pub fn number(mut self, field: u8, mut value: u32) -> Self {
        if value == 0 || self.len + 6 > self.bytes.len() {
            return self;
        }
        self.bytes[self.len] = field << 3;
        self.len += 1;
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            self.bytes[self.len] = if value == 0 { byte } else { byte | 0x80 };
            self.len += 1;
            if value == 0 {
                return self;
            }
        }
    }

    /// Add a signed number field (field numbers up to 15). A negative
    /// value takes ten bytes, as the encoding has it for this field type.
    pub fn signed(mut self, field: u8, value: i32) -> Self {
        if value >= 0 {
            return self.number(field, value as u32);
        }
        if self.len + 11 > self.bytes.len() {
            return self;
        }
        let mut bits = value as i64 as u64;
        self.bytes[self.len] = field << 3;
        self.len += 1;
        for i in 0..10 {
            let byte = (bits & 0x7F) as u8;
            bits >>= 7;
            self.bytes[self.len] = if i == 9 { byte } else { byte | 0x80 };
            self.len += 1;
        }
        self
    }

    /// Add a field with a number that has a fraction (field numbers up
    /// to 15): four bytes, as the encoding has it for this field type.
    pub fn float(mut self, field: u8, value: f32) -> Self {
        if value == 0.0 || self.len + 5 > self.bytes.len() {
            return self;
        }
        self.bytes[self.len] = field << 3 | 5;
        self.bytes[self.len + 1..self.len + 5].copy_from_slice(&value.to_le_bytes());
        self.len += 5;
        self
    }

    /// Add a text field (field numbers up to 15); longer text is cut.
    pub fn text(mut self, field: u8, text: &str) -> Self {
        let room = self.bytes.len().saturating_sub(self.len + 2);
        let n = text.len().min(room).min(127);
        if n == 0 {
            return self;
        }
        self.bytes[self.len] = field << 3 | 2;
        self.bytes[self.len + 1] = n as u8;
        self.bytes[self.len + 2..self.len + 2 + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += 2 + n;
        self
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// One protobuf field value.
#[derive(Clone, Copy)]
pub enum Value<'a> {
    Varint(u64),
    Fixed32(u32),
    Fixed64(u64),
    Bytes(&'a [u8]),
}

impl Value<'_> {
    pub fn as_u32(&self) -> Option<u32> {
        match *self {
            Value::Varint(v) => Some(v as u32),
            _ => None,
        }
    }
    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Value::Fixed32(v) => Some(f32::from_bits(v)),
            _ => None,
        }
    }
}

/// Iterates over the fields of a protobuf message: (field number, value).
/// Stops at the first malformed field.
pub struct Fields<'a>(pub &'a [u8]);

/// Read one number; returns it and the bytes used.
pub fn varint(data: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0u64;
    for (i, &b) in data.iter().enumerate().take(10) {
        value |= ((b & 0x7F) as u64) << (7 * i);
        if b & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let (key, used) = varint(self.0)?;
        let rest = &self.0[used..];
        let (value, used) = match key & 7 {
            0 => {
                let (v, n) = varint(rest)?;
                (Value::Varint(v), n)
            }
            1 => (Value::Fixed64(u64::from_le_bytes(rest.get(..8)?.try_into().ok()?)), 8),
            5 => (Value::Fixed32(u32::from_le_bytes(rest.get(..4)?.try_into().ok()?)), 4),
            2 => {
                let (len, n) = varint(rest)?;
                (Value::Bytes(rest.get(n..n + len as usize)?), n + len as usize)
            }
            _ => return None,
        };
        self.0 = &rest[used..];
        Some(((key >> 3) as u32, value))
    }
}

/// Write one number; returns the bytes used.
pub fn put_varint(out: &mut [u8], mut value: u32) -> usize {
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
