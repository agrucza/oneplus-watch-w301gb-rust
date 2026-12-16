//! The wires to the Apollo, and the blocks that go over them.
//!
//! Everything here mirrors the stock app (factory build, addresses from
//! its disassembly):
//!
//! * SPI1 with the STM32 as *slave* (0x0808FA84): 8-bit, mode 0, no hardware
//!   chip select; SCK PA5, MISO PA6, MOSI PA7 (alternate function 5); DMA1
//!   channel 3 receives (request 10), channel 6 transmits (request 11).
//! * Every transfer is a fixed block of 256 bytes, announced on handshake
//!   pins (task at 0x080B58FC, pins set up at 0x0805D806):
//!     PG1   input   Apollo: "I have a block for you"
//!     PA15  output  STM32:  "ready, clock it in"   (while receiving)
//!     PF10  output  STM32:  "I have a block for you" (while sending)
//!     PG12  output  Apollo reset, low = held in reset
//!     PF7   output  open-drain, left high (purpose unknown)

use core::ptr::{read_volatile, write_volatile};

use embassy_stm32::gpio::{Input, Level, Output, OutputOpenDrain, Pull, Speed};
use embassy_stm32::{interrupt, peripherals, Peri};
use embassy_time::{Duration, Instant, Timer};

use crate::hal::reg::{RCC_AHB1ENR, RCC_APB2ENR, modify};
use crate::logic::checksum::crc8;

pub(super) const BLOCK: usize = 256;

const GPIOA: usize = 0x4800_0000;

const SPI1: usize = 0x4001_3000;
const SPI_CR1: *mut u32 = SPI1 as *mut u32;
const SPI_CR2: *mut u32 = (SPI1 + 0x04) as *mut u32;
const SPI_SR: *const u32 = (SPI1 + 0x08) as *const u32;
const SPI_DR: *mut u8 = (SPI1 + 0x0C) as *mut u8;
/// Software slave management with the slave permanently selected.
const CR1_SLAVE: u32 = 1 << 9;
const CR1_SPE: u32 = 1 << 6;
/// 8-bit frames, receive threshold of one byte.
const CR2_8BIT: u32 = 0b0111 << 8 | 1 << 12;
const CR2_RXDMAEN: u32 = 1 << 0;
const CR2_TXDMAEN: u32 = 1 << 1;

const DMA1: usize = 0x4002_0000;
const DMA_IFCR: *mut u32 = (DMA1 + 0x04) as *mut u32;
const DMAMUX1: usize = 0x4002_0800;
const RX_CHANNEL: usize = 3;
const TX_CHANNEL: usize = 6;
const REQUEST_SPI1_RX: u32 = 10;
const REQUEST_SPI1_TX: u32 = 11;

fn dma(channel: usize, register: usize) -> *mut u32 {
    (DMA1 + 0x08 + 0x14 * (channel - 1) + register) as *mut u32
}
const CCR: usize = 0x0;
const CNDTR: usize = 0x4;
const CPAR: usize = 0x8;
const CMAR: usize = 0xC;
/// A channel's "all bytes moved" interrupt (CCR), and its flag in the
/// DMA's status and clear registers.
const CCR_TCIE: u32 = 1 << 1;
const DMA_ISR: *const u32 = DMA1 as *const u32;
const fn moved(channel: usize) -> u32 {
    1 << (4 * (channel - 1) + 1)
}
/// The two lines that say an exchange is on, as their "low" bits in
/// their ports' set/reset registers: `ready` is PA15, `have_data` PF10.
const GPIOA_BSRR: *mut u32 = (GPIOA + 0x18) as *mut u32;
const GPIOF_BSRR: *mut u32 = (0x4800_1400 + 0x18) as *mut u32;
const READY_LOW: u32 = 1 << (15 + 16);
const HAVE_DATA_LOW: u32 = 1 << (10 + 16);

// An exchange ends with its line dropping, and that must follow the
// last byte at once: a line left up for milliseconds the Apollo takes
// for the next block (seen on the watch as button reports arriving
// twice). A task cannot promise that, since the other task may be at
// work for a long stretch; so the line is dropped here, in the
// interrupt that says the block has moved. The task tidies up
// afterwards in its own time.

/// The block from the Apollo is in: `ready` goes low.
#[interrupt]
unsafe fn DMA1_CHANNEL3() {
    unsafe {
        if read_volatile(DMA_ISR) & moved(RX_CHANNEL) != 0 {
            write_volatile(DMA_IFCR, moved(RX_CHANNEL));
            write_volatile(GPIOA_BSRR, READY_LOW);
        }
    }
}

