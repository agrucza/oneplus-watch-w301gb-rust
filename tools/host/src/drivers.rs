//! The firmware's driver files that need no hardware, used as they are.

#[path = "../../../src/drivers/touch_report.rs"]
pub mod touch_report;

/// The Apollo's messages: what is sent and what its reports hold.
#[path = "../../../src/drivers/apollo/messages/mod.rs"]
pub mod apollo_messages;

/// Under the name the firmware has it by.
pub mod apollo {
    pub use super::apollo_messages as messages;
}
