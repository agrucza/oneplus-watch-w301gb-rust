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

/// Run the card at 48 MHz instead of 12 (`sdmmc::high_speed`).
const EMMC_HIGH_SPEED: bool = true;
/// Run the card on four data lines instead of one (`sdmmc::four_data_lines`).
const EMMC_FOUR_LINES: bool = true;
/// Diagnosis: time reading this many sectors from the card at start, before
/// and after each change; 0 = no timing (each change is then still checked
/// by reading eight sectors before and after). Measured with 2048 sectors:
/// 1049 ms at 12 MHz on one data line, 443 ms at 48 MHz, 312 ms on four
/// data lines, 64 ms with 64 sectors per command.
const EMMC_TIMED_SECTORS: u32 = 0;

/// Read `EMMC_TIMED_SECTORS` sectors from the start of the card; returns
/// the milliseconds it took and a sum over the data.
fn time_card_read() -> Result<(u64, u32), sdmmc::Error> {
    let mut buffer = [0u32; 128];
    let mut sum = 0u32;
    let start = Instant::now();
    for sector in 0..EMMC_TIMED_SECTORS.max(8) {
        sdmmc::read_sector(sector, &mut buffer)?;
        sum = buffer.iter().fold(sum, |s, &w| s.rotate_left(1) ^ w);
        if sector % 256 == 0 {
            watchdog::feed();
        }
    }
    Ok((start.elapsed().as_millis(), sum))
}

/// Diagnosis: a large file to read through the filesystem at start, once
/// without and once with reading ahead; empty = no timing. Measured with
/// `packetA/stm32/stm32_app.bin` (1,974,264 bytes): 944 ms sector by
/// sector, 335 ms reading ahead.
const EMMC_TIMED_FILE: &str = "";

/// Read the whole of `EMMC_TIMED_FILE`; returns its length, a sum over its
/// bytes and the milliseconds it took.
fn time_file_read(partition: storage::Partition) -> Result<(u32, u32, u64), u8> {
    let mut reader = storage::FileReader::open(partition, EMMC_TIMED_FILE)?;
    let mut buffer = [0u8; 2048];
    let (mut total, mut sum) = (0u32, 0u32);
    let start = Instant::now();
    loop {
        let n = reader.read(&mut buffer).map_err(|()| 6u8)?;
        if n == 0 {
            break;
        }
        sum = buffer[..n].iter().fold(sum, |s, &b| s.rotate_left(1) ^ b as u32);
        total += n as u32;
        watchdog::feed();
    }
    reader.close();
    Ok((total, sum, start.elapsed().as_millis()))
}

/// Diagnosis: time the same file without and with reading ahead and
/// compare what was read.
fn time_read_ahead(partition: storage::Partition, log: &mut Log) {
    storage::set_read_ahead(false);
    let plain = time_file_read(partition);
    storage::set_read_ahead(true);
    let ahead = time_file_read(partition);
    match (plain, ahead) {
        (Ok((len, sum, ms)), Ok((len_ahead, sum_ahead, ms_ahead))) => {
            let _ = writeln!(
                log.stamp(),
                "storage: {} bytes of {} read in {} ms sector by sector, {} ms reading ahead, data {}",
                len,
                EMMC_TIMED_FILE,
                ms,
                ms_ahead,
                if len == len_ahead && sum == sum_ahead { "identical" } else { "DIFFERENT" }
            );
            if len != len_ahead || sum != sum_ahead {
                storage::set_read_ahead(false);
                let _ = writeln!(log.stamp(), "storage: reading ahead switched off");
            }
        }
        (plain, ahead) => {
            let _ = writeln!(log.stamp(), "storage: file timing failed (plain {:?}, ahead {:?})", plain.err(), ahead.err());
        }
    }
}

/// Diagnosis: write a scratch file of this many bytes to the log volume at
/// start, time it, read it back and empty it again; 0 = no write timing.
/// Measured with 256 KB: 397 ms one sector per command, 100 ms with
/// consecutive sectors collected.
const EMMC_TIMED_WRITE: usize = 0;

