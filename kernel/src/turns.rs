// SPDX-License-Identifier: GPL-2.0-or-later
//! The programs that run, and whose turn it is: they take turns in a plain ring. What called `run`
//! keeps the main stack and has the CPU again when all have ended or the time is over.

use core::array;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::agreed::{Instruction, Program};
use crate::copy;
use crate::cpu::{self, InterruptsOff, Shared};
use crate::image;
use crate::pages::{PROGRAMS, Pages};
use crate::segments;
use crate::stacks::Stack;
use crate::switch;
use crate::timer;
use crate::vectors;

const TURN_US: u64 = 1000;

/// What a program is started with.
#[derive(Clone, Copy)]
pub struct Start {
    pub program: Program,
    pub instruction: Instruction,
    pub argument: u64,
}

/// How a program ended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// With the request for it, and this number.
    Asked(u64),
    Stopped(Exception),
    /// It had the CPU or waited for it when the time was over.
    TimeOver,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Exception {
    pub vector: u64,
    pub error_code: u64,
    /// In `CR2`. Only a page fault writes it.
    pub address: u64,
    pub rip: u64,
}

/// What `run` returns.
pub struct Ran {
    /// In the order of the numbers. `None` where no program was started.
    pub ends: [Option<End>; PROGRAMS],
    /// How often a program was cut off for another one.
    pub cuts: u64,
}

struct Now {
    /// `None`: the number is free. Otherwise the program, and how it ended if it has.
    programs: [Option<(Program, Option<End>)>; PROGRAMS],
    /// For `CR3`. The last ones are the tables of the loader.
    page_tables: [u64; PROGRAMS + 1],
    /// `MAIN` while the main stack has the CPU.
    running: usize,
    /// When `run` ends, whatever the programs do.
    limit: u64,
    cuts: u64,
}

/// The number of the main stack.
const MAIN: usize = PROGRAMS;

static NOW: Shared<Now> = Shared::new(Now {
    programs: [None; PROGRAMS],
    page_tables: [0; PROGRAMS + 1],
    running: MAIN,
    limit: 0,
    cuts: 0,
});

/// Where each program goes on in the kernel, then where the main stack does.
static STACK_POINTERS: [AtomicU64; PROGRAMS + 1] = [const { AtomicU64::new(0) }; PROGRAMS + 1];

impl Now {
    /// The next one that has not ended, which can be the same again, or the main stack.
    fn next(&self) -> usize {
        (1..=PROGRAMS)
            .map(|distance| (self.running % PROGRAMS + distance) % PROGRAMS)
            .find(|number| matches!(self.programs[*number], Some((_, None))))
            .unwrap_or(MAIN)
    }

    /// All that changes with the program, but the stack. Returns what `switch` needs.
    fn hand_over(&mut self, to: usize) -> (*mut u64, u64) {
        let from = self.running;
        self.running = to;
        if from != MAIN {
            vectors::save(from);
        }
        if to != MAIN {
            vectors::load(to);
            segments::set_stack_from_programs(Stack::Program(to).range().end);
        }
        // SAFETY: the tables of all programs have the upper half of those of the loader.
        unsafe { cpu::set_page_tables(self.page_tables[to]) };
        (
            STACK_POINTERS[from].as_ptr(),
            STACK_POINTERS[to].load(Relaxed),
        )
    }
}

/// Before the first program.
pub fn begin() {
    NOW.borrow().page_tables[MAIN] = cpu::page_tables();
}

/// Called on the main stack, when no program runs. So the CPU has left the stacks of all that were
/// there before. Returns the number.
pub fn start(start: &Start) -> usize {
    let mut now = NOW.borrow();
    assert!(
        now.running == MAIN,
        "a program is started on the main stack"
    );
    let mut numbers = now.programs.iter();
    let number = numbers.position(Option::is_none).expect("a free number");
    let pages = Pages::new(number, now.page_tables[MAIN]);
    now.page_tables[number] = pages.top();
    now.programs[number] = Some((start.program, None));
    let arguments = [
        start.program as u64,
        start.instruction as u64,
        start.argument,
    ];
    // SAFETY: the number was free, so nobody uses the stack and the buffer.
    let stack_pointer = unsafe {
        copy::clear(number);
        switch::first(Stack::Program(number), image::entry(), arguments)
    };
    STACK_POINTERS[number].store(stack_pointer, Relaxed);
    vectors::reset(number);
    number
}

/// Lets the programs that were started take turns, for at most this time. Afterwards all numbers are
/// free again.
pub fn run(limit_us: u64) -> Ran {
    let time = cpu::now();
    {
        let mut now = NOW.borrow();
        now.limit = time + timer::from_us(limit_us);
        now.cuts = 0;
    }
    timer::set(time + timer::from_us(TURN_US));
    go_on(|now| now.next());
    let mut now = NOW.borrow();
    Ran {
        ends: array::from_fn(|number| {
            let (_, end) = now.programs[number].take()?;
            Some(end.unwrap_or(End::TimeOver))
        }),
        cuts: now.cuts,
    }
}

/// The number of the program that has the CPU, or is in the kernel with a request.
pub fn running() -> usize {
    let _off = InterruptsOff::new();
    let running = NOW.borrow().running;
    assert!(running != MAIN, "no program has the CPU");
    running
}

/// Comes back when the caller has its next turn.
pub fn give_up() {
    go_on(|now| now.next());
}

/// Of the running program. Nobody comes back to its stack.
pub fn end(end: End) -> ! {
    go_on(|now| {
        let running = now.running;
        let (_, ended) = now.programs[running].as_mut().expect("a program that runs");
        *ended = Some(end);
        now.next()
    });
    unreachable!("a program that ended has the CPU")
}

/// The interrupt of the timer.
pub extern "C" fn tick() {
    // Before the switch: the next one runs outside of this interrupt.
    timer::end_of_interrupt();
    go_on(|now| {
        let time = cpu::now();
        if time >= now.limit {
            return MAIN;
        }
        timer::set(time + timer::from_us(TURN_US));
        let next = now.next();
        now.cuts += u64::from(next != now.running);
        next
    });
}

/// Gives the CPU to the one that `choose` returns.
fn go_on(choose: impl FnOnce(&mut Now) -> usize) {
    let _off = InterruptsOff::new();
    let (save, load) = {
        let mut now = NOW.borrow();
        let to = choose(&mut now);
        if to == now.running {
            return;
        }
        now.hand_over(to)
    };
    // SAFETY: who has not ended is new, or waits in this function. So does the main stack while a
    // program runs. Interrupts are off.
    unsafe { switch::switch(save, load) };
}
