//! What the HAL does not provide for this chip, at register level. Knows the
//! STM32, nothing about the watch's other chips.

pub mod clock_tree;
pub mod dsi;
pub mod fmc;
pub mod shutdown;
pub mod reg;
pub mod rtc;
pub mod sdmmc;
pub mod stop;
pub mod wake;
