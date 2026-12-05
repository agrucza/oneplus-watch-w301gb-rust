//! Rules and formats that need no hardware: no chip, no task, no global
//! variable that changes. Every layer may use what is here, and the PC
//! builds and tests it as it is (`tools/host`).

pub mod alert;
pub mod apps;
pub mod brightness;
pub mod call;
pub mod clock_file;
pub mod crc8;
pub mod damage;
pub mod days;
pub mod fault;
pub mod font;
pub mod font_data;
pub mod heart;
pub mod inquiry;
pub mod pair_table;
pub mod phone_file;
pub mod playlist;
pub mod settings;
pub mod sounds;
pub mod stay;
pub mod transfer;
pub mod wav;
