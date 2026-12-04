//! Start-up: bring the hardware up in a safe order, hand each chip to
//! the part that runs it, and start the tasks. Also here, until they get
//! a home of their own: the timing trials of the storage chip and the
//! turning over of the log file.

use core::fmt::Write;

use embassy_executor::Spawner;
use embassy_time::Instant;

use crate::board::Board;
use crate::boot::{faults, ticket, watchdog};
use crate::bus::shared;
use crate::drivers::{apollo, audio, buttons, light, panel, psram, touch};
use crate::hal::{clocks, sdmmc};
use crate::log::Log;
use crate::services::update::server::Server;
use crate::services::{bluetooth, clock, factory, storage};
use crate::system::card::{speed_up_card, time_file_write, time_read_ahead, EMMC_FOUR_LINES, EMMC_HIGH_SPEED, EMMC_TIMED_FILE, EMMC_TIMED_WRITE};
use crate::system::files::settings_load;
use crate::system::main_loop::main_loop;
use crate::system::sensors::{Sensors, LIGHT_FIRST_READING};
use crate::ui::display::{display_task, Screen};

/// Volume the update package and the installed image file live on.
const IMAGE_VOLUME: usize = 1;
/// Volume with the log folder.
const LOG_VOLUME: usize = 3;

/// Returns only if the watch cannot be reached or served; the caller then
/// resets, which takes the watch back to the stock firmware.
pub async fn run(spawner: Spawner, board: Board) {
    crate::boot::stack::paint();
    board.power.switch_on().await;
    let _ = ticket::report(ticket::STAGE_POWER, 0);

    // --- Storage and log ----------------------------------------------------
    watchdog::feed();
    if let Err(e) = sdmmc::init() {
        let _ = ticket::report(ticket::STAGE_INIT_FAILED, e as u8);
        return;
    }
    let Ok(log_partition) = storage::inspect(LOG_VOLUME) else {
        let _ = ticket::report(ticket::STAGE_LOG, 1);
        return;
    };
    let rotated = rotate_log(log_partition);
    storage::set_files(log_partition);
    let mut log = Log::start(storage::keep_log);
    let _ = writeln!(log.stamp(), "--- w301 rust app: ota server ---");
    shared::load_settings(settings_load(log_partition, &mut log));
    match rotated {
        Some(Ok(len)) => {
            let _ = writeln!(log.stamp(), "log: the previous log ({} bytes) is now log/rust.old; this file starts afresh", len);
        }
        Some(Err(step)) => {
            let _ = writeln!(log.stamp(), "log: could not move the old log aside (step {}); it stays as it is", step);
        }
        None => {}
    }
    faults::write_reset_cause(log.stamp());
    faults::write_last_fault(&mut log);
    clocks::log_state(&mut log);
    clock::start(&mut log);
    if let Err(step) = log.flush() {
        let _ = ticket::report(ticket::STAGE_LOG, step);
        return;
    }
    let _ = ticket::report(ticket::STAGE_LOG, 0); // log works; the rest follows

    if EMMC_HIGH_SPEED || EMMC_FOUR_LINES {
        if !speed_up_card(&mut log) {
            // No storage: leave, which resets and returns to the stock
            // firmware, as for a card that never started.
            let _ = ticket::report(ticket::STAGE_INIT_FAILED, 14);
            return;
        }
        let _ = log.flush();
    }

    let Ok(image_partition) = storage::inspect(IMAGE_VOLUME) else {
        let _ = writeln!(log.stamp(), "volume 1 not readable");
        let _ = log.flush();
        return;
    };
    if !EMMC_TIMED_FILE.is_empty() {
        time_read_ahead(image_partition, &mut log);
        let _ = log.flush();
    }
    if EMMC_TIMED_WRITE != 0 {
        // The same file twice: every sector on its own, then with
        // consecutive sectors collected into one command.
        storage::set_write_collecting(false);
        let _ = writeln!(log.stamp(), "storage: write timing, one sector per command");
        time_file_write(log_partition, &mut log);
        storage::set_write_collecting(true);
        let _ = writeln!(log.stamp(), "storage: write timing, consecutive sectors collected");
        if !time_file_write(log_partition, &mut log) {
            storage::set_write_collecting(false);
            let _ = writeln!(log.stamp(), "storage: collecting writes switched off");
        }
        let _ = log.flush();
    }

    // --- Bluetooth: become the watch the PC is paired with -----------------
    // If Bluetooth cannot be started there is no way to reach us, so fall
    // through and reset (back to the stock firmware).
    if let Some(link) = bluetooth::start(board.bluetooth, &mut log).await {
        let _ = log.flush();
        // Bluetooth first, then the Apollo: once released it may reset us
        // again, and by then the PC must be able to reach the watch.
        // The board revision, measured once as in the stock app; the Apollo
        // asks for it.
        // The board revision, measured as the stock app does; the Apollo
        // asks for it after its start.
        let _ = log.flush();
        let (revision, reading) = board.revision.measure();
        let _ = writeln!(log.stamp(), "board revision {} (reading {} of 4095, {} mV)", revision, reading, reading as u32 * 1800 / 4096);
        let codec_awake = board.codec_supply.off(revision);
        if codec_awake.is_some() {
            let _ = writeln!(log.stamp(), "audio codec supply (PB1) held off");
        }
        let _ = log.flush();
        let mut apollo = apollo::Apollo::start(board.apollo, crate::services::turn::gate()).await;
        if let Some(apollo) = apollo.as_mut() {
            apollo.set_revision(revision);
        }
        let _ = writeln!(log.stamp(), "apollo: {}", if apollo.is_some() { "released from reset" } else { "not started" });

        // External memory, then the display with its framebuffer in it.
        // Last, so that a problem here cannot keep Bluetooth from coming up.
        // Should the memory bus hang, the watchdog resets us - and since no
        // PC has connected to this boot yet, that reset returns to the stock
        // firmware instead of looping.
        let _ = log.flush();
        let mut has_screen = false;
        psram::init().await;
        if PSRAM_FULL_TEST {
            // Before the display uses the memory: the test overwrites it all.
            psram::full_test(&mut log);
            let _ = log.flush();
        }
        if psram::quick_check(&mut log) {
            let _ = writeln!(log.stamp(), "psram: ready");
            // The 2 MB at FRAMEBUFFER belong to the display alone.
            let frames: [&'static mut panel::Frame; panel::FRAMES] =
                core::array::from_fn(|n| unsafe { &mut *((psram::FRAMEBUFFER + n * psram::FRAME_SPACING) as *mut panel::Frame) });
            let panel = panel::Panel::start(board.display, frames, &mut log).await;
            // The display has a task of its own from here on, and the
            // touch controller goes with it (see `display_task`).
            let touch = touch::Touch::start(board.touch, &mut log).await;
            has_screen = true;
            spawner.spawn(display_task(Screen::new(panel), Some(touch)).unwrap());
        } else {
            let _ = writeln!(log.stamp(), "display: not started, no memory for the picture");
        }
        let _ = log.flush();
        // Sensor bus and light sensor. Nothing depends on them.
        let mut bus = board.sensor_bus.open();
        light::scan(&mut bus, &mut log);
        // Sound: the driver and the pin that wakes the codec, which stays
        // low between sounds. Only on the board revisions whose steps
        // are known.
        let audio = codec_awake.map(|awake| {
            let (audio, port) = audio::Audio::new(board.audio);
            // The samples are sent by a task of their own.
            spawner.spawn(audio::player(port).unwrap());
            (audio, awake)
        });
        let factor = factory::light_calibration(&mut log).unwrap_or_else(|| {
            let _ = writeln!(log.stamp(), "light sensor: using the stock default factor {}", light::DEFAULT_FACTOR);
            light::DEFAULT_FACTOR
        });
        let light = light::LightSensor::start(&mut bus, factor, &mut log).await;
        let _ = log.flush();
        let sensors = Sensors {
            bus,
            audio,
            image: image_partition,
            light,
            last_raw: None,
            last_lux: None,
            ready_at: Instant::now() + LIGHT_FIRST_READING,
            read_at: None,
            light_nothing: 0,
            light_restart_due: false,
            light_restarts: 0,
            light_resting: false,
            light_rests: 0,
            logged_for: None,
            logged: 0,
            brightest: 0,
        };
        let buttons = buttons::Buttons::start(board.upper_button);
        if let Some(mut server) = Server::new(image_partition) {
            // An image a PC has reached before books itself again from
            // here on, without waiting for a PC.
            server.stay_if_reached(&mut log);
            main_loop(link, server, apollo, buttons, has_screen, sensors).await;
        }
    }

    match log.flush() {
        Ok(()) => {
            let _ = ticket::report(ticket::STAGE_LOG, 15);
        }
        Err(step) => {
            let _ = ticket::report(ticket::STAGE_LOG, step);
        }
    }
}

/// The log file is started afresh at a start that finds it larger than
/// this; what was in it is kept as `log/rust.old` (one generation).
const LOG_LIMIT: u32 = 256 * 1024;

/// Start the log file afresh if it has grown past `LOG_LIMIT`. Returns
/// the size of the file that was moved aside, for the first log line.
fn rotate_log(partition: storage::Partition) -> Option<Result<u32, u8>> {
    static mut PIECE: [u8; 16384] = [0; 16384];
    let mut probe = [0u8; 1];
    let (len, _) = storage::read_tail(partition, "LOG", "RUST.LOG", &mut probe).ok()?;
    if len <= LOG_LIMIT {
        return None;
    }
    // Safety: used only here, once, before anything else runs.
    let piece = unsafe { &mut *core::ptr::addr_of_mut!(PIECE) };
    let copied = (|| {
        storage::append(partition, "LOG", "RUST.OLD", &[]).map_err(|_| 1u8)?; // make sure it exists
        let mut reader = storage::FileReader::open(partition, "log/RUST.LOG").map_err(|_| 2u8)?;
        let mut writer = storage::FileWriter::rewrite(partition, &["LOG"], "RUST.OLD").map_err(|_| 3u8)?;
        loop {
            let n = reader.read(piece).map_err(|()| 4u8)?;
            if n == 0 {
                break;
            }
            writer.write(&piece[..n]).map_err(|()| 5u8)?;
            watchdog::feed();
        }
        reader.close();
        writer.finish().map_err(|()| 6u8)
    })();
    // Only once the copy is safely there is the log emptied.
    Some(copied.and_then(|()| {
        storage::FileWriter::rewrite(partition, &["LOG"], "RUST.LOG").map_err(|_| 7u8)?.finish().map_err(|()| 8u8)?;
        Ok(len)
    }))
}

/// Diagnosis: write and read back the whole PSRAM at every start (about
/// 4 s). On while the memory bus speed is being changed.
const PSRAM_FULL_TEST: bool = false;
