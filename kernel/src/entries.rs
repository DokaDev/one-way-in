// SPDX-License-Identifier: GPL-2.0-or-later
//! Where programs come into the kernel with a request, and the interrupt of the timer.
//!
//! One rule for the registers on all ways: `rbx`, `rbp`, `rsp` and `r12` to `r15` are unchanged,
//! because the compiled code preserves them. The answer is in `rax`. The others hold 0, or what
//! `SYSRET` needs in `rcx` and `r11`: address and flags of the program, which it knows.
//!
//! With `SWAPGS` the base of `gs` is that of the kernel as long as the CPU is in it, but for the first
//! and the last instructions. So everything that comes from a program and goes back to it has to
//! exchange the two, whether it uses `gs` or not.

use core::arch::{asm, naked_asm};
use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::agreed::{ASK, ASK_LENGTH, Instruction, VECTOR};
use crate::exceptions::{PAGE_FAULT, UNDEFINED, set_gate_for_programs, set_handler};
use crate::memory;
use crate::requests::request;
use crate::segments::{self, PROGRAM_CODE, PROGRAM_DATA};
use crate::timer::{self, TIMER};
use crate::turns;

/// How a program gets into the kernel with its requests, and back.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Interrupt,
    SyscallSysret,
    SyscallIretq,
    CallGate,
    UndefinedInstruction,
    PageFault,
}

impl Way {
    pub const ALL: [Way; 6] = [
        Way::Interrupt,
        Way::SyscallSysret,
        Way::SyscallIretq,
        Way::CallGate,
        Way::UndefinedInstruction,
        Way::PageFault,
    ];

    pub fn instruction(self) -> Instruction {
        match self {
            Way::Interrupt => Instruction::Interrupt,
            Way::SyscallSysret | Way::SyscallIretq => Instruction::Syscall,
            Way::CallGate => Instruction::Gate,
            Way::UndefinedInstruction => Instruction::Undefined,
            Way::PageFault => Instruction::Access,
        }
    }

    /// The CPU leaves interrupts on when it goes through the call gate. One that comes before the first
    /// instruction finds the segment of the kernel and the base of the program.
    pub fn can_swap(self) -> bool {
        self != Way::CallGate
    }
}

impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Way::Interrupt => "interrupt",
            Way::SyscallSysret => "syscall_sysret",
            Way::SyscallIretq => "syscall_iretq",
            Way::CallGate => "call_gate",
            Way::UndefinedInstruction => "undefined_instruction",
            Way::PageFault => "page_fault",
        })
    }
}

/// What the entries of `SYSCALL` need before they have a stack: the top of the one of the running
/// program in the kernel, and a place for the stack pointer of the program. The second is in use only
/// while interrupts are off.
pub static STACKS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Not 0: the entries with `SWAPGS` are in use.
pub static SWAPS: AtomicU64 = AtomicU64::new(0);

/// The vector of the exception with which the running program makes its requests, or 0.
pub static ASKS: AtomicU64 = AtomicU64::new(0);

/// `clac` or `stac`. A CPU without `SMAP` does not have them, so their places are written down.
macro_rules! smap_place {
    ($instruction:literal) => {
        concat!(
            "771: ",
            $instruction,
            "
            .pushsection .smap_places, \"a\", @progbits
            .quad 771b
            .popsection"
        )
    };
}

/// A program can set the alignment check flag, and with it `SMAP` does not bind the kernel. A gate
/// leaves the flag as it is.
macro_rules! clear_alignment_check {
    () => {
        $crate::entries::smap_place!("clac")
    };
}

/// For what can also come from the kernel: with the saved code segment at this offset from the stack
/// pointer. In the first and the last instructions of the entries of requests interrupts are off, and
/// the handlers of what can come there all the same do not use `gs`.
macro_rules! swap_if_from_program {
    ($code_segment:literal) => {
        concat!(
            "test byte ptr [rsp + ",
            $code_segment,
            "], 3
            jz 772f
            cmp qword ptr [rip + {swaps}], 0
            je 772f
            swapgs
            772:"
        )
    };
}

/// The last instruction on a way to a program. If the address there is not canonical, the exception comes
/// in the kernel, but with the base of `gs` of the program. So the places are written down.
macro_rules! way_back {
    ($instruction:literal) => {
        concat!(
            "773: ",
            $instruction,
            "
            .pushsection .ways_back, \"a\", @progbits
            .quad 773b
            .popsection"
        )
    };
}

pub(crate) use {clear_alignment_check, smap_place, swap_if_from_program, way_back};

/// The seventh argument of `request` lies on the stack, and the fourth in another register than the
/// program had to use: `SYSCALL` takes `rcx` for itself.
macro_rules! call_request {
    () => {
        "push rax
        mov rcx, r10
        call {request}
        add rsp, 8"
    };
}