/// The block to the Apollo has left memory: once the last bytes have
/// left the SPI too (its FIFO empty, the bus idle), `have_data` goes
/// low. The Apollo is clocking them out at that moment, so the wait is
/// short; it is bounded all the same, and the task waits for the same
/// thing afterwards.
#[interrupt]
unsafe fn DMA1_CHANNEL6() {
    unsafe {
        if read_volatile(DMA_ISR) & moved(TX_CHANNEL) != 0 {
            write_volatile(DMA_IFCR, moved(TX_CHANNEL));
            for _ in 0..20_000 {
                if read_volatile(SPI_SR) & (0b11 << 11 | 1 << 7) == 0 {
                    write_volatile(GPIOF_BSRR, HAVE_DATA_LOW);
                    break;
                }
            }
        }
    }
}

/// Pins of the Apollo link.
pub struct Resources {
    pub request: Peri<'static, peripherals::PG1>,
    pub ready: Peri<'static, peripherals::PA15>,
    pub have_data: Peri<'static, peripherals::PF10>,
    pub reset: Peri<'static, peripherals::PG12>,
    pub pf7: Peri<'static, peripherals::PF7>,
    // PA5, PA6 and PA7 are set up for SPI1 directly on the registers.
    pub _sck: Peri<'static, peripherals::PA5>,
    pub _miso: Peri<'static, peripherals::PA6>,
    pub _mosi: Peri<'static, peripherals::PA7>,
}

pub(super) struct Blocks {
    request: Input<'static>,
    ready: Output<'static>,
    have_data: Output<'static>,
    _reset: Output<'static>,
    _pf7: OutputOpenDrain<'static>,
    rx: &'static mut [u8; BLOCK],
    tx: &'static mut [u8; BLOCK],
}

impl Blocks {
    /// Set up the link and let the Apollo run (reset pulse, then released).
    pub(super) async fn start(r: Resources) -> Option<Self> {
        let rx = cortex_m::singleton!(: [u8; BLOCK] = [0; BLOCK])?;
        let tx = cortex_m::singleton!(: [u8; BLOCK] = [0; BLOCK])?;
        unsafe {
            modify(RCC_AHB1ENR, 0, 1 << 0 | 1 << 2); // DMA1, DMAMUX1
            modify(RCC_APB2ENR, 0, 1 << 12); // SPI1
            let _ = read_volatile(RCC_APB2ENR);
            for n in 5..=7u32 {
                modify(GPIOA as *mut u32, 0b11 << (2 * n), 0b10 << (2 * n)); // alternate function
                modify((GPIOA + 0x08) as *mut u32, 0, 0b11 << (2 * n)); // very high speed
                modify((GPIOA + 0x0C) as *mut u32, 0b11 << (2 * n), 0); // no pull
                modify((GPIOA + 0x20) as *mut u32, 0xF << (4 * n), 5 << (4 * n)); // AF5 = SPI1
            }
            write_volatile(SPI_CR1, CR1_SLAVE);
            write_volatile(SPI_CR2, CR2_8BIT);
        }
        // The interrupts that end an exchange (see `DMA1_CHANNEL3`).
        unsafe {
            cortex_m::peripheral::NVIC::unmask(interrupt::DMA1_CHANNEL3);
            cortex_m::peripheral::NVIC::unmask(interrupt::DMA1_CHANNEL6);
        }
        let request = Input::new(r.request, Pull::None);
        let ready = Output::new(r.ready, Level::Low, Speed::VeryHigh);
        let have_data = Output::new(r.have_data, Level::Low, Speed::VeryHigh);
        let pf7 = OutputOpenDrain::new(r.pf7, Level::High, Speed::Low);
        // Reset pulse as in the stock app (0x0805D9B8), then let it run.
        let mut reset = Output::new(r.reset, Level::Low, Speed::Low);
        Timer::after_millis(2).await;
        reset.set_high();
        Some(Self { request, ready, have_data, _reset: reset, _pf7: pf7, rx, tx })
    }

    /// The Apollo has a block for us.
    pub(super) fn announced(&self) -> bool {
        self.request.is_high()
    }

    /// The block received last. A copy, since what is in it changes what
    /// is kept beside it.
    pub(super) fn received(&self) -> [u8; BLOCK] {
        *self.rx
    }

    /// Begin a new block to be sent.
    pub(super) fn clear(&mut self) {
        self.tx.fill(0);
    }

