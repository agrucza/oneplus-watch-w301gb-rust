//! Clock tree.
//!
//! The stock firmware (bootloader 0x0800C932, app 0x0804DE98) runs from the
//! external crystal through the main PLL: divide by 3, multiply by 30,
//! divide by 2 = 120 MHz, with flash latency 5 in voltage range 1 "boost".
//! SDMMC1 is fed separately, from the internal MSI oscillator at 48 MHz.
//!
//! Measured on the watch: the crystal is 24 MHz (24.01 MHz against the
//! crystal-trimmed MSI, using TIM17's internal HSE/32 input), and boost mode
//! is still active when the bootloader hands over (PWR_CR5 = 0).
//!
//! This app runs the same: 120 MHz, all bus dividers 1. The HAL sets the
//! flash latency (5), boost mode and the bus-divider step that the chip
//! requires for a switch above 80 MHz; that needs the HAL from upstream
//! commit e1b23ae or newer (see `Cargo.toml`), the 0.6.0 release stops at
//! latency 4, which is only valid up to 100 MHz. 120 MHz divides exactly
//! to the Bluetooth UART's 3,000,000 baud (by 40).

use core::fmt::Write;
use core::ptr::{read_volatile, write_volatile};

use embassy_stm32::rcc::mux::{Adcsel, Clk48sel};
use embassy_stm32::rcc::{LsConfig, LseConfig, LseDrive, LseMode, RtcClockSource};
use embassy_stm32::rcc::{Hse, HseMode, MSIRange, Pll, PllMul, PllPreDiv, PllRDiv, PllSource, Sysclk};
use embassy_stm32::time::Hertz;
use embassy_stm32::Config;

use crate::hal::reg::{modify, RCC_APB1ENR1, RCC_BDCR, RCC_CFGR, RCC_CR, RCC_PLLCFGR};
use crate::log::Log;

pub const CRYSTAL_HZ: u32 = 24_000_000;
/// SDMMC1's clock, independent of the system clock.
pub const SDMMC_KERNEL_HZ: u32 = 48_000_000;

const PWR_CR5: *mut u32 = 0x4000_7080 as *mut u32;
const FLASH_ACR: *const u32 = 0x4002_2000 as *const u32;

/// Fill in the clock part of the HAL configuration. Call before
/// `embassy_stm32::init`.
pub fn configure(config: &mut Config) {
    // Voltage range 1 boost (PWR_CR5.R1MODE = 0) is required above 80 MHz.
    // The bootloader leaves it on; make sure, since the HAL does not set it.
    unsafe {
        write_volatile(RCC_APB1ENR1, read_volatile(RCC_APB1ENR1) | 1 << 28); // PWR clock
        let _ = read_volatile(RCC_APB1ENR1);
        write_volatile(PWR_CR5, read_volatile(PWR_CR5) & !(1 << 8));
    }

    config.rcc.hse = Some(Hse { freq: Hertz(CRYSTAL_HZ), mode: HseMode::Oscillator });
    config.rcc.pll = Some(Pll {
        source: PllSource::Hse,
        prediv: PllPreDiv::Div3, // 8 MHz into the PLL
        mul: PllMul::Mul30,      // 240 MHz
        divp: None,
        divq: None,
        divr: Some(PllRDiv::Div2), // 120 MHz system clock
    });
    config.rcc.sys = Sysclk::Pll1R;
    // Display pixel clock, as in the stock app: PLLSAI2 = HSE / 3 * 10 / 2 =
    // 40 MHz, which the LTDC divides by 2.
    config.rcc.pllsai2 = Some(Pll {
        source: PllSource::Hse,
        prediv: PllPreDiv::Div3,
        mul: PllMul::Mul10,
        divp: None,
        divq: None,
        divr: Some(PllRDiv::Div2),
    });
    // MSI stays on at 48 MHz as the 48 MHz peripheral clock (SDMMC1), as in
    // the stock firmware (CLK48SEL = MSI).
    config.rcc.msi = Some(MSIRange::Range48m);
    config.rcc.mux.clk48sel = Clk48sel::Msi;
    // The converter's clock is the system clock, as in the stock firmware
    // (its peripheral clock set-up at 0x0804DF40 selects SYSCLK for the
    // ADC); it is divided at the converter, see `board::RevisionPin`.
    config.rcc.mux.adcsel = Adcsel::Sys;
}

/// Log the clock registers as they are now.
pub fn log_state(log: &mut Log) {
    let (bdcr, cr, cfgr, pllcfgr, acr, cr5) = unsafe {
        (
            read_volatile(RCC_BDCR),
            read_volatile(RCC_CR),
            read_volatile(RCC_CFGR),
            read_volatile(RCC_PLLCFGR),
            read_volatile(FLASH_ACR),
            read_volatile(PWR_CR5),
        )
    };
    let source = ["MSI", "HSI16", "HSE", "PLL"][((cfgr >> 2) & 0b11) as usize];
    let _ = writeln!(
        log.stamp(),
        "clocks: system clock from {}, flash latency {}, boost {}; RCC_CR={:#010x} CFGR={:#010x} PLLCFGR={:#010x} BDCR={:#010x}",
        source,
        acr & 0b111,
        if cr5 & 1 << 8 == 0 { "on" } else { "off" },
        cr,
        cfgr,
        pllcfgr,
        bdcr
    );
}

