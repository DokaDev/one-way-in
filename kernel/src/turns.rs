// SPDX-License-Identifier: GPL-2.0-or-later
//! The programs that run, and whose turn it is: they take turns in a plain ring. What called `run`
//! keeps the main stack and has the CPU again when all have ended or the time is over.

use core::array;
use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::agreed::Program;
use crate::copy;
use crate::cpu::{self, InterruptsOff, Shared};
use crate::entries::{self, Way};
use crate::exceptions;
use crate::image;
use crate::pages::{PROGRAMS, Pages};
use crate::requests;
use crate::segments;
use crate::stacks::Stack;
use crate::switch;
use crate::timer;
use crate::vectors;

pub const TURN_US: u64 = 1000;

/// What a program is started with.
#[derive(Clone, Copy)]
pub struct Start {
    pub program: Program,
    pub way: Way,
    pub arguments: [u64; 2],
    /// Number of the program whose shared page it has too.
    pub shared_with: Option<usize>,
    /// The two bytes at the end of the last page of the lower half, if it has that page.
    pub last_page: Option<[u8; 2]>,
}

impl Start {
    pub fn new(program: Program, way: Way, arguments: [u64; 2]) -> Self {
        Start {
            program,
            way,
            arguments,
            shared_with: None,
            last_page: None,
        }
    }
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
    pub counts: Counts,
}

#[derive(Clone, Copy)]
pub struct Counts {
    /// How often the timer has interrupted.
    pub ticks: u64,
    /// How often a program was cut off for another one, and how often of these inside the kernel.
    pub cuts: u64,
    pub cuts_in_kernel: u64,
    /// Whether the time was over while a program was inside the kernel.
    pub over_in_kernel: bool,
    /// How often its own trap flag led each program to a debug exception, and where the last one was.
    pub traps: [(u64, u64); PROGRAMS],
}

const NONE: Counts = Counts {
    ticks: 0,
    cuts: 0,
    cuts_in_kernel: 0,
    over_in_kernel: false,
    traps: [(0, 0); PROGRAMS],
};

#[derive(Clone, Copy)]
struct Running {
    program: Program,
    way: Way,
    /// The segment registers, while it does not have the CPU.
    segments: u64,
    /// If it has ended.
    end: Option<End>,
}

/// With the address where a page fault was.
impl fmt::Display for Exception {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let name = exceptions::NAMES[self.vector as usize];
        write!(f, "{name}:{:#x}", self.error_code)?;
        if self.vector == exceptions::PAGE_FAULT {
            write!(f, " address={:#x}", self.address)?;
        }
        write!(f, " rip={:#x}", self.rip)
    }
}

struct Now {
    /// `None`: the number is free.
    programs: [Option<Running>; PROGRAMS],
    /// For `CR3`. The last ones are the tables of the loader.
    page_tables: [u64; PROGRAMS + 1],
    /// `MAIN` while the main stack has the CPU.
    running: usize,
    /// When `run` ends, whatever the programs do.
    limit: u64,
    /// How long each one may keep the CPU.
    turn: u64,
    /// On purpose wrong: the first two programs have the same stack in the kernel.
    one_stack: bool,
    counts: Counts,
}

/// The number of the main stack.
const MAIN: usize = PROGRAMS;

static NOW: Shared<Now> = Shared::new(Now {
    programs: [None; PROGRAMS],
    page_tables: [0; PROGRAMS + 1],
    running: MAIN,
    limit: 0,
    turn: 0,
    one_stack: false,
    counts: NONE,
});

/// Where each program goes on in the kernel, then where the main stack does.
static STACK_POINTERS: [AtomicU64; PROGRAMS + 1] = [const { AtomicU64::new(0) }; PROGRAMS + 1];

impl Now {
    fn is_ready(&self, number: usize) -> bool {
        self.programs[number].is_some_and(|program| program.end.is_none())
    }

    /// The next one that has not ended, which can be the same again, or the main stack. After that one
    /// it is the turn of the first.
    fn next(&self) -> usize {
        let last = self.running.min(PROGRAMS - 1);
        (1..=PROGRAMS)
            .map(|distance| (last + distance) % PROGRAMS)
            .find(|number| self.is_ready(*number))
            .unwrap_or(MAIN)
    }

