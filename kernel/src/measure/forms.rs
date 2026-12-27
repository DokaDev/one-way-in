// SPDX-License-Identifier: GPL-2.0-or-later
//! Entries for the request for nothing that are put together from parts. The parts are those of the
//! entries in entries.rs, in the same order. Name and code of a form come from the same number.

use core::arch::naked_asm;
use core::fmt;
use core::slice;
use core::sync::atomic::AtomicU64;

use crate::agreed::{ASK, ASK_LENGTH, Instruction};
use crate::entries::{ASKS, STACKS, Way, clear_alignment_check};
use crate::exceptions::PAGE_FAULT;
use crate::requests::request;
use crate::segments::{PROGRAM_CODE, PROGRAM_DATA};

/// What an entry does between the instruction of the program and the one that goes back.
#[derive(Clone, Copy, PartialEq)]
pub struct Parts(pub u32);

pub const FAULT: u32 = 1 << 0;
pub const FROM: u32 = 1 << 1;
pub const ADDRESS: u32 = 1 << 2;
pub const SWAPGS: u32 = 1 << 3;
pub const CLAC: u32 = 1 << 4;
pub const CLD: u32 = 1 << 5;
pub const STACK: u32 = 1 << 6;
pub const FRAME: u32 = 1 << 7;
pub const TABLES: u32 = 1 << 8;
pub const SAVE: u32 = 1 << 9;
pub const STI: u32 = 1 << 10;
pub const REQUEST: u32 = 1 << 11;
pub const CLEAR: u32 = 1 << 12;
pub const CLI: u32 = 1 << 13;
pub const IRETQ: u32 = 1 << 14;

const NAMES: [(u32, &str, &str); 14] = [
    (
        FROM,
        "from",
        "test of the code segment and of what means a request",
    ),
    (ADDRESS, "address", "cr2 compared"),
    (FAULT, "fault", "error code dropped, instruction skipped"),
    (SWAPGS, "swapgs", "swapgs twice"),
    (CLAC, "clac", "clac"),
    (CLD, "cld", "cld"),
    (
        STACK,
        "stack",
        "stack changed twice, 3 words pushed and popped",
    ),
    (FRAME, "frame", "2 words more, as iretq takes them"),
    (TABLES, "tables", "cr3 written twice"),
    (SAVE, "save", "15 registers pushed and popped"),
    (STI, "sti", "sti"),
    (REQUEST, "request", "the table of requests"),
    (CLEAR, "clear", "registers set to 0"),
    (CLI, "cli", "cli"),
];

/// What the entries of the kernel do on this way.
pub fn of_kernel(way: Way, swaps: bool) -> Parts {
    let parts = match way {
        Way::SyscallSysret => WHOLE_SYSRET,
        Way::SyscallIretq => WHOLE_IRETQ,
        Way::PageFault => WHOLE_FAULT,
        _ => WHOLE_INTERRUPT,
    };
    Parts(if swaps { parts | SWAPGS | CLI } else { parts })
}

pub const WHOLE_INTERRUPT: u32 = CLAC | CLD | STI | REQUEST | CLEAR | IRETQ;
pub const WHOLE_FAULT: u32 = WHOLE_INTERRUPT | FROM | ADDRESS | FAULT;
pub const WHOLE_SYSRET: u32 = STACK | STI | REQUEST | CLEAR | CLI;
pub const WHOLE_IRETQ: u32 = STACK | FRAME | STI | REQUEST | CLEAR | IRETQ;

impl Parts {
    pub fn has(self, part: u32) -> bool {
        self.0 & part != 0
    }

    /// The short names or the long ones. All end with the instruction that goes back.
    fn write(self, f: &mut fmt::Formatter, long: bool, between: &str) -> fmt::Result {
        for (part, name, what) in NAMES {
            if self.has(part) {
                write!(f, "{}{between}", if long { what } else { name })?;
            }
        }
        f.write_str(if self.has(IRETQ) { "iretq" } else { "sysretq" })
    }
}

/// For the name of a row.
impl fmt::Display for Parts {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.write(f, false, "+")
    }
}

/// For what is in it.
pub struct Long(pub Parts);

impl fmt::Display for Long {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.write(f, true, ", ")
    }
}

const RAX: usize = 0;
const RCX: usize = 1;
const R11: usize = 8;

impl Parts {
    /// What a program finds in `rax`, `rcx`, `rdx`, `rsi`, `rdi`, `r8` to `r11` after it had `before`
    /// there and has asked for the sum of its arguments. `None`: anything. `behind` is the address
    /// behind the instruction that went in.
    pub fn after(
        self,
        instruction: Instruction,
        before: [u64; 9],
        behind: u64,
    ) -> [Option<u64>; 9] {
        let mut entered = before.map(Some);
        if instruction == Instruction::Syscall {
            // The CPU has put the address and the flags there.
            (entered[RCX], entered[R11]) = (Some(behind), None);
        }
        let mut after = match () {
            () if self.has(SAVE) => entered,
            () if self.has(CLEAR) => [Some(0); 9],
            () if self.has(REQUEST) => [None; 9],
            () => entered,
        };
        if !self.has(IRETQ) {
            (after[RCX], after[R11]) = (Some(behind), None);
        }
        // rdx, rsi, rdi, r8, r9, r10.
        let sum = before[2..8].iter().sum();
        after[RAX] = Some(if self.has(REQUEST) { sum } else { before[RAX] });
        after
    }
}