/// But `rcx` and `r11`.
macro_rules! clear_registers {
    () => {
        "xor edx, edx
        xor esi, esi
        xor edi, edi
        xor r8d, r8d
        xor r9d, r9d
        xor r10d, r10d"
    };
}

macro_rules! clear_rcx_and_r11 {
    () => {
        "xor ecx, ecx
        xor r11d, r11d"
    };
}

/// The entries that exist twice: with the stack of the kernel found at a fixed address, or with
/// `SWAPGS`.
macro_rules! entries {
    (
        $interrupt:ident, $syscall_sysret:ident, $syscall_iretq:ident, $undefined:ident, $page_fault:ident,
        $swap:literal, $interrupts_off:literal, $kernel_stack:literal, $program_stack:literal
    ) => {
        /// The CPU has changed to the stack of the program in the kernel, has pushed 5 words, and has
        /// turned interrupts off. One word more, and the stack is aligned for the call.
        #[unsafe(naked)]
        extern "C" fn $interrupt() {
            naked_asm!(
                $swap,
                clear_alignment_check!(),
                "cld",
                "sti",
                call_request!(),
                clear_registers!(),
                clear_rcx_and_r11!(),
                $interrupts_off,
                $swap,
                way_back!("iretq"),
                request = sym request,
            )
        }

        /// The CPU has changed neither the stack nor the base of `gs`. The mask has turned interrupts
        /// off and cleared the flags that a program could have set.
        #[unsafe(naked)]
        extern "C" fn $syscall_sysret() {
            naked_asm!(
                $swap,
                concat!("mov ", $program_stack, ", rsp"),
                concat!("mov rsp, ", $kernel_stack),
                concat!("push ", $program_stack),
                "push rcx",
                "push r11",
                "sti",
                call_request!(),
                clear_registers!(),
                // From here on the stack is that of the program again, sooner or later.
                "cli",
                "pop r11",
                "pop rcx",
                "pop rsp",
                $swap,
                "sysretq",
                request = sym request,
                stacks = sym STACKS,
            )
        }

        /// The same in, but builds the frame that `iretq` takes.
        #[unsafe(naked)]
        extern "C" fn $syscall_iretq() {
            naked_asm!(
                $swap,
                concat!("mov ", $program_stack, ", rsp"),
                concat!("mov rsp, ", $kernel_stack),
                "push {data}",
                concat!("push ", $program_stack),
                "push r11",
                "push {code}",
                "push rcx",
                "sti",
                call_request!(),
                clear_registers!(),
                clear_rcx_and_r11!(),
                $interrupts_off,
                $swap,
                way_back!("iretq"),
                request = sym request,
                stacks = sym STACKS,
                data = const PROGRAM_DATA,
                code = const PROGRAM_CODE,
            )
        }

        /// An instruction that does not exist. If the program has said before that it means a request,
        /// it goes on behind the 2 bytes of `UD2`.
        #[unsafe(naked)]
        extern "C" fn $undefined() {
            naked_asm!(
                "test byte ptr [rsp + 8], 3",
                "jz 2f",
                "cmp qword ptr [rip + {asks}], {undefined}",
                "jne 2f",
                "add qword ptr [rsp], 2",
                "jmp {interrupt}",
                "2:",
                "jmp exception_entries + {undefined} * 16",
                asks = sym ASKS,
                interrupt = sym $interrupt,
                undefined = const UNDEFINED,
            )
        }

        /// An access to memory that the program does not have. The same, if it was the address that
        /// means a request. Below the 5 words is an error code.
        #[unsafe(naked)]
        extern "C" fn $page_fault() {
            naked_asm!(
                "test byte ptr [rsp + 16], 3",
                "jz 2f",
                "cmp qword ptr [rip + {asks}], {page_fault}",
                "jne 2f",
                "push rax",
                "mov rax, cr2",
                "cmp rax, {ask}",
                "pop rax",
                "jne 2f",
                "add rsp, 8",
                "add qword ptr [rsp], {length}",
                "jmp {interrupt}",
                "2:",
                "jmp exception_entries + {page_fault} * 16",
                asks = sym ASKS,
                ask = const ASK,
                length = const ASK_LENGTH,
                interrupt = sym $interrupt,
                page_fault = const PAGE_FAULT,
            )
        }
    };
}

entries!(
    interrupt,
    syscall_sysret,
    syscall_iretq,
    undefined,
    page_fault,
    "",
    "",
    "[rip + {stacks}]",
    "[rip + {stacks} + 8]"
);
entries!(
    interrupt_swapped,
    syscall_sysret_swapped,
    syscall_iretq_swapped,
    undefined_swapped,
    page_fault_swapped,
    "swapgs",
    "cli",
    // The base of `gs` is the address of the same place.
    "gs:[0] /* {stacks} */",
    "gs:[8] /* {stacks} */"
);

