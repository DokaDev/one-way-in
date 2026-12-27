// SPDX-License-Identifier: GPL-2.0-or-later
//! What is in the registers before and after a request.

use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::agreed::{ASK, FINISHED, GATE, Instruction, VECTOR, WRONG};
use crate::call::Calls;
use crate::numbers::{REFUSED, Request};
use crate::time;

/// In the order of the names in `agreed`, up to `rflags`.
const COUNT: usize = 17;
const RAX: usize = 0;
const RCX: usize = 2;
const R11: usize = 10;
const RSP: usize = 15;
const RFLAGS: usize = 16;
const VECTORS: usize = 17;
const SEGMENTS: usize = 18;
const GS_BASE: usize = 19;

/// Flags: bit 1 is always set, and interrupts are on.
const ALWAYS: u64 = 1 << 1 | 1 << 9;
/// Flags that calculations change: carry, parity, adjust, zero, sign, overflow.
const ARITHMETIC: u64 = 0x8d5;

/// Those that a request leaves as they are.
const PRESERVED: [usize; 7] = [1, 6, 11, 12, 13, 14, RSP];
/// Number and arguments.
const ARGUMENTS: [usize; 6] = [5, 4, 3, 9, 7, 8];

static GIVEN: [AtomicU64; COUNT] = [const { AtomicU64::new(0) }; COUNT];
static FOUND: [AtomicU64; COUNT] = [const { AtomicU64::new(0) }; COUNT];
/// The stack pointer that the function needs to return.
static KEPT: AtomicU64 = AtomicU64::new(0);

/// Loads all registers from `GIVEN`, goes into the kernel and writes down in `FOUND` what is in them
/// then. The flags are taken from the stack that `GIVEN` names, directly before the instruction, or
/// not at all. Returns the address of the next instruction.
macro_rules! over_request {
    ($name:ident, $flags:literal, $instruction:literal $(, $operand:ident = const $value:expr)*) => {
        #[unsafe(naked)]
        extern "C" fn $name() -> u64 {
            naked_asm!(
                "push rbx",
                "push rbp",
                "push r12",
                "push r13",
                "push r14",
                "push r15",
                "mov [rip + {kept}], rsp",
                "mov rax, [rip + {given}]",
                "mov rbx, [rip + {given} + 1 * 8]",
                "mov rcx, [rip + {given} + 2 * 8]",
                "mov rdx, [rip + {given} + 3 * 8]",
                "mov rsi, [rip + {given} + 4 * 8]",
                "mov rdi, [rip + {given} + 5 * 8]",
                "mov rbp, [rip + {given} + 6 * 8]",
                "mov r8, [rip + {given} + 7 * 8]",
                "mov r9, [rip + {given} + 8 * 8]",
                "mov r10, [rip + {given} + 9 * 8]",
                "mov r11, [rip + {given} + 10 * 8]",
                "mov r12, [rip + {given} + 11 * 8]",
                "mov r13, [rip + {given} + 12 * 8]",
                "mov r14, [rip + {given} + 13 * 8]",
                "mov r15, [rip + {given} + 14 * 8]",
                "mov rsp, [rip + {given} + 15 * 8]",
                $flags,
                $instruction,
                "2:",
                "mov [rip + {found}], rax",
                "mov [rip + {found} + 1 * 8], rbx",
                "mov [rip + {found} + 2 * 8], rcx",
                "mov [rip + {found} + 3 * 8], rdx",
                "mov [rip + {found} + 4 * 8], rsi",
                "mov [rip + {found} + 5 * 8], rdi",
                "mov [rip + {found} + 6 * 8], rbp",
                "mov [rip + {found} + 7 * 8], r8",
                "mov [rip + {found} + 8 * 8], r9",
                "mov [rip + {found} + 9 * 8], r10",
                "mov [rip + {found} + 10 * 8], r11",
                "mov [rip + {found} + 11 * 8], r12",
                "mov [rip + {found} + 12 * 8], r13",
                "mov [rip + {found} + 13 * 8], r14",
                "mov [rip + {found} + 14 * 8], r15",
                "mov [rip + {found} + 15 * 8], rsp",
                "mov rsp, [rip + {kept}]",
                "pushfq",
                "pop [rip + {found} + 16 * 8]",
                "push 2",
                "popfq",
                "lea rax, [rip + 2b]",
                "pop r15",
                "pop r14",
                "pop r13",
                "pop r12",
                "pop rbp",
                "pop rbx",
                "ret",
                $($operand = const $value,)*
                kept = sym KEPT,
                given = sym GIVEN,
                found = sym FOUND,
            )
        }
    };
}