/// An entry, and with which instruction programs get to it.
#[derive(Clone, Copy)]
pub struct Form {
    pub instruction: Instruction,
    pub parts: Parts,
    pub entry: extern "C" fn(),
}

pub const fn interrupt<const PARTS: u32>() -> Form {
    Form {
        instruction: Instruction::Interrupt,
        parts: Parts(PARTS),
        entry: from_gate::<PARTS>,
    }
}

pub const fn fault<const PARTS: u32>() -> Form {
    Form {
        instruction: Instruction::Access,
        parts: Parts(PARTS),
        entry: from_gate::<PARTS>,
    }
}

pub const fn syscall<const PARTS: u32>() -> Form {
    Form {
        instruction: Instruction::Syscall,
        parts: Parts(PARTS),
        entry: from_syscall::<PARTS>,
    }
}

/// For `CR3`: the tables without the program, and those of the program.
pub static PAGE_TABLES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

macro_rules! part {
    ($part:literal, $($code:expr),+) => {
        concat!(".if {parts} & {", $part, "}\n", $($code, "\n",)+ ".endif")
    };
}

/// With a word more, so that the stack is aligned as without it.
macro_rules! save {
    () => {
        part!(
            "save",
            "push rax\n push rcx\n push rdx\n push rbx\n push rbp\n push rsi\n push rdi",
            "push r8\n push r9\n push r10\n push r11\n push r12\n push r13\n push r14\n push r15",
            "sub rsp, 8"
        )
    };
}

/// The answer goes into the place of `rax`.
macro_rules! load {
    () => {
        part!(
            "save",
            "mov [rsp + 15 * 8], rax",
            "add rsp, 8",
            "pop r15\n pop r14\n pop r13\n pop r12\n pop r11\n pop r10\n pop r9\n pop r8",
            "pop rdi\n pop rsi\n pop rbp\n pop rbx\n pop rdx\n pop rcx\n pop rax"
        )
    };
}

macro_rules! write_tables {
    ($place:literal) => {
        part!(
            "tables",
            "push rax",
            concat!("mov rax, [rip + {page_tables} + ", $place, "]"),
            "mov cr3, rax",
            "pop rax"
        )
    };
}

macro_rules! call_request {
    () => {
        part!(
            "request",
            "push rax\n mov rcx, r10\n call {call}\n add rsp, 8"
        )
    };
}

macro_rules! clear_registers {
    () => {
        part!(
            "clear",
            "xor edx, edx\n xor esi, esi\n xor edi, edi\n xor r8d, r8d\n xor r9d, r9d\n xor r10d, r10d",
            ".if {parts} & {iretq}\n xor ecx, ecx\n xor r11d, r11d\n .endif"
        )
    };
}

#[unsafe(naked)]
extern "C" fn from_gate<const PARTS: u32>() {
    naked_asm!(
        part!(
            "from",
            "test byte ptr [rsp + 16], 3\n jz 9f",
            "cmp qword ptr [rip + {asks}], {page_fault}\n jne 9f"
        ),
        part!(
            "address",
            "push rax\n mov rax, cr2\n cmp rax, {ask}\n pop rax\n jne 9f"
        ),
        // The entry of the kernel has a jump there too.
        part!("fault", "add rsp, 8\n add qword ptr [rsp], {length}\n jmp 3f\n 3:"),
        part!("swapgs", "swapgs"),
        ".if {parts} & {clac}",
        clear_alignment_check!(),
        ".endif",
        part!("cld", "cld"),
        write_tables!("0"),
        save!(),
        part!("sti", "sti"),
        call_request!(),
        clear_registers!(),
        part!("cli", "cli"),
        load!(),
        write_tables!("8"),
        part!("swapgs", "swapgs"),
        "iretq",
        "9: ud2",
        parts = const PARTS,
        from = const FROM,
        address = const ADDRESS,
        fault = const FAULT,
        swapgs = const SWAPGS,
        clac = const CLAC,
        cld = const CLD,
        tables = const TABLES,
        save = const SAVE,
        sti = const STI,
        request = const REQUEST,
        clear = const CLEAR,
        cli = const CLI,
        iretq = const IRETQ,
        asks = sym ASKS,
        page_fault = const PAGE_FAULT,
        ask = const ASK,
        length = const ASK_LENGTH,
        page_tables = sym PAGE_TABLES,
        call = sym request,
    )
}