    /// Stop the SPI and both DMA channels and empty the receive FIFO.
    fn idle(&mut self) {
        unsafe {
            write_volatile(dma(RX_CHANNEL, CCR), 0);
            write_volatile(dma(TX_CHANNEL, CCR), 0);
            write_volatile(SPI_CR2, CR2_8BIT);
            write_volatile(SPI_CR1, CR1_SLAVE);
            for _ in 0..8 {
                let _ = read_volatile(SPI_DR);
            }
            let _ = read_volatile(SPI_SR);
            write_volatile(DMA_IFCR, 0xF << (4 * (RX_CHANNEL - 1)) | 0xF << (4 * (TX_CHANNEL - 1)));
        }
    }

    /// Wait until a DMA channel has moved all its bytes. False on timeout.
    async fn wait_done(channel: usize, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while unsafe { read_volatile(dma(channel, CNDTR)) } != 0 {
            if Instant::now() > end {
                return false;
            }
            Timer::after_micros(200).await;
        }
        true
    }

    /// Receive one block the Apollo has announced. False on timeout.
    pub(super) async fn receive(&mut self) -> bool {
        self.idle();
        unsafe {
            write_volatile((DMAMUX1 + 4 * (RX_CHANNEL - 1)) as *mut u32, REQUEST_SPI1_RX);
            write_volatile(dma(RX_CHANNEL, CPAR), SPI_DR as u32);
            write_volatile(dma(RX_CHANNEL, CMAR), self.rx.as_mut_ptr() as u32);
            write_volatile(dma(RX_CHANNEL, CNDTR), BLOCK as u32);
            write_volatile(dma(RX_CHANNEL, CCR), 1 << 7 | CCR_TCIE | 1); // memory increment, interrupt when done, enable
            write_volatile(SPI_CR2, CR2_8BIT | CR2_RXDMAEN);
            write_volatile(SPI_CR1, CR1_SLAVE | CR1_SPE);
        }
        self.ready.set_high();
        let done = Self::wait_done(RX_CHANNEL, Duration::from_secs(1)).await;
        // Low already if the block came (`DMA1_CHANNEL3`); after a
        // time-out this is what ends the exchange.
        self.ready.set_low();
        self.idle();
        done
    }

    /// Send the block that was put together. False on timeout.
    pub(super) async fn send(&mut self) -> bool {
        self.idle();
        unsafe {
            write_volatile((DMAMUX1 + 4 * (TX_CHANNEL - 1)) as *mut u32, REQUEST_SPI1_TX);
            write_volatile(dma(TX_CHANNEL, CPAR), SPI_DR as u32);
            write_volatile(dma(TX_CHANNEL, CMAR), self.tx.as_ptr() as u32);
            write_volatile(dma(TX_CHANNEL, CNDTR), BLOCK as u32);
            write_volatile(dma(TX_CHANNEL, CCR), 1 << 7 | 1 << 4 | CCR_TCIE | 1); // increment, memory -> SPI, interrupt when done, enable
            write_volatile(SPI_CR2, CR2_8BIT | CR2_TXDMAEN);
            write_volatile(SPI_CR1, CR1_SLAVE | CR1_SPE);
        }
        self.have_data.set_high();
        let mut done = Self::wait_done(TX_CHANNEL, Duration::from_secs(1)).await;
        if done {
            // The last bytes are still in the SPI's FIFO: wait until it is
            // empty (FTLVL, bits 12:11) and the bus is idle (BSY, bit 7).
            let end = Instant::now() + Duration::from_millis(100);
            while unsafe { read_volatile(SPI_SR) } & (0b11 << 11 | 1 << 7) != 0 {
                if Instant::now() > end {
                    done = false;
                    break;
                }
                Timer::after_micros(200).await;
            }
        }
        self.have_data.set_low();
        self.idle();
        done
    }

    /// Append one frame with protobuf `body` to the transmit block at
    /// `offset`; returns the offset after it. Flags and the two u32 stay
    /// zero, as in the stock heartbeat.
    pub(super) fn push_frame(&mut self, offset: usize, body: &[u8]) -> usize {
        let n = body.len();
        let f = &mut self.tx[offset..offset + 13 + n];
        f.fill(0);
        f[0] = 0x7E;
        f[2] = n as u8;
        f[12..12 + n].copy_from_slice(body);
        f[12 + n] = crc8(&f[1..12 + n]);
        offset + 13 + n
    }
}
