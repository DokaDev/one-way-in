// SPDX-License-Identifier: GPL-2.0-or-later
//! Registers of the CPU, interrupts on and off, and data that needs them off.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count, _rdtsc};
use core::cell::{RefCell, RefMut};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const INTERRUPTS: u64 = 1 << 9;

fn flags() -> u64 {
    let flags: u64;
    // SAFETY: only reads the flags. No `nomem`: what needs interrupts off stays behind this.
    unsafe { asm!("pushfq", "pop {}", out(reg) flags, options(preserves_flags)) };
    flags
}

fn interrupts_are_on() -> bool {
    flags() & INTERRUPTS != 0
}

const DIRECTION: u64 = 1 << 10;
const LEVEL: u64 = 0b11 << 12;
const NESTED_TASK: u64 = 1 << 14;
const ALIGNMENT_CHECK: u64 = 1 << 18;

/// The flags of a program that the kernel must not run with. Without `SMAP` there is no `clac`, and the
/// alignment check flag means nothing in the kernel.
static NOT_IN_KERNEL: AtomicU64 = AtomicU64::new(DIRECTION | LEVEL | NESTED_TASK);

pub fn not_in_kernel() -> u64 {
    NOT_IN_KERNEL.load(Relaxed)
}

/// In a handler: what a program can have set must be cleared by now.
#[track_caller]
pub fn check_flags() {
    assert!(
        flags() & not_in_kernel() == 0,
        "flags of a program in the kernel"
    );
}

/// Turns interrupts off for as long as the result lives, then on again if they were on.
#[must_use = "interrupts go on again when this is dropped"]
pub struct InterruptsOff {
    were_on: bool,
}

impl InterruptsOff {
    pub fn new() -> Self {
        let were_on = interrupts_are_on();
        // SAFETY: with interrupts off nothing happens that could not happen with them on.
        unsafe { asm!("cli", options(nostack, preserves_flags)) };
        InterruptsOff { were_on }
    }
}

impl Drop for InterruptsOff {
    fn drop(&mut self) {
        if self.were_on {
            // SAFETY: they were on before, and all handlers are in place since then.
            unsafe { asm!("sti", options(nostack, preserves_flags)) };
        }
    }
}

/// Data that the interrupt of the timer uses too. There is one CPU, so with interrupts off nobody else
/// gets at it.
pub struct Shared<T>(RefCell<T>);

// SAFETY: `borrow` checks that interrupts are off, and there is one CPU. A borrow that is kept
// too long is found by the RefCell.
unsafe impl<T: Send> Sync for Shared<T> {}

impl<T> Shared<T> {
    pub const fn new(value: T) -> Self {
        Shared(RefCell::new(value))
    }

    #[track_caller]
    pub fn borrow(&self) -> RefMut<'_, T> {
        assert!(!interrupts_are_on(), "shared data with interrupts on");
        self.0.borrow_mut()
    }
}

/// The time, in steps of the time stamp counter.
pub fn now() -> u64 {
    // SAFETY: every x86_64 CPU has the counter, and CR4.TSD does not bind the kernel.
    unsafe { _rdtsc() }
}

/// Physical address of the highest page table, with the bits below 12.
pub fn page_tables() -> u64 {
    let cr3: u64;
    // SAFETY: reading cr3 changes nothing.
    unsafe { asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags)) };
    cr3
}

/// Removes all translations too: there are no global pages.
///
/// # Safety
/// The tables map the upper half as the ones in use do.
pub unsafe fn set_page_tables(cr3: u64) {
    // SAFETY: the caller answers for the tables.
    unsafe { asm!("mov cr3, {}", in(reg) cr3, options(nostack, preserves_flags)) };
}

/// Whether QEMU runs without KVM, so that the CPU is a program.
pub fn is_emulated() -> bool {
    /// This is a virtual machine, and the leaf below names it.
    const HYPERVISOR: u32 = 1 << 31;
    let name = __cpuid(0x4000_0000);
    let name = [name.ebx, name.ecx, name.edx].map(u32::to_le_bytes);
    __cpuid(1).ecx & HYPERVISOR != 0 && name.as_flattened() == b"TCGTCGTCGTCG"
}

/// Whether `SYSRET` to an address that is not canonical ends in the program. With the other vendor the
/// exception comes in the kernel, on the stack pointer of the program.
pub fn is_amd() -> bool {
    let name = __cpuid(0);
    let name = [name.ebx, name.edx, name.ecx].map(u32::to_le_bytes);
    name.as_flattened() == b"AuthenticAMD"
}

/// Which of the protections against programs, and against mistakes of the kernel with them, are on.
#[derive(Clone, Copy)]
pub struct Protections {
    /// The kernel cannot execute what belongs to a program.
    pub smep: bool,
    /// The kernel cannot use what belongs to a program, unless it sets the alignment check flag.
    pub smap: bool,
    /// Programs cannot ask where the tables of the CPU are.
    pub umip: bool,
}

/// Turns on those that the CPU has.
pub fn protect() -> Protections {
    const UMIP: u64 = 1 << 11;
    const SMEP: u64 = 1 << 20;
    const SMAP: u64 = 1 << 21;
    /// In `CR0`: the alignment check flag of a program counts. The loader does not say what it is.
    const ALIGNMENT_MASK: u64 = 1 << 18;

    let features = if __cpuid(0).eax >= 7 {
        __cpuid_count(7, 0)
    } else {
        // Without the leaf the CPU has none of them.
        return Protections {
            smep: false,
            smap: false,
            umip: false,
        };
    };
    let protections = Protections {
        smep: features.ebx & 1 << 7 != 0,
        smap: features.ebx & 1 << 20 != 0,
        umip: features.ecx & 1 << 2 != 0,
    };
    if protections.smap {
        NOT_IN_KERNEL.fetch_or(ALIGNMENT_CHECK, Relaxed);
    }
    let mut on = 0;
    for (has, bit) in [
        (protections.smep, SMEP),
        (protections.smap, SMAP),
        (protections.umip, UMIP),
    ] {
        on |= if has { bit } else { 0 };
    }
    // SAFETY: the CPU has what is turned on, and no page is open to programs yet, so nothing that the
    // kernel does now is stopped by it.
    unsafe {
        asm!(
            "mov {word}, cr4",
            "or {word}, {on}",
            "mov cr4, {word}",
            "mov {word}, cr0",
            "and {word}, {mask}",
            "mov cr0, {word}",
            word = out(reg) _,
            on = in(reg) on,
            mask = in(reg) !ALIGNMENT_MASK,
            options(nostack),
        );
    }
    protections
}
