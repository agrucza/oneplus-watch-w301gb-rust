//! The last 256 bytes of the memory, which the linker leaves out and no
//! start clears (`memory.x`): what is to be known at the next start
//! before the storage chip is up. Measured: a record put here before a
//! reset is found again after the bootloader has installed the image
//! anew. A loss of power wipes it.
//!
//! - The first 64 bytes: a fault's record (`faults`).
//! - The next 16: the token that this build stays (`services::stay`).
//! - From byte 128, 64 bytes: where the firmware stood when it stopped
//!   feeding the watchdog (`hang`), in the form of a fault's record.

use crate::services::stay::{Token, TOKEN_LEN};

const START: usize = 0x2009_FF00;
pub const FAULT: *mut [u8; crate::services::fault::LEN] = START as *mut _;
const TOKEN: *mut [u8; TOKEN_LEN] = (START + 0x40) as *mut _;
pub const HUNG: *mut [u8; crate::services::fault::LEN] = (START + 0x80) as *mut _;

/// The token as it stands, if there is one.
pub fn token() -> Option<Token> {
    // Safety: the place is outside everything the linker uses.
    Token::decode(&unsafe { TOKEN.read_volatile() })
}

pub fn set_token(token: Token) {
    // Safety: as above.
    unsafe { TOKEN.write_volatile(token.encode()) };
}

/// No token: the next start books the stock firmware until the storage
/// chip is up, as a build no PC has reached does.
pub fn clear_token() {
    // Safety: as above.
    unsafe { TOKEN.write_volatile([0; TOKEN_LEN]) };
}

/// This start has settled: the token's count begins again.
pub fn settle_token() {
    if let Some(token) = token() {
        set_token(Token { early: 0, ..token });
    }
}