/// Diagnosis: how fast writing through the filesystem is, and in what
/// pattern the filesystem crate writes its sectors. True if the file was
/// written and read back identical.
fn time_file_write(partition: storage::Partition, log: &mut Log) -> bool {
    const DIR: &str = "LOG";
    const NAME: &str = "WTEST.BIN";
    static mut PIECE: [u8; 16384] = [0; 16384];
    // Safety: used only here, from the one task that starts the card.
    let piece = unsafe { &mut *core::ptr::addr_of_mut!(PIECE) };
    for (i, b) in piece.iter_mut().enumerate() {
        *b = (i as u32).wrapping_mul(2654435761).to_le_bytes()[3];
    }
    // The file has to exist before it can be rewritten.
    if let Err(step) = storage::append(partition, DIR, NAME, &[]) {
        let _ = writeln!(log.stamp(), "storage: scratch file could not be made (step {})", step);
        return false;
    }
    let _ = storage::take_write_stats();
    let start = Instant::now();
    let written = (|| {
        let mut writer = storage::FileWriter::rewrite(partition, &[DIR], NAME).map_err(|_| ())?;
        for _ in 0..EMMC_TIMED_WRITE / piece.len() {
            writer.write(piece)?;
            watchdog::feed();
        }
        writer.finish()
    })();
    let ms = start.elapsed().as_millis();
    let stats = storage::take_write_stats();
    let _ = writeln!(
        log.stamp(),
        "storage: {} bytes written in {} ms ({}); {} sector writes, {} right after the one before, longest run {}",
        EMMC_TIMED_WRITE,
        ms,
        if written.is_ok() { "ok" } else { "FAILED" },
        stats.sectors,
        stats.in_sequence,
        stats.longest_run
    );
    // Read it back and compare.
    let mut same = true;
    let mut total = 0usize;
    match storage::FileReader::open(partition, "log/WTEST.BIN") {
        Ok(mut reader) => {
            let mut buffer = [0u8; 2048];
            loop {
                let Ok(n) = reader.read(&mut buffer) else {
                    same = false;
                    break;
                };
                if n == 0 {
                    break;
                }
                same &= buffer[..n] == piece[total % piece.len()..][..n];
                total += n;
                watchdog::feed();
            }
            reader.close();
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "storage: scratch file could not be opened (step {})", step);
            same = false;
        }
    }
    let _ = writeln!(
        log.stamp(),
        "storage: {} bytes read back, {}",
        total,
        if same && total == EMMC_TIMED_WRITE { "identical" } else { "DIFFERENT" }
    );
    // Leave it empty.
    let emptied = storage::FileWriter::rewrite(partition, &[DIR], NAME).map_err(|_| ()).and_then(|w| w.finish());
    if emptied.is_err() {
        let _ = writeln!(log.stamp(), "storage: scratch file could not be emptied");
    }
    written.is_ok() && same && total == EMMC_TIMED_WRITE && emptied.is_ok()
}

/// Sectors per command in the multi-sector timing.
const EMMC_CHUNK: usize = 64;

/// Diagnosis: read the timed sectors again, `EMMC_CHUNK` per command, and
/// compare with what the single reads delivered. False if a read failed:
/// the card may then be stuck in the middle of a transfer.
fn time_card_read_chunked(reference: u32, log: &mut Log) -> bool {
    static mut BUFFER: [u32; EMMC_CHUNK * 128] = [0; EMMC_CHUNK * 128];
    // Safety: used only here, from the one task that starts the card.
    let buffer = unsafe { &mut *core::ptr::addr_of_mut!(BUFFER) };
    let mut sum = 0u32;
    let start = Instant::now();
    let mut sector = 0;
    while sector < EMMC_TIMED_SECTORS {
        if let Err(e) = sdmmc::read_sectors(sector, buffer) {
            let _ = writeln!(log.stamp(), "emmc: {} sectors per command failed at sector {} (error {})", EMMC_CHUNK, sector, e as u8);
            return false;
        }
        sum = buffer.iter().fold(sum, |s, &w| s.rotate_left(1) ^ w);
        sector += EMMC_CHUNK as u32;
        watchdog::feed();
    }
    let _ = writeln!(
        log.stamp(),
        "emmc: {} sectors per command: read in {} ms, data {}",
        EMMC_CHUNK,
        start.elapsed().as_millis(),
        if sum == reference { "identical" } else { "DIFFERENT" }
    );
    true
}

