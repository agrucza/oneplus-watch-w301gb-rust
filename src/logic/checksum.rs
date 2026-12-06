//! The check sums the firmware uses: crc8 as the stock bootloader's
//! flag block, the factory data file and the Apollo link have it (and
//! the phone's file, which is ours); CRC32 as a firmware package has
//! it; and FNV-1a for the records and files that are only ours (a
//! fault's record, the stay token, the saved time).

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

/// CRC32 as used by zlib (polynomial 0xEDB88320).
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// Running CRC32; start with `0xFFFF_FFFF`, invert at the end.
pub fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc = CRC_TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc
}

/// FNV-1a over `bytes`, 32 bits.
pub fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5u32, |sum, &b| (sum ^ b as u32).wrapping_mul(0x0100_0193))
}