    /// All that changes with the program, but the stack. Returns what `switch` needs.
    fn hand_over(&mut self, to: usize) -> (*mut u64, u64) {
        let from = self.running;
        self.running = to;
        if let Some(Some(program)) = self.programs.get_mut(from) {
            vectors::save(from);
            program.segments = segments::data();
        }
        if let Some(Some(program)) = self.programs.get(to) {
            let stack = Stack::Program(if self.one_stack && to == 1 { 0 } else { to });
            entries::set_running(program.way, stack.range().end);
            vectors::load(to);
            segments::set_data(program.segments);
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
    let shared_of = start.shared_with.unwrap_or(number);
    let mut pages = Pages::new(number, shared_of, now.page_tables[MAIN]);
    if let Some(instruction) = start.last_page {
        pages.add_last(instruction);
    }
    now.page_tables[number] = pages.top();
    now.programs[number] = Some(Running {
        program: start.program,
        way: start.way,
        segments: 0,
        end: None,
    });
    let arguments = [
        start.program as u64,
        start.way.instruction() as u64,
        start.arguments[0],
        start.arguments[1],
    ];
    // SAFETY: the number was free, so nobody uses the stack, the buffer and the page.
    let stack_pointer = unsafe {
        copy::clear(number);
        requests::begin(number, pages.shared);
        switch::first(Stack::Program(number), image::entry(), arguments)
    };
    STACK_POINTERS[number].store(stack_pointer, Relaxed);
    vectors::reset(number);
    number
}

/// Lets the programs that were started take turns of this length, for at most this time. Afterwards all
/// numbers are free again.
pub fn run(limit_us: u64, turn_us: u64) -> Ran {
    let time = cpu::now();
    {
        let mut now = NOW.borrow();
        now.limit = time + timer::from_us(limit_us);
        now.turn = timer::from_us(turn_us);
        now.counts = NONE;
        timer::set(time + now.turn);
    }
    go_on(|now| now.next());
    let mut now = NOW.borrow();
    Ran {
        ends: array::from_fn(|number| {
            let program = now.programs[number].take()?;
            Some(program.end.unwrap_or(End::TimeOver))
        }),
        counts: now.counts,
    }
}

/// The number of the program that has the CPU, or is in the kernel with a request.
pub fn running() -> usize {
    let _off = InterruptsOff::new();
    let running = NOW.borrow().running;
    assert!(running != MAIN, "no program has the CPU");
    running
}

/// The way of the running program.
pub fn way() -> Way {
    let _off = InterruptsOff::new();
    let now = NOW.borrow();
    now.programs[now.running].expect("a program that runs").way
}

/// Comes back when the caller has its next turn.
pub fn give_up() {
    go_on(|now| now.next());
}

/// Of the running program. Nobody comes back to its stack.
pub fn end(end: End) -> ! {
    go_on(|now| {
        let running = now.running;
        let program = now.programs[running].as_mut();
        program.expect("a program that runs").end = Some(end);
        now.next()
    });
    unreachable!("a program that ended has the CPU")
}

/// Of the running program, by an exception that it has caused. Says which one it was.
pub fn stop(exception: Exception) -> ! {
    {
        let now = NOW.borrow();
        let program = now.programs[now.running].expect("a program that runs");
        println!(
            "PROGRAM_STOPPED program={:?} | number={} {exception}",
            program.program, now.running
        );
    }
    end(End::Stopped(exception))
}

/// From now on the first two programs have one stack in the kernel, or each its own again.
pub fn set_one_stack(one: bool) {
    NOW.borrow().one_stack = one;
}

pub fn have_one_stack() -> bool {
    NOW.borrow().one_stack
}

/// The second program does not get the CPU again.
pub fn end_second() {
    let mut now = NOW.borrow();
    now.programs[1].as_mut().expect("a second program").end = Some(End::TimeOver);
}

/// The trap flag of the running program has led to an exception in front of this address.
pub fn traced(rip: u64) {
    let mut now = NOW.borrow();
    let running = now.running;
    let (count, last) = &mut now.counts.traps[running];
    *count += 1;
    *last = rip;
}

/// The interrupt of the timer, with the code segment that it came from.
pub extern "C" fn tick(code_segment: u64) {
    cpu::check_flags();
    // Before the switch: the next one runs outside of this interrupt.
    timer::end_of_interrupt();
    go_on(|now| {
        now.counts.ticks += 1;
        let time = cpu::now();
        if time >= now.limit {
            now.counts.over_in_kernel = code_segment & 3 == 0;
            return MAIN;
        }
        timer::set(time + now.turn);
        let next = now.next();
        if next != now.running {
            now.counts.cuts += 1;
            now.counts.cuts_in_kernel += u64::from(code_segment & 3 == 0);
        }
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