/// Without `STACK` it stays on the stack of the program, and only returns.
#[unsafe(naked)]
extern "C" fn from_syscall<const PARTS: u32>() {
    naked_asm!(
        part!("swapgs", "swapgs"),
        part!("stack", "mov [rip + {stacks} + 8], rsp\n mov rsp, [rip + {stacks}]"),
        ".if {parts} & {frame}",
        "push {data}\n push [rip + {stacks} + 8]\n push r11\n push {code}\n push rcx",
        ".elseif {parts} & {stack}",
        "push [rip + {stacks} + 8]\n push rcx\n push r11",
        ".endif",
        write_tables!("0"),
        save!(),
        part!("sti", "sti"),
        call_request!(),
        clear_registers!(),
        part!("cli", "cli"),
        load!(),
        write_tables!("8"),
        ".if {parts} & {iretq}",
        part!("swapgs", "swapgs"),
        "iretq",
        ".elseif {parts} & {frame}",
        "pop rcx\n add rsp, 8\n pop r11\n pop rsp",
        ".elseif {parts} & {stack}",
        "pop r11\n pop rcx\n pop rsp",
        ".endif",
        part!("swapgs", "swapgs"),
        "sysretq",
        parts = const PARTS,
        swapgs = const SWAPGS,
        stack = const STACK,
        frame = const FRAME,
        tables = const TABLES,
        save = const SAVE,
        sti = const STI,
        request = const REQUEST,
        clear = const CLEAR,
        cli = const CLI,
        iretq = const IRETQ,
        stacks = sym STACKS,
        data = const PROGRAM_DATA,
        code = const PROGRAM_CODE,
        page_tables = sym PAGE_TABLES,
        call = sym request,
    )
}

impl Form {
    /// Whether the bytes of the entry are those of its parts, one after the other, and nothing else.
    pub fn is_as_named(&self, smap: bool) -> bool {
        let has = |part| self.parts.has(part);
        let syscall = self.instruction == Instruction::Syscall;
        let clac: &[u8] = if smap {
            &[0x0f, 0x01, 0xca]
        } else {
            &[0x0f, 0x1f, 0x00]
        };
        let cleared = if has(IRETQ) { 20 } else { 15 };
        // And the `pop` behind it.
        const WRITE_CR3: [u8; 4] = [0x0f, 0x22, 0xd8, 0x58];
        // With how each one begins, and its length.
        let pieces: [(bool, &[u8], usize); 24] = [
            (has(FROM), &[0xf6, 0x44, 0x24, 0x10, 3], 17),
            (has(ADDRESS), &[0x50, 0x0f, 0x20, 0xd0], 13),
            (
                has(FAULT),
                &[0x48, 0x83, 0xc4, 8, 0x48, 0x83, 0x04, 0x24],
                11,
            ),
            (has(SWAPGS), &[0x0f, 0x01, 0xf8], 3),
            (has(CLAC), clac, 3),
            (has(CLD), &[0xfc], 1),
            (has(STACK), &[0x48, 0x89, 0x25], 14),
            (has(FRAME), &[0x6a, PROGRAM_DATA as u8, 0xff, 0x35], 13),
            (has(STACK) && !has(FRAME), &[0xff, 0x35], 9),
            (has(TABLES), &[0x50, 0x48, 0x8b, 0x05], 8),
            (has(TABLES), &WRITE_CR3, 4),
            (has(SAVE), &[0x50, 0x51, 0x52, 0x53, 0x55], 27),
            (has(STI), &[0xfb], 1),
            (has(REQUEST), &[0x50, 0x4c, 0x89, 0xd1, 0xe8], 13),
            (has(CLEAR), &[0x31, 0xd2, 0x31, 0xf6, 0x31, 0xff], cleared),
            (has(CLI), &[0xfa], 1),
            (has(SAVE), &[0x48, 0x89, 0x44, 0x24, 15 * 8], 32),
            (has(TABLES), &[0x50, 0x48, 0x8b, 0x05], 8),
            (has(TABLES), &WRITE_CR3, 4),
            (has(FRAME) && !has(IRETQ), &[0x59, 0x48, 0x83, 0xc4, 8], 8),
            (has(STACK) && !has(FRAME), &[0x41, 0x5b, 0x59, 0x5c], 4),
            (has(SWAPGS), &[0x0f, 0x01, 0xf8], 3),
            (has(IRETQ), &[0x48, 0xcf], 2),
            (syscall && !has(IRETQ), &[0x48, 0x0f, 0x07], 3),
        ];
        let mut place = self.entry as *const u8;
        pieces.into_iter().all(|(there, begins, length)| {
            if !there {
                return true;
            }
            // SAFETY: the code of the entry, as long as all pieces before were there.
            let found = unsafe { slice::from_raw_parts(place, begins.len()) };
            place = place.wrapping_add(length);
            found == begins
        })
    }
}
