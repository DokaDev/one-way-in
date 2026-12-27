#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Puts single mistakes into copies of the code that measures, boots the part that has them, and sees whether
anything notices.

Runs on the host with KVM: tools/measuring_mistakes.py [which]
All else is as in tools/kernel_mistakes.py, which does the work: which ones, list, SIGTERM, BUILDS, BOOT_LOCK
and the lines of the result.
What can notice: a check in the kernel, by the name that it has in its FAILED line, a failed assertion
("panic"), and tools/join.py, next to a boot of the same part without a mistake: a row is missing, new or
there twice ("rows"). That is seen after the boot, so the time with it says nothing.
"two_ways" are the two ways to find the same time. They can also notice a machine that has too much to do. If
nothing else notices a mistake, it is booted a second time, and counts only if the same rows fail again.
A mistake that only makes a time wrong is not noticed, because no time is known before. Those have the reason
with them ("hole"). They can be seen next to other boots, or not at all.
"""
import dataclasses
import hashlib
import os
import re
import shutil
import subprocess
import sys

sys.dont_write_bytecode = True  # no __pycache__ next to the tools
import kernel_mistakes
from kernel_mistakes import m

PART = "kernel/src/measure/"
FRAME, COPY = PART + "mod.rs", "kernel/src/copy.rs"
TIME, PROGRAM = "programs/src/measured.rs", "programs/src/measure.rs"

# By the feature of the kernel for the part that is booted.
MISTAKES = {
    "measure-calls": [
        m(TIME, "clock: no fence",
          ('asm!("lfence", "rdtsc", "lfence",', 'asm!("rdtsc",'),
          hole="Every try gets shorter, not only the empty one. Nothing says how long one should be"),
        m(TIME, "clock: no fence before",
          ('asm!("lfence", "rdtsc", "lfence",', 'asm!("rdtsc", "lfence",'),
          hole="As without any fence"),
        m(TIME, "clock: no fence behind",
          ('asm!("lfence", "rdtsc", "lfence",', 'asm!("lfence", "rdtsc",'),
          hole="As without any fence"),
        m(TIME, "clock: cpuid instead of the fences",
          ('asm!("lfence", "rdtsc", "lfence",',
           'asm!("push rbx", "xor eax, eax", "cpuid", "pop rbx", "rdtsc", "lfence", out("ecx") _,')),
        m(TIME, "a try: one round too many",
          ("for _ in 0..black_box(count) {", "for _ in 0..black_box(count) + 1 {")),
        m(TIME, "a try: the count is known to the compiler",
          ("for _ in 0..black_box(count) {", "for _ in 0..count {"),
          hole="Only the empty try and the loop of the comparison get shorter: the work itself cannot be left out"),
        m(TIME, "a try: something leaves the machine before each",
          ("    let mut time = |count| {\n",
           """\
    let mut time = |count| {
        core::arch::x86_64::__cpuid(0);
""")),
        m(TIME, "a try: something leaves the machine in each",
          ("        for _ in 0..black_box(count) {",
           "        core::arch::x86_64::__cpuid(0);\n        for _ in 0..black_box(count) {")),
        m(TIME, "a try: the answers are not looked at",
          ("wrong |= work();", "work();"),
          hole="Changes no time, and cannot show as long as the answers are right"),
        m(TIME, "tries: none to warm up",
          ("(self.tries / 100).max(3)", "self.tries / 10000"),
          hole="A few slow tries among so many move neither the median nor the 99 %"),
        m(TIME, "tries: the last one is not kept",
          ("for place in &times[..job.tries as usize] {", "for place in &times[..job.tries as usize - 1] {")),
        m(TIME, "in one go: half as much work",
          ("time(job.rounds * job.tries)", "time(job.rounds * job.tries / 2)")),
        m(TIME, "in one go: the longest of three",
          (".map(|_| time(job.rounds * job.tries)).min()", ".map(|_| time(job.rounds * job.tries)).max()"),
          hole="In one go gets longer by about 12 %, too little for the check that compares the two ways"),
        m(TIME, "divisor: a try counts as one",
          ("pub fn at_once(self) -> u64 {", "_ => self.rounds,", "_ => 1,")),
        m(TIME, "divisor: twice as many",
          ("pub fn at_once(self) -> u64 {", "_ => self.rounds,", "_ => self.rounds * 2,")),
        m(TIME, "clock: started behind the work",
          ("        time_stamp() - start\n    };",
           """\
        let _ = start;
        let start = time_stamp();
        time_stamp() - start
    };""")),
        m(FRAME, "ns: ten per cent too many",
          ("timer::to_us(steps * 1_000_000)", "timer::to_us(steps * 1_100_000)")),
        m(FRAME, "times: not sorted",
          ("        sorted.sort_unstable();\n", "")),
        m(FRAME, "median: the first quarter",
          ("median: sorted[tries / 2]", "median: sorted[tries / 4]")),
        m(FRAME, "median: the smallest",
          ("median: sorted[tries / 2]", "median: sorted[0]")),
        m(FRAME, "99 %: is 90 %",
          ("p99: sorted[tries * 99 / 100]", "p99: sorted[tries * 90 / 100]")),
        m(FRAME, "1 %: is 10 %",
          ("p1: sorted[tries / 100]", "p1: sorted[tries / 10]")),
        m(FRAME, "largest: is 99 %",
          ("largest: sorted[tries - 1]", "largest: sorted[tries * 99 / 100]")),
        m(FRAME, "mean: of all tries",
          ("let middle = &sorted[tries / 100..=tries * 99 / 100];", "let middle = &sorted[..];")),
        m(FRAME, "the empty try is not subtracted",
          ("self.mean.saturating_sub(empty.mean)", "self.mean")),
        m(FRAME, "exit: yes only from twice as long on",
          ("Some(exit) if time > exit / 2 =>", "Some(exit) if time > exit * 2 =>")),
        m(FRAME, "exit: never seen",
          ("saturating_sub(empty.smallest) / job.ways_in();", "saturating_sub(times.smallest) / job.ways_in();")),
        m(FRAME, "outside: all longer than the median",
          ("**time > times.median + half", "**time > times.median + half / 10_000"),
          hole="Nothing says how many tries something came into from outside"),
        m(FRAME, "the timer comes each 100 us",
          ("turns::run(LIMIT_US, LIMIT_US)", "turns::run(LIMIT_US, 100)")),
        m(PROGRAM, "cpuid: does nothing",
          ("                __cpuid(0);\n",
           "")),
        m(PROGRAM, "call: does not call",
          ('instead_of_a_request!("call {one}", one = one) ^ 1',
           'instead_of_a_request!("/* {one} */", one = one) ^ 1')),
        m(PROGRAM, "loop: nothing in it",
          ('time(job, &TIMES, || instead_of_a_request!(""))', "time(job, &TIMES, || 0)"),
          hole="Nothing says how long it takes to go round"),
        m(PROGRAM, "syscall: is INT n",
          ("Instruction::Syscall => for_each_instruction!(Syscall,",
           "Instruction::Syscall => for_each_instruction!(Interrupt,")),
        m(PROGRAM, "request: another one",
          ("                let nothing = || calls.request(Request::Nothing, FOR_NOTHING);",
           "                let nothing = || calls.request(Request::Sum, FOR_NOTHING);")),
        m(FRAME, "way: SYSRET instead of IRETQ",
          ("turns::start(&Start::new(Program::Measure, way, arguments));",
           """let way = if way == Way::SyscallIretq { Way::SyscallSysret } else { way };
            turns::start(&Start::new(Program::Measure, way, arguments));""")),
        m(FRAME, "SWAPGS: never",
          ("entries::set_swaps(swaps);\n        *TASK",
           "entries::set_swaps(false);\n        *TASK")),
        m(PART + "calls.rs", "SWAPGS: named the other way round",
          ('if swaps { "swapped" } else { "unused" }', 'if swaps { "unused" } else { "swapped" }')),
        m(PART + "calls.rs", "single calls: a hundred as well",
          ("in [(1, 5000), (100, 1000)] {", "in [(100, 5000), (100, 1000)] {")),
    ],
    "measure-inside": [
        m(FRAME, "forms: the gate keeps the entry of the kernel",
          ("Instruction::Interrupt => set_gate_for_programs(u64::from(VECTOR), entry),",
           "Instruction::Interrupt => (),")),
        m(FRAME, "forms: SYSCALL keeps the entry of the kernel",
          ("unsafe { timer::write(entries::LSTAR, entry as usize as u64) },",
           "unsafe { timer::write(entries::LSTAR, timer::read(entries::LSTAR)) },")),
        m(PART + "forms.rs", "clac: left out",
          ('".if {parts} & {clac}",', '".if 0 & {clac}",')),
        m(PART + "forms.rs", "cld: always",
          ('part!("cld", "cld"),', '"cld", ".if {parts} & {cld}", ".endif",')),
        m(PART + "forms.rs", "clear: one register less",
          ('xor r9d, r9d\\n xor r10d, r10d"', 'xor r9d, r9d"')),
        m(PART + "forms.rs", "request: not called",
          ("mov rcx, r10\\n call {call}\\n",
           "mov rcx, r10\\n .byte 0xf, 0x1f, 0x44, 0, 0\\n .if 0\\n call {call}\\n .endif\\n")),
        m(PART + "forms.rs", "swapgs: once and nothing",
          ("""".elseif {parts} & {stack}",
        "pop r11\\n pop rcx\\n pop rsp",
        ".endif",
        part!("swapgs", "swapgs"),""",
           """".elseif {parts} & {stack}",
        "pop r11\\n pop rcx\\n pop rsp",
        ".endif",""")),
        m(PART + "forms.rs", "names of sti and cli swapped",
          ('(STI, "sti", "sti"),', '(STI, "cli", "cli"),')),
        m(PART + "inside.rs", "difference: the other way round",
          ("with - without", "without - with"),
          hole="Nothing says that a part makes an entry longer, and there are some that do not"),
        m(PART + "inside.rs", "difference: of the same entry",
          ("whole: [$form::<{ $whole & !($part) }>(), $form::<{ $whole }>()],",
           "whole: [$form::<{ $whole }>(), $form::<{ $whole }>()],")),
        m(PART + "inside.rs", "sum: with parts that are not of the kernel",
          ("if part.of_kernel {", 'if part.of_kernel || part.name == "swapgs" {'),
          hole="Nothing says how long the parts are together: what does not add up is not made to"),
        m(PART + "inside.rs", "passes: the slowest",
          ("entry.fastest.min(median)", "entry.fastest.max(median)")),
    ],
    "measure-faults": [
        m(PROGRAM, "access: to a page that is there",
          ("|| access(second)", "|| access(TOGETHER)")),
        m(PART + "faults.rs", "program: the same page twice",
          ('("missing_in_highest_table", NOTHING_NEAR,', '("missing_in_highest_table", ASK,')),
        m(PART + "faults.rs", "program: the page of the kernel is one that is missing",
          ("let kernel = TIMES.as_ptr() as u64;", "let kernel = !0xfff;")),
        m(PART + "faults.rs", "kernel: a fault in the row without one",
          ("copy(there, 1, 0)", "copy(NOTHING_NEAR, 1, COPY_FAULT)")),
        m(PART + "faults.rs", "kernel: no fault in the row with one",
          ("""let what = "the same with a page fault, until the copy has returned";
    entries::set_swaps(false);
    rows.row_in_kernel(name, JOB, what, NOTHING_NEAR, || {
        copy(NOTHING_NEAR, 1, COPY_FAULT)
    });""",
           """let what = "the same with a page fault, until the copy has returned";
    entries::set_swaps(false);
    rows.row_in_kernel(name, JOB, what, NOTHING_NEAR, || {
        copy(there, 1, 0)
    });""")),
        m(PART + "faults.rs", "kernel: the handler stays the one of the kernel",
          ("    set_handler(PAGE_FAULT, go_on_behind_copy);\n",
           "")),
    ],
    "measure-many": [
        m(PROGRAM, "page: the kernel does not look at it",
          ("calls.request(Request::LookAtPage, [0; 6])", "calls.request(Request::Nothing, [0; 6])")),
        m(PROGRAM, "page: one request is not written",
          ("for request in first..first + count {", "for request in first + 1..first + count {")),
        m(PROGRAM, "page: the answers are not read",
          ("wrong | page::word(page::place(request) + ANSWER).load(Relaxed)", "wrong | request & 0"),
          hole="Not further apart than two boots"),
        m(TIME, "divisor: not the number of requests",
          ("Work::Page | Work::GiveUp => self.rounds * self.size,\n",
           "Work::GiveUp => self.rounds * self.size,\n")),
        m(PART + "many.rs", "page is faster if it is slower",
          ("page.median < calls.median", "page.median > calls.median"),
          hole="Nothing says from which number on the page is faster"),
    ],
    "measure-tables": [
        m(PART + "forms.rs", "cr3: read instead of written",
          ('"mov cr3, rax"', '"mov rax, cr3"')),
        m(PART + "forms.rs", "cr3: on the way out only",
          ("""write_tables!("0"),
        save!(),
        part!("sti", "sti"),
        call_request!(),
        clear_registers!(),
        part!("cli", "cli"),
        load!(),
        write_tables!("8"),
        ".if {parts} & {iretq}",""",
           """save!(),
        part!("sti", "sti"),
        call_request!(),
        clear_registers!(),
        part!("cli", "cli"),
        load!(),
        write_tables!("8"),
        ".if {parts} & {iretq}",""")),
        m(PART + "tables.rs", "cr3: the same tables twice",
          ("PAGE_TABLES[usize::from(is_program)].store(cpu::page_tables(), Relaxed);",
           """let _ = is_program;
    PAGE_TABLES.iter().for_each(|tables| tables.store(cpu::page_tables(), Relaxed));""")),
        m(PART + "tables.rs", "global: the bit is not set in the entries",
          ("                value | GLOBAL\n",
           "                value\n")),
        m(PART + "tables.rs", "global: the bit is not set in CR4",
          ("bit = in(reg) if global { GLOBAL_PAGES as u64 } else { 0 },",
           "bit = in(reg) if global { 0_u64 } else { 0 },")),
        m(PART + "tables.rs", "global: stays on",
          ("    for global in [false, true] {", "    for global in [true, true] {")),
        m(PROGRAM, "pages: half as many",
          ("(0..pages).fold(0,", "(0..pages.div_ceil(2)).fold(0,")),
        m(PROGRAM, "pages: always the first eight",
          ("let word = Together((page * 512 +", "let word = Together((page % 8 * 512 +")),
        m(PROGRAM, "pages: all at the same place in the page",
          ("(page * 512 + page % 64 * 8)", "(page * 512)")),
    ],
    "measure-giving-up": [
        m(FRAME, "nobody else is there",
          ("Work::GiveUp => (job.size, Work::Partner),", "Work::GiveUp => (1, Work::Partner),")),
        m(PROGRAM, "once: until it is back itself",
          ("let time = time_stamp() - START.of_all().load(Relaxed);", "let time = time_stamp() - before;"),
          ("        START.of_all().store(time_stamp(), Relaxed);",
           "        let before = time_stamp();\n        START.of_all().store(before, Relaxed);")),
        m(PROGRAM, "once: the clock starts late",
          ("        let answer = calls.request(Request::GiveUp, [0; 6]);\n        let time",
           """\
        let answer = calls.request(Request::GiveUp, [0; 6]);
        START.of_all().store(time_stamp(), Relaxed);
        let time""")),
        m(PROGRAM, "the program does not give up",
          ("let give_up = || calls.request(Request::GiveUp, [0; 6]);",
           "let give_up = || calls.request(Request::Nothing, [0; 6]);")),
        m(TIME, "divisor: not the number of programs",
          ("Work::Page | Work::GiveUp => self.rounds * self.size,\n",
           "Work::Page => self.rounds * self.size,\n")),
    ],
    "measure-buffers": [
        m(PART + "buffers.rs", "check: always the same",
          ("        copy::set_check(check);\n",
           "")),
        m(PART + "buffers.rs", "SMAP: stays on",
          ("        set_smap(false);\n",
           "")),
        m(PART + "buffers.rs", "SMAP: stac and clac stay",
          ("code.write_volatile(NOTHING);", "code.write_volatile([first, second, last]);")),
        m(PART + "buffers.rs", "SMAP: the bit in CR4 stays",
          ("bit = in(reg) if on { SMAP } else { 0 },", "bit = in(reg) if on { SMAP } else { SMAP },")),
        m(PART + "buffers.rs", "place: no border",
          ("TOGETHER + PAGE_SIZE - (size / 2).min(PAGE_SIZE / 2)", "TOGETHER + 0 * PAGE_SIZE")),
        m(PART + "buffers.rs", "distance: behind instead of ahead",
          ("TOGETHER + PAGE_SIZE - ahead", "TOGETHER + PAGE_SIZE + ahead")),
        m(PROGRAM, "length: always 8",
          ("let copy = || calls.request(request, [second, job.size, 0, 0, 0, 0]) ^ answer;",
           "let copy = || calls.request(request, [second, 8, 0, 0, 0, 0]) ^ answer;")),
        m(PROGRAM, "direction: always from the program",
          ("Work::WriteBuffer => (Request::WriteBuffer, job.size),",
           "Work::WriteBuffer => (Request::ReadBuffer, job.size),")),
        m(COPY, "the buffer of the kernel lies anywhere",
          ("#[repr(align(4096))]\nstruct Buffer",
           "#[repr(align(8))]\nstruct Buffer")),
    ],
}

REGISTERS = {"rax", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11"}

# Of each part, a log without a mistake.
WITHOUT = {}
# The rows that failed in the last boot of a kernel, if only the two ways did not agree.
ROWS = {}


def kind_of(line):
    """The check that has failed."""
    failed = re.match(r"FAILED (.*?): (.*)", line)
    if not failed:
        return None
    name, why = failed.groups()
    if why.endswith("are not the same"):
        return "two_ways"
    if name in ("statistics", "clock"):
        return name
    what = re.sub(r" with .*", "", why.partition(": ")[0])
    return "registers" if what in REGISTERS else what.replace(" ", "_")


def boot(folder, accel, run):
    noticed, end = kernel_mistakes.boot(folder, accel, run, kind_of)
    log = os.path.join(folder, "build", "kernel.log")
    with open(log, errors="replace") as f:
        text = f.read()
    if run not in WITHOUT:
        # The first boot of each part has no mistake.
        WITHOUT[run] = os.path.join(os.path.dirname(folder), run + ".log")
        shutil.copy(log, WITHOUT[run])
    elif "MEASURE_END" in text:
        join = os.path.join(folder, "tools", "join.py")
        said = subprocess.run([sys.executable, join, WITHOUT[run], log], capture_output=True, text=True).stdout
        if re.search(r"\.log: (no row|twice)", said):
            noticed["rows"] = max(noticed.values(), default=0)
    if noticed.keys() == {"two_ways"}:
        with open(os.path.join(folder, "build/target-kernel/x86_64-unknown-none/release/kernel"), "rb") as f:
            kernel = hashlib.sha256(f.read()).digest()
        rows = set(re.findall(r"^FAILED (.*?): .* are not the same", text, re.M))
        if not rows & ROWS.setdefault(kernel, rows):
            noticed = {}
    return noticed, end


if __name__ == "__main__":
    if "tcg" in sys.argv:
        sys.exit("without KVM the times say nothing")
    kernel_mistakes.main(
        [dataclasses.replace(mistake, run=run) for run, mistakes in MISTAKES.items() for mistake in mistakes],
        boot, {"two_ways", "limit"})
