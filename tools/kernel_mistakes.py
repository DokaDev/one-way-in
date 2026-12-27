#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Puts single mistakes into copies of the kernel, boots them, and sees whether a boot notices.

Runs on the host, as tools/boot.sh does: tools/kernel_mistakes.py [kvm|tcg] [which]
Which ones: a part of a name, or numbers as in 3,10-20,200-.
To stop it, send SIGTERM: the boot that is on comes to its end, and the copies are removed. Each result
is written at once, so with the number after the last one, as in 120-, it goes on later.
tools/kernel_mistakes.py list: only looks whether each mistake still fits the code, and prints them.
BUILDS copies (2) are built at the same time, each with the limits of ./dev. One boot at a time. If
other things start virtual machines too, BOOT_LOCK can name a file that is locked during each boot.
A line of the result: number, file, mistake, then what noticed it first and how long after the start
of the kernel, everything that noticed it, and how far the boot came: to the end, or the last try
that it finished, with the text of a panic. Or "NOT NOTICED".
What can notice: a try that comes out differently from what is expected, by its name, a failed check
("panic"), the program that works beside each try ("work_beside"), the report of an exception that
nobody expected ("exception"), the CPU starting again ("reset"), and the limit in time ("limit").
The limit and the work beside a try can also notice a machine that has too much to do. If nothing else
notices a mistake, it is booted a second time, and counts only if that is so again. The line then has
the result of the second boot, and behind it that of the first one.
Mistakes that change nothing that could be seen have the reason with them, and so have those that
could be seen, but not in any try ("hole").
Fails if another one is not noticed, or if one of these is.
"""
import collections
import concurrent.futures
import dataclasses
import fcntl
import os
import queue
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

# For one boot, in seconds, the firmware included.
LIMIT = {"kvm": 45, "tcg": 60}

KERNEL = "kernel/src/"
ENTRIES, EXCEPTIONS, SEGMENTS = KERNEL + "entries.rs", KERNEL + "exceptions.rs", KERNEL + "segments.rs"
SWITCH, TURNS, VECTORS = KERNEL + "switch.rs", KERNEL + "turns.rs", KERNEL + "vectors.rs"
COPY, PAGES, CPU, TIMER = KERNEL + "copy.rs", KERNEL + "pages.rs", KERNEL + "cpu.rs", KERNEL + "timer.rs"
CARELESS, REQUESTS, RANGE = KERNEL + "careless.rs", KERNEL + "requests.rs", "src/range.rs"

REGISTERS = "rax rcx rdx rbx rbp rsi rdi r8 r9 r10 r11 r12 r13 r14 r15".split()
PRESERVED = "rbx rbp r12 r13 r14 r15".split()
CHANGED = [r for r in REGISTERS if r not in PRESERVED]


@dataclasses.dataclass
class Mistake:
    file: str
    name: str
    # Text as it is and text with the mistake, or before them the first line of the function or macro
    # that they are in. The text has to be there exactly once.
    changes: tuple
    # A feature of the kernel, for a run that is made for one exception.
    run: str = ""
    # Why nothing changes that could be seen, and why no try looks at it. For one of the two ways to
    # boot: {"tcg": "..."}.
    without_effect: object = None
    hole: object = None

    def reason(self, accel):
        """What is said instead of "NOT NOTICED", and why."""
        for kind, reason in (("without effect", self.without_effect), ("hole", self.hole)):
            reason = reason.get(accel) if isinstance(reason, dict) else reason
            if reason:
                return kind, reason
        return None, None


def m(file, name, *changes, **more):
    return Mistake(file, name, changes, **more)


INTERRUPT = 'extern "C" fn $interrupt() {'
SYSRET = 'extern "C" fn $syscall_sysret() {'
SYSCALL_IRETQ = 'extern "C" fn $syscall_iretq() {'
UNDEFINED = 'extern "C" fn $undefined() {'
PAGE_FAULT = 'extern "C" fn $page_fault() {'
CALL_GATE = 'pub extern "C" fn call_gate() {'
TIMER_ENTRY = 'extern "C" fn timer_entry() {'
INTO_PROGRAM = 'pub extern "C" fn into_program() {'

INDENT = " " * 16
SWAP_IN = {
    INTERRUPT: f"$swap,\n{INDENT}clear_alignment_check!(),",
    SYSRET: f'$swap,\n{INDENT}concat!("mov ", $program_stack, ", rsp"),',
    SYSCALL_IRETQ: f'$swap,\n{INDENT}concat!("mov ", $program_stack, ", rsp"),',
}
SWAP_OUT = {
    INTERRUPT: f"$interrupts_off,\n{INDENT}$swap,",
    SYSRET: f'"pop rsp",\n{INDENT}$swap,',
    SYSCALL_IRETQ: f"$interrupts_off,\n{INDENT}$swap,",
}
WAYS = {INTERRUPT: "interrupt", SYSRET: "syscall_sysret", SYSCALL_IRETQ: "syscall_iretq", CALL_GATE: "call_gate"}

IN_PROGRAM = {"tcg": "Without KVM the exception comes in the program, not at this instruction"}


def user_bit(address):
    """At all levels of the tables of a new program."""
    return ("        pages.load();\n", f"""        pages.load();
        let mut table = pages.top();
        for level in (0..4).rev() {{
            let entry = unsafe {{ memory::entry(table + index({address}, level)) }};
            entry.fetch_or(USER, Relaxed);
            if entry.load(Relaxed) & 1 << 7 != 0 {{
                break;
            }}
            table = entry.load(Relaxed) & ADDRESS;
        }}
