//! What the firmware does with the drivers.

pub mod bluetooth;
pub mod runtime;
pub mod calls;
pub mod clock;
pub mod factory;
pub mod gestures;
pub mod music;
pub mod pairing;
pub mod search;
pub mod progress;
#[allow(dead_code)] // some read helpers have no caller at the moment
pub mod storage;
pub mod tone;
pub mod turn;
pub mod update;
