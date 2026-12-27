// SPDX-License-Identifier: GPL-2.0-or-later
//! Halting, and the time stamp counter.

use core::arch::asm;
use core::arch::x86_64::_rdtsc;

/// Turns them on with the next instruction, halts until one has been handled, and turns them off again.
/// `sti` holds interrupts back for one instruction. So one that has been waiting ends the halt, and
/// none can come between the two.
pub fn halt_until_interrupt() {
    // SAFETY: the callers have interrupts off, and all handlers are in place.
    unsafe { asm!("sti", "hlt", "cli", options(nostack)) };
}

/// The time, in steps of the time stamp counter.
pub fn now() -> u64 {
    // SAFETY: every x86_64 CPU has the counter, and CR4.TSD does not bind the kernel.
    unsafe { _rdtsc() }
}
