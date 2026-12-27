// SPDX-License-Identifier: GPL-2.0-or-later
//! Times what a program can do, as the kernel asks for it. The times are kept until the end: nothing is
//! said between two tries.

use core::arch::x86_64::__cpuid;
use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering, Ordering::Relaxed};

use crate::agreed::{ASK, Instruction, VECTOR};
use crate::call::Calls;
use crate::measured::{
    BEFORE, Job, PAGES_TOGETHER, TELL, TOGETHER, TRIES, Tell, Timed, Work, time, time_stamp,
};
use crate::numbers::ring::{ANSWER, ANSWERED, ASKED, FIRST_ARGUMENT};
use crate::numbers::{Error, REFUSED, Request};
use crate::page;

static TIMES: [AtomicU64; TRIES] = [const { AtomicU64::new(0) }; TRIES];

/// Arguments for the request for nothing. The one for a sum would not answer with 0.
const FOR_NOTHING: [u64; 6] = [1, 0, 0, 0, 0, 0];

/// The same loop for each instruction, so that the choice between them is not in it.
macro_rules! for_each_instruction {
    ($calls:expr, |$same:ident| $body:expr) => {
        match $calls.0 {
            Instruction::Interrupt => for_each_instruction!(Interrupt, $same, $body),
            Instruction::Syscall => for_each_instruction!(Syscall, $same, $body),
            Instruction::Gate => for_each_instruction!(Gate, $same, $body),
            Instruction::Undefined => for_each_instruction!(Undefined, $same, $body),
            Instruction::Access => for_each_instruction!(Access, $same, $body),
        }
    };
    ($instruction:ident, $same:ident, $body:expr) => {{
        let $same = Calls(Instruction::$instruction);
        $body
    }};
}

/// Sets the registers as for a request for nothing, and expects that all may have changed that can
/// change then. Returns `rax`.
macro_rules! instead_of_a_request {
    ($code:literal $(, $name:ident = $value:path)?) => {{
        let answer: u64;
        // SAFETY: code of this program that changes no other registers.
        unsafe {
            asm!(
                $code,
                $($name = sym $value,)?
                inlateout("rax") Request::Nothing as u64 => answer,
                inlateout("rdi") 0_u64 => _,
                inlateout("rsi") 0_u64 => _,
                inlateout("rdx") 0_u64 => _,
                inlateout("r10") 0_u64 => _,
                inlateout("r8") 0_u64 => _,
                inlateout("r9") 0_u64 => _,
                lateout("rcx") _,
                lateout("r11") _,
            );
        }
        answer
    }};
}

