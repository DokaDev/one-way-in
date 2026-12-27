// SPDX-License-Identifier: GPL-2.0-or-later
//! The programs. All are in one binary, and a number says at the start which one it is.
#![no_std]
#![no_main]

#[allow(dead_code)]
mod agreed;
mod buffers;
mod call;
mod forbidden;
#[path = "../../src/numbers.rs"]
#[allow(dead_code)]
mod numbers;
mod page;
mod registers;

use core::arch::asm;
use core::panic::PanicInfo;

use agreed::{FINISHED, Instruction, Program};
use call::Calls;
use numbers::Request;

/// The kernel sets the stack pointer as after a call.
#[unsafe(no_mangle)]
extern "C" fn _start(program: u64, instruction: u64, argument: u64, second: u64) -> ! {
    let calls = Calls(Instruction::from_number(instruction).expect("an instruction"));
    let result = match Program::from_number(program).expect("a program") {
        Program::Nothing => nothing(calls),
        Program::Work => work(calls, argument),
        Program::Registers => registers::all(calls, argument),
        Program::Flags => registers::flags(calls, argument),
        Program::StackPointer => registers::stack_pointer(calls, argument),
        Program::Forbidden => forbidden::act(argument, second),
        Program::ReadBuffer => buffers::read(calls, argument, second),
        Program::WriteBuffer => buffers::write(calls, argument, second),
        Program::Buffers => buffers::often(calls, argument),
        Program::Page => page::rounds(calls, argument),
    };
    calls.end(result)
}

fn nothing(calls: Calls) -> u64 {
    match calls.request(Request::Nothing, [0; 6]) {
        0 => FINISHED,
        _ => 0,
    }
}

/// The kernel does the same calculation, without the requests.
fn work(calls: Calls, steps: u64) -> u64 {
    let mut value = 0;
    for step in 0..steps {
        value = calls.request(Request::Sum, [value, value, value, value, value, step + 3]);
        if step % 64 == 0 {
            calls.request(Request::GiveUp, [0; 6]);
        }
    }
    value
}

/// In steps of the time stamp counter.
fn time() -> u64 {
    // SAFETY: reading the counter changes nothing, and programs may.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Not allowed to a program, so the kernel ends it and says where.
#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {
        // SAFETY: the kernel ends the program before the next instruction.
        unsafe { asm!("hlt", options(nomem, nostack)) };
    }
}
