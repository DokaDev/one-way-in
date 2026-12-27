// SPDX-License-Identifier: GPL-2.0-or-later
//! What is in the time of a request: entries that have one part more or one part less than others.
//!
//! Each part is measured in two ways: next to nothing but what an entry cannot do without (`least`),
//! and next to all that the entry of the kernel does (`whole`). If the CPU did one thing after the
//! other, both would be the same, and the parts together would be the difference between the two
//! entries. For `SYSCALL`, `PART` lines have both and the `SUM` line has all parts together. They are
//! differences between the medians of the rows, each from the fastest of three passes over all rows.
//! What does not add up is not made to.

use crate::agreed::Instruction;
use crate::entries::Way;
use crate::measured::{Job, Work};

use super::forms::*;
use super::{Ns, Rows, Task};

const AT_ONCE: u64 = 100;
const TRIES: u64 = 1000;
const PASSES: u64 = 3;

struct Part {
    name: &'static str,
    /// Whether the entry of the kernel has it, without `SWAPGS`.
    of_kernel: bool,
    /// Without it and with it.
    least: [Form; 2],
    whole: [Form; 2],
}

/// A part of the entry of the kernel, which is `$whole`.
macro_rules! part {
    ($form:ident, $name:literal, $part:expr, $least:expr, $whole:expr) => {
        Part {
            name: $name,
            of_kernel: true,
            least: [$form::<{ $least }>(), $form::<{ $least | $part }>()],
            whole: [$form::<{ $whole & !($part) }>(), $form::<{ $whole }>()],
        }
    };
}

/// Not a part of `$whole`. `$less` is what it stands for.
macro_rules! other_part {
    ($form:ident, $name:literal, $part:expr, $least:expr, $whole:expr, $less:expr) => {
        Part {
            name: $name,
            of_kernel: false,
            least: [$form::<{ $least }>(), $form::<{ $least | $part }>()],
            whole: [
                $form::<{ $whole }>(),
                $form::<{ $whole & !($less) | $part }>(),
            ],
        }
    };
}

const FROM_INTERRUPT: [Part; 8] = [
    part!(interrupt, "clac", CLAC, IRETQ, WHOLE_INTERRUPT),
    part!(interrupt, "cld", CLD, IRETQ, WHOLE_INTERRUPT),
    part!(interrupt, "sti", STI, IRETQ, WHOLE_INTERRUPT),
    part!(interrupt, "request", REQUEST, IRETQ, WHOLE_INTERRUPT),
    part!(interrupt, "clear", CLEAR, IRETQ, WHOLE_INTERRUPT),
    other_part!(interrupt, "sti+cli", STI | CLI, IRETQ, WHOLE_INTERRUPT, 0),
    other_part!(interrupt, "swapgs", SWAPGS, IRETQ, WHOLE_INTERRUPT, 0),
    // What is loaded again does not have to be cleared.
    other_part!(
        interrupt,
        "save_not_clear",
        SAVE,
        IRETQ,
        WHOLE_INTERRUPT,
        CLEAR
    ),
];

const FROM_SYSCALL: [Part; 7] = [
    // One without the other would leave interrupts on while the stack is that of the program.
    part!(syscall, "sti+cli", STI | CLI, STACK, WHOLE_SYSRET),
    part!(syscall, "request", REQUEST, STACK, WHOLE_SYSRET),
    part!(syscall, "clear", CLEAR, STACK, WHOLE_SYSRET),
    other_part!(syscall, "swapgs", SWAPGS, STACK, WHOLE_SYSRET, 0),
    other_part!(syscall, "save_not_clear", SAVE, STACK, WHOLE_SYSRET, CLEAR),
    other_part!(syscall, "frame", FRAME, STACK, WHOLE_SYSRET, 0),
    other_part!(
        syscall,
        "frame+iretq",
        FRAME | IRETQ,
        STACK,
        WHOLE_SYSRET,
        0
    ),
];

const FROM_FAULT: [Part; 2] = [
    part!(fault, "from", FROM, FAULT | IRETQ, WHOLE_FAULT),
    part!(fault, "address", ADDRESS, FAULT | IRETQ, WHOLE_FAULT),
];

