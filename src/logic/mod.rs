//! Rules and formats that several layers use, since `system` and `ui`
//! may not use each other. Nothing here needs hardware: no chip, no
//! task, no global variable that changes. A rule or format with one
//! user is not here but beside that user. The PC builds and tests
//! these files as they are (`tools/host`).

pub mod action;
pub mod alert;
pub mod apps;
pub mod audio;
pub mod bluetooth;
pub mod checksum;
pub mod date_time;
pub mod days;
pub mod font;
pub mod font_data;
pub mod heart;
pub mod page;
pub mod readings;
pub mod settings;
pub mod stay;
pub mod text;
pub mod touch;
pub mod transfer;
