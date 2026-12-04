//! The checksum the stock bootloader's flag block, the factory data file
//! and the Apollo link all use.

/// crc8, poly 0x31, init 0, MSB first (bootloader `0x08009A84`; the Apollo
/// link uses the same one).
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x31 } else { crc << 1 };
        }
    }
    crc
}