/// `second` is an address, or the number of the program in its row.
pub fn all(calls: Calls, job: u64, second: u64) -> ! {
    let job = Job::from_word(job).expect("something to measure");
    tell(Tell::Begin, 0, 0);
    if matches!(job.work, Work::Read | Work::RequestAndRead) {
        for page in 0..job.size as usize {
            let line = page % 64;
            Together(page * 512 + line * 8).of_all().store(1, Relaxed);
        }
    }
    match job.work {
        Work::Empty => say(job, time(job, &TIMES, || 0)),
        Work::Cpuid => {
            let cpuid = || {
                __cpuid(0);
                0
            };
            say(job, time(job, &TIMES, cpuid));
        }
        Work::Loop => say(job, time(job, &TIMES, || instead_of_a_request!(""))),
        Work::Call => {
            // Only the function sets `rax` to 1.
            let call = || instead_of_a_request!("call {one}", one = one) ^ 1;
            say(job, time(job, &TIMES, call));
        }
        Work::Chain => {
            let chain = || {
                let mut number = 1_u64;
                // SAFETY: only computes.
                unsafe {
                    asm!(
                        ".rept 200",
                        "imul {number}, {number}",
                        ".endr",
                        number = inout(reg) number,
                        options(nomem, nostack),
                    );
                }
                number ^ 1
            };
            say(job, time(job, &TIMES, chain));
        }
        Work::Access => say(job, time(job, &TIMES, || access(second))),
        Work::Read => say(job, time(job, &TIMES, || read(job.size) ^ job.size)),
        Work::Request => {
            for_each_instruction!(calls, |calls| {
                let nothing = || calls.request(Request::Nothing, FOR_NOTHING);
                say(job, time(job, &TIMES, nothing));
            });
            registers(calls);
        }
        Work::RequestAndRead => for_each_instruction!(calls, |calls| {
            let both = || calls.request(Request::Nothing, FOR_NOTHING) | read(job.size) ^ job.size;
            say(job, time(job, &TIMES, both));
        }),
        Work::Page => for_each_instruction!(calls, |calls| {
            let mut asked = 0;
            let mut timed = time(job, &TIMES, || in_page(calls, &mut asked, job.size));
            // The last ones are still there, each with its number.
            for request in asked - job.size..asked {
                let argument = page::word(page::place(request) + FIRST_ARGUMENT);
                timed.wrong |= argument.load(Relaxed) ^ request;
            }
            say(job, timed);
        }),
        Work::GiveUp => {
            for_each_instruction!(calls, |calls| {
                let give_up = || calls.request(Request::GiveUp, [0; 6]);
                say(job, time(job, &TIMES, give_up));
            });
            THROUGH.of_all().store(1, Relaxed);
        }
        Work::Partner => {
            let (mut count, mut wrong) = (0, 0);
            for_each_instruction!(calls, |calls| {
                while THROUGH.of_all().load(Relaxed) == 0 {
                    wrong |= calls.request(Request::GiveUp, [0; 6]);
                    count += 1;
                }
            });
            tell(Tell::Partner, count, wrong);
        }
        Work::ReadBuffer | Work::WriteBuffer | Work::Refused => {
            let (request, answer) = match job.work {
                Work::ReadBuffer => (Request::ReadBuffer, job.size),
                Work::WriteBuffer => (Request::WriteBuffer, job.size),
                _ => (Request::ReadBuffer, REFUSED | Error::Missing as u64),
            };
            // Before the first copy the two buffers are not the same.
            const IN_KERNEL: u8 = 1;
            const HERE: u8 = 2;
            let buffer = [second, job.size, 0, 0, 0, 0];
            if job.work != Work::Refused {
                fill(second, job.size, IN_KERNEL);
                calls.request(Request::ReadBuffer, buffer);
                fill(second, job.size, HERE);
            }
            for_each_instruction!(calls, |calls| {
                let copy = || calls.request(request, [second, job.size, 0, 0, 0, 0]) ^ answer;
                let mut timed = time(job, &TIMES, copy);
                if job.work != Work::Refused {
                    // Now both hold what was read or written.
                    let first = if job.work == Work::ReadBuffer {
                        HERE
                    } else {
                        IN_KERNEL
                    };
                    timed.wrong |= wrong_bytes(second, job.size, first);
                    timed.wrong |= calls.request(Request::WriteBuffer, buffer) ^ job.size;
                    timed.wrong |= wrong_bytes(second, job.size, first);
                }
                say(job, timed);
            });
        }
        Work::GiveUpOnce => for_each_instruction!(calls, |calls| give_up_once(calls, job, second)),
    }
    tell(Tell::Finished, 0, 0);
    unreachable!("the kernel came back from the end")
}

/// A word of the memory that all programs of the row have.
struct Together(usize);

const THROUGH: Together = Together(0);
const START: Together = Together(1);
const COUNT: Together = Together(2);
const WRONG: Together = Together(3);
/// The first of them.
const TIMES_TOGETHER: Together = Together(512);

impl Together {
    fn of_all(self) -> &'static AtomicU64 {
        assert!(self.0 < PAGES_TOGETHER * 512, "a word of these pages");
        // SAFETY: the kernel has mapped the pages before the program goes on behind `Tell::Begin`, and
        // all programs use only atomic words of them.
        unsafe { &*(TOGETHER as *const AtomicU64).add(self.0) }
    }
}

/// Each program starts the clock before it gives up the CPU, and stops the one that the program before
/// it has started.
#[inline(always)]
fn give_up_once(calls: Calls, job: Job, number: u64) {
    let wanted = job.warm() + job.tries;
    let start = time_stamp();
    loop {
        START.of_all().store(time_stamp(), Relaxed);
        let answer = calls.request(Request::GiveUp, [0; 6]);
        let time = time_stamp() - START.of_all().load(Relaxed);
        let count = COUNT.of_all().load(Relaxed);
        if count >= wanted {
            break;
        }
        WRONG.of_all().fetch_or(answer, Relaxed);
        if let Some(number) = count.checked_sub(job.warm()) {
            let place = Together(TIMES_TOGETHER.0 + number as usize);
            place.of_all().store(time, Relaxed);
        }
        COUNT.of_all().store(count + 1, Relaxed);
    }
    if number > 0 {
        return;
    }
    let total = (time_stamp() - start) * job.tries / wanted;
    for number in 0..job.tries {
        let time = Together(TIMES_TOGETHER.0 + number as usize).of_all();
        tell(Tell::Time, number, time.load(Relaxed));
    }
    tell(Tell::Total, total, 0);
    let done = COUNT.of_all().load(Relaxed);
    tell(Tell::Done, done, WRONG.of_all().load(Relaxed));
}

