//! What the firmware does with the drivers.

pub mod bluetooth;
pub mod brightness;
pub mod call;
pub mod runtime;
pub mod days;
pub mod calls;
pub mod canvas;
pub mod clock;
pub mod damage;
pub mod factory;
pub mod fault;
pub mod font;
pub mod font_data;
pub mod gestures;
pub mod heart;
pub mod log;
pub mod pair_table;
pub mod inquiry;
pub mod music;
pub mod pairing;
pub mod playlist;
pub mod search;
pub mod stay;
pub mod progress;
#[allow(dead_code)] // some read helpers have no caller at the moment
pub mod storage;
pub mod tone;
pub mod turn;
pub mod update;
pub mod wav;