/// The CPU has changed the stack and has pushed 4 words. Interrupts are still on, and all flags are
/// those of the program: it can even have set the trap flag. Then the debug exception comes before the
/// first instruction, and its handler goes on at `call_gate_traced`.
#[unsafe(naked)]
pub extern "C" fn call_gate() {
    naked_asm!(
        "pushfq",
        "2:",
        // Clears all, also the one for interrupts.
        "push 2",
        "popfq",
        "sti",
        call_request!(),
        clear_registers!(),
        clear_rcx_and_r11!(),
        // With the trap flag among them, the exception comes after the next instruction.
        "popfq",
        way_back!("retfq"),
        ".global call_gate_traced",
        "call_gate_traced:",
        "pushfq",
        "or qword ptr [rsp], {trap}",
        "jmp 2b",
        request = sym request,
        trap = const TRAP,
    )
}

unsafe extern "C" {
    fn call_gate_traced();
}

/// If the trap flag of a program has led to a debug exception in front of this instruction of the
/// kernel, returns where the kernel goes on.
pub fn after_trap(address: u64) -> Option<u64> {
    (address == call_gate as *const () as u64).then_some(call_gate_traced as *const () as u64)
}

/// Saves what a call may change. `tick` comes back when what was cut off has its next turn. 5 and 9
/// words: aligned.
#[unsafe(naked)]
extern "C" fn timer_entry() {
    naked_asm!(
        clear_alignment_check!(),
        "cld",
        swap_if_from_program!("8"),
        "push rax",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        // The code segment that the CPU has saved.
        "mov rdi, [rsp + 10 * 8]",
        "call {tick}",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rax",
        swap_if_from_program!("8"),
        way_back!("iretq"),
        swaps = sym SWAPS,
        tick = sym turns::tick,
    )
}

/// The first instruction in a program, with everything on the stack that it begins with. `switch` has
/// loaded the preserved registers with 0, and interrupts are off.
#[unsafe(naked)]
pub extern "C" fn into_program() {
    naked_asm!(
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "xor eax, eax",
        "xor r8d, r8d",
        "xor r9d, r9d",
        "xor r10d, r10d",
        "xor r11d, r11d",
        swap_if_from_program!("8"),
        way_back!("iretq"),
        swaps = sym SWAPS,
    )
}

const TRAP: u64 = 1 << 8;
const INTERRUPTS: u64 = 1 << 9;
const DIRECTION: u64 = 1 << 10;
const LEVEL: u64 = 0b11 << 12;
const NESTED_TASK: u64 = 1 << 14;
const ALIGNMENT_CHECK: u64 = 1 << 18;

/// The flags that `SYSCALL` clears.
const MASK: u64 = TRAP | INTERRUPTS | DIRECTION | LEVEL | NESTED_TASK | ALIGNMENT_CHECK;

const EFER: u32 = 0xc000_0080;
const STAR: u32 = 0xc000_0081;
pub const LSTAR: u32 = 0xc000_0082;
const SFMASK: u32 = 0xc000_0084;
const GS_BASE: u32 = 0xc000_0101;
pub const OTHER_GS_BASE: u32 = 0xc000_0102;

unsafe extern "C" {
    /// Set by link.ld. Between them are the addresses of all `clac` and `stac`.
    static smap_places_start: u64;
    static smap_places_end: u64;
    static ways_back_start: u64;
    static ways_back_end: u64;
}

/// Whether the exception of the kernel at `rip` was the way back to a program. If so, the kernel has its
/// base of `gs` again afterwards, and the program can only be ended.
pub fn way_back_failed(rip: u64, rsp: u64) -> bool {
    let mut place = &raw const ways_back_start;
    // SAFETY: the linker has put one address after the other here.
    while place != &raw const ways_back_end && unsafe { place.read() } != rip {
        // SAFETY: not behind the end yet.
        place = unsafe { place.add(1) };
    }
    if place == &raw const ways_back_end {
        return false;
    }
    // SAFETY: at such a place the stack pointer leads to an address and a code segment.
    let code_segment = unsafe { (rsp as *const u64).add(1).read() };
    // The kernel can also go back to itself with the same instruction.
    let to_program = code_segment & 3 == 3;
    if to_program && SWAPS.load(Relaxed) != 0 {
        // SAFETY: the instruction before the one that has failed was the same.
        unsafe { asm!("swapgs", options(nomem, nostack, preserves_flags)) };
    }
    to_program
}

/// Where the base of `gs` leads while the CPU is in the kernel, with `SWAPGS`.
pub fn data_of_kernel() -> u64 {
    STACKS.as_ptr() as u64
}

