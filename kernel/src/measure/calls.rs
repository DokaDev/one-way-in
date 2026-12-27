// SPDX-License-Identifier: GPL-2.0-or-later
//! One request for nothing on every way, against a call inside of the program.

use crate::entries::Way;
use crate::measured::{Job, Work};

use super::{Rows, Task};

/// Without `UD2`, which leaves the virtual machine: KVM takes every invalid opcode itself.
pub const WAYS: [Way; 5] = [
    Way::Interrupt,
    Way::SyscallSysret,
    Way::SyscallIretq,
    Way::CallGate,
    Way::PageFault,
];

pub fn all(rows: &mut Rows) {
    for (work, name, what) in [
        (Work::Loop, "none", "the registers set, counting"),
        (
            Work::Call,
            "call",
            "the same, call, one register set to 0, ret",
        ),
    ] {
        both(
            rows,
            format_args!("way={name}"),
            work,
            Way::Interrupt,
            false,
            what,
        );
    }
    for swaps in [false, true] {
        let gs = if swaps { "swapped" } else { "unused" };
        for way in WAYS.into_iter().filter(|way| !swaps || way.can_swap()) {
            both(
                rows,
                format_args!("way={way} gs={gs}"),
                Work::Request,
                way,
                swaps,
                WHAT,
            );
        }
        // Next to the others it shows what a way in takes that leaves the machine.
        let job = Job {
            work: Work::Request,
            rounds: 1,
            size: 1,
            tries: 1000,
        };
        let way = Way::UndefinedInstruction;
        let task = Task {
            swaps,
            ..Task::new(way, job)
        };
        rows.row(format_args!("call way={way} gs={gs}"), &task, WHAT);
    }
}

const WHAT: &str = "the request for nothing, as the kernel carries it out";

/// Each one alone, and many in a row.
fn both(
    rows: &mut Rows,
    name: core::fmt::Arguments,
    work: Work,
    way: Way,
    swaps: bool,
    what: &str,
) {
    for (rounds, tries) in [(1, 5000), (100, 1000)] {
        let job = Job {
            work,
            rounds,
            size: 1,
            tries,
        };
        let task = Task {
            swaps,
            ..Task::new(way, job)
        };
        rows.row(format_args!("call {name}"), &task, what);
    }
}
