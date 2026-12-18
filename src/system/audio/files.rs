//! The files codec and amplifier are set up with.
//!
//! The codec's came with the watch and lie on the image volume. The
//! amplifier's patch and settings are not in this firmware either. They
//! are files on the log volume, as the maker's Linux driver loads its
//! `aw8896_fw_d.bin`, `aw8896_fw_e.bin` and `aw8896_cfg.bin`: here
//! `LOG/AW8896FD.BIN` or `LOG/AW8896FE.BIN` (by the ROM version) and
//! `LOG/AW8896CF.BIN`, and `LOG/AW8896CV.BIN` for calls. They are cut
//! from the watch's own stock app and put there once with
//! `tools/ota.sh amplifier`. Without them nothing is played.

use core::fmt::Write;

use crate::boot::watchdog;
use crate::drivers::codec::Codec;
use crate::log::Log;
use crate::system::storage::{self, Partition};

/// The codec's settings for playing at 48 kHz and at 44.1 kHz, on the
/// image volume. They differ in the clock's numbers and nothing else.
pub(super) const CODEC_FILES: [(u32, &str); 2] = [(48_000, "packetA/codec/adsp_for_playback_48.bin"), (44_100, "packetA/codec/adsp_for_playback_441.bin")];
/// The amplifier's files on the log volume (see the top of this file).
pub(super) const PATCH_FILES: [&str; 2] = ["LOG/AW8896FD.BIN", "LOG/AW8896FE.BIN"];
pub(super) const SETTINGS_FILE: &str = "LOG/AW8896CF.BIN";
/// The amplifier's settings for a phone call: the stock app has a block
/// of its own for that (0x080D8E9E), 13 of its 62 words different.
pub(super) const VOICE_SETTINGS_FILE: &str = "LOG/AW8896CV.BIN";
/// The codec's files for a phone call (0x080BDCB2): its settings for a
/// call's sound at 8 kHz and at 16 kHz, the program for its signal
/// processor (echo and noise), and that program's parameters.
pub(super) const VOICE_FILES: [&str; 2] = ["packetA/codec/adsp_for_voice_config.bin", "packetA/codec/adsp_for_voice_config_16k.bin"];
pub(super) const VOICE_PROGRAM: &str = "packetA/codec/adsp_for_voice_algo.bin";
pub(super) const VOICE_PARAMETERS: &str = "packetA/codec/adsp_for_voice_parm.bin";

/// Read a whole small file. `None` if it is not there, empty, or longer
/// than `into`.
pub(super) fn read_file<'a>(volume: Partition, path: &str, into: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut reader = storage::FileReader::open(volume, path).ok()?;
    let length = reader.len() as usize;
    let read = if length == 0 || length > into.len() { None } else { reader.read(&mut into[..length]).ok() };
    reader.close();
    (read == Some(length)).then(|| &into[..length])
}

/// Write a file of codec settings: a length, then pairs of address and
/// value (0x080BDA28). `input` is the microphone's gain where another
/// than the file's is wanted. None if the file could not be read (said
/// in the log), else whether the codec took every write.
pub(super) async fn codec_settings(codec: &mut Codec, image: Partition, path: &str, input: Option<u32>, log: &mut Log) -> Option<bool> {
    let Ok(mut reader) = storage::FileReader::open(image, path) else {
        let _ = writeln!(log.stamp(), "sound: {} could not be read", path);
        return None;
    };
    let length = reader.len() as usize;
    let mut head = [0u8; 4];
    let read = reader.read(&mut head) == Ok(4);
    let said = u32::from_be_bytes(head) as usize;
    if !read || length < 12 || said + 4 != length || said % 8 != 0 {
        reader.close();
        let _ = writeln!(log.stamp(), "sound: {} is {} bytes and says {}: not the file that was read", path, length, said);
        return None;
    }
    let mut taken = true;
    let mut buffer = [0u8; 512];
    let mut left = said;
    while left > 0 {
        let piece = left.min(buffer.len());
        if reader.read(&mut buffer[..piece]) != Ok(piece) {
            reader.close();
            let _ = writeln!(log.stamp(), "sound: {} could not be read to its end", path);
            return None;
        }
        taken &= codec.settings(&buffer[..piece], input).await;
        left -= piece;
        watchdog::feed();
    }
    reader.close();
    Some(taken)
}

/// Write a program for the codec's signal processor: a length, then
/// blocks of an address, a byte count and that many bytes, each block
/// written in one go from its address on (0x080BDAC8, 0x080BD96E).
/// False if the file could not be read or the codec did not take it.
pub(super) fn codec_program(codec: &mut Codec, image: Partition, path: &str, log: &mut Log) -> bool {
    let Ok(mut reader) = storage::FileReader::open(image, path) else {
        let _ = writeln!(log.stamp(), "sound: {} could not be read", path);
        return false;
    };
    let length = reader.len() as usize;
    let mut head = [0u8; 8];
    let read = reader.read(&mut head[..4]) == Ok(4);
    let said = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let mut whole = read && said + 4 == length;
    let (mut left, mut blocks, mut taken) = (said, 0u32, true);
    let mut buffer = [0u8; 512];
    while whole && left >= 8 {
        whole = reader.read(&mut head) == Ok(8);
        let address = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let mut count = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
        left -= 8;
        if !whole || count > left {
            whole = false;
            break;
        }
        left -= count;
        taken &= codec.open_block(address);
        while count > 0 {
            let piece = count.min(buffer.len());
            if reader.read(&mut buffer[..piece]) != Ok(piece) {
                whole = false;
                break;
            }
            taken &= codec.block_bytes(&buffer[..piece]);
            count -= piece;
        }
        codec.close_block();
        blocks += 1;
        watchdog::feed();
    }
    reader.close();
    let _ = writeln!(log.stamp(), "sound: {}: {} bytes in {} blocks, {}{}", path, said - left, blocks, if taken { "taken" } else { "NOT all taken" }, if whole { "" } else { "; the file is NOT whole" });
    whole && taken
}