over_request!(interrupt, "", "int {vector}", vector = const VECTOR);
over_request!(interrupt_flags, "popfq", "int {vector}", vector = const VECTOR);
over_request!(syscall, "", "syscall");
over_request!(syscall_flags, "popfq", "syscall");
over_request!(gate, "", "call fword ptr [rip + GATE_ADDRESS]");
over_request!(gate_flags, "popfq", "call fword ptr [rip + GATE_ADDRESS]");
over_request!(undefined, "", "ud2");
over_request!(undefined_flags, "popfq", "ud2");
over_request!(access, "", "test [{ask}], al", ask = const ASK);
over_request!(access_flags, "popfq", "test [{ask}], al", ask = const ASK);

fn over(calls: Calls, flags: bool, given: &[u64; COUNT]) -> ([u64; COUNT], u64) {
    for (word, value) in GIVEN.iter().zip(given) {
        word.store(*value, Relaxed);
    }
    let next = match (calls.0, flags) {
        (Instruction::Interrupt, false) => interrupt(),
        (Instruction::Interrupt, true) => interrupt_flags(),
        (Instruction::Syscall, false) => syscall(),
        (Instruction::Syscall, true) => syscall_flags(),
        (Instruction::Gate, false) => gate(),
        (Instruction::Gate, true) => gate_flags(),
        (Instruction::Undefined, false) => undefined(),
        (Instruction::Undefined, true) => undefined_flags(),
        (Instruction::Access, false) => access(),
        (Instruction::Access, true) => access_flags(),
    };
    (FOUND.each_ref().map(|word| word.load(Relaxed)), next)
}

