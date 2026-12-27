// SPDX-License-Identifier: GPL-2.0-or-later
//! The programs. All are in one binary, and a number says at the start which one it is.
#![no_std]
#![no_main]

#[allow(dead_code)]
mod agreed;
mod call;
#[path = "../../src/numbers.rs"]
#[allow(dead_code)]
mod numbers;

use core::arch::asm;
use core::panic::PanicInfo;

use agreed::{FINISHED, Instruction, Program};
use call::Calls;
use numbers::Request;

/// The kernel sets the stack pointer as after a call.
#[unsafe(no_mangle)]
extern "C" fn _start(program: u64, instruction: u64, _argument: u64) -> ! {
    let calls = Calls(Instruction::from_number(instruction).expect("an instruction"));
    let result = match Program::from_number(program).expect("a program") {
        Program::Nothing => nothing(calls),
    };
    calls.end(result)
}

fn nothing(calls: Calls) -> u64 {
    match calls.request(Request::Nothing, [0; 6]) {
        0 => FINISHED,
        _ => 0,
    }
}

/// Not allowed to a program, so the kernel ends it and says where.
#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {
        // SAFETY: the kernel ends the program before the next instruction.
        unsafe { asm!("hlt", options(nomem, nostack)) };
    }
}
