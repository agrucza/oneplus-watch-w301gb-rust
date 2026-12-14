//! Whether a reset comes back to this firmware: the server's part in
//! it. Every start first books the return to the stock firmware; this
//! is where the booking is changed, at a start and when a PC has
//! shaken hands (see the opening comment of `server`, "Staying in
//! Rust", and `logic::stay`).

use core::fmt::Write;

use super::Server;
use crate::boot::{kept, ticket, BUILD};
use crate::log::Log;
use crate::logic::stay;
use crate::system::stay::{mark_read, mark_write, MARK_FILE};
use crate::system::storage::{self, own_files};

impl Server {
    /// Book this image again in place of the stock firmware, if the
    /// file the bootloader would install is this image. True if booked.
    pub(super) fn book_stay(&mut self, log: &mut Log) -> bool {
        // Our own first 512 bytes, as flashed.
        let own = unsafe { core::slice::from_raw_parts(0x0801_E000 as *const u8, 512) };
        if storage::file_starts_with(self.image_partition, "ota/stm32/stm32_app.bin", own) && ticket::request_install(ticket::Source::Ota, 0x8B).is_ok() {
            self.staying = true;
            // The next start books this image from its first moment.
            if kept::token().is_none_or(|token| token.build != BUILD) {
                kept::set_token(stay::Token { build: BUILD, early: 0 });
            }
            let _ = writeln!(log.stamp(), "ota: a reset now comes back to this image");
        } else {
            self.image_file_is_ours = false;
            let rebooked = self.leave_to_stock();
            let _ = writeln!(log.stamp(), "ota: image file is not this image; a reset returns to stock{}", if rebooked { "" } else { " (the booking could NOT be changed)" });
        }
        self.staying
    }

    /// Book the stock firmware in place of this image, if this image is
    /// what is booked (a start may have booked it from its first
    /// moment), and take the token away. False if the booking could not
    /// be changed.
    pub(super) fn leave_to_stock(&mut self) -> bool {
        kept::clear_token();
        self.staying = false;
        !ticket::stays() || ticket::request_install(ticket::Source::PacketA, 0x8C).is_ok()
    }

    /// At start: an image a PC has reached before books itself again
    /// without waiting for one, unless too many of its starts in a row
    /// did not settle; then it gives itself up and the watch returns to
    /// the stock firmware, which is what is booked until here
    /// (`logic::stay`).
    pub fn stay_if_reached(&mut self, log: &mut Log) {
        let Some(files) = crate::system::storage::files() else {
            return;
        };
        let _ = writeln!(log.stamp(), "ota: from its first moment this start had booked {}", if ticket::stayed_at_start() { "this image again (the token in memory was this build's)" } else { "the stock firmware (no token of this build in memory)" });
        match stay::at_start(mark_read(files), BUILD) {
            stay::Start::Unreached => {
                let rebooked = self.leave_to_stock();
                let _ = writeln!(log.stamp(), "ota: build {} has not been reached by a PC yet; a reset returns to stock until one shakes hands{}", BUILD, if rebooked { "" } else { " (the booking could NOT be changed)" });
            }
            stay::Start::Stay(mark) => {
                // The count first: a start that is not counted could
                // go round for ever.
                if !mark_write(files, mark) {
                    let rebooked = self.leave_to_stock();
                    let _ = writeln!(log.stamp(), "ota: the mark of this build could not be written; a reset returns to stock{}", if rebooked { "" } else { " (the booking could NOT be changed)" });
                    return;
                }
                self.marked = true;
                let _ = writeln!(log.stamp(), "ota: build {} was reached by a PC before; start {} in a row that has not settled yet (the stock firmware after {})", BUILD, mark.unsettled, stay::UNSETTLED_MOST);
                self.book_stay(log);
            }
            stay::Start::GiveUp => {
                let _ = storage::delete(files, own_files::DIR, MARK_FILE);
                let rebooked = self.leave_to_stock();
                let _ = writeln!(log.stamp(), "ota: {} starts of build {} in a row did not settle; it is given up, returning to stock{}", stay::UNSETTLED_MOST, BUILD, if rebooked { "" } else { " (the booking could NOT be changed)" });
                let _ = log.flush();
                if rebooked {
                    crate::hal::rtc::reset_on_the_second();
                }
            }
        }
    }

    /// Whether a reset comes back to this firmware: the bootloader is
    /// booked to install it again, which happens once a PC has been in
    /// touch since the start. Otherwise a reset goes to the stock
    /// firmware.
    pub fn staying(&self) -> bool {
        self.staying
    }
}
