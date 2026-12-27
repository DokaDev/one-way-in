// SPDX-License-Identifier: GPL-2.0-or-later
//! Page faults that are answered: of a program, by how far the CPU gets in the page tables, and of the
//! kernel, in the copy that may fault.

use core::arch::{asm, naked_asm};
use core::sync::atomic::AtomicU64;

use crate::agreed::ASK;
use crate::copy::{FAULT as COPY_FAULT, copy_bytes};
use crate::entries::{self, Way};
use crate::exceptions::{PAGE_FAULT, set_handler};
use crate::measured::{Job, Work};
use crate::pages::PRESENT;

use super::forms::{self, FAULT, IRETQ, Long};
use super::tables::LastEntry;
use super::{Rows, SAID, TIMES, Task};

/// Nothing is mapped in this part of the address space, so the highest table has no entry for it.
const NOTHING_NEAR: u64 = 0x7000_0000_0000;

const JOB: Job = Job {
    work: Work::Access,
    rounds: 100,
    size: 1,
    tries: 1000,
};

pub fn all(rows: &mut Rows) {
    of_program(rows);
    of_kernel(rows);
}

fn of_program(rows: &mut Rows) {
    // As little as possible in the kernel, so that the rest is the CPU. Next to it the same by `INT n`,
    // which does not look for an address.
    let interrupt = forms::interrupt::<IRETQ>();
    let work = Work::Request;
    let task = Task {
        form: Some(interrupt),
        ..Task::new(Way::Interrupt, Job { work, ..JOB })
    };
    let name = format_args!("fault from=program by=interrupt");
    rows.row(name, &task, Long(interrupt.parts));

    let form = forms::fault::<{ FAULT | IRETQ }>();
    let kernel = TIMES.as_ptr() as u64;
    for (why, address, missing_in) in [
        ("missing_in_lowest_table", ASK, Some(0)),
        ("missing_in_highest_table", NOTHING_NEAR, Some(3)),
        ("there_but_not_for_programs", kernel, None),
    ] {
        let task = Task {
            form: Some(form),
            address,
            ..Task::new(Way::PageFault, JOB)
        };
        let name = format_args!("fault from=program by=access page={why}");
        rows.row(name, &task, Long(form.parts));
        let LastEntry { level, value } = SAID.borrow().last_entry;
        let expected = u64::from(missing_in.is_none());
        rows.check(name, "page is there", value & PRESENT, expected);
        if let Some(expected) = missing_in {
            rows.check(name, "missing in table", level, expected);
        }
    }
}

fn of_kernel(rows: &mut Rows) {
    let source = AtomicU64::new(0);
    let mut to = 0_u8;
    let mut copy = |from: u64, length: u64, expected: u64| {
        // SAFETY: at most one byte, into `to`. The other side is a byte of the kernel, or an address
        // of the lower half, where the copy may fault.
        expected ^ unsafe { copy_bytes(&raw mut to, from as *const u8, length) }
    };
    let there = source.as_ptr() as u64;
    let name = format_args!("fault from=kernel by=none");
    let what = "stac, copy of 1 byte, clac";
    rows.row_in_kernel(name, JOB, what, 0, || copy(there, 1, 0));
    let name = format_args!("fault from=kernel by=copy handler=of_kernel");
    let what = "the same with a page fault, until the copy has returned";
    entries::set_swaps(false);
    rows.row_in_kernel(name, JOB, what, NOTHING_NEAR, || {
        copy(NOTHING_NEAR, 1, COPY_FAULT)
    });
    let name = format_args!("fault from=kernel by=copy handler=least");
    let what = "the same, and the handler only changes the address and rax";
    set_handler(PAGE_FAULT, go_on_behind_copy);
    rows.row_in_kernel(name, JOB, what, NOTHING_NEAR, || {
        copy(NOTHING_NEAR, 1, OTHER_FAULT)
    });
    let name = format_args!("fault from=kernel by=access handler=least");
    let what = "one instruction that reads, and the handler only skips it";
    set_handler(PAGE_FAULT, go_on_behind_access);
    rows.row_in_kernel(name, JOB, what, NOTHING_NEAR, || {
        // SAFETY: reads nothing: the handler goes on behind the 2 bytes of the instruction.
        unsafe {
            asm!("mov al, [rdi]", in("rdi") NOTHING_NEAR, out("al") _, options(nostack));
        }
        last_address() ^ NOTHING_NEAR
    });
    entries::set_swaps(false);
}

/// Not what the handler of the kernel returns, so that the two can be told apart.
const OTHER_FAULT: u64 = COPY_FAULT ^ 1;

/// Every page fault is taken for one of the copy.
#[unsafe(naked)]
extern "C" fn go_on_behind_copy() {
    naked_asm!(
        "add rsp, 8",
        "lea rax, [rip + copy_ends]",
        "mov [rsp], rax",
        "movabs rax, {fault}",
        "iretq",
        fault = const OTHER_FAULT,
    )
}

#[unsafe(naked)]
extern "C" fn go_on_behind_access() {
    naked_asm!("add rsp, 8", "add qword ptr [rsp], 2", "iretq")
}

/// So that the address of an earlier page fault is not taken for a new one.
pub fn forget_address() {
    // SAFETY: only page faults use the register, and there is none now.
    unsafe { asm!("mov cr2, {}", in(reg) 0_u64, options(nomem, nostack, preserves_flags)) };
}

/// The address of the last page fault.
pub fn last_address() -> u64 {
    let address;
    // SAFETY: only reads the register.
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };
    address
}
