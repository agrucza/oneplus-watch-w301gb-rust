//! The firmware's own source files, used as they are.

#[path = "../../../src/system/battery_life.rs"]
pub mod battery_life;
#[path = "../../../src/system/clock_file.rs"]
pub mod clock_file;
#[path = "../../../src/system/input/bindings.rs"]
pub mod input_bindings;
#[path = "../../../src/system/input/presses.rs"]
pub mod input_presses;

#[path = "../../../src/system/bluetooth/playlist.rs"]
pub mod bluetooth_playlist;
#[path = "../../../src/system/bluetooth/music/frames.rs"]
pub mod bluetooth_music_frames;
#[path = "../../../src/system/bluetooth/reconnect/rule.rs"]
pub mod bluetooth_reconnect_rule;
#[path = "../../../src/system/bluetooth/reconnect/phone_file.rs"]
pub mod bluetooth_reconnect_phone_file;

/// Under the names the firmware has them by.
pub mod input {
    pub use super::input_bindings as bindings;
    pub use super::input_presses as presses;
}
pub mod bluetooth {
    pub use super::bluetooth_playlist as playlist;
    pub mod music {
        pub use super::super::bluetooth_music_frames as frames;
    }
    pub mod reconnect {
        pub use super::super::bluetooth_reconnect_phone_file as phone_file;
        pub use super::super::bluetooth_reconnect_rule as rule;
    }
}
