//! The PC's side, over the Bluetooth chip's serial port: its commands
//! (`server`: a new firmware, files to and from the watch, music, the
//! time, the way back to the stock firmware), the package a firmware
//! comes in (`package`), and what of all that is going on right now,
//! for the page that shows it and takes the wearer's yes or no
//! (`progress`).

pub mod package;
pub mod progress;
pub mod server;
