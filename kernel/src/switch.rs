// SPDX-License-Identifier: GPL-2.0-or-later
//! Going from one stack of the kernel to another, and from a new one into a program.

use core::arch::naked_asm;

use crate::agreed::STACK_TOP;
use crate::segments;
use crate::stacks::Stack;

/// `rbx`, `rbp`, `r12` to `r15`: what a call preserves, and so all that has to be kept for code that
/// calls `switch`. Interrupts are off on both sides, and the flags are those of the kernel.
const PRESERVED: usize = 6;

/// Writes the stack pointer to `save` and goes on where another call of this function had written
/// `load`. Returns when somebody passes what `save` holds now.
///
/// # Safety
/// `load` comes from `save` of an earlier call or from `first`, and is used once. Interrupts are off.
#[unsafe(naked)]
pub unsafe extern "C" fn switch(save: *mut u64, load: u64) {
    naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov [rdi], rsp",
        "mov rsp, rsi",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    )
}

/// The words on the stack of a program that has not run yet.
const FIRST: usize = PRESERVED + 1 + 3 + 5;

/// Fills the top of a stack so that the first `switch` to it goes on in a program, at `entry` and with
/// these arguments. All other registers are 0 there, and interrupts are on.
///
/// # Safety
/// Nobody uses the stack.
pub unsafe fn first(stack: Stack, entry: u64, arguments: [u64; 3]) -> u64 {
    const INTERRUPTS: u64 = 1 << 9;
    /// Bit 1 is always set.
    const FLAGS: u64 = INTERRUPTS | 1 << 1;

    let mut words = [0; FIRST];
    words[PRESERVED] = into_program as *const () as u64;
    words[PRESERVED + 1..][..3].copy_from_slice(&arguments);
    words[PRESERVED + 4..].copy_from_slice(&[
        entry,
        u64::from(segments::PROGRAM_CODE),
        FLAGS,
        // As after a call.
        STACK_TOP - 8,
        u64::from(segments::PROGRAM_DATA),
    ]);
    let start = stack.range().end - size_of_val(&words) as u64;
    // SAFETY: the words lie inside the stack, and the caller answers for the rest.
    unsafe { (start as *mut [u64; FIRST]).write(words) };
    start
}

/// `switch` has loaded the preserved registers with 0.
#[unsafe(naked)]
extern "C" fn into_program() {
    naked_asm!(
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "xor eax, eax",
        "xor ecx, ecx",
        "xor r8d, r8d",
        "xor r9d, r9d",
        "xor r10d, r10d",
        "xor r11d, r11d",
        "iretq",
    )
}