/// The bytes from this address on, each with what it is to hold. With another `first` all are others.
fn bytes(address: u64, length: u64, first: u8) -> impl Iterator<Item = (&'static AtomicU8, u8)> {
    (0..length).map(move |offset| {
        // SAFETY: the kernel has mapped the buffer for this row, and nobody else uses it now.
        let byte = unsafe { AtomicU8::from_ptr((address + offset) as *mut u8) };
        (byte, first + (offset % 251) as u8)
    })
}

fn fill(address: u64, length: u64, first: u8) {
    bytes(address, length, first).for_each(|(byte, value)| byte.store(value, Relaxed));
}

fn wrong_bytes(address: u64, length: u64, first: u8) -> u64 {
    bytes(address, length, first).fold(0, |wrong, (byte, value)| {
        wrong | u64::from(byte.load(Relaxed) ^ value)
    })
}

/// Puts so many requests into the shared page, lets the kernel look, and reads the answers.
#[inline(always)]
fn in_page(calls: Calls, asked: &mut u64, count: u64) -> u64 {
    let first = *asked;
    for request in first..first + count {
        page::put(request, Request::Nothing as u64, [request, 0, 0, 0, 0, 0]);
    }
    *asked += count;
    page::word(ASKED).store(*asked, Ordering::Release);
    let looked = calls.request(Request::LookAtPage, [0; 6]);
    let answered = page::word(ANSWERED).load(Ordering::Acquire);
    (first..first + count).fold(looked ^ count | answered ^ *asked, |wrong, request| {
        wrong | page::word(page::place(request) + ANSWER).load(Relaxed)
    })
}

/// One word from each page, in another line of the cache each, so that they do not all want the same
/// place there. Returns their sum.
#[inline(always)]
fn read(pages: u64) -> u64 {
    (0..pages).fold(0, |all, page| {
        let word = Together((page * 512 + page % 64 * 8) as usize);
        all + word.of_all().load(Relaxed)
    })
}

/// `test [address], al` with 7 bytes, as in a request by page fault. The kernel goes on behind it.
#[inline(always)]
fn access(address: u64) -> u64 {
    let answer: u64;
    // SAFETY: the program cannot read there. The kernel changes no other registers than for a request.
    unsafe {
        asm!(
            // The address is in a register, which takes 4 bytes for an offset of 0 to be as long.
            ".byte 0x84, 0x84, 0x27, 0, 0, 0, 0",
            inlateout("rax") Request::Nothing as u64 => answer,
            inlateout("rdi") address => _,
            lateout("rsi") _,
            lateout("rdx") _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r10") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    answer
}

#[unsafe(naked)]
extern "C" fn one() {
    naked_asm!("mov eax, 1", "ret")
}

/// Says what a request leaves in the registers that it may change.
fn registers(calls: Calls) {
    let mut found = BEFORE;
    let [rax, rcx, rdx, rsi, rdi, r8, r9, r10, r11] = &mut found;
    let behind: u64;
    macro_rules! ask {
        ($instruction:literal $(, $value:expr)?) => {
            // SAFETY: the request only adds numbers.
            unsafe {
                asm!(
                    $instruction,
                    "2: lea {behind}, [rip + 2b]",
                    $(const $value,)?
                    behind = out(reg) behind,
                    inlateout("rax") *rax,
                    inlateout("rcx") *rcx,
                    inlateout("rdx") *rdx,
                    inlateout("rsi") *rsi,
                    inlateout("rdi") *rdi,
                    inlateout("r8") *r8,
                    inlateout("r9") *r9,
                    inlateout("r10") *r10,
                    inlateout("r11") *r11,
                )
            }
        };
    }
    match calls.0 {
        Instruction::Interrupt => ask!("int {}", VECTOR),
        Instruction::Syscall => ask!("syscall"),
        Instruction::Gate => ask!("call fword ptr [rip + GATE_ADDRESS]"),
        Instruction::Undefined => ask!("ud2"),
        Instruction::Access => ask!("test [{}], al", ASK),
    }
    for (number, value) in found.into_iter().enumerate() {
        tell(Tell::Register, number as u64, value);
    }
    tell(Tell::Behind, behind, 0);
}

/// The times are in `TIMES`.
fn say(job: Job, timed: Timed) {
    for (number, time) in TIMES[..job.tries as usize].iter().enumerate() {
        tell(Tell::Time, number as u64, time.load(Relaxed));
    }
    tell(Tell::Total, timed.total, 0);
    tell(Tell::Done, timed.done, timed.wrong);
}

fn tell(what: Tell, first: u64, second: u64) {
    // SAFETY: the kernel only takes the numbers. It does not keep to the rule for registers here.
    unsafe {
        asm!(
            "int {tell}",
            tell = const TELL,
            in("rdi") what as u64,
            in("rsi") first,
            in("rdx") second,
            clobber_abi("C"),
            options(nostack),
        );
    }
}
