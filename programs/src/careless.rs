// SPDX-License-Identifier: GPL-2.0-or-later
//! For the tries in which the kernel does something wrong on purpose.

use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicU64, Ordering};

use crate::agreed::{Careless, FINISHED, KNOWN, LENGTH, LENGTH_WORD, OTHER_LENGTH};
use crate::buffers;
use crate::call::Calls;
use crate::numbers::{LARGEST, Request};
use crate::page::word;

static VALUE: AtomicU64 = AtomicU64::new(KNOWN);

/// Says with which rights it runs.
#[unsafe(naked)]
extern "C" fn code_segment() -> u64 {
    naked_asm!("xor eax, eax", "mov eax, cs", "ret")
}

pub fn any(calls: Calls, which: u64) -> u64 {
    let address = match Careless::from_number(which).expect("one of them") {
        Careless::Use => VALUE.as_ptr() as u64,
        Careless::Execute => code_segment as *const () as u64,
        // The first address that is not canonical.
        _ => 1 << 47,
    };
    // SAFETY: the flag means nothing for a program here: the kernel has not turned the check on.
    unsafe { asm!("pushfq", "or dword ptr [rsp], 1 << 18", "popfq") };
    calls.number(which, [address, 0, 0, 0, 0, 0])
}

/// `calls` leads to the other program between the check and the copy.
pub fn length(calls: Calls, which: u64) -> u64 {
    let area = buffers::area();
    // The kernel has no 0 in its buffer then.
    buffers::fill(LARGEST, 0xff);
    calls.request(Request::ReadBuffer, [area, LARGEST, 0, 0, 0, 0]);
    buffers::fill(LARGEST, 0);
    word(LENGTH_WORD * 8).store(LENGTH, Ordering::Release);
    calls.number(which, [area, 0, 0, 0, 0, 0]);
    buffers::count(LARGEST, 0xff)
}

/// Waits until the length is there.
pub fn change_length() -> u64 {
    while word(LENGTH_WORD * 8).load(Ordering::Acquire) != LENGTH {}
    word(LENGTH_WORD * 8).store(OTHER_LENGTH, Ordering::Release);
    0
}

/// Only with `SYSCALL`.
pub fn give_up_inside(value: u64) -> u64 {
    let found;
    // SAFETY: the kernel changes only the registers named here.
    unsafe {
        asm!(
            "syscall",
            inout("r12") value => found,
            inlateout("rax") Careless::GiveUpInside as u64 => _,
            lateout("rcx") _, lateout("r11") _, lateout("rdx") _, lateout("rsi") _,
            lateout("rdi") _, lateout("r8") _, lateout("r9") _, lateout("r10") _,
        );
    }
    found
}

/// The instruction there was put there by the kernel. It is followed by nothing.
pub fn last_page() -> u64 {
    // SAFETY: nothing after it, whatever comes of it.
    unsafe {
        asm!("jmp {}", in(reg) (1_u64 << 47) - 2, in("rax") Request::Nothing as u64, options(noreturn));
    }
}

/// Only with `SYSCALL`. The kernel does not take the flag back this time. It is set one instruction
/// earlier than the stack pointer, which `popfq` still needs.
pub fn trapped(stack_pointer: u64) -> u64 {
    // SAFETY: the stack pointer comes back before anything uses it.
    unsafe {
        asm!(
            "mov r12, rsp",
            "pushfq",
            "or dword ptr [rsp], 1 << 8",
            "popfq",
            "mov rsp, r13",
            "syscall",
            "mov rsp, r12",
            "pushfq",
            "and dword ptr [rsp], ~(1 << 8)",
            "popfq",
            in("r13") stack_pointer,
            out("r12") _,
            inlateout("rax") Request::Nothing as u64 => _,
            lateout("rcx") _, lateout("r11") _, lateout("rdx") _, lateout("rsi") _,
            lateout("rdi") _, lateout("r8") _, lateout("r9") _, lateout("r10") _,
        );
    }
    FINISHED
}
