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
pub const SYSRET_BASE: u16 = 0x18 | 3;
/// With the lowest two bits set, as a program has them in its registers.
pub const PROGRAM_DATA: u16 = 0x20 | 3;
pub const PROGRAM_CODE: u16 = 0x28 | 3;
const TASK: u16 = 0x30;

/// Of the call gate. Programs name it with the lowest two bits set.
const CALL_GATE: u16 = 0x40;

/// Numbers of the stacks in the task state segment, for the exceptions that can come while the CPU is
/// on no stack of the kernel.
pub const DOUBLE_FAULT_STACK: u8 = 1;
pub const DEBUG_STACK: u8 = 2;
pub const NMI_STACK: u8 = 3;

/// The task state segment and the call gate take two places each.
static SEGMENTS: [AtomicU64; 10] = [
    AtomicU64::new(0),
    AtomicU64::new(0x00af_9b00_0000_ffff),
    AtomicU64::new(0x00cf_9300_0000_ffff),
    AtomicU64::new(0),
    AtomicU64::new(0x00cf_f300_0000_ffff),
    AtomicU64::new(0x00af_fb00_0000_ffff),
    AtomicU64::new(0),
    AtomicU64::new(0),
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
    for (number, stack) in [
        (DOUBLE_FAULT_STACK, Stack::DoubleFault),
        (DEBUG_STACK, Stack::Debug),
    ] {
        set_stack(0x24, number - 1, stack.range().end);
    }
    set_stack(0x24, NMI_STACK - 1, nmi_stack_top());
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

/// Two words are left above the frames, so that they stay aligned. The first one is `value`.
pub fn set_above_nmi_stack(value: u64) {
    // SAFETY: inside the stack, and nothing else uses the word.
    unsafe { (nmi_stack_top() as *mut u64).write_volatile(value) };
}

pub fn nmi_stack_top() -> u64 {
    Stack::Nmi.range().end - 16
}

/// Whether the CPU has the segment table of `start`. With one for each CPU its address would say which
/// CPU this is.
pub fn is_own_table_in_use() -> bool {
    let mut table = Table {
        limit: 0,
        address: 0,
    };
    // SAFETY: writes the 10 bytes of the operand.
    unsafe { asm!("sgdt [{}]", in(reg) &raw mut table, options(nostack, preserves_flags)) };
    table.address == SEGMENTS.as_ptr() as u64
}

/// Programs get into the kernel at `entry` with a far call, or no longer.
pub fn set_call_gate(entry: Option<extern "C" fn()>) {
    let (low, high) = entry.map_or((0, 0), |entry| {
        let entry = entry as usize as u64;
        // Present, for programs, type 12. It has no number of a stack, as a gate for interrupts can.
        let low =
            entry & 0xffff | u64::from(CODE) << 16 | 0xec << 40 | (entry >> 16 & 0xffff) << 48;
        (low, entry >> 32)
    });
    let place = usize::from(CALL_GATE) / 8;
    SEGMENTS[place].store(low, Relaxed);
    SEGMENTS[place + 1].store(high, Relaxed);
}

/// `ds`, `es`, `fs`, `gs`, 16 bits each. In 64-bit mode they have no meaning, but a program can put
/// something there, and another one could read it.
pub fn data() -> u64 {
    let (ds, es, fs, gs): (u32, u32, u32, u32);
    // SAFETY: only reads them.
    unsafe {
        asm!(
            "mov {:e}, ds", "mov {:e}, es", "mov {:e}, fs", "mov {:e}, gs",
            out(reg) ds, out(reg) es, out(reg) fs, out(reg) gs,
            options(nomem, nostack, preserves_flags),
        );
    }
    [gs, fs, es, ds]
        .iter()
        .fold(0, |all, one| all << 16 | u64::from(*one))
}

/// Loads what `data` has returned, or 0. Interrupts are off.
pub fn set_data(segments: u64) {
    // Loading them takes longer than looking, and in most cases it is 0 on both sides.
    if segments == data() {
        return;
    }
    // SAFETY: a program had loaded them, so the kernel can. It does not use them.
    unsafe {
        asm!(
            "mov ds, {all:e}",
            "shr {all}, 16",
            "mov es, {all:e}",
            "shr {all}, 16",
            "mov fs, {all:e}",
            "shr {all}, 16",
            // This changes the base too, which must not be that of the kernel then.
            "swapgs",
            "mov gs, {all:e}",
            "swapgs",
            all = inout(reg) segments => _,
            options(nomem, nostack),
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