/// Apply one change to the card's bus and check it: the same sectors are
/// read before and after, timed, and compared. False if the change failed
/// or the data differs; the card is then in an unknown state.
fn card_step(what: &str, reference: u32, change: fn() -> Result<(), sdmmc::Error>, log: &mut Log) -> bool {
    match change().and_then(|()| time_card_read()) {
        Ok((ms, sum)) => {
            let same = sum == reference;
            if EMMC_TIMED_SECTORS != 0 || !same {
                let _ = writeln!(log.stamp(), "emmc: {}: read in {} ms, data {}", what, ms, if same { "identical" } else { "DIFFERENT" });
            }
            same
        }
        Err(e) => {
            let _ = writeln!(log.stamp(), "emmc: {} failed (error {})", what, e as u8);
            false
        }
    }
}

/// Bring the card's bus up to the stock firmware's speed, one step at a
/// time. A step that fails is taken back by starting the card again and
/// repeating the steps that worked. False only if the card could not be
/// brought back: then there is no storage and the caller must give up.
fn speed_up_card(log: &mut Log) -> bool {
    let Ok((ms, reference)) = time_card_read() else {
        let _ = writeln!(log.stamp(), "emmc: reading failed before any change");
        return sdmmc::init().is_ok();
    };
    if EMMC_TIMED_SECTORS != 0 {
        let _ = writeln!(log.stamp(), "emmc: 12 MHz, one data line: {} sectors read in {} ms", EMMC_TIMED_SECTORS, ms);
    }
    let steps: [(bool, &str, fn() -> Result<(), sdmmc::Error>); 2] =
        [(EMMC_HIGH_SPEED, "48 MHz", sdmmc::high_speed), (EMMC_FOUR_LINES, "four data lines", sdmmc::four_data_lines)];
    let mut done = 0;
    for (n, &(wanted, what, change)) in steps.iter().enumerate() {
        if !wanted {
            break;
        }
        if card_step(what, reference, change, log) {
            done = n + 1;
            continue;
        }
        // Start the card again and repeat what worked before this step.
        let _ = writeln!(log.stamp(), "emmc: taking \"{}\" back", what);
        if sdmmc::init().is_err() {
            let _ = writeln!(log.stamp(), "emmc: CARD RESTART FAILED");
            return false;
        }
        for &(_, _, earlier) in &steps[..done] {
            if earlier().is_err() {
                // Even that fails now: stay at the slow settings.
                return sdmmc::init().is_ok();
            }
        }
        break;
    }
    // What the card says about itself, which also shows that it took the
    // settings above.
    let info_read = match sdmmc::card_info() {
        Ok(info) => {
            let _ = writeln!(
                log.stamp(),
                "emmc: {} sectors ({} MB), settings revision {}, speeds {:#04x}, timing {}, bus width {}, power notice {}",
                info.sectors,
                info.sectors / 2048,
                info.revision,
                info.device_type,
                info.timing,
                info.bus_width,
                info.power_notice
            );
            true
        }
        Err(e) => {
            let _ = writeln!(log.stamp(), "emmc: extended settings could not be read (error {})", e as u8);
            false
        }
    };
    if !info_read || (EMMC_TIMED_SECTORS != 0 && !time_card_read_chunked(reference, log)) {
        // Start the card again and repeat the steps that had worked.
        let _ = writeln!(log.stamp(), "emmc: restarting the card after the failed read");
        if sdmmc::init().is_err() {
            let _ = writeln!(log.stamp(), "emmc: CARD RESTART FAILED");
            return false;
        }
        for &(_, _, step) in &steps[..done] {
            if step().is_err() {
                return sdmmc::init().is_ok();
            }
        }
    }
    true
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