/// The first instruction of the kernel on this way.
pub fn first_instruction(way: Way) -> u64 {
    let swaps = SWAPS.load(Relaxed) != 0;
    let entry: extern "C" fn() = match (way, swaps) {
        (Way::Interrupt, false) => interrupt,
        (Way::Interrupt, true) => interrupt_swapped,
        (Way::SyscallSysret, false) => syscall_sysret,
        (Way::SyscallSysret, true) => syscall_sysret_swapped,
        (Way::SyscallIretq, false) => syscall_iretq,
        (Way::SyscallIretq, true) => syscall_iretq_swapped,
        (Way::CallGate, _) => call_gate,
        (Way::UndefinedInstruction, false) => undefined,
        (Way::UndefinedInstruction, true) => undefined_swapped,
        (Way::PageFault, false) => page_fault,
        (Way::PageFault, true) => page_fault_swapped,
    };
    entry as usize as u64
}

/// On purpose wrong: `SYSCALL` leaves the trap flag of the program on.
pub fn set_trap_masked(masked: bool) {
    let mask = if masked { MASK } else { MASK & !TRAP };
    // SAFETY: with a stack of its own the debug exception can come at any instruction.
    unsafe { timer::write(SFMASK, mask) };
}

/// Before the first program, and before the first interrupt.
pub fn start(smap: bool) {
    if !smap {
        leave_out_smap();
    }
    set_handler(TIMER, timer_entry);
    let selectors = u64::from(segments::SYSRET_BASE) << 48 | u64::from(segments::CODE) << 32;
    // SAFETY: every x86_64 CPU has the registers. Nobody executes `SYSCALL` before `set_running` has
    // written the address, and the segments lie as it needs them.
    unsafe {
        timer::write(EFER, timer::read(EFER) | 1);
        timer::write(STAR, selectors);
    }
    set_trap_masked(true);
    segments::set_above_nmi_stack(data_of_kernel());
    set_swaps(false);
}

/// From now on the entries with `SWAPGS`, or those without it. Called on the main stack.
pub fn set_swaps(swaps: bool) {
    SWAPS.store(u64::from(swaps), Relaxed);
    let entries: [extern "C" fn(); 3] = if swaps {
        [interrupt_swapped, undefined_swapped, page_fault_swapped]
    } else {
        [interrupt, undefined, page_fault]
    };
    let [interrupt, undefined, page_fault] = entries;
    set_gate_for_programs(u64::from(VECTOR), interrupt);
    set_handler(UNDEFINED, undefined);
    set_handler(PAGE_FAULT, page_fault);
    segments::set_call_gate((!swaps).then_some(call_gate));
    let base = if swaps { data_of_kernel() } else { 0 };
    // SAFETY: no code but the entries that were set here uses `gs`.
    unsafe {
        timer::write(GS_BASE, base);
        timer::write(OTHER_GS_BASE, 0);
        // Of the entries before. The next program writes it.
        timer::write(LSTAR, 0);
    }
    SYSCALL.store(0, Relaxed);
}

/// What `LSTAR` holds.
static SYSCALL: AtomicU64 = AtomicU64::new(0);

/// Before the CPU goes to a program that uses this way, with the end of its stack in the kernel.
pub fn set_running(way: Way, stack: u64) {
    segments::set_stack_from_programs(stack);
    STACKS[0].store(stack, Relaxed);
    let asks = match way {
        Way::UndefinedInstruction => UNDEFINED,
        Way::PageFault => PAGE_FAULT,
        _ => 0,
    };
    ASKS.store(asks, Relaxed);
    let entry = match (way, SWAPS.load(Relaxed) != 0) {
        (Way::SyscallIretq, false) => syscall_iretq,
        (Way::SyscallIretq, true) => syscall_iretq_swapped,
        (_, false) => syscall_sysret,
        (_, true) => syscall_sysret_swapped,
    } as *const () as u64;
    if SYSCALL.swap(entry, Relaxed) != entry {
        // SAFETY: an entry for `SYSCALL`.
        unsafe { timer::write(LSTAR, entry) };
    }
}

/// Writes an instruction of the same length that does nothing over each of them.
fn leave_out_smap() {
    const NOTHING: [u8; 3] = [0x0f, 0x1f, 0x00];
    let mut place = &raw const smap_places_start;
    while place != &raw const smap_places_end {
        // SAFETY: the linker has put one address after the other here. Each is one of 3 bytes in the
        // code, which can be written through the direct map, and nobody executes them yet.
        unsafe {
            let address = memory::direct(memory::physical(place.read()));
            (address as *mut [u8; 3]).write_volatile(NOTHING);
            place = place.add(1);
        }
    }
}
