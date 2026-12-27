// SPDX-License-Identifier: GPL-2.0-or-later
//! Registers, flags and stack pointer over a request.

use core::fmt;
use core::sync::atomic::Ordering::Relaxed;

use crate::agreed::{FINISHED, Program, REGISTERS, WRONG};
use crate::entries::Way;
use crate::memory::Page;
use crate::timer;
use crate::turns::{self, End, Ran, Start};

use super::{LIMIT_US, STEPS, beside_work, report, result_of_work};

const RIGHT: &str = "all_right";

/// The registers that a program has found wrong.
struct Wrong(End);

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            End::Asked(number) if number as u32 != FINISHED as u32 => {
                f.write_str("wrong")?;
                let wrong = number as u32 >> WRONG;
                let bits = REGISTERS.iter().enumerate();
                for (_, name) in bits.filter(|(bit, _)| wrong >> bit & 1 != 0) {
                    write!(f, ":{name}")?;
                }
                Ok(())
            }
            End::Asked(_) => f.write_str("right"),
            end => end.fmt(f),
        }
    }
}

fn is_right(end: End) -> bool {
    matches!(end, End::Asked(number) if number as u32 == FINISHED as u32)
}

/// Three programs make requests with known values in all registers and cut each other off, a fourth
/// one works.
pub fn known(way: Way, gs: &str) -> bool {
    const TIME_US: u64 = 20_000;
    let start = |program, argument| {
        turns::start(&Start {
            program,
            way,
            argument,
        })
    };
    let numbers =
        [1, 2, 3].map(|owner| start(Program::Registers, timer::from_us(TIME_US) << 8 | owner));
    let work = start(Program::Work, STEPS);
    let Ran { ends, counts } = turns::run(LIMIT_US);
    let ends_of_three = numbers.map(|number| ends[number].expect("was started"));
    let came_out = if ends[work] != Some(End::Asked(result_of_work(STEPS))) {
        "work_disturbed"
    } else if ends_of_three.into_iter().all(is_right) {
        RIGHT
    } else {
        "registers_wrong"
    };
    let [first, second, third] = ends_of_three.map(Wrong);
    let requests = ends_of_three.map(|end| match end {
        End::Asked(number) => number >> 32,
        _ => 0,
    });
    report(
        format_args!("registers way={way} gs={gs}"),
        RIGHT,
        came_out,
        format_args!(
            "{first} {second} {third} requests={requests:?} cuts={} in_kernel={}",
            counts.cuts, counts.cuts_in_kernel
        ),
    )
}

/// Each of these flags set before the request, then all of them.
pub fn flags(way: Way, gs: &str) -> bool {
    const FLAGS: [(&str, u64); 7] = [
        ("trap", 1 << 8),
        ("direction", 1 << 10),
        ("level", 3 << 12),
        ("nested_task", 1 << 14),
        ("alignment_check", 1 << 18),
        ("identification", 1 << 21),
        (
            "all",
            1 << 8 | 1 << 10 | 3 << 12 | 1 << 14 | 1 << 18 | 1 << 21,
        ),
    ];
    let mut right = true;
    for (name, flags) in FLAGS {
        let (end, ran) = beside_work(Program::Flags, way, flags);
        let (traps, last) = ran.counts.traps[0];
        right &= report(
            format_args!("flags way={way} gs={gs} set={name}"),
            RIGHT,
            if is_right(end) { RIGHT } else { "wrong" },
            format_args!("{} traps={traps} last={last:#x}", Wrong(end)),
        );
    }
    right
}

/// The program calls with a stack pointer that is of no use, or that points into the kernel. Nothing is
/// written there.
pub fn stack_pointers(way: Way, gs: &str) -> bool {
    const KNOWN: u64 = 0x5555_aaaa_3333_cccc;
    static IN_KERNEL: Page = Page::empty();
    IN_KERNEL
        .0
        .iter()
        .for_each(|word| word.store(KNOWN, Relaxed));
    let middle = &raw const IN_KERNEL.0[256] as u64;
    let mut right = true;
    for (name, stack_pointer) in [
        ("0", 0),
        ("8", 8),
        ("not_aligned", 0x5f_a003),
        ("not_canonical", 1 << 63),
        ("in_kernel", middle),
    ] {
        let (end, _) = beside_work(Program::StackPointer, way, stack_pointer);
        let written = IN_KERNEL.0.iter().any(|word| word.load(Relaxed) != KNOWN);
        let came_out = match (is_right(end), written) {
            (_, true) => "written_in_kernel",
            (true, false) => RIGHT,
            (false, false) => "wrong",
        };
        right &= report(
            format_args!("stack_pointer way={way} gs={gs} value={name}"),
            RIGHT,
            came_out,
            format_args!("{}", Wrong(end)),
        );
    }
    right
}
