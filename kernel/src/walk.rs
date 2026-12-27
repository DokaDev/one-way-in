// SPDX-License-Identifier: GPL-2.0-or-later
//! Goes through an entry of the kernel and its way out one instruction at a time, and lets an `NMI` come
//! at each place: in front of each instruction that the kernel executes there with a request. Only the
//! requests of the program with the number 0 count.
//!
//! The first request writes down the places. Each request after it has one `NMI`. It comes in two ways.
//! "Built": the handler of the debug exception writes the frame that the CPU would write, and jumps to
//! the handler of the `NMI`. "Real": sent from the handler of the debug exception it would come there,
//! because only an `NMI` holds back others. So that one sends a second and goes back without `iretq`. The
//! second one waits for the next `iretq`, which is the one that goes back to the place.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::cpu::{self, Shared};
use crate::entries;
use crate::exceptions::{Frame, NMI, pop_registers};
use crate::requests::request;
use crate::segments;
use crate::stacks::Stack;
use crate::timer;
use crate::turns;

/// More than any entry has.
const MOST: usize = 96;

/// How a handler can find the data of the kernel, or can know whether `gs` leads there.
pub const RULES: [&str; 5] = [
    "code_segment",
    "sign_of_base",
    "above_stack",
    "stack_pointer",
    "table",
];

#[derive(Clone, Copy, PartialEq)]
pub struct Seen {
    pub rip: u64,
    /// One bit for each of `RULES` that was wrong.
    pub wrong: u64,
}

