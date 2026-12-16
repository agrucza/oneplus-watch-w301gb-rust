//! What is exchanged when the Apollo has started.

use super::{Encoder, Fields};

// What the stock app sends when the Apollo has started. Its trigger is the
// Apollo's list of sensor chips (kind 52): the handler at 0x0806CFE8
// acknowledges it and calls 0x080AB4BC, which sends the time (kind 5), the
// STM32 firmware's version text (kind 6) and then the settings, beginning
// with the setup status (kind 140, see `setup_finished`).

/// The time: field 2 = seconds since 1970 in GMT, field 3 = time zone in
/// minutes, signed (stock sender 0x0806D594).
///
/// In the Apollo (main task, 0x4010C in its image): local time = GMT +
/// zone x 60. Its running clock is moved to that, its clock chip is set to
/// it, the zone is stored (also in its flash, item 0x21) and its daily
/// algorithms are told that the time is valid. It logs `Time set:UTC=...
/// timeZone=...` and the resulting date and time.
pub fn time(gmt_seconds: u32, zone_minutes: i16) -> Encoder {
    Encoder::new().number(2, gmt_seconds).signed(3, zone_minutes as i32)
}

/// Answer to the Apollo's question for the board revision.
///
/// After its start the Apollo sends kind 7 with field 1 = 11 and field
/// 4 = 1 ("get", from its main task near 0x3FDB8), once. The stock app answers with kind 7, field 3 = the revision
/// and field 4 = 2 (0x0805C654).
///
/// What the Apollo does with the answer (0x3F08E to 0x3F1C4, 0xFDE6): it
/// names the revision in its log (0 B280_DVT, 1 B280_PVT, 2 B281_EVT,
/// anything else B281_DVT) and stores it; its start value is -1. For
/// every value but 2 it prints its start-up banner; for 1 it also
/// reconfigures two of its pins (45, 47). The only other reader is the
/// link's pin set-up (0x54248), which gives its pin 9 a pull for revision
/// 0 only. It accepts the answer only with field 2 = 0 (0x3F036) and
/// sends nothing back. Together with its question it sends another kind
/// 7 (field 2 = 0x25, field 4 = 2): its stored battery identification.
pub fn revision_answer(revision: u8) -> Encoder {
    Encoder::new().number(3, revision as u32).number(4, 2)
}

/// True if a kind 7 message is the Apollo's question for the board
/// revision.
pub fn asks_for_revision(payload: &[u8]) -> bool {
    let field = |n: u32| Fields(payload).find(|&(tag, _)| tag == n).and_then(|(_, v)| v.as_u32()).unwrap_or(0);
    field(1) == 11 && field(4) == 1
}

/// The STM32 firmware's version text: field 1 = 1, field 2 = the text, up
/// to 47 characters (stock sender 0x0806D5E8; the stock text is
/// "CONBINE_LTAQ4002_0664_202109111518").
///
/// In the Apollo (main task, 0x3F27A in its image): it keeps the text,
/// logs it as `st version:...`, and because field 1 is 1 it answers with
/// a message of the same kind carrying field 1 = 0 and its own version
/// text.
pub fn version(text: &str) -> Encoder {
    Encoder::new().number(1, 1).text(2, text)
}

/// Tell the Apollo that the watch is past its first-time setup.
///
/// Without this the Apollo never detects the wrist, and without a wrist it
/// does not switch the heart-rate sensor on:
///
///   - The stock app sends kind 140 with the value 3 when setup is over
///     (0x08033CBC, log text "SEND OOBE status").
///   - The Apollo's handler for it (`lcAlgoOOBEStatusSet`, 0x151B2 in its
///     image) stores the value and, if it is 3, switches its capacitive
///     wear detection on (`lcAlgoOffbodySwitchCap`).
///   - Its wrist check (`lcAlgoWearWristCheckExe`) then sets the wear state
///     to 8 once both the capacitive sensor and the optical sensor see
///     skin, and `lcAlgoHeartRateEnable` does nothing unless the state is 8.
///
/// The Apollo keeps the value in its own flash.
pub fn setup_finished() -> Encoder {
    Encoder::new().number(1, 3)
}

// Settings. After the setup status the stock app sends its settings to the
// Apollo, in this order (0x08033D38): do-not-disturb (kind 122), sedentary
// reminder (125), raise-to-wake (121), heart-rate monitoring (123) with
// stress monitoring (135), kind 142, SpO2 monitoring (124) and the screen
// status (130). The first three and the last are read through on both
// sides and sent here. The Apollo keeps none of them across its restart.

/// Tell the Apollo where its own log text goes and what it contains.
///
/// Stock: the command `AT^LOGSETPARA=APOLLO=0x...` (0x0809D238 in B.70;
/// low 4 bits = level, bits 8 and up = module mask) ends in the sender
/// 0x0806D774: field 1 = 2, field 2 = level, field 3 = module mask.
///
/// In the Apollo (`lcLogEventParse`, 0x408B0 in its image): with level and
/// mask both non-zero, field 1 becomes the output mode and the level and
/// mask are stored; otherwise the mode goes back to 1. In mode 2 the log
/// text is sent to the STM32 in blocks that start with 0x7F, a type byte
/// and a length (0x1CFF6). The Apollo's start values are mode 1, level 4,
/// mask 0x001801CF. How the message gets from the Apollo's dispatcher to
/// that routine has not been read.
pub fn log_setting(to_stm32: bool, level: u8, modules: u32) -> Encoder {
    if to_stm32 {
        Encoder::new().number(1, 2).number(2, level as u32).number(3, modules)
    } else {
        Encoder::new()
    }
}
