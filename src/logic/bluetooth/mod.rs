//! Bluetooth's rules and formats, without the chip: what a phone
//! call's packets mean, what a search finds, the table of paired
//! devices, the file that names the phone, and when the phone is
//! asked for its connection again.

pub mod call;
pub mod inquiry;
pub mod pair_table;
pub mod phone_file;
pub mod reconnect;