#[derive(Clone, Copy)]
pub struct Place {
    pub rip: u64,
    pub flags: u64,
    /// The stack pointer is not in the kernel.
    pub stack_of_program: bool,
    /// By the built `NMI` and by the real one.
    pub seen: [Option<Seen>; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// In the program, or there was no request yet.
    Outside,
    Walking,
    /// In `request`, which is not walked through.
    Inside,
    /// The `NMI` of this request has been made. The kernel goes on without stops.
    Left,
}

pub struct Walk {
    on: bool,
    state: State,
    /// Number of the place that comes next.
    next: usize,
    /// 0 during the first request.
    pub count: usize,
    /// Two for each place.
    turn: usize,
    /// The breakpoint at the first instruction can come a second time after the `NMI` there.
    skip: bool,
    /// The flags with which `request` begins.
    pub flags_inside: u64,
    pub places: [Place; MOST],
}

const OFF: Walk = Walk {
    on: false,
    state: State::Outside,
    next: 0,
    count: 0,
    turn: 0,
    skip: false,
    flags_inside: 0,
    places: [Place {
        rip: 0,
        flags: 0,
        stack_of_program: false,
        seen: [None; 2],
    }; MOST],
};

static WALK: Shared<Walk> = Shared::new(OFF);

/// The next `NMI` is the first of two.
static FIRST: AtomicBool = AtomicBool::new(false);

/// In the flags.
const TRAP: u64 = 1 << 8;
/// No breakpoint at the next instruction.
const RESUME: u64 = 1 << 16;

/// What the CPU says in `DR6`: the two breakpoints, and the trap flag.
const BEGIN: u64 = 1 << 0;
const BACK: u64 = 1 << 1;
pub const STEP: u64 = 1 << 14;

/// Before the programs start. With an address the requests begin at this instruction, without one with
/// the trap flag of the program, which the mask then has to let through.
pub fn start(first: Option<u64>) {
    *WALK.borrow() = Walk { on: true, ..OFF };
    set_breakpoint(BEGIN, first);
}

/// When all programs have ended.
pub fn end() -> Walk {
    set_breakpoint(BEGIN, None);
    set_breakpoint(BACK, None);
    core::mem::replace(&mut *WALK.borrow(), OFF)
}

/// The debug exception. Returns whether it belongs to this.
pub fn debug(frame: &mut Frame, status: u64) -> bool {
    let mut walk = WALK.borrow();
    if !walk.on {
        return false;
    }
    let other = turns::running() != 0;
    if frame.cs & 3 == 3 {
        // The end of a request that had no `NMI`, if the trap flag was on until then.
        if !other && walk.state == State::Walking {
            walk.state = State::Outside;
        }
        return false;
    }
    // Every way on from here goes to the same instruction again.
    frame.rflags = frame.rflags & !TRAP | RESUME;
    if other {
        return true;
    }
    let back = status & BACK != 0;
    if walk.state == State::Inside && back {
        walk.state = State::Walking;
    } else if walk.state != State::Walking || status & STEP == 0 {
        // The first instruction, or the end of a request whose `NMI` has come.
        if back {
            return true;
        }
        if walk.skip {
            walk.skip = false;
            return true;
        }
        if !walk.begin() {
            return true;
        }
    }
    if frame.rip == request as *const () as u64 {
        // SAFETY: the call has just pushed the address to which it comes back.
        let back = unsafe { (frame.rsp as *const u64).read() };
        set_breakpoint(BACK, Some(back));
        walk.state = State::Inside;
        walk.flags_inside = frame.rflags & !(TRAP | RESUME);
        return true;
    }
    let number = walk.next;
    walk.next += 1;
    if walk.count == 0 {
        walk.places[number] = Place {
            rip: frame.rip,
            flags: frame.rflags & !(TRAP | RESUME),
            stack_of_program: !Stack::all().any(|stack| {
                let range = stack.range();
                (range.start..=range.end).contains(&frame.rsp)
            }),
            seen: [None; 2],
        };
    } else if number == walk.turn / 2 {
        walk.state = State::Left;
        walk.skip = status & BEGIN != 0;
        let real = walk.turn % 2 == 1;
        drop(walk);
        if real {
            send_first();
        } else {
            // SAFETY: nobody else is on the stack of the `NMI`, and the frame is the one that the
            // entry has made.
            unsafe { jump_to_handler(frame) };
        }
        return true;
    }
    frame.rflags |= TRAP;
    true
}

impl Walk {
    /// A new request. Returns whether there is something left to do.
    fn begin(&mut self) -> bool {
        if self.count == 0 {
            // 0 again if this is the first one.
            self.count = self.next;
        } else if self.state == State::Left {
            self.turn += 1;
        }
        self.next = 0;
        let left = self.count == 0 || self.turn < 2 * self.count;
        self.state = if left { State::Walking } else { State::Outside };
        left
    }
}

/// The `NMI`. Returns whether it belongs to this.
pub fn nmi(frame: &mut Frame) -> bool {
    if FIRST.load(Relaxed) {
        send();
        FIRST.store(false, Relaxed);
        // SAFETY: the first one comes while `send_first` waits for it, on the stack of the debug
        // exception.
        unsafe { leave_without_iretq(frame) };
    }
    let mut walk = WALK.borrow();
    let (place, way) = (walk.turn / 2, walk.turn % 2);
    if walk.state != State::Left || walk.places[place].seen[way].is_some() {
        return false;
    }
    walk.places[place].seen[way] = Some(Seen {
        rip: frame.rip,
        wrong: wrong_rules(frame),
    });
    true
}

/// A handler that finds the data in one of these ways would be wrong here.
fn wrong_rules(frame: &Frame) -> u64 {
    const GS_BASE: u32 = 0xc000_0101;
    let data = entries::data_of_kernel();
    // SAFETY: every x86_64 CPU has the register, and reading it changes nothing.
    let base = unsafe { timer::read(GS_BASE) };
    let leads_there = base == data;
    // SAFETY: the word that `segments` has put above the frames on this stack.
    let above = unsafe { (&raw const *frame).add(1).cast::<u64>().read() };
    // With more CPUs the distance from the first of these stacks would be the number of the CPU.
    let on_its_stack = Stack::Nmi.range().contains(&(&raw const *frame as u64));
    [
        (frame.cs & 3 == 0) != leads_there,
        (base >> 63 != 0) != leads_there,
        above != data,
        !on_its_stack,
        !segments::is_own_table_in_use(),
    ]
    .into_iter()
    .rev()
    .fold(0, |all, wrong| all << 1 | u64::from(wrong))
}

/// Through the local interrupt controller, to this CPU itself.
fn send() {
    const COMMAND: u32 = 0x830;
    const NMI_TO_SELF: u64 = 0b01 << 18 | 1 << 14 | 0b100 << 8;
    // SAFETY: `timer::start` has turned the controller on, and the `NMI` has a handler.
    unsafe { timer::write(COMMAND, NMI_TO_SELF) };
}

fn send_first() {
    const LIMIT_US: u64 = 100_000;
    let end = cpu::now() + timer::from_us(LIMIT_US);
    FIRST.store(true, Relaxed);
    send();
    while FIRST.load(Relaxed) {
        assert!(cpu::now() < end, "the first NMI does not come");
    }
}

/// Goes back to what the `NMI` has interrupted, in the kernel. The CPU still holds back the next one.
///
/// # Safety
/// The frame is one of the kernel, made by the entry, and its stack pointer has free space below it.
unsafe fn leave_without_iretq(frame: &mut Frame) -> ! {
    frame.rsp -= 16;
    // SAFETY: the kernel does not use memory below a stack pointer, and the caller answers for the
    // rest. The registers are those of the frame.
    unsafe {
        (frame.rsp as *mut [u64; 2]).write([frame.rflags, frame.rip]);
        asm!(
            "mov rsp, {frame}",
            pop_registers!(),
            // Behind them: vector, error code and three words more.
            "mov rsp, [rsp + 5 * 8]",
            "popfq",
            "ret",
            frame = in(reg) &raw mut *frame,
            options(noreturn),
        )
    }
}

/// Goes to the handler of the `NMI` as if one had come at the place in the frame.
///
/// # Safety
/// Nobody is on the stack of the `NMI`, and the frame was made by the entry.
unsafe fn jump_to_handler(frame: &mut Frame) -> ! {
    let start = segments::nmi_stack_top() - 5 * 8;
    // SAFETY: the top of that stack, which is free. The entry of the `NMI` finds what the CPU would
    // have left.
    unsafe {
        (start as *mut [u64; 5]).write([frame.rip, frame.cs, frame.rflags, frame.rsp, frame.ss]);
        frame.rsp = start;
        asm!(
            "mov rsp, {frame}",
            pop_registers!(),
            "mov rsp, [rsp + 5 * 8]",
            "jmp exception_entries + {nmi} * 16",
            frame = in(reg) &raw mut *frame,
            nmi = const NMI,
            options(noreturn),
        )
    }
}

/// One of the two, by its bit in `DR6`. It is for one instruction.
fn set_breakpoint(which: u64, address: Option<u64>) {
    /// Bit 10 is always set.
    const NONE: u64 = 1 << 10;
    // SAFETY: only leads to debug exceptions, which have a handler and a stack.
    unsafe {
        let mut control: u64;
        asm!("mov {}, dr7", out(reg) control, options(nomem, nostack, preserves_flags));
        // Bit 0 for the first, bit 2 for the second.
        let enable = which * which;
        control &= !enable;
        if let Some(address) = address {
            if which == BEGIN {
                asm!("mov dr0, {}", in(reg) address, options(nomem, nostack, preserves_flags));
            } else {
                asm!("mov dr1, {}", in(reg) address, options(nomem, nostack, preserves_flags));
            }
            control |= enable;
        }
        asm!("mov dr7, {}", in(reg) control | NONE, options(nomem, nostack, preserves_flags));
    }
}
