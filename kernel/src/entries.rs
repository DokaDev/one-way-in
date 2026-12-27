// SPDX-License-Identifier: GPL-2.0-or-later
//! Where programs come into the kernel with a request, and the interrupt of the timer.
//!
//! One rule for the registers on all ways: `rbx`, `rbp`, `rsp` and `r12` to `r15` are unchanged,
//! because the compiled code preserves them. The answer is in `rax`. The others hold 0.

use core::arch::naked_asm;

use crate::agreed::VECTOR;
use crate::exceptions::{set_gate_for_programs, set_handler};
use crate::memory;
use crate::requests::request;
use crate::timer::TIMER;
use crate::turns;

/// A program can set the alignment check flag, and with it `SMAP` does not bind the kernel. A gate
/// leaves the flag as it is. A CPU without `SMAP` does not have the instruction, so its places are
/// written down.
macro_rules! clear_alignment_check {
    () => {
        "771: clac
        .pushsection .clac_places, \"a\", @progbits
        .quad 771b
        .popsection"
    };
}
pub(crate) use clear_alignment_check;

/// The seventh argument of `request` lies on the stack, and the fourth in another register than the
/// program had to use: `SYSCALL` takes `rcx` for itself.
macro_rules! call_request {
    () => {
        "push rax
        mov rcx, r10
        call {request}
        add rsp, 8"
    };
}

macro_rules! clear_registers {
    () => {
        "xor ecx, ecx
        xor edx, edx
        xor esi, esi
        xor edi, edi
        xor r8d, r8d
        xor r9d, r9d
        xor r10d, r10d
        xor r11d, r11d"
    };
}

/// The CPU has changed to the stack of the program in the kernel, has pushed 5 words, and has turned
/// interrupts off. One word more, and the stack is aligned for the call.
#[unsafe(naked)]
extern "C" fn interrupt_entry() {
    naked_asm!(
        clear_alignment_check!(),
        "cld",
        "sti",
        call_request!(),
        clear_registers!(),
        "iretq",
        request = sym request,
    )
}

/// Saves what a call may change. `tick` comes back when what was cut off has its next turn. 5 and 9
/// words: aligned.
#[unsafe(naked)]
extern "C" fn timer_entry() {
    naked_asm!(
        clear_alignment_check!(),
        "cld",
        "push rax",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "call {tick}",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "iretq",
        tick = sym turns::tick,
    )
}

unsafe extern "C" {
    /// Set by link.ld. Between them are the addresses of all `clac`.
    static clac_places_start: u64;
    static clac_places_end: u64;
}

/// Before the first program, and before the first interrupt.
pub fn start(smap: bool) {
    if !smap {
        leave_out_clac();
    }
    set_handler(TIMER, timer_entry);
    set_gate_for_programs(u64::from(VECTOR), interrupt_entry);
}

/// Writes an instruction of the same length that does nothing over each of them.
fn leave_out_clac() {
    const NOTHING: [u8; 3] = [0x0f, 0x1f, 0x00];
    let mut place = &raw const clac_places_start;
    while place != &raw const clac_places_end {
        // SAFETY: the linker has put one address after the other here. Each is one of 3 bytes in the
        // code, which can be written through the direct map, and nobody executes them yet.
        unsafe {
            let address = memory::direct(memory::physical(place.read()));
            (address as *mut [u8; 3]).write_volatile(NOTHING);
            place = place.add(1);
        }
    }
}
