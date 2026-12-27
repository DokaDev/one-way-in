// SPDX-License-Identifier: GPL-2.0-or-later
//! The kernel's own segment table and task state segment. In 64-bit mode the latter is only a list
//! of stacks: one that the CPU changes to when it comes from a program, and seven that a gate of the
//! interrupt table can name, to which it changes whatever the current stack is.

use core::arch::asm;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use crate::stacks::Stack;

/// `SYSCALL` takes the first two one after the other, `SYSRET` the two of the programs in the other
/// order, and one place before them that is for 32-bit code. Here it is empty.
pub const CODE: u16 = 0x08;
const DATA: u16 = 0x10;
/// With the lowest two bits set, as a program has them in its registers.
pub const PROGRAM_DATA: u16 = 0x20 | 3;
pub const PROGRAM_CODE: u16 = 0x28 | 3;
const TASK: u16 = 0x30;

/// Number of the stack that only the double fault uses.
pub const DOUBLE_FAULT_STACK: u8 = 1;

/// The task state segment takes two places.
static SEGMENTS: [AtomicU64; 8] = [
    AtomicU64::new(0),
    AtomicU64::new(0x00af_9b00_0000_ffff),
    AtomicU64::new(0x00cf_9300_0000_ffff),
    AtomicU64::new(0),
    AtomicU64::new(0x00cf_f300_0000_ffff),
    AtomicU64::new(0x00af_fb00_0000_ffff),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

/// 104 bytes. In 32-bit words, because its 64-bit fields are not aligned.
static TASK_STATE: [AtomicU32; 26] = [const { AtomicU32::new(0) }; 26];

/// The operand of `lgdt` and `lidt`.
#[repr(C, packed)]
pub struct Table {
    limit: u16,
    address: u64,
}

impl Table {
    pub fn new<const LEN: usize>(entries: &'static [AtomicU64; LEN]) -> Table {
        Table {
            limit: size_of_val(entries) as u16 - 1,
            address: entries.as_ptr() as u64,
        }
    }
}

pub fn start() {
    set_stack(0x24, DOUBLE_FAULT_STACK - 1, Stack::DoubleFault.range().end);
    // There is no table of allowed ports: it would start behind the end of the segment.
    let size = size_of_val(&TASK_STATE) as u32;
    TASK_STATE[25].store(size << 16, Relaxed);

    let base = TASK_STATE.as_ptr() as u64;
    // Present, type 9: a task state segment that is not in use yet.
    let low =
        u64::from(size - 1) | (base & 0xff_ffff) << 16 | 0x89 << 40 | (base >> 24 & 0xff) << 56;
    SEGMENTS[6].store(low, Relaxed);
    SEGMENTS[7].store(base >> 32, Relaxed);

    let table = Table::new(&SEGMENTS);
    // SAFETY: code and data have the numbers and the meaning they had with the loader, all tables
    // are static, and `retfq` takes the two values pushed before it.
    unsafe {
        asm!(
            "lgdt [{table}]",
            "push {code}",
            "lea {next}, [rip + 2f]",
            "push {next}",
            "retfq",
            "2:",
            "mov ss, {data:e}",
            // In 64-bit mode they have no meaning, but a program could read what is in them.
            "mov ds, {none:e}",
            "mov es, {none:e}",
            "mov fs, {none:e}",
            "mov gs, {none:e}",
            "lldt {none:x}",
            "ltr {task:x}",
            table = in(reg) &table,
            code = const CODE,
            next = out(reg) _,
            data = in(reg) u32::from(DATA),
            none = in(reg) 0_u32,
            task = in(reg) u32::from(TASK),
        );
    }
}

/// Where the CPU puts what it pushes when it comes from a program.
pub fn set_stack_from_programs(top: u64) {
    set_stack(0x04, 0, top);
}

/// `first` is the offset of the list.
fn set_stack(first: usize, number: u8, top: u64) {
    let word = first / 4 + usize::from(number) * 2;
    TASK_STATE[word].store(top as u32, Relaxed);
    TASK_STATE[word + 1].store((top >> 32) as u32, Relaxed);
}
