//! The file that keeps which paired device is the phone: the address of
//! the device whose hands-free connection last came up, so that the
//! watch can ask that device for the connection again after a start.
//! One line, the address in hexadecimal and a check sum over it.
//!
//! "A1B2C3D4E5F6 7F\n"

use crate::logic::checksum::crc8;

/// The length of the file.
pub const FILE_SIZE: usize = 16;

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// The file's text for `address`.
pub fn text(address: [u8; 6]) -> [u8; FILE_SIZE] {
    let mut out = [b' '; FILE_SIZE];
    for (n, byte) in address.iter().enumerate() {
        out[2 * n] = HEX[(byte >> 4) as usize];
        out[2 * n + 1] = HEX[(byte & 15) as usize];
    }
    let sum = crc8(&out[..12]);
    out[13] = HEX[(sum >> 4) as usize];
    out[14] = HEX[(sum & 15) as usize];
    out[15] = b'\n';
    out
}

/// The address a file holds; `None` if it is not whole.
pub fn parse(bytes: &[u8]) -> Option<[u8; 6]> {
    let line = core::str::from_utf8(bytes).ok()?.trim_end();
    let (address, sum) = line.split_once(' ')?;
    if address.len() != 12 || sum.len() != 2 || u8::from_str_radix(sum, 16).ok()? != crc8(address.as_bytes()) {
        return None;
    }
    let mut out = [0u8; 6];
    for (n, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(address.get(2 * n..2 * n + 2)?, 16).ok()?;
    }
    Some(out)
}
