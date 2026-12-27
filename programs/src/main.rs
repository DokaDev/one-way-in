// SPDX-License-Identifier: GPL-2.0-or-later
//! The programs. All are in one binary, and a number says at the start which one it is.
#![no_std]
#![no_main]

#[allow(dead_code)]
mod agreed;
mod buffers;
mod call;
mod careless;
mod forbidden;
mod measure;
#[allow(dead_code)]
mod measured;
#[path = "../../src/numbers.rs"]
#[allow(dead_code)]
mod numbers;
mod page;
mod registers;

use core::arch::{asm, naked_asm};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use agreed::{Careless, FINISHED, Instruction, Program};
use call::Calls;
use numbers::{Error, REFUSED, Request};

/// What was in the registers at the start, but for the four with the arguments and the stack pointer.
static AT_START: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

/// The kernel sets the stack pointer as after a call.
#[unsafe(naked)]
#[unsafe(no_mangle)]
extern "C" fn _start() -> ! {
    naked_asm!(
        "mov [rip + {start}], rax",
        "mov [rip + {start} + 1 * 8], rbx",
        "mov [rip + {start} + 2 * 8], rbp",
        "mov [rip + {start} + 3 * 8], r8",
        "mov [rip + {start} + 4 * 8], r9",
        "mov [rip + {start} + 5 * 8], r10",
        "mov [rip + {start} + 6 * 8], r11",
        "mov [rip + {start} + 7 * 8], r12",
        "mov [rip + {start} + 8 * 8], r13",
        "mov [rip + {start} + 9 * 8], r14",
        "mov [rip + {start} + 10 * 8], r15",
        "jmp {begin}",
        start = sym AT_START,
        begin = sym begin,
    )
}

extern "C" fn begin(program: u64, instruction: u64, argument: u64, second: u64) -> ! {
    let calls = Calls(Instruction::from_number(instruction).expect("an instruction"));
    let result = match Program::from_number(program).expect("a program") {
        Program::Nothing => nothing(calls),
        Program::Work => work(calls, argument),
        Program::Registers => registers::all(calls, argument),
        Program::Flags => registers::flags(calls, argument),
        Program::StackPointer => registers::stack_pointer(calls, argument),
        Program::Forbidden => forbidden::act(argument, second),
        Program::ReadBuffer => buffers::read(calls, argument, second),
        Program::WriteBuffer => {
            buffers::write(calls, Request::WriteBuffer as u64, argument, second)
        }
        Program::Buffers => buffers::often(calls, argument),
        Program::Page => page::rounds(calls, argument),
        Program::Unknown => unknown(calls),
        Program::Announce => page::announce(calls),
        Program::EndInPage => page::end(calls),
        Program::Look => page::look(calls, argument),
        Program::Change => page::change(calls, argument, second),
        Program::Careless => careless::any(calls, argument),
        Program::PageGone => buffers::write(calls, Careless::PageGone as u64, argument, second),
        Program::Length => careless::length(calls, argument),
        Program::ChangeLength => careless::change_length(),
        Program::GiveUpInside => careless::give_up_inside(argument),
        Program::LastPage => careless::last_page(),
        Program::FlagsOften => registers::flags_often(calls, argument, second),
        Program::Trapped => careless::trapped(argument),
        Program::Spin => registers::spin(argument, second),
        Program::Fresh => fresh(calls),
        Program::Measure => measure::all(calls, argument, second),
    };
    calls.end(result)
}

/// All that it can look at has to be as if nobody had been there before.
fn fresh(calls: Calls) -> u64 {
    let registers = AT_START.iter().all(|register| register.load(Relaxed) == 0);
    let found = [
        !registers,
        !registers::are_vectors_new(),
        !registers::gs_starts_at_0(),
        !buffers::is_memory_new(),
        !buffers::is_kernel_buffer_new(calls),
    ];
    let wrong = found
        .iter()
        .rev()
        .fold(0, |all, one| all << 1 | u64::from(*one));
    if wrong == 0 { FINISHED } else { wrong << 8 }
}

fn nothing(calls: Calls) -> u64 {
    match calls.request(Request::Nothing, [0; 6]) {
        0 => FINISHED,
        _ => 0,
    }
}

/// All 64 bits of the number count: each one that exists, with one bit more, and some others.
fn unknown(calls: Calls) -> u64 {
    let refused = REFUSED | Error::NoSuchRequest as u64;
    let more = |request: Request| (3..64).map(move |bit| request as u64 | 1 << bit);
    let mut tried = 0;
    for number in Request::ALL
        .into_iter()
        .flat_map(more)
        .chain([7, REFUSED, u64::MAX])
    {
        if calls.number(number, [0; 6]) != refused {
            return number << 8;
        }
        tried += 1;
    }
    FINISHED | tried << 32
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
