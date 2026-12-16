//! The audio codec, a Cirrus CS47L15, on SPI2 (PB10 clock, PC1 out, PC2
//! in, PB12 select; mode 0).
//!
//! A transfer is four address bytes (top bit set for a read), two of
//! padding, then the value, two bytes below address 0x3000 and four from
//! there on (stock app, B.70: 0x080BD81E, 0x080BD774). PB1 high wakes it
//! (this board revision), PB6 is its reset, PA3 carries its 3 MHz clock
//! from timer 2 (0x08031016). Register 0 reads 0x6370.
//!
//! What it does is set by files of the stock firmware, which
//! `drivers::audio` reads and hands over here in pieces: settings
//! (`settings`) and a program for its signal processor (`open_block`,
//! `block_bytes`, `close_block`). The settings for playback are a reset,
//! its clocks from the 3 MHz, three audio ports, and what the STM32
//! sends on the second port mixed to the first, which feeds the
//! amplifier. They are written without a pause in the stock app; here
//! the codec's "boot done" bit (0x1880, bit 7) is waited for after the
//! reset, as its datasheet asks.

use embassy_stm32::gpio::Output;
use embassy_stm32::mode::Blocking;
use embassy_stm32::spi::{self, Spi};
use embassy_time::Timer;

/// The microphone input's register (IN1L control) and its value for
/// recording: analog, +31 dB. The codec's file for playing has +15 dB
/// (0x809E), at which speech from an arm's length reached 1,100 of
/// 32,768 at most (measured 2026-11-26); +31 dB is what the stock app's
/// second set of voice files has (0x80BE). The file's value is replaced
/// as the file is written, since the gain is not to change while the
/// input is on (datasheet).
const INPUT_REGISTER: u32 = 0x0310;
pub const INPUT_RECORDING: u32 = 0x80BE;

/// The steps of a call's volume, as the phone counts them.
const VOICE_LEVELS: u8 = 16;

/// The codec's mixer value for a call's volume step: the stock app's
/// table (0x081EAEBC, its sixteen values read there). 2 dB a step from
/// 32 dB below full, and the last step 4 dB, to full.
pub fn voice_volume(level: u8) -> u32 {
    match level.min(VOICE_LEVELS - 1) {
        15 => 0x80,
        level => 0x40 + 4 * level as u32,
    }
}

/// The quietest volume worth having: the codec's mixer value the stock
/// app's own speaker test uses, 22 dB below full (0x080BCB78). Two units
/// are a dB, 0x80 is full.
pub const VOLUME_QUIET: u32 = 0x0054;

pub struct Codec {
    spi: Spi<'static, Blocking, spi::mode::Master>,
    select: Output<'static>,
}

impl Codec {
    pub fn new(spi: Spi<'static, Blocking, spi::mode::Master>, select: Output<'static>) -> Self {
        Self { spi, select }
    }

    /// Write a register.
    fn write(&mut self, address: u32, value: u32) -> bool {
        let a = (address & 0x7FFF_FFFF).to_be_bytes();
        let v = value.to_be_bytes();
        let mut frame = [a[0], a[1], a[2], a[3], 0, 0, 0, 0, 0, 0];
        let length = if address < 0x3000 {
            frame[6..8].copy_from_slice(&v[2..]);
            8
        } else {
            frame[6..10].copy_from_slice(&v);
            10
        };
        self.select.set_low();
        let done = self.spi.blocking_write(&frame[..length]).is_ok();
        self.select.set_high();
        done
    }

    /// Read a two-byte register.
    fn read(&mut self, address: u32) -> u16 {
        let a = (address | 0x8000_0000).to_be_bytes();
        let mut frame = [a[0], a[1], a[2], a[3], 0, 0, 0, 0];
        self.select.set_low();
        let _ = self.spi.blocking_transfer_in_place(&mut frame);
        self.select.set_high();
        u16::from_be_bytes([frame[6], frame[7]])
    }

    /// What it says it is: 0x6370.
    pub fn id(&mut self) -> u16 {
        self.read(0)
    }

    /// The state of its clocks.
    pub fn clock_status(&mut self) -> u16 {
        self.read(0x1881)
    }

    /// Write settings, pairs of address and value of four bytes each
    /// (0x080BDA28). `input` is the microphone's gain where another than
    /// the settings' is wanted. Whether it took every write.
    pub async fn settings(&mut self, records: &[u8], input: Option<u32>) -> bool {
        let mut taken = true;
        for record in records.chunks_exact(8) {
            let address = u32::from_be_bytes([record[0], record[1], record[2], record[3]]);
            let value = u32::from_be_bytes([record[4], record[5], record[6], record[7]]);
            let value = input.filter(|_| address == INPUT_REGISTER).unwrap_or(value);
            taken &= self.write(address, value);
            if address == 0 {
                // A write to register 0 resets the codec.
                let mut waited = 0;
                while self.read(0x1880) & 0x0080 == 0 && waited < 50 {
                    Timer::after_millis(1).await;
                    waited += 1;
                }
            }
        }
        taken
    }

    /// Begin a block of the signal processor's program: bytes written in
    /// one go from `address` on (0x080BD96E). `close_block` has to
    /// follow.
    pub fn open_block(&mut self, address: u32) -> bool {
        let a = (address & 0x7FFF_FFFF).to_be_bytes();
        self.select.set_low();
        self.spi.blocking_write(&[a[0], a[1], a[2], a[3], 0, 0]).is_ok()
    }

    pub fn block_bytes(&mut self, bytes: &[u8]) -> bool {
        self.spi.blocking_write(bytes).is_ok()
    }

    pub fn close_block(&mut self) {
        self.select.set_high();
    }

    /// The mixer value for what the STM32 sends on its port: 0x80 = 0 dB,
    /// two units a dB.
    pub fn set_volume(&mut self, volume: u32) -> bool {
        let mut taken = true;
        for register in [0x0701, 0x0703, 0x0709, 0x070B] {
            taken &= self.write(register, volume);
        }
        taken
    }

    /// The mixer value for a call's sound on its way to the amplifier.
    pub fn set_voice_volume(&mut self, volume: u32) -> bool {
        self.write(0x0701, volume)
    }

    /// The volume as the codec has it, a call's or the port's.
    pub fn volume(&mut self, voice: bool) -> u16 {
        self.read(if voice { 0x0701 } else { 0x0703 })
    }
}