""")


MISTAKES = [
    # What the entries of requests have in common.
    m(ENTRIES, "request: fourth argument from the wrong register", ("        mov rcx, r10\n", "")),
    *(m(ENTRIES, f"request: {r} not cleared", ("macro_rules! clear_registers {", f"xor {r}, {r}", "nop"))
      for r in "edx esi edi r8d r9d r10d".split()),
    *(m(ENTRIES, f"request: {r} not cleared", ("macro_rules! clear_rcx_and_r11 {", f"xor {r}, {r}", "nop"))
      for r in "ecx r11d".split()),
    *(m(ENTRIES, f"{name}: registers not cleared", (way, "clear_registers!(),", ""))
      for way, name in WAYS.items()),
    *(m(ENTRIES, f"{name}: rcx and r11 not cleared", (way, "clear_rcx_and_r11!(),", ""))
      for way, name in WAYS.items() if way != SYSRET),

    # Interrupts and flags at the entries.
    m(ENTRIES, "interrupt: clac forgotten", (INTERRUPT, "clear_alignment_check!(),", "")),
    m(ENTRIES, "interrupt: cld forgotten", (INTERRUPT, '"cld",', "")),
    m(ENTRIES, "call_gate: flags of the program stay",
      (CALL_GATE, '"push 2",\n        "popfq",\n', "")),
    m(ENTRIES, "call_gate: flags of the program not given back",
      (CALL_GATE, '"popfq",\n        way_back!', '"add rsp, 8",\n        way_back!')),
    m(ENTRIES, "call_gate: trap flag of the program lost",
      (CALL_GATE, '"or qword ptr [rsp], {trap}",', '"or qword ptr [rsp], {trap} * 0",')),
    m(ENTRIES, "call_gate: debug exception at the first instruction not known",
      ("(address == call_gate as *const () as u64)", "(address == 0)")),
    *(m(ENTRIES, f"{name}: interrupts stay off", (way, '"sti",', "")) for way, name in WAYS.items()),
    *(m(ENTRIES, f"{name}: interrupts on until the way back", (way, off, ""))
      for way, name, off in ((INTERRUPT, "interrupt", "$interrupts_off,"),
                             (SYSRET, "syscall_sysret", '"cli",'),
                             (SYSCALL_IRETQ, "syscall_iretq", "$interrupts_off,"))),
    *(m(ENTRIES, f"mask: {bit} left out",
        ("const MASK: u64 = TRAP | INTERRUPTS | DIRECTION | LEVEL | NESTED_TASK | ALIGNMENT_CHECK;",
         "const MASK: u64 = (TRAP | INTERRUPTS | DIRECTION | LEVEL | NESTED_TASK | ALIGNMENT_CHECK) & !" + bit + ";"),
        without_effect={"LEVEL": "No program can change its level, so it is 0 before the call too",
                        "DIRECTION": {"tcg": "Without KVM SYSCALL always clears this flag"}}.get(bit))
      for bit in "TRAP INTERRUPTS DIRECTION LEVEL NESTED_TASK ALIGNMENT_CHECK".split()),

    # Base of gs.
    *(m(ENTRIES, f"{WAYS[way]}: no swapgs at the start", (way, text, text.replace("$swap,", "")))
      for way, text in SWAP_IN.items()),
    *(m(ENTRIES, f"{WAYS[way]}: no swapgs at the end", (way, text, text.replace("$swap,", "")))
      for way, text in SWAP_OUT.items()),
    m(ENTRIES, "into_program: no swapgs", (INTO_PROGRAM, 'swap_if_from_program!("8"),', '"/* {swaps} */",')),
    m(ENTRIES, "timer: no swapgs at the start",
      (TIMER_ENTRY, 'swap_if_from_program!("8"),\n        "push rax",', '"push rax",')),
    m(ENTRIES, "timer: no swapgs at the end",
      (TIMER_ENTRY, '"pop rax",\n        swap_if_from_program!("8"),', '"pop rax",')),
    m(ENTRIES, "timer: swapgs also from the kernel",
      (TIMER_ENTRY, 'swap_if_from_program!("8"),\n        "push rax",',
       '"cmp qword ptr [rip + {swaps}], 0", "je 4f", "swapgs", "4:",\n        "push rax",'),
      (TIMER_ENTRY, '"pop rax",\n        swap_if_from_program!("8"),',
       '"pop rax", "cmp qword ptr [rip + {swaps}], 0", "je 5f", "swapgs", "5:",')),
    m(EXCEPTIONS, "exception: no swapgs at the start", ('    swap_if_from_program!("24"),\n', "")),
    m(EXCEPTIONS, "exception: no swapgs at the end", ('    swap_if_from_program!("8"),\n', "")),
    m(ENTRIES, "way back that fails: no swapgs",
      ('unsafe { asm!("swapgs", options(nomem, nostack, preserves_flags)) };', ""), without_effect=IN_PROGRAM),
    m(ENTRIES, "programs have the base of the kernel",
      ("timer::write(OTHER_GS_BASE, 0);", "timer::write(OTHER_GS_BASE, base);")),
    m(SEGMENTS, "gs of the next program loaded over the base of the kernel",
      ('"swapgs",\n            "mov gs, {all:e}",\n            "swapgs",', '"mov gs, {all:e}",')),

    # The way back that fails.
    *(m(ENTRIES, f"{name}: way back not written down", (way, f'way_back!("{last}")', f'"{last}"'),
        without_effect=IN_PROGRAM)
      for way, name, last in ((INTERRUPT, "interrupt", "iretq"), (SYSCALL_IRETQ, "syscall_iretq", "iretq"),
                              (CALL_GATE, "call_gate", "retfq"))),
    m(ENTRIES, "timer: way back not written down", (TIMER_ENTRY, 'way_back!("iretq")', '"iretq"'),
      hole="Needs an interrupt between SYSRET to the end of the lower half and the exception there"),

    # Exceptions as ways in.
    m(ENTRIES, "undefined: does not look where it comes from",
      (UNDEFINED, '"test byte ptr [rsp + 8], 3",\n' + INDENT + '"jz 2f",', ""),
      without_effect="The kernel has no such instruction in what it executes"),
    m(ENTRIES, "undefined: always a request",
      (UNDEFINED, '"cmp qword ptr [rip + {asks}], {undefined}",\n' + INDENT + '"jne 2f",', '"/* {asks} */",')),
    m(ENTRIES, "undefined: goes on at the same instruction",
      (UNDEFINED, '"add qword ptr [rsp], 2",', "")),
    m(ENTRIES, "page_fault: does not look where it comes from",
      (PAGE_FAULT, '"test byte ptr [rsp + 16], 3",\n' + INDENT + '"jz 2f",', "")),
    m(ENTRIES, "page_fault: a request whatever the program has said",
      (PAGE_FAULT, '"cmp qword ptr [rip + {asks}], {page_fault}",\n' + INDENT + '"jne 2f",', '"/* {asks} */",')),
    m(ENTRIES, "page_fault: a request at every address",
      (PAGE_FAULT, '"cmp rax, {ask}",\n' + INDENT + '"pop rax",\n' + INDENT + '"jne 2f",', '"pop rax /* {ask} */",')),
    m(ENTRIES, "page_fault: rax lost", (PAGE_FAULT, '"push rax",', '"push 0",')),
    m(ENTRIES, "page_fault: error code stays on the stack", (PAGE_FAULT, '"add rsp, 8",', "")),

    # What changes with the running program.
    m(ENTRIES, "switch of programs: stack of the CPU not changed",
      ("    segments::set_stack_from_programs(stack);\n",
       "    if STACKS[0].load(Relaxed) == 0 {\n        segments::set_stack_from_programs(stack);\n    }\n")),
    m(ENTRIES, "switch of programs: stack for SYSCALL not changed",
      ("STACKS[0].store(stack, Relaxed);", "let _ = STACKS[0].compare_exchange(0, stack, Relaxed, Relaxed);")),
    m(ENTRIES, "switch of programs: entry for SYSCALL not changed",
      ("if SYSCALL.swap(entry, Relaxed) != entry {", "if SYSCALL.swap(entry, Relaxed) == 0 {")),
    m(ENTRIES, "switch of programs: exception for requests not changed",
      ("ASKS.store(asks, Relaxed);", "let _ = ASKS.compare_exchange(0, asks, Relaxed, Relaxed);")),
    m(TURNS, "switch of programs: page tables not changed",
      ("unsafe { cpu::set_page_tables(self.page_tables[to]) };",
       "if from == MAIN { unsafe { cpu::set_page_tables(self.page_tables[to]) } };")),
    m(TURNS, "switch of programs: vector registers not saved", ("            vectors::save(from);\n", "")),
    m(TURNS, "switch of programs: vector registers not loaded", ("            vectors::load(to);\n", "")),
    *(m(VECTORS, f"switch of programs: {name} not saved",
        ("pub fn save(number: usize) {", 'in("eax") PARTS', f'in("eax") PARTS & !{bit}'))
      for name, bit in (("x87 unit", 1), ("vector registers, 128 bits,", 2), ("vector registers, upper half,", 4))),
    m(TURNS, "switch of programs: segments not saved", ("            program.segments = segments::data();\n", "")),
    m(TURNS, "switch of programs: segments not loaded",
      ("            segments::set_data(program.segments);\n", "")),
    m(TURNS, "two programs have one stack in the kernel", ("if self.one_stack && to == 1 { 0 }", "if to == 1 { 0 }")),
    *(m(SWITCH, f"switch: {r} not kept", (f'"push {r}",', '"push rax",'), (f'"pop {r}",', '"pop rcx",'))
      for r in PRESERVED),
    m(SWITCH, "switch: r14 and r15 swapped", ('"pop r15",\n        "pop r14",', '"pop r14",\n        "pop r15",')),
    *(m(ENTRIES, f"timer: {r} not kept",
        (TIMER_ENTRY, f'"push {r}",', '"push 0",'), (TIMER_ENTRY, f'"pop {r}",', '"lea rsp, [rsp + 8]",'))
      for r in CHANGED),
    m(ENTRIES, "timer: clac forgotten", (TIMER_ENTRY, "clear_alignment_check!(),", "")),
    m(ENTRIES, "timer: cld forgotten", (TIMER_ENTRY, '"cld",', "")),
    m(ENTRIES, "timer: flags taken for the code segment",
      (TIMER_ENTRY, '"mov rdi, [rsp + 10 * 8]",', '"mov rdi, [rsp + 11 * 8]",')),

    # A new program.
    *(m(ENTRIES, f"new program: {r} not cleared", (INTO_PROGRAM, f'"xor {r}, {r}",', ""))
      for r in "eax r8d r9d r10d r11d".split()),
    m(SWITCH, "new program: interrupts off", ("const FLAGS: u64 = INTERRUPTS | 1 << 1;", "const FLAGS: u64 = (INTERRUPTS & 0) | 1 << 1;")),
    m(SWITCH, "new program: may use ports", ("const FLAGS: u64 = INTERRUPTS | 1 << 1;", "const FLAGS: u64 = INTERRUPTS | 1 << 1 | 3 << 12;")),
    m(TURNS, "new program: buffer in the kernel not cleared", ("        copy::clear(number);\n", "")),
    m(TURNS, "new program: count of requests in the page not reset",
      ("        requests::begin(number, pages.shared);\n", "        if start.program == Program::Nothing { requests::begin(number, pages.shared) }\n")),
    m(TURNS, "new program: vector registers not reset", ("    vectors::reset(number);\n", "")),
    m(VECTORS, "new program: vector registers only partly reset",
      ("    words.iter().for_each(|word| word.store(0, Relaxed));\n", "")),
    m(PAGES, "new program: memory not cleared", ("        clear(page);\n", "")),
    m(PAGES, "new program: shared page not cleared", ("        clear(shared);\n", "")),
    m(PAGES, "new program: highest table not cleared", ("        clear(top);\n", "")),

    # What the pages allow.
    m(PAGES, "user bit in the highest table not taken away",
      ("entry.load(Relaxed) & !USER", "entry.load(Relaxed)"),
      without_effect="The loader sets it nowhere. It is a second protection"),
    m(PAGES, "user bit for the half of the kernel, highest table only",
      ("entry.load(Relaxed) & !USER", "entry.load(Relaxed) | USER"),
      without_effect="The tables below do not have it, and the CPU wants it at every level"),
    m(PAGES, "user bit for code of the kernel", user_bit("crate::entries::call_gate as *const () as u64")),
    m(PAGES, "user bit for a page of the other program, where the kernel has it",
      user_bit("&raw const shared_in_kernel(1).0 as u64")),
    m(PAGES, "user bit for the direct map", user_bit("memory::direct(shared_in_kernel(1).physical())")),
    m(PAGES, "code can be written", ("                    segment.writable,\n", "                    true,\n")),
    m(PAGES, "data and constants can be executed", ("                    segment.executable,\n", "                    true,\n")),
    m(PAGES, "shared page can be executed", ("self.map(SHARED, self.shared, true, false);", "self.map(SHARED, self.shared, true, true);")),
    m(PAGES, "stack can be executed", ("self.map(address, page, true, false);", "self.map(address, page, true, true);")),
    *(m(CPU, f"{bit} not turned on", (f"(protections.{bit.lower()}, {bit}),", f"(false, {bit}),"))
      for bit in ("SMEP", "SMAP", "UMIP")),
    m(CPU, "programs may write the base of gs", ("let mut on = 0;", "let mut on = 1 << 16;")),
    m(CPU, "programs may read the performance counters", ("let mut on = 0;", "let mut on = 1 << 8;")),
    m(CPU, "alignment check counts for programs",
      ('"and {word}, {mask}",', '"or {word}, {mask}",'), ("mask = in(reg) !ALIGNMENT_MASK,", "mask = in(reg) ALIGNMENT_MASK,"),
      without_effect={"tcg": "QEMU without KVM does not have this check"}),

    # Gates and segments.
    m(ENTRIES, "gate for requests closed to programs",
      ("set_gate_for_programs(u64::from(VECTOR), interrupt);", "set_handler(u64::from(VECTOR), interrupt);")),
    *(m(EXCEPTIONS, f"gate {n} open to programs",
        ("set_gate(vector, entry, stack, 0);", f"set_gate(vector, entry, stack, if vector == {n} {{ 3 }} else {{ 0 }});"))
      for n in range(32) if n not in (1, 6, 14)),
    m(EXCEPTIONS, "gate 1 open to programs", ("set_gate(DEBUG, entry, stack, 0);", "set_gate(DEBUG, entry, stack, 3);")),
    m(ENTRIES, "gate 6 open to programs", ("set_handler(UNDEFINED, undefined);", "set_gate_for_programs(UNDEFINED, undefined);")),
    m(ENTRIES, "gate 14 open to programs", ("set_handler(PAGE_FAULT, page_fault);", "set_gate_for_programs(PAGE_FAULT, page_fault);")),
    m(ENTRIES, "gate of the timer open to programs", ("set_handler(TIMER, timer_entry);", "set_gate_for_programs(TIMER, timer_entry);")),
    *(m(TIMER, f"gate {n:#x} open to programs",
        ("        set_handler(vector, nobody_asked);\n",
         f"        if vector == {n:#x} {{\n            crate::exceptions::set_gate_for_programs(vector, nobody_asked);\n"
         "        } else {\n            set_handler(vector, nobody_asked);\n        }\n"))
      for n in (0x27, 0x2f, 0xff)),
    m(EXCEPTIONS, "gates leave interrupts on", ("(0x8e | level << 5)", "(0x8f | level << 5)")),
    m(SEGMENTS, "call gate closed to programs", ("0xec << 40", "0x8c << 40")),
    m(ENTRIES, "call gate open while the others use swapgs",
      ("segments::set_call_gate((!swaps).then_some(call_gate));", "segments::set_call_gate(Some(call_gate));")),
    m(SEGMENTS, "code of the kernel open to programs", ("0x00af_9b00_0000_ffff", "0x00af_fb00_0000_ffff")),
    m(SEGMENTS, "data of the kernel open to programs", ("0x00cf_9300_0000_ffff", "0x00cf_f300_0000_ffff")),
    m(SEGMENTS, "task state segment open to programs", ("0x89 << 40", "0xe9 << 40"),
      without_effect="In 64-bit mode nothing that a program may execute uses it"),
    m(SEGMENTS, "SYSRET without the level in the selectors", ("pub const SYSRET_BASE: u16 = 0x18 | 3;", "pub const SYSRET_BASE: u16 = 0x18;"),
      without_effect={"tcg": "Without KVM SYSRET puts the level in by itself"}),
    m(SEGMENTS, "table of allowed ports inside the task state segment", ("TASK_STATE[25].store(size << 16, Relaxed);", "TASK_STATE[25].store(0, Relaxed);")),

    # Exceptions.
    m(EXCEPTIONS, "double fault without a stack of its own",
      ("DOUBLE_FAULT => segments::DOUBLE_FAULT_STACK,", "DOUBLE_FAULT => 0,"), run="main-overflow"),
    m(EXCEPTIONS, "debug exception without a stack of its own", ("DEBUG => segments::DEBUG_STACK,", "DEBUG => 0,")),
    m(EXCEPTIONS, "NMI without a stack of its own",
      ("NMI | MACHINE_CHECK => segments::NMI_STACK,", "MACHINE_CHECK => segments::NMI_STACK,")),
    m(EXCEPTIONS, "machine check without a stack of its own",
      ("NMI | MACHINE_CHECK => segments::NMI_STACK,", "NMI => segments::NMI_STACK,"),
      hole="No machine check comes"),
    m(EXCEPTIONS, "an NMI ends the program that it comes in",
      ("let of_the_machine = matches!(frame.vector, NMI | DOUBLE_FAULT | MACHINE_CHECK);", "let of_the_machine = false;"),
      hole="No try sends an NMI outside of the walk. It would end the machine"),
    m(EXCEPTIONS, "exception: clac forgotten", ("    clear_alignment_check!(),\n", "")),
    m(EXCEPTIONS, "exception: cld forgotten", ("    cld\n", "")),
    m(EXCEPTIONS, "exception: address of the page fault not handed on", ("    mov rsi, cr2\n", "    xor esi, esi\n")),
    *(m(EXCEPTIONS, f"exception: {r} not kept",
        (f"    push {r}\n", "    push 0\n"), ("macro_rules! pop_registers {", f"pop {r}", "lea rsp, [rsp + 8]"))
      for r in REGISTERS),
    m(EXCEPTIONS, "debug exception: status not taken back", ('"mov {}, dr6", "mov dr6, {}"', '"mov {}, dr6", "/* {} */"')),

    # Addresses and lengths of programs, and the copy.
    m(RANGE, "no bounds check", ("if start > PROGRAM_END - length {", "if false && start > PROGRAM_END - length {")),
    m(RANGE, "bounds check of the start only", ("if start > PROGRAM_END - length {", "if start >= PROGRAM_END {")),
    m(RANGE, "bounds check of a sum that can go over 2^64",
      ("if start > PROGRAM_END - length {", "if start.wrapping_add(length) > PROGRAM_END {")),
    m(RANGE, "last page of the lower half allowed", ("pub const PROGRAM_END: u64 = (1 << 47) - PAGE_SIZE;", "pub const PROGRAM_END: u64 = 1 << 47;")),
    m(RANGE, "any length", ("if length == 0 || length > LARGEST {", "if length == 0 {")),
    m(RANGE, "length 0 allowed", ("if length == 0 || length > LARGEST {", "if length > LARGEST {")),
    m(COPY, "tables not looked at before the copy", ("Some(find(access, range)?)", "{\n        let _ = find;\n        None\n    }")),
    m(COPY, "tables looked at as if the kernel only reads", ("look_up(range, access, cpu", "look_up(range, Access::Read, cpu")),
    m(COPY, "copy through the direct map: always to the start of the buffer", ("            buffer = buffer.add(length);\n", "")),
    m(COPY, "copy through the direct map: buffer of another program",
      ("BUFFERS[turns::running()]", "BUFFERS[0 * turns::running()]")),
    m(COPY, "copy: buffer of another program", ("buffer(turns::running())", "buffer(0 * turns::running())")),
    m(COPY, "copy: missing and read only swapped", ("fault if fault & 1 != 0 =>", "fault if fault & 1 == 0 =>")),
    m(COPY, "copy: stac forgotten", ('        smap_place!("stac"),\n', "")),
    m(COPY, "copy: clac forgotten", ("        clear_alignment_check!(),\n", "")),
    m(COPY, "copy: clac left out after a page fault",
      ('        ".global copy_ends",\n        "copy_ends:",\n        clear_alignment_check!(),\n',
       '        clear_alignment_check!(),\n        ".global copy_ends",\n        "copy_ends:",\n')),
    m(COPY, "copy: page fault not known", ("rip == &raw const copy_may_fault as u64 &&", "rip == 0 &&")),
    m(CARELESS, "length read twice", ("write_with_length_in_page(address, false)", "write_with_length_in_page(address, true)")),
    m(REQUESTS, "address and length swapped", ("let [first, second, ..] = arguments;", "let [second, first, ..] = arguments;")),
    m(REQUESTS, "requests in the page: a program that ends goes on",
      ("Request::End => turns::end(End::Asked(first)),", "Request::End => Ok(first),")),

    # Turns.
    m(TURNS, "interrupt of the timer not ended", ("    timer::end_of_interrupt();\n", "")),
    m(TURNS, "timer not set again", ("        timer::set(time + now.turn);\n        let next", "        let next")),
]


# What a busy machine can lead to without any mistake.
BY_TIME = {"limit", "work_beside"}

# For the lock, in seconds.
WAITED = []


def borders(text, first_line, what):
    """From this line to the brace that closes it."""
    if text.count(first_line) != 1:
        sys.exit(f"{what}: the line is there {text.count(first_line)} times: {first_line!r}")
    at = text.index(first_line)
    line = text[text.rfind("\n", 0, at) + 1:]
    indent = line[:len(line) - len(line.lstrip(" "))]
    return at, text.index("\n" + indent + "}", at)


def put_in(sources, mistake):
    """The text of the file with the mistake."""
    text = sources[mistake.file]
    what = f"{mistake.file}: {mistake.name}"
    for *where, right, wrong in mistake.changes:
        start, end = borders(text, where[0], what) if where else (0, len(text))
        part = text[start:end]
        if part.count(right) != 1:
            sys.exit(f"{what}: the text is there {part.count(right)} times: {right!r}")
        text = text[:start] + part.replace(right, wrong) + text[end:]
    return text


def copy(source, folder):
    left_out = shutil.ignore_patterns(".git", ".omc", "build", "target", ".zig-cache", "zig-out")
    shutil.copytree(source, folder, ignore=left_out, symlinks=True)


def write(folder, sources):
    """All files, also the unchanged ones: the last mistake may have been in another one."""
    for file, text in sources.items():
        path = os.path.join(folder, file)
        with open(path) as f:
            same = f.read() == text
        # What has not changed is not built again.
        if not same:
            with open(path, "w") as f:
                f.write(text)


def build(folder, run):
    """As tools/boot.sh does it, which then finds it done."""
    command = 'cd kernel && cargo build --release --features "$1" --target-dir /work/build/target-kernel'
    done = subprocess.run([os.path.join(folder, "dev"), "sh", "-c", command, "sh", run],
                          stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if done.returncode != 0:
        raise RuntimeError("does not build: " + done.stderr[-2000:])


def follow(path, running):
    """The lines of a file that is being written, each with the time when it was there."""
    said = b""
    while True:
        ended = not running()
        try:
            with open(path, "rb") as f:
                f.seek(len(said))
                new = f.read()
        except FileNotFoundError:
            new = b""
        now = time.monotonic()
        lines = (said.rpartition(b"\n")[2] + new).split(b"\n")
        said += new
        for line in lines if ended else lines[:-1]:
            yield now, re.sub(r"\x1b\[[0-9;?=]*[A-Za-z]|\r", "", line.decode("ascii", "replace"))
        if ended:
            return
        time.sleep(0.02)


def boot(folder, accel, run, kind_of=lambda line: None):
    """What noticed something, each with the time since the start of the kernel, and how it ended."""
    log = os.path.join(folder, "build", "kernel.log")
    if os.path.exists(log):
        os.remove(log)
    lock = open(os.environ.get("BOOT_LOCK", os.devnull), "a")
    if "BOOT_LOCK" in os.environ:
        before = time.monotonic()
        fcntl.flock(lock, fcntl.LOCK_EX)
        WAITED.append(time.monotonic() - before)
    noticed, start, last, done, before_this = {}, None, None, "before the first try", ""
    environment = os.environ | {"BOOT_LIMIT": str(LIMIT[accel])}
    with lock, subprocess.Popen([os.path.join(folder, "tools", "boot.sh"), accel, "256", run], env=environment,
                                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.PIPE, text=True) as running:
        for now, line in follow(log, lambda: running.poll() is None):
            if "KERNEL_START" in line:
                start = now
            if start is None:
                continue
            if line:
                last = now - start
            tried = re.match(r"TRY (\w+)(.*?) expected=(\S+) came_out=(\S+)", line)
            if tried:
                done = f"after {tried[1]}{tried[2]}"
            if tried and tried[3] != tried[4]:
                noticed.setdefault(tried[1], last)
            elif line.startswith("PANIC"):
                noticed.setdefault("panic", last)
            elif before_this.startswith("PANIC"):
                # The second line of a panic says which one it was.
                if line.startswith("the work beside it ended with"):
                    noticed["work_beside"] = noticed.pop("panic")
                done += f", panic: {line}"
            elif line == "EXCEPTION_EXPECTED false":
                noticed.setdefault("exception", last)
            elif kind := kind_of(line):
                noticed.setdefault(kind, last)
            before_this = line
        said = running.stderr.read()
        total = time.monotonic() - start if start else 0
    if running.returncode == 0:
        return noticed, "to the end"
    status = re.search(r"QEMU ended with status (\d+)", said)
    if start is None or not status:
        raise RuntimeError("does not start: " + said[-1000:])
    if status[1] == "35":
        # It ended by itself: with the last try, or before that.
        return noticed, "to the end" if not {"panic", "work_beside", "exception"} & noticed.keys() else done
    kind = {"0": "reset", "124": "limit"}.get(status[1], "qemu_" + status[1])
    noticed.setdefault(kind, total if kind == "limit" else last)
    return noticed, done


def fit(root, mistakes):
    """The files that get mistakes. Ends the script if a mistake does not fit."""
    sources = {}
    for file in dict.fromkeys(mistake.file for mistake in mistakes):
        with open(os.path.join(root, file)) as f:
            sources[file] = f.read()
    for mistake in mistakes:
        if put_in(sources, mistake) == sources[mistake.file]:
            sys.exit(f"{mistake.file}: {mistake.name}: changes nothing")
    return sources


def in_words(noticed, end):
    if not noticed:
        return "NOT NOTICED"
    kind = min(noticed, key=noticed.get)
    return f"{noticed[kind]:.1f} s {kind} | {', '.join(noticed)} | {end}"


def main(mistakes=MISTAKES, boot=boot, by_time=BY_TIME):
    words = sys.argv[1:]
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    if words == ["list"]:
        fit(root, mistakes)
        for number, mistake in enumerate(mistakes, 1):
            print(f"{number:3} {mistake.file}: {mistake.name}")
        return
    accel = words.pop(0) if words and words[0] in LIMIT else "kvm"
    wanted = words[0] if words else ""
    if re.fullmatch(r"\d+(-\d*)?(,\d+(-\d*)?)*", wanted):
        ranges = [[int(n or len(mistakes)) for n in part.split("-")] for part in wanted.split(",")]
        chosen = [(n, m) for n, m in enumerate(mistakes, 1) if any(r[0] <= n <= r[-1] for r in ranges)]
    else:
        chosen = [(n, m) for n, m in enumerate(mistakes, 1) if wanted in m.file + ": " + m.name]
    if not chosen:
        sys.exit("no mistake with this number or text")
    # Otherwise the copies would stay.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("stopped"))
    began = time.monotonic()
    count, by_kind, alone = collections.Counter(), collections.Counter(), collections.Counter()
    os.makedirs(os.path.join(root, "build"), exist_ok=True)
    workers = int(os.environ.get("BUILDS", "2"))
    # The repository may change while this runs, so all copies are made from a first one.
    with (tempfile.TemporaryDirectory(prefix="kernel-mistakes-", dir=os.path.join(root, "build")) as below,
          concurrent.futures.ThreadPoolExecutor(workers) as pool):
        first = os.path.join(below, "first")
        copy(root, first)
        sources = fit(first, mistakes)

        free = queue.SimpleQueue()
        for number in range(workers):
            folder = os.path.join(below, str(number))
            copy(first, folder)
            free.put(folder)
        one_boot = queue.SimpleQueue()
        one_boot.put(None)

        def one(changed, run=""):
            """What came out of each boot. The last one counts."""
            folder, boots = free.get(), []
            try:
                write(folder, sources | changed)
                build(folder, run)
                for _ in range(2):
                    turn = one_boot.get()
                    try:
                        boots.append(boot(folder, accel, run))
                    finally:
                        one_boot.put(turn)
                    noticed, _ = boots[-1]
                    if not noticed or noticed.keys() - by_time:
                        break
                return boots
            finally:
                free.put(folder)

        for run in dict.fromkeys(mistake.run for _, mistake in chosen):
            *before, (noticed, _) = one({}, run)
            for first in before:
                print(f"without a mistake: first boot: {in_words(*first)}", flush=True)
            if noticed:
                sys.exit(f"without a mistake: {noticed}")

        results = {number: pool.submit(one, {mistake.file: put_in(sources, mistake)}, mistake.run)
                   for number, mistake in chosen}
        for number, mistake in chosen:
            try:
                *before, (noticed, end) = results[number].result()
            except BaseException:
                # The boot that is on comes to its end, the others are left out.
                pool.shutdown(cancel_futures=True)
                raise
            says = in_words(noticed, end)
            if noticed:
                by_kind.update(noticed.keys())
                if len(noticed) == 1:
                    alone.update(noticed.keys())
            what, reason = mistake.reason(accel)
            if reason and noticed:
                count["NOTICED AGAINST EXPECTATION"] += 1
                says = f"NOTICED, but expected as {what}: {says}"
            elif reason:
                count[what] += 1
                says = f"{what}: {reason}"
            else:
                count["noticed" if noticed else "NOT NOTICED"] += 1
            for first in before:
                says += f" | first boot: {in_words(*first)}"
            print(f"{number:3} {mistake.file}: {mistake.name}: {says}", flush=True)
    print(f"{len(chosen)} put in, {accel}, {(time.monotonic() - began) / 60:.0f} minutes, "
          f"{sum(WAITED) / 60:.0f} of them waiting for the lock: "
          + ", ".join(f"{n} {what}" for what, n in count.items()))
    print("noticed by: " + ", ".join(f"{kind} {n}" for kind, n in by_kind.most_common()))
    print("noticed by nothing else: " + (", ".join(f"{kind} {n}" for kind, n in alone.most_common()) or "none"))
    sys.exit(any(what.isupper() for what in count))


if __name__ == "__main__":
    main()