const RCC_APB1ENR1_PWREN: u32 = 1 << 28;
const PWR_CR1: *mut u32 = 0x4000_7000 as *mut u32;
const PWR_CR1_DBP: u32 = 1 << 8;
const BDCR_LSEON: u32 = 1 << 0;
const BDCR_LSERDY: u32 = 1 << 1;
const BDCR_LSEDRV: u32 = 0b11 << 3;
const BDCR_RTCSEL: u32 = 0b11 << 8;
const BDCR_RTCSEL_LSE: u32 = 0b01 << 8;
const BDCR_RTCEN: u32 = 1 << 15;

/// Whether the clock in the backup domain runs from the crystal. It does
/// on every start but the one after a loss of power.
pub fn low_speed_clock_runs() -> bool {
    let bdcr = unsafe { read_volatile(RCC_BDCR) };
    bdcr & (BDCR_LSEON | BDCR_RTCEN) == (BDCR_LSEON | BDCR_RTCEN) && bdcr & BDCR_RTCSEL == BDCR_RTCSEL_LSE
}

/// Switch the 32 kHz crystal on and make it the clock's source, after a
/// loss of power, in the stock app's order: the crystal's drive at its
/// lowest and the crystal on (0x0804DF4A, 0x0806B184), wait until it is
/// ready, then the source chosen and the clock switched on (0x0807421E,
/// 0x0804C33E). False if the crystal was not ready in time: the stock
/// app allows it 5 s, and so does the count here at the 120 MHz the
/// bootloader hands over with (at a slower clock the watchdog ends the
/// wait). To be called before the HAL starts.
pub fn start_low_speed_clock() -> bool {
    unsafe {
        modify(RCC_APB1ENR1, 0, RCC_APB1ENR1_PWREN);
        let _ = read_volatile(RCC_APB1ENR1); // let the clock enable take effect
        modify(PWR_CR1, 0, PWR_CR1_DBP); // allow writes to the backup domain
        if read_volatile(RCC_BDCR) & BDCR_LSEON == 0 {
            modify(RCC_BDCR, BDCR_LSEDRV, 0);
            modify(RCC_BDCR, 0, BDCR_LSEON);
        }
        let mut ready = false;
        for _ in 0..150_000_000u32 {
            if read_volatile(RCC_BDCR) & BDCR_LSERDY != 0 {
                ready = true;
                break;
            }
        }
        if ready {
            modify(RCC_BDCR, BDCR_RTCSEL, BDCR_RTCSEL_LSE);
            modify(RCC_BDCR, 0, BDCR_RTCEN);
        }
        ready
    }
}

/// Describe the RTC/LSE setup that is already running, instead of choosing one.
///
/// The HAL resets the whole backup domain (RTC time and backup registers) when
/// RCC_BDCR differs from its configuration. The first round trip did exactly
/// that: the watch came back with its clock at 2000-01-01. Reading BDCR and
/// handing the HAL the same settings leaves the stock firmware's RTC alone.
///
/// After a loss of power there is nothing running to describe: the
/// backup domain is empty, and the stock bootloader only selects the
/// crystal as the clock's source without switching either on (its
/// `SystemClock_Config`, 0x0800C932). `start_low_speed_clock` and
/// `rtc::start` have then set both up before this is called. Should
/// that have failed, the HAL is asked for the same set-up, since it
/// cannot start without a clock for the RTC; it waits for the crystal
/// without a limit, and the watchdog ends the start.
pub fn adopt_low_speed_clocks() -> LsConfig {
    let bdcr = unsafe { read_volatile(RCC_BDCR) };
    let lse_on = bdcr & 1 != 0;
    let lse_bypass = bdcr & (1 << 2) != 0;
    let lse_drive = match (bdcr >> 3) & 0b11 {
        0 => LseDrive::Low,
        1 => LseDrive::MediumLow,
        2 => LseDrive::MediumHigh,
        _ => LseDrive::High,
    };
    let rtc_enabled = bdcr & (1 << 15) != 0;
    let rtc = match (bdcr >> 8) & 0b11 {
        1 if rtc_enabled && lse_on => RtcClockSource::Lse,
        2 if rtc_enabled => RtcClockSource::Lsi,
        _ => RtcClockSource::Disable,
    };
    if rtc == RtcClockSource::Disable {
        return LsConfig {
            rtc: RtcClockSource::Lse,
            lsi: true,
            lse: Some(LseConfig { frequency: Hertz(32_768), mode: LseMode::Oscillator(LseDrive::Low) }),
        };
    }
    LsConfig {
        rtc,
        lsi: true, // the watchdog runs from LSI anyway
        lse: lse_on.then_some(LseConfig {
            frequency: Hertz(32_768),
            mode: if lse_bypass { LseMode::Bypass } else { LseMode::Oscillator(lse_drive) },
        }),
    }
}
