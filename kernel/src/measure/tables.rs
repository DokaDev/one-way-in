// SPDX-License-Identifier: GPL-2.0-or-later
//! Other page tables for the kernel than for the program: `CR3` is written on the way in and on the way
//! out. Here both have all of the kernel, so the entries can write it at any place, and the time is
//! that of the writing and of what is missing in the TLB afterwards.
//!
//! This also has the pages that programs have together.

use core::arch::asm;
use core::sync::atomic::Ordering::Relaxed;

use crate::cpu;
use crate::entries::Way;
use crate::measured::{Job, PAGES_TOGETHER, TOGETHER, Work};
use crate::memory::{self, Page};
use crate::pages::{ADDRESS, NOT_EXECUTABLE, PRESENT, UPPER_HALF, USER, WRITABLE};

use super::forms::{self, Form, PAGE_TABLES, TABLES, WHOLE_INTERRUPT, WHOLE_SYSRET};
use super::{Ns, Rows, Task};

/// In an entry that leads to memory: `CR3` can be written without removing the translation.
const GLOBAL: u64 = 1 << 8;
/// In an entry above the lowest table: it leads to memory and not to another table.
const LARGE: u64 = 1 << 7;

pub fn all(rows: &mut Rows) {
    const WAYS: [(Way, [Form; 2]); 2] = [
        (
            Way::Interrupt,
            [
                forms::interrupt::<WHOLE_INTERRUPT>(),
                forms::interrupt::<{ WHOLE_INTERRUPT | TABLES }>(),
            ],
        ),
        (
            Way::SyscallSysret,
            [
                forms::syscall::<WHOLE_SYSRET>(),
                forms::syscall::<{ WHOLE_SYSRET | TABLES }>(),
            ],
        ),
    ];
    let job = |work, size| Job {
        work,
        rounds: if size > 8 { 10 } else { 100 },
        size,
        tries: 500,
    };
    for size in [1, 8, 64, 512] {
        let name = format_args!("tables way=none pages={size}");
        let task = Task::new(Way::Interrupt, job(Work::Read, size));
        rows.row(name, &task, "one word read from each page");
    }
    for global in [false, true] {
        let entries = set_global(global);
        println!("GLOBAL kernel={global} entries={entries}");
        let name = format_args!("global kernel={global}");
        let bit = last_entry(PAGES.as_ptr() as u64).value & GLOBAL;
        rows.check(name, "bit in the entry", bit, u64::from(global) * GLOBAL);
        let bit = super::cr4() & GLOBAL_PAGES as u64;
        let expected = u64::from(global) * GLOBAL_PAGES as u64;
        rows.check(name, "bit in cr4", bit, expected);
        for (way, forms) in WAYS {
            for size in [0, 1, 8, 64, 512] {
                let [same, other] = forms.map(|form| {
                    let tables = if form.parts.has(TABLES) {
                        "other"
                    } else {
                        "same"
                    };
                    let name = format_args!(
                        "tables way={way} kernel_global={global} tables={tables} pages={size}"
                    );
                    let task = Task {
                        form: Some(form),
                        ..Task::new(way, job(Work::RequestAndRead, size))
                    };
                    let what = "the request, then one word read from each page";
                    let times = rows.row(name, &task, what);
                    times.map_or(Ns::ZERO, |times| Ns::of(times.median, task.job.rounds))
                });
                println!(
                    "TABLES way={way} kernel_global={global} pages={size} longer_by={}",
                    other - same
                );
            }
        }
    }
    set_global(false);
}

/// The tables for the entries that write `CR3`. Called on the main stack, then when a program begins.
pub fn set_for_forms(is_program: bool) {
    PAGE_TABLES[usize::from(is_program)].store(cpu::page_tables(), Relaxed);
}

/// For all pages of the kernel, in the tables that all programs share with it. Returns how many entries
/// there are.
fn set_global(global: bool) -> u64 {
    let entries = set_in_table(cpu::page_tables() & ADDRESS, 3, global);
    // SAFETY: the bit only says that the CPU keeps translations of entries with `GLOBAL`. Changing it
    // removes all of them, and it was not set before.
    unsafe {
        asm!(
            "mov {word}, cr4",
            "and {word}, {others}",
            "mov cr4, {word}",
            "or {word}, {bit}",
            "mov cr4, {word}",
            word = out(reg) _,
            others = const !GLOBAL_PAGES,
            bit = in(reg) if global { GLOBAL_PAGES as u64 } else { 0 },
            options(nostack),
        );
    }
    entries
}

/// Bit in `CR4`.
const GLOBAL_PAGES: i64 = 1 << 7;

/// `level` is 3 for the highest table.
fn set_in_table(table: u64, level: u64, global: bool) -> u64 {
    let first = if level == 3 { UPPER_HALF as u64 } else { 0 };
    let mut count = 0;
    for index in first..512 {
        // SAFETY: a table of the kernel.
        let entry = unsafe { memory::entry(table + index * 8) };
        let value = entry.load(Relaxed);
        if value & PRESENT == 0 {
            continue;
        }
        if level == 0 || value & LARGE != 0 {
            let value = if global {
                value | GLOBAL
            } else {
                value & !GLOBAL
            };
            entry.store(value, Relaxed);
            count += 1;
        } else {
            count += set_in_table(value & ADDRESS, level - 1, global);
        }
    }
    count
}

/// Where the way through the tables ends for an address: at an entry that leads to memory or to nothing.
#[derive(Clone, Copy)]
pub struct LastEntry {
    /// 0 is the lowest table.
    pub level: u64,
    pub value: u64,
}

/// In the tables in use.
pub fn last_entry(address: u64) -> LastEntry {
    let mut table = cpu::page_tables() & ADDRESS;
    let mut level = 3;
    loop {
        let index = (address >> (12 + 9 * level)) % 512;
        // SAFETY: a table in use.
        let value = unsafe { memory::entry(table + index * 8) }.load(Relaxed);
        if level == 0 || value & PRESENT == 0 || value & LARGE != 0 {
            return LastEntry { level, value };
        }
        table = value & ADDRESS;
        level -= 1;
    }
}

/// Three tables, from the highest one of a program on, and the pages.
static LEADING_THERE: [Page; 3] = [const { Page::empty() }; 3];
static PAGES: [Page; PAGES_TOGETHER] = [const { Page::empty() }; PAGES_TOGETHER];

pub fn clear_together() {
    let words = PAGES.iter().flat_map(|page| &page.0);
    words.for_each(|word| word.store(0, Relaxed));
}

/// Puts them into the tables in use, which are those of a program that has nothing there.
pub fn map_together() {
    const { assert!(TOGETHER == 1 << 39 && PAGES_TOGETHER == 512) };
    let to_table = |page: &'static Page| page.physical() | PRESENT | WRITABLE | USER;
    let [third, second, lowest] = &LEADING_THERE;
    for (entry, page) in lowest.0.iter().zip(&PAGES) {
        entry.store(to_table(page) | NOT_EXECUTABLE, Relaxed);
    }
    second.0[0].store(to_table(lowest), Relaxed);
    third.0[0].store(to_table(second), Relaxed);
    // SAFETY: the tables in use.
    let entry = unsafe { memory::entry((cpu::page_tables() & ADDRESS) + 8) };
    entry.store(to_table(third), Relaxed);
}
