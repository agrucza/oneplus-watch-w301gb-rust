//! How the app ends when something goes wrong, and why the last boot ended.
//!
//! Without a debugger every failure must end in a reset, never in a hang.
//! Before resetting, each handler rewrites the return ticket with its own
//! report byte, so the bootloader log (`err=` in 3:log/ota.log) shows how
//! the app ended: 142 panic, 143 hard fault, 141 unexpected interrupt. A
//! watchdog reset or a power loss leaves the last regular report; for
//! the watchdog's, `hang` notes where the processor stood.
//!
//! Where the reset leads is what was booked before the fault and is left
//! as it was (`ticket::rebook`): the stock firmware, or this image again
//! once it is one a PC has reached (`logic::stay`).
//!
//! The handler also keeps where it happened (`boot::fault_record`), in the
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
use crate::boot::fault_record::{self, Fault};

const RCC_CSR: *mut u32 = 0x4002_1094 as *mut u32;
/// Where a fault's record is kept across the reset.
const KEPT: *mut [u8; fault_record::LEN] = crate::boot::kept::FAULT;

fn leave(fault: Fault) -> ! {
    // Safety: the place is outside everything the linker uses.
    unsafe { KEPT.write_volatile(fault.encode()) };
    let _ = ticket::rebook(fault.kind);
    SCB::sys_reset()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let fault = Fault::new(fault_record::PANIC);
    leave(match info.location() {
        Some(place) => fault.at(place.file(), place.line()),
        None => fault,
    })
}

#[exception]
unsafe fn HardFault(ef: &ExceptionFrame) -> ! {
    let mut fault = Fault::new(fault_record::HARD_FAULT);
    fault.pc = ef.pc();
    fault.lr = ef.lr();
    leave(fault)
}

#[exception]
unsafe fn DefaultHandler(irqn: i16) {
    let mut fault = Fault::new(fault_record::UNEXPECTED_INTERRUPT);
    fault.irq = irqn;
    leave(fault)
}

/// The reset before this start was the watchdog's (`write_reset_cause`).
static BY_WATCHDOG: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Write where the run before stood when it stopped feeding the
/// watchdog (`hang`). A note that is still there says that run was
/// never fed again, whatever the reset cause reads after the
/// bootloader has had its turn; a watchdog's reset without a note is
/// said as well. The note is wiped.
fn write_last_hang(log: &mut crate::log::Log) {
    use fmt::Write;
    // Safety: the place is outside everything the linker uses.
    let note = Fault::decode(&unsafe { crate::boot::kept::HUNG.read_volatile() }).filter(|f| f.kind == fault_record::WATCHDOG);
    unsafe { crate::boot::kept::HUNG.write_volatile([0; fault_record::LEN]) };
    let by_watchdog = BY_WATCHDOG.load(core::sync::atomic::Ordering::Relaxed);
    let _ = match note {
        Some(f) => writeln!(
            log.stamp(),
            "last run: stopped feeding the watchdog; {} s after the last time the processor stood at {:#010x}, called from {:#010x} (the reset cause {} the watchdog)",
            f.line,
            f.pc,
            f.lr,
            if by_watchdog { "names" } else { "does not name" }
        ),
        None if by_watchdog => writeln!(log.stamp(), "last run: ended by the watchdog; where it stood was not noted (interrupts held off, a hang in an interrupt, or the note did not survive)"),
        None => Ok(()),
    };
}

/// Write how the run before this one ended, if it ended in a fault: by
/// the report byte it left in the return ticket, and by the record it
/// kept in memory, which is wiped here. To be called after
/// `write_reset_cause`.
pub fn write_last_fault(log: &mut crate::log::Log) {
    use fmt::Write;
    write_last_hang(log);
    // Safety: see `KEPT`.
    let kept = Fault::decode(&unsafe { KEPT.read_volatile() });
    unsafe { KEPT.write_volatile([0; fault_record::LEN]) };
    let report = ticket::report_before();
    let name = |kind: u8| match kind {
        fault_record::PANIC => "a panic",
        fault_record::HARD_FAULT => "a hard fault",
        _ => "an unexpected interrupt",
    };
    let by_report = matches!(report, fault_record::UNEXPECTED_INTERRUPT | fault_record::PANIC | fault_record::HARD_FAULT);
    if kept.is_none() && !by_report {
        return;
    }
    let out = log.stamp();
    match kept {
        Some(f) => {
            let _ = write!(out, "last run: ended in {}", name(f.kind));
            let _ = match f.kind {
                fault_record::PANIC if f.file_len != 0 => writeln!(out, " at {}:{}", f.file(), f.line),
                fault_record::PANIC => writeln!(out, ", place not known"),
                fault_record::HARD_FAULT => writeln!(out, " at {:#010x}, called from {:#010x}", f.pc, f.lr),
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
    BY_WATCHDOG.store(csr & 1 << 29 != 0, core::sync::atomic::Ordering::Relaxed);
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