pub fn all(rows: &mut Rows) {
    const LISTS: [&[Part]; 3] = [&FROM_INTERRUPT, &FROM_SYSCALL, &FROM_FAULT];
    let mut seen = Seen {
        entries: [None; PLACES],
    };
    for pass in 1..=PASSES {
        // Even less than the least: it stays on the stack of the program.
        seen.measure(rows, pass, Way::SyscallSysret, Some(syscall::<0>()));
        for part in LISTS.into_iter().flatten() {
            for form in part.least.into_iter().chain(part.whole) {
                seen.measure(rows, pass, way_of(&form), Some(form));
            }
        }
        for way in [Way::Interrupt, Way::SyscallSysret, Way::PageFault] {
            seen.measure(rows, pass, way, None);
        }
    }
    for list in LISTS {
        // The one that is put together here has to be as long as the one that is not.
        let whole = list[0].whole[1];
        let way = way_of(&whole);
        let times = [None, Some(whole)].map(|form| seen.fastest(way, form));
        let name = format_args!("inside way={way} parts=of_kernel");
        rows.same(
            name,
            AT_ONCE,
            [("own", times[0]), ("put_together", times[1])],
        );
    }
    parts_of_syscall(&seen);
}

/// Not for the entries from a gate. They have two speeds, further apart than any part takes, and tries of
/// the same code change between them. So the difference between two of them says nothing.
fn parts_of_syscall(seen: &Seen) {
    let (least, whole) = (FROM_SYSCALL[0].least[0], FROM_SYSCALL[0].whole[1]);
    let way = way_of(&whole);
    let [least, whole] = [least, whole].map(|form| seen.fastest(way, Some(form)));
    let mut sums = [Ns::ZERO; 2];
    for part in &FROM_SYSCALL {
        let [least, whole] = [part.least, part.whole].map(|forms| {
            let [without, with] = forms.map(|form| seen.fastest(way_of(&form), Some(form)));
            with - without
        });
        if part.of_kernel {
            sums = [sums[0] + least, sums[1] + whole];
        }
        println!(
            "PART way={way} part={} of_kernel={} next_to_least={least} in_whole={whole}",
            part.name, part.of_kernel
        );
    }
    let [next_to_least, in_whole] = sums;
    println!(
        "SUM way={way} least={least} whole={whole} difference={} parts_next_to_least={next_to_least} parts_in_whole={in_whole}",
        whole - least
    );
}

fn way_of(form: &Form) -> Way {
    match form.instruction {
        Instruction::Interrupt => Way::Interrupt,
        Instruction::Syscall if form.parts.has(IRETQ) => Way::SyscallIretq,
        Instruction::Syscall => Way::SyscallSysret,
        _ => Way::PageFault,
    }
}

/// Room for the forms above.
const PLACES: usize = 64;

/// The entries with a row.
struct Seen {
    entries: [Option<Entry>; PLACES],
}

#[derive(Clone, Copy)]
struct Entry {
    way: Way,
    /// `None`: the one of the kernel.
    parts: Option<Parts>,
    /// The median of the fastest pass. What else the machine has to do makes a pass longer, and never
    /// shorter.
    fastest: Ns,
    last_pass: u64,
}

impl Seen {
    /// Not a second time in a pass: a form is in several differences.
    fn measure(&mut self, rows: &mut Rows, pass: u64, way: Way, form: Option<Form>) {
        let parts = form.map(|form| form.parts);
        let mut places = self.entries.iter_mut();
        let place = places
            .find(|place| place.is_none_or(|entry| (entry.way, entry.parts) == (way, parts)))
            .expect("a free place");
        if place.is_some_and(|entry| entry.last_pass == pass) {
            return;
        }
        let job = Job {
            work: Work::Request,
            rounds: AT_ONCE,
            size: 1,
            tries: TRIES,
        };
        let task = Task {
            form,
            ..Task::new(way, job)
        };
        let times = match parts {
            Some(parts) => rows.row(
                format_args!("inside way={way} parts={parts} pass={pass}"),
                &task,
                Long(parts),
            ),
            None => rows.row(
                format_args!("inside way={way} parts=of_kernel pass={pass}"),
                &task,
                "the entry of the kernel",
            ),
        };
        // A row that failed makes the boot fail, whatever the differences are then.
        let median = times.map_or(Ns::ZERO, |times| Ns::of(times.median, AT_ONCE));
        let fastest = place.map_or(median, |entry| entry.fastest.min(median));
        *place = Some(Entry {
            way,
            parts,
            fastest,
            last_pass: pass,
        });
        rows.check(
            format_args!("inside way={way} pass={pass}"),
            "fastest is longer",
            (fastest > median).into(),
            0,
        );
    }

    fn fastest(&self, way: Way, form: Option<Form>) -> Ns {
        let parts = form.map(|form| form.parts);
        let mut entries = self.entries.iter().flatten();
        let entry = entries.find(|entry| (entry.way, entry.parts) == (way, parts));
        entry.expect("has a row").fastest
    }
}
