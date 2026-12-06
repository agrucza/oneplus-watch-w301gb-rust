//! Bluetooth's rules and formats, without the chip: what a phone
//! call's packets mean, what a search finds, and the table of paired
//! devices. Both `system` and `ui` use them.

pub mod call;
pub mod inquiry;
pub mod pair_table;