/// Different for each owner, turn and register, in all bits. The factor is odd, so no two products
/// are the same.
fn known(owner: u64, turn: u64, register: usize) -> u64 {
    ((turn << 16) + (owner << 8) + register as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// One bit for each register that a request for a sum has left as it must not.
fn wrong(given: &[u64; COUNT], found: &[u64; COUNT], next: u64, flags: u64) -> u64 {
    let sum = ARGUMENTS
        .iter()
        .fold(0_u64, |sum, register| sum.wrapping_add(given[*register]));
    let mut wrong = 0;
    for register in 0..RFLAGS {
        let right = match register {
            RAX => found[RAX] == sum & !REFUSED,
            _ if PRESERVED.contains(&register) => found[register] == given[register],
            // `SYSRET` needs them for what the program knows already.
            RCX => [0, next].contains(&found[RCX]),
            R11 => [0, flags].contains(&found[R11]),
            _ => found[register] == 0,
        };
        wrong |= u64::from(!right) << register;
    }
    wrong
}

/// For `wrong`, where nobody has set flags: always the same but for those that results of calculations
/// leave.
fn plain_flags(found: &[u64; COUNT]) -> u64 {
    ALWAYS | found[R11] & ARITHMETIC
}

/// Goes on until the time is over or something is wrong.
pub fn all(calls: Calls, argument: u64) -> u64 {
    let owner = argument & 0xff;
    let end = time() + (argument >> 8);
    let vectors = core::array::from_fn(|word| known(owner, 0, 32 + word));
    // Another way of rounding for each, all exceptions masked.
    let control = [0x1f80 | (owner % 4) << 13, 0x037f | (owner % 4) << 10];
    load_vectors(&vectors, &control);
    let segments = [owner % 2 * 0x23; 4];
    load_segments(&segments);
    let mut turn = 0;
    loop {
        turn += 1;
        let mut given = core::array::from_fn(|register| known(owner, turn, register));
        given[RAX] = Request::Sum as u64;
        let (found, next) = over(calls, false, &given);
        let mut wrong = wrong(&given, &found, next, plain_flags(&found));
        let (found_vectors, found_control) = read_vectors();
        wrong |= u64::from(found_vectors != vectors || found_control != control) << VECTORS;
        wrong |= u64::from(read_segments() != segments) << SEGMENTS;
        wrong |= u64::from(!gs_starts_at_0()) << GS_BASE;
        if wrong != 0 {
            return wrong << WRONG | turn << 32;
        }
        if time() > end {
            return FINISHED | turn << 32;
        }
    }
}

/// Sets the flags, asks for a sum, and looks at registers and flags.
pub fn flags(calls: Calls, flags: u64) -> u64 {
    /// After the exception that it leads to the kernel takes it back.
    const TRAP: u64 = 1 << 8;
    /// Only the kernel can change it.
    const LEVEL: u64 = 0b11 << 12;

    let stack = [flags];
    let mut given = core::array::from_fn(|register| known(1, 1, register));
    given[RAX] = Request::Sum as u64;
    given[RSP] = &raw const stack as u64;
    let (found, next) = over(calls, true, &given);
    given[RSP] += 8;
    let before = flags & !LEVEL | ALWAYS;
    let mut wrong = wrong(&given, &found, next, before);
    let after = found[RFLAGS] & !ARITHMETIC;
    wrong |= u64::from(after != before & !TRAP) << RFLAGS;
    if wrong != 0 {
        return wrong << WRONG;
    }
    FINISHED
}

pub fn flags_often(calls: Calls, value: u64, count: u64) -> u64 {
    let ends = (0..count).map(|_| flags(calls, value));
    ends.fold(FINISHED, |all, end| if all == FINISHED { end } else { all })
}

/// Is cut off at any place of its loop, and has to find everything unchanged.
pub fn spin(flags: u64, time_left: u64) -> u64 {
    let given: [u64; 13] = core::array::from_fn(|register| known(3, 1, register));
    let segments = [0x23; 4];
    load_segments(&segments);
    let mut found = [0_u64; 15];
    // SAFETY: writes only to `found` and to the stack. Between the two `popfq` nothing depends on the
    // flags. All registers but the stack pointer are written down before and loaded again.
    unsafe {
        asm!(
            "push rbx",
            "push rbp",
            "push rdi",
            "push rsi",
            "push rdx",
            "mov rbx, rcx",
            ".irp n, 12,11,10,9,8,7,6,5,4,3,2,1,0",
            "push [rbx + 8 * \\n]",
            ".endr",
            "pop rax", "pop rbx", "pop rdx", "pop rsi", "pop rdi", "pop rbp", "pop r8", "pop r9",
            "pop r10", "pop r11", "pop r12", "pop r13", "pop r14",
            "mov r15, rsp",
            "pop rcx",
            "popfq",
            "3:",
            "dec rcx",
            "jnz 3b",
            "pushfq",
            "sub rsp, 8",
            "push r15", "push r14", "push r13", "push r12", "push r11", "push r10", "push r9", "push r8",
            "push rbp", "push rdi", "push rsi", "push rdx", "push rbx", "push rax",
            // Flags as the compiled code needs them, then all of it to `found`.
            "push 2",
            "popfq",
            "mov rdi, [rsp + 16 * 8]",
            "mov rsi, rsp",
            "mov ecx, 14",
            "rep movsq",
            "mov rax, [rsp + 15 * 8]",
            "mov [rdi], rax",
            "add rsp, 17 * 8",
            "pop rbp",
            "pop rbx",
            inout("rdi") found.as_mut_ptr() => _,
            inout("rsi") flags | ALWAYS => _,
            inout("rdx") time_left => _,
            inout("rcx") given.as_ptr() => _,
            out("rax") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _, out("r12") _,
            out("r13") _, out("r14") _, out("r15") _,
        );
    }
    let same = found[..13] == given && read_segments() == segments;
    if same && found[14] & !ARITHMETIC == flags | ALWAYS {
        FINISHED
    } else {
        0
    }
}

/// As after a reset, and the segments are empty.
pub fn are_vectors_new() -> bool {
    let (vectors, [control, control_x87]) = read_vectors();
    vectors == [0; 16 * 4]
        && control as u32 == 0x1f80
        && control_x87 as u16 == 0x37f
        && read_segments() == [0; 4]
}

pub fn stack_pointer(calls: Calls, stack_pointer: u64) -> u64 {
    let mut given = core::array::from_fn(|register| known(1, 1, register));
    given[RAX] = Request::Sum as u64;
    given[RSP] = stack_pointer;
    let (found, next) = over(calls, false, &given);
    match wrong(&given, &found, next, plain_flags(&found)) {
        0 => FINISHED,
        wrong => wrong << WRONG,
    }
}

type Vectors = [u64; 16 * 4];

/// All 256 bits of the 16 registers, their control register, and the control word of the x87 unit.
fn load_vectors(vectors: &Vectors, control: &[u64; 2]) {
    // SAFETY: the compiled code does not use these registers. The kernel only starts programs on a
    // CPU that has them.
    unsafe {
        asm!(
            ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15",
            "vmovdqu ymm\\n, [{vectors} + 32 * \\n]",
            ".endr",
            "ldmxcsr [{control}]",
            "fldcw [{control} + 8]",
            vectors = in(reg) vectors,
            control = in(reg) control,
            options(nostack, readonly, preserves_flags),
        );
    }
}

fn read_vectors() -> (Vectors, [u64; 2]) {
    let mut vectors = [0; 16 * 4];
    let mut control = [0; 2];
    // SAFETY: writes to the two arrays only.
    unsafe {
        asm!(
            ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15",
            "vmovdqu [{vectors} + 32 * \\n], ymm\\n",
            ".endr",
            "stmxcsr [{control}]",
            "fnstcw [{control} + 8]",
            vectors = in(reg) &mut vectors,
            control = in(reg) &mut control,
            options(nostack, preserves_flags),
        );
    }
    (vectors, control)
}

/// `ds`, `es`, `fs`, `gs`: 0 or the data segment of the programs. They have no meaning, but keep what
/// is put there.
fn load_segments(segments: &[u64; 4]) {
    let [ds, es, fs, gs] = segments;
    // SAFETY: both values are allowed, and the compiled code does not use the segments.
    unsafe {
        asm!(
            "mov ds, {:e}", "mov es, {:e}", "mov fs, {:e}", "mov gs, {:e}",
            in(reg) *ds, in(reg) *es, in(reg) *fs, in(reg) *gs,
            options(nomem, nostack, preserves_flags),
        );
    }
}

fn read_segments() -> [u64; 4] {
    let (ds, es, fs, gs): (u64, u64, u64, u64);
    // SAFETY: only reads them.
    unsafe {
        asm!(
            "mov {:e}, ds", "mov {:e}, es", "mov {:e}, fs", "mov {:e}, gs",
            out(reg) ds, out(reg) es, out(reg) fs, out(reg) gs,
            options(nomem, nostack, preserves_flags),
        );
    }
    [ds, es, fs, gs]
}

/// Reads the same word with the segment and without it. If the base were one of the kernel, this would
/// end in a page fault.
pub fn gs_starts_at_0() -> bool {
    static WORD: AtomicU64 = AtomicU64::new(0x1234_5678_9abc_def0);
    let word: u64;
    // SAFETY: only reads.
    unsafe {
        asm!("mov {}, gs:[{}]", out(reg) word, in(reg) &WORD, options(readonly, nostack, preserves_flags));
    }
    word == WORD.load(Relaxed)
}

// The operand of the far call, in the constants. The CPU does not look at the offset.
core::arch::global_asm!(
    ".pushsection .rodata.gate, \"a\", @progbits",
    ".balign 8",
    ".global GATE_ADDRESS",
    "GATE_ADDRESS:",
    ".long 0",
    ".short {gate}",
    ".popsection",
    gate = const GATE,
);
