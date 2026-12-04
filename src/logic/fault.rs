//! What is kept of a fault for the next start: where a panic was, or
//! where the processor stood at a hard fault.
//!
//! The handler has no file system to write to. It puts a short record
//! into a corner of the memory that nothing else uses and that a reset
//! does not clear (`boot::faults`); the next start finds it there,
//! writes it to the log and wipes it. The record carries a check sum,
//! so memory that held something else, or was overwritten on the way,
//! is taken for no record.

/// How a run ended, as the handlers name it in the return ticket too.
pub const UNEXPECTED_INTERRUPT: u8 = 0x8D;
pub const PANIC: u8 = 0x8E;
pub const HARD_FAULT: u8 = 0x8F;
/// Not a fault and never in the return ticket: the note of where the
/// firmware stood when it stopped feeding the watchdog (`boot::hang`).
/// `pc` and `lr` as for a hard fault; `line` holds the seconds since
/// the watchdog was last fed.
pub const WATCHDOG: u8 = 0x8C;

/// The record's length in memory.
pub const LEN: usize = 64;
/// The most of a source file's name that is kept: its end.
pub const FILE_MOST: usize = 40;
const MAGIC: [u8; 4] = *b"W3FT";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fault {
    /// `PANIC`, `HARD_FAULT` or `UNEXPECTED_INTERRUPT`.
    pub kind: u8,
    /// A panic's place: the end of the file's name, and the line.
    pub file: [u8; FILE_MOST],
    pub file_len: u8,
    pub line: u32,
    /// A hard fault's place: the instruction and the caller's.
    pub pc: u32,
    pub lr: u32,
    /// An unexpected interrupt's number.
    pub irq: i16,
}

impl Fault {
    pub const fn new(kind: u8) -> Self {
        Self { kind, file: [0; FILE_MOST], file_len: 0, line: 0, pc: 0, lr: 0, irq: 0 }
    }

    /// The same with a panic's place.
    pub fn at(mut self, file: &str, line: u32) -> Self {
        let bytes = file.as_bytes();
        let tail = &bytes[bytes.len().saturating_sub(FILE_MOST)..];
        self.file[..tail.len()].copy_from_slice(tail);
        self.file_len = tail.len() as u8;
        self.line = line;
        self
    }

    /// The file's name as kept.
    pub fn file(&self) -> &str {
        core::str::from_utf8(&self.file[..(self.file_len as usize).min(FILE_MOST)]).unwrap_or("?")
    }

    pub fn encode(&self) -> [u8; LEN] {
        let mut out = [0u8; LEN];
        out[..4].copy_from_slice(&MAGIC);
        out[4] = self.kind;
        out[5] = self.file_len.min(FILE_MOST as u8);
        out[6..8].copy_from_slice(&self.irq.to_le_bytes());
        out[8..12].copy_from_slice(&self.line.to_le_bytes());
        out[12..16].copy_from_slice(&self.pc.to_le_bytes());
        out[16..20].copy_from_slice(&self.lr.to_le_bytes());
        out[20..20 + FILE_MOST].copy_from_slice(&self.file);
        let sum = check(&out[..LEN - 4]);
        out[LEN - 4..].copy_from_slice(&sum.to_le_bytes());
        out
    }

    /// The record these bytes hold, if they hold one.
    pub fn decode(bytes: &[u8; LEN]) -> Option<Fault> {
        let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        if bytes[..4] != MAGIC || word(LEN - 4) != check(&bytes[..LEN - 4]) {
            return None;
        }
        let mut file = [0u8; FILE_MOST];
        file.copy_from_slice(&bytes[20..20 + FILE_MOST]);
        Some(Fault { kind: bytes[4], file, file_len: bytes[5].min(FILE_MOST as u8), irq: i16::from_le_bytes([bytes[6], bytes[7]]), line: word(8), pc: word(12), lr: word(16) })
    }
}

/// A check sum over the record (FNV-1a).
fn check(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5u32, |sum, &b| (sum ^ b as u32).wrapping_mul(0x0100_0193))
}
