//! Where the firmware stood when it stopped feeding the watchdog.
//!
//! The watchdog itself resets without a word (the independent watchdog
//! has no interrupt of its own; RM0432 ch. 41). So a second, soft one
//! looks on: the processor's system tick, about once a second, checks
//! whether the watchdog was fed since. When it was not for
//! `HUNG_AFTER_S` seconds, the tick's handler notes where the
//! processor was interrupted, in the memory a reset leaves alone
//! (`kept`); the watchdog's reset follows some seconds later, and the
//! next start writes the note to the log (`faults::write_last_fault`).
//! Fed again after all, the note is wiped.
//!
//! What this cannot see: a hang with interrupts held off, or in an
//! interrupt handler, since the tick does not get its turn then. The
//! tick stands still while the processor is stopped; nothing hangs
//! then either.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use embassy_time::Instant;

use crate::boot::{kept, watchdog};
use crate::boot::fault_record::{self, Fault};

/// Unfed for this long, the place is noted. The watchdog resets after
/// 20 s (`main`), and the task that feeds it does so every 2 s.
const HUNG_AFTER_S: u32 = 15;

const SYST_CSR: *mut u32 = 0xE000_E010 as *mut u32;
const SYST_RVR: *mut u32 = 0xE000_E014 as *mut u32;
const SYST_CVR: *mut u32 = 0xE000_E018 as *mut u32;

/// The second since start at which the watchdog was last seen fed.
static FED_AT: AtomicU32 = AtomicU32::new(0);
static NOTED: AtomicBool = AtomicBool::new(false);

/// Start the tick: the longest period it has, 2^24 counts of the
/// processor's clock divided by 8, which is 1.1 s at 120 MHz. To be
/// called once the HAL's clock runs.
pub fn start() {
    FED_AT.store(Instant::now().as_secs() as u32, Relaxed);
    unsafe {
        SYST_RVR.write_volatile(0x00FF_FFFF);
        SYST_CVR.write_volatile(0);
        // Enabled, with its interrupt; bit 2 clear: the divided clock.
        SYST_CSR.write_volatile(0b011);
    }
}

// The tick's handler, in place of the run-time's default: it hands the
// stack the processor saved its registers on to `w301_tick` (bit 2 of
// the return code says which of the two stacks that was).
core::arch::global_asm!(
    ".section .text.SysTick, \"ax\"",
    ".global SysTick",
    ".type SysTick, %function",
    ".thumb_func",
    "SysTick:",
    "tst lr, #4",
    "ite eq",
    "mrseq r0, msp",
    "mrsne r0, psp",
    "b w301_tick",
);

/// `frame`: the eight words the processor saved when the tick
/// interrupted it: r0 to r3, r12, the caller's address (lr), the
/// instruction it stood at (pc), the status word.
#[no_mangle]
unsafe extern "C" fn w301_tick(frame: *const u32) {
    let now = Instant::now().as_secs() as u32;
    if watchdog::take_fed() {
        FED_AT.store(now, Relaxed);
        if NOTED.swap(false, Relaxed) {
            // Safety: the place is outside everything the linker uses.
            unsafe { kept::HUNG.write_volatile([0; fault_record::LEN]) };
        }
        return;
    }
    let unfed = now.wrapping_sub(FED_AT.load(Relaxed));
    if unfed >= HUNG_AFTER_S && !NOTED.swap(true, Relaxed) {
        let mut note = Fault::new(fault_record::WATCHDOG);
        // Safety: the processor's own frame, on the stack it named.
        note.lr = unsafe { frame.add(5).read_volatile() };
        note.pc = unsafe { frame.add(6).read_volatile() };
        note.line = unfed;
        // Safety: as above.
        unsafe { kept::HUNG.write_volatile(note.encode()) };
    }
}
