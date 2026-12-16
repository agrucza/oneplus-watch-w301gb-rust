//! OnePlus Watch W301 (STM32L4R9) - Rust application on the Embassy HAL.
//!
//! Loaded by the stock bootloader (0x0800_0000), which jumps to the vector
//! table at 0x0801_E000.
//!
//! There is no debug probe: images arrive over Bluetooth, through the stock
//! firmware's updater or this app's own (`system::bluetooth::pc`). Every boot
//! starts the same way:
//!
//!   1. first thing after boot, book the "return ticket" (`boot::ticket`):
//!      the next reset makes the bootloader re-install the stock app from
//!      eMMC;
//!   2. start the watchdog, so a hang also ends in that reset;
//!   3. bring the hardware up and run (`start`).
//!
//! Layers, each using only the ones before it: `boot` (start, faults, the
//! way back), `hal` (the STM32 where the HAL has gaps), `drivers` (one
//! module per chip), `bus` (the messages),
//! and on top `system` (everything that is not on the display) and `ui`
//! (everything that is), which use each other only through the bus.
//! Beside them, used by all: `logic` (rules and formats without hardware)
//! and `log` (the log's buffer). Above them all `start`, which hands
//! every chip to its owner, and `board`, the one place that assigns
//! pins. `tools/structure.py` checks this; `docs/system-design.md` says
//! where the tree is going.

#![no_std]
#![no_main]

mod board;
mod boot;
mod bus;
mod drivers;
mod hal;
mod log;
mod logic;
mod start;
mod system;
mod ui;

use cortex_m::peripheral::SCB;
use defmt_rtt as _; // log transport; harmless without a probe attached
use embassy_executor::Spawner;
use embassy_stm32::Config;
use embassy_time::Timer;

use boot::{ticket, watchdog};

/// Watchdog period; a hang returns to the stock app after this long.
const WATCHDOG_SECS: u32 = 20;

#[embassy_executor::main(executor = "embassy_stm32::executor::Executor", entry = "cortex_m_rt::entry")]
async fn main(spawner: Spawner) {
    // 1. Return ticket - before anything that could go wrong. What the
    //    run before left in it is noted first.
    ticket::note_report_before();
    //    A build a PC has reached, and that stayed in the run before,
    //    books itself again from this first moment (the token in memory
    //    that a reset leaves alone, `boot::kept`); every other start
    //    books the stock firmware until the storage chip is up. The
    //    token counts these starts, so that an image that fails early
    //    every time is given up.
    let (stay, token) = logic::stay::early(boot::kept::token(), boot::BUILD);
    if let Some(token) = token {
        boot::kept::set_token(token);
    }
    let booked = ticket::book_at_start(stay);

    // 2. Dead-man switch - also before the HAL, so a hang in its start-up
    //    code is covered too.
    watchdog::start(WATCHDOG_SECS);
    // Freeze the watchdog while a debugger has the core halted
    // (DBGMCU_APB1FZR1.DBG_IWDG_STOP), so attaching does not end in a reset.
    unsafe {
        const DBGMCU_APB1FZR1: *mut u32 = 0xE004_2008 as *mut u32;
        DBGMCU_APB1FZR1.write_volatile(DBGMCU_APB1FZR1.read_volatile() | 1 << 12);
    }

    // After a loss of power neither the 32 kHz crystal nor the clock
    // runs, and the HAL's start-up waits for them without a limit. They
    // are set up here first, as the stock app does it. How far this got
    // is noted in the record the bootloader prints (`err=` in
    // 3:log/ota.log: 129 begun, 130 the crystal runs, 131 it does not,
    // 132 the clock counts, 133 it does not), since nothing else can be
    // written this early.
    if !hal::clock_tree::low_speed_clock_runs() {
        let _ = ticket::report(ticket::STAGE_BOOTED, 1);
        let crystal = hal::clock_tree::start_low_speed_clock();
        let _ = ticket::report(ticket::STAGE_BOOTED, if crystal { 2 } else { 3 });
        if crystal {
            let clock = hal::rtc::start();
            let _ = ticket::report(ticket::STAGE_BOOTED, if clock { 4 } else { 5 });
        }
    }

    let mut config = Config::default();
    config.rcc.ls = hal::clock_tree::adopt_low_speed_clocks();
    hal::clock_tree::configure(&mut config);
    // No debug clocks in the low-power modes (the stock app clears the
    // same register before it stops).
    config.enable_debug_during_sleep = false;
    let p = embassy_stm32::init(config);
    // The HAL's executor stops the processor whenever nothing it knows of
    // is busy. It knows nothing of the drivers that work on the registers
    // themselves (Apollo link, eMMC, PSRAM, display), so stopping is
    // forbidden from the first moment and only allowed where the
    // firmware says so.
    hal::stop::forbid();
    // The clock runs: from here on it is noted where the firmware
    // stands if it stops feeding the watchdog.
    boot::hang::start();

    match booked {
        Ok(existing) => defmt::info!("return ticket booked (existing flag block: {})", existing),
        Err(e) => defmt::error!("return ticket FAILED: {}", e),
    }

    // 3. The application.
    spawner.spawn(watchdog_feeder().unwrap());
    start::run(spawner, board::Board::new(p)).await;
    Timer::after_millis(100).await;

    SCB::sys_reset();
}

/// Feeds the watchdog for as long as the executor is alive. If the app hangs
/// in a busy loop, this task no longer runs and the watchdog resets the
/// watch - which, with the return ticket booked, brings the stock firmware
/// back.
#[embassy_executor::task]
async fn watchdog_feeder() {
    loop {
        watchdog::feed();
        Timer::after_secs(2).await;
    }
}
