//! How the app ends when something goes wrong, and why the last boot ended.
//!
//! Without a debugger every failure must end in a reset, never in a hang.
//! Before resetting, each handler rewrites the return ticket with its own
//! report byte, so the bootloader log (`err=` in 3:log/ota.log) shows how
//! the app ended: 142 panic, 143 hard fault, 141 unexpected interrupt. A
//! watchdog reset or a power loss leaves the last regular report.
//!
//! Where the reset leads is what was booked before the fault and is left
//! as it was (`ticket::rebook`): the stock firmware, or this image again
//! once it is one a PC has reached (`services::stay`).
//!
//! The handler also keeps where it happened (`services::fault`), in the
//! last 256 bytes of the memory, which the linker leaves out and no start
//! clears (`memory.x`). The next start writes it to the log
//! (`write_last_fault`). Measured: the record of a panic was found again
//! after the bootloader had installed the image anew (its stack starts
//! at 0x20076D28, well below). A record that did not survive, as after a
//! loss of power, is taken for none.

use core::fmt;
use core::panic::PanicInfo;

use cortex_m::peripheral::SCB;
use cortex_m_rt::{exception, ExceptionFrame};

use crate::boot::ticket;
use crate::services::fault::{self, Fault};

const RCC_CSR: *mut u32 = 0x4002_1094 as *mut u32;
/// Where a fault's record is kept across the reset.
const KEPT: *mut [u8; fault::LEN] = crate::boot::kept::FAULT;

fn leave(fault: Fault) -> ! {
    // Safety: the place is outside everything the linker uses.
    unsafe { KEPT.write_volatile(fault.encode()) };
    let _ = ticket::rebook(fault.kind);
    SCB::sys_reset()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let fault = Fault::new(fault::PANIC);
    leave(match info.location() {
        Some(place) => fault.at(place.file(), place.line()),
        None => fault,
    })
}

#[exception]
unsafe fn HardFault(ef: &ExceptionFrame) -> ! {
    let mut fault = Fault::new(fault::HARD_FAULT);
    fault.pc = ef.pc();
    fault.lr = ef.lr();
    leave(fault)
}

#[exception]
unsafe fn DefaultHandler(irqn: i16) {
    let mut fault = Fault::new(fault::UNEXPECTED_INTERRUPT);
    fault.irq = irqn;
    leave(fault)
}

/// Write how the run before this one ended, if it ended in a fault: by
/// the report byte it left in the return ticket, and by the record it
/// kept in memory, which is wiped here.
pub fn write_last_fault(log: &mut crate::services::log::Log) {
    use fmt::Write;
    // Safety: see `KEPT`.
    let kept = Fault::decode(&unsafe { KEPT.read_volatile() });
    unsafe { KEPT.write_volatile([0; fault::LEN]) };
    let report = ticket::report_before();
    let name = |kind: u8| match kind {
        fault::PANIC => "a panic",
        fault::HARD_FAULT => "a hard fault",
        _ => "an unexpected interrupt",
    };
    let by_report = matches!(report, fault::UNEXPECTED_INTERRUPT | fault::PANIC | fault::HARD_FAULT);
    if kept.is_none() && !by_report {
        return;
    }
    let out = log.stamp();
    match kept {
        Some(f) => {
            let _ = write!(out, "last run: ended in {}", name(f.kind));
            let _ = match f.kind {
                fault::PANIC if f.file_len != 0 => writeln!(out, " at {}:{}", f.file(), f.line),
                fault::PANIC => writeln!(out, ", place not known"),
                fault::HARD_FAULT => writeln!(out, " at {:#010x}, called from {:#010x}", f.pc, f.lr),
                _ => writeln!(out, ", number {}", f.irq),
            };
        }
        None if by_report => {
            let _ = writeln!(out, "last run: ended in {} (by the return ticket; the record of where did not survive)", name(report));
        }
        None => {}
    }
}

/// Write why the processor was last reset, then clear the record so the
/// next boot shows only its own cause. Every reset sets "pin"; the other
/// flags say what pulled it. "pin" alone means the reset line was driven
/// from outside the processor.
pub fn write_reset_cause(out: &mut impl fmt::Write) {
    let csr = unsafe { RCC_CSR.read_volatile() };
    unsafe { RCC_CSR.write_volatile(csr | 1 << 23) }; // RMVF: clear the flags
    let _ = out.write_str("reset cause:");
    let names = [
        (31, " low-power"),
        (30, " window-watchdog"),
        (29, " watchdog"),
        (28, " software"),
        (27, " brown-out"),
        (26, " pin"),
        (25, " option-bytes"),
        (24, " firewall"),
    ];
    for (bit, name) in names {
        if csr & 1 << bit != 0 {
            let _ = out.write_str(name);
        }
    }
    let _ = writeln!(out, " (RCC_CSR={:#010x})", csr);
}
