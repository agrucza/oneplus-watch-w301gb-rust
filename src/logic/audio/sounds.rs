//! The watch's own sounds: the stock firmware's files on the storage
//! chip, and the numbers they go by.

/// The sounds: what the row says, and the file on the image volume.
pub const SOUNDS: [(&str, &str); 6] = [
    ("ALARM", "packetA/audio/alarm_clock.wav"),
    ("CALL", "packetA/audio/calling.wav"),
    ("MESSAGE", "packetA/audio/sms.wav"),
    ("LOW BATTERY", "packetA/audio/low_battery.wav"),
    ("CHARGING", "packetA/audio/connect_charging.wav"),
    ("TEST TONE", "packetA/audio/spkT.wav"),
];

/// The row after the sounds: record two seconds from the microphone and
/// play them back. As a number it follows the sounds'; the one after it
/// stands for playing the recording.
pub const RECORD: usize = SOUNDS.len();
pub const REPLAY: usize = RECORD + 1;

/// The sounds that tell of something, as numbers in `SOUNDS`.
pub const CALL: usize = 1;
pub const MESSAGE: usize = 2;
pub const LOW_BATTERY: usize = 3;
pub const CHARGING: usize = 4;
