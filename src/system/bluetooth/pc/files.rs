//! Files between the PC and the watch, beside a firmware package: one
//! of the watch's files sent to the PC, and a small file the PC puts
//! among the firmware's own.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use super::progress;
use super::serial::{is_close_of, is_frame_confirmation, spp_send, PC_GONE, SPP_MAX_DATA};
use super::server::CHUNK_DATA;
use super::streams::Streams;
use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::logic::transfer::Transfer;
use crate::system::stay::MARK_FILE;
use crate::system::storage::{self, own_files, FileReader};

/// Data bytes per frame when sending a file (the stock firmware uses the same).
const EXPORT_FRAME: usize = 0xA000;

/// Send the file named by `what` ("<volume>:<path>") to the PC in the stock
/// export format. `buf` is scratch space. Returns the number of bytes sent.
/// Music and sounds go on meanwhile (`streams`).
/// A missing file is answered like an empty one, with just the closing word.
pub(super) async fn export_file(
    link: &mut Link,
    handle: [u8; 2],
    what: &str,
    buf: &mut [u8; CHUNK_DATA + 4],
    streams: &mut Streams<'_>,
    log: &mut Log,
) -> Result<usize, &'static str> {
    let mut reader = None;
    let mut problem = None;
    match what.split_once(':') {
        Some((volume, path)) => match volume.parse::<usize>() {
            Ok(v) if v < 4 => match storage::inspect(v) {
                Ok(partition) => match FileReader::open(partition, path) {
                    Ok(r) => reader = Some(r),
                    Err(_) => problem = Some("file not found"),
                },
                Err(_) => problem = Some("volume not readable"),
            },
            _ => problem = Some("no such volume"),
        },
        None => problem = Some("name must be <volume>:<path>"),
    }

    let mut total = 0usize;
    let mut result = Ok(());
    if let Some(reader) = reader.as_mut() {
        let mut left = reader.len() as usize;
        let whole = left;
        progress::begin_sized(Transfer::Sending, whole);
        while left > 0 && result.is_ok() {
            if progress::cancelled() {
                result = Err("ended on the watch");
                break;
            }
            let n = left.min(EXPORT_FRAME);
            // Frame: 0x40, length (u32 big-endian), data.
            buf[0] = 0x40;
            buf[1..5].copy_from_slice(&(n as u32).to_be_bytes());
            match reader.read(&mut buf[5..5 + n]) {
                Ok(got) if got == n => {}
                _ => {
                    result = Err("reading the file failed");
                    break;
                }
            }
            let mut confirmed = false;
            for piece in buf[..5 + n].chunks(SPP_MAX_DATA) {
                match spp_send(link, handle, piece, streams, log).await {
                    Ok(early) => confirmed |= early,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            if result.is_err() {
                break;
            }
            total += n;
            left -= n;
            progress::at(total, whole);
            // The PC confirms every frame with "062\r". Packets for the
            // music or a sound that come meanwhile are answered; they
            // do not count among the 40 waited through, but the wait
            // ends after 20 s.
            let mut others = 0;
            let mut gone = false;
            let begun = Instant::now();
            while !confirmed && others < 40 && begun.elapsed() < Duration::from_secs(20) {
                let (opcode, start) = match link.receive(Duration::from_millis(500)).await {
                    Some(p) if is_frame_confirmation(&p) => {
                        confirmed = true;
                        continue;
                    }
                    Some(p) if is_close_of(&p, handle) => {
                        gone = true;
                        break;
                    }
                    Some(p) => match streams.theirs(&p) {
                        Some(theirs) => theirs,
                        None => {
                            others += 1;
                            continue;
                        }
                    },
                    None => {
                        others += 1;
                        continue;
                    }
                };
                streams.take(opcode, start, link, log).await;
            }
            if !confirmed {
                result = Err(if gone { PC_GONE } else { "the PC did not confirm a frame" });
            }
        }
    }
    progress::end();
    if let Some(reader) = reader {
        reader.close();
    }
    result?;
    let _ = spp_send(link, handle, b"AT^FILE_EXPORT_OVER", streams, log).await?;
    match problem {
        Some(reason) => Err(reason),
        None => Ok(total),
    }
}

/// "AT^W301PUT=<NAME>,<hex>": write a small file into the log folder of
/// the log volume, in place of one of that name. For the few files this
/// firmware reads but does not carry (the amplifier's patch and
/// settings, see `drivers::audio`). The name is a short one of capitals
/// and digits with an extension; the content comes as hex in the same
/// packet, so 440 bytes are the most.
pub(super) fn put_small_file(put: &str, log: &mut Log) -> bool {
    let Some((name, hex)) = put.split_once(',') else {
        return false;
    };
    let named_well = name.len() <= 12
        && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.')
        && name.split_once('.').is_some_and(|(stem, ext)| (1..=8).contains(&stem.len()) && (1..=3).contains(&ext.len()) && !ext.contains('.'));
    // Not over the log, the settings or what the firmware keeps there.
    let reserved = ["RUST.LOG", "RUST.OLD", "RUST.CFG", "RUST.DAY", MARK_FILE, "PAIRS.BAK"].contains(&name);
    let mut content = [0u8; 440];
    let digits = hex.as_bytes();
    if !named_well || reserved || digits.is_empty() || digits.len() % 2 != 0 || digits.len() / 2 > content.len() {
        let _ = writeln!(log.stamp(), "put: refused (name {:?}, {} hex digits)", name, digits.len());
        return false;
    }
    let length = digits.len() / 2;
    for (byte, pair) in content.iter_mut().zip(digits.chunks_exact(2)) {
        let digit = |d: u8| (d as char).to_digit(16);
        let (Some(high), Some(low)) = (digit(pair[0]), digit(pair[1])) else {
            let _ = writeln!(log.stamp(), "put: refused, {:?} is not hex", name);
            return false;
        };
        *byte = (high << 4 | low) as u8;
    }
    let Some(partition) = storage::files() else {
        return false;
    };
    let written = own_files::replace(partition, name, &content[..length]);
    match written {
        Ok(()) => {
            let _ = writeln!(log.stamp(), "put: 3:log/{} written, {} bytes", name, length);
        }
        Err(step) => {
            let _ = writeln!(log.stamp(), "put: 3:log/{} could NOT be written (step {})", name, step);
        }
    }
    written.is_ok()
}
