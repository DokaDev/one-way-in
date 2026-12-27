// SPDX-License-Identifier: GPL-2.0-or-later
//! The measurements of docs/plan.md. Only with the feature `measure`, and with one like
//! `measure-calls` that part alone.
//!
//! A program does the work and looks at the clock. When it is through with a row it says all times one
//! after the other, by an interrupt that only exists for that (`TELL`). The timer is set once for each
//! row, to its limit in time. So there is no tick in any try: the first one ends the row as failed.
//!
//! Each row is one line:
//!
//! `ROW <name> at_once=<n> tries=<n> median=<ns> p1= p99= largest= mean= empty= exit=<yes|no|unclear|none> outside=<n|-> | <what is in it>`
//!
//! - All times are ns for one time the work was done. A try does it `at_once` times in a row, and its
//!   time is divided by that. The largest one too: what came from outside is spread over all of them.
//! - `mean` is that of the tries between p1 and p99. The counter goes up in steps (`resolution`), and
//!   every median is a multiple of one. The mean of many tries is not.
//! - `empty` is the mean of tries with nothing in them, divided in the same way. It is not subtracted.
//! - `exit`: whether the virtual machine is left each time the work is done. `CPUID` always leaves it.
//!   If even the fastest try took more than half of that longer than an empty one, for each time the
//!   work was done, the answer is yes, and below a tenth of it no. In between it is unclear: there may
//!   be ways out that are shorter than the one of `CPUID`, and work that takes as long without one.
//!   Without KVM there is nothing to leave.
//! - `outside`: how many tries took more than that half longer than the median. Something came from
//!   outside then, mostly an interrupt of the real machine. `-` unless `exit=no`, and if they take
//!   longer than ten exits.
//!
//! `SAME` lines have the time for one in two ways: the mean of the row without that of an empty try, and
//! as much work as in all its tries in one go, without a look at the clock in between. If they are not
//! the same, the row is measured again, with an `AGAIN` line for what is not used. `FAILED` lines
//! make the boot fail. Nothing is printed between the tries of a row.

mod buffers;
mod calls;
mod faults;
mod forms;
mod giving_up;
mod inside;
mod many;
mod tables;

use core::arch::{asm, naked_asm};
use core::fmt;
use core::ops::{Add, Sub};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::agreed::{Instruction, Program, VECTOR};
use crate::cpu::{self, InterruptsOff, Protections, Shared};
use crate::entries::{self, Way, clear_alignment_check};
use crate::exceptions::{PAGE_FAULT, set_gate_for_programs, set_handler};
use crate::machine;
use crate::measured::{self, BEFORE, Job, TELL, TRIES, Tell, Work};
use crate::segments;
use crate::timer;
use crate::turns::{self, End, Start};

use forms::Form;
use tables::LastEntry;

/// How often a row is measured if its time is not the same in two ways. When the machine has other
/// work, one of the two can fall into it.
const ATTEMPTS: u64 = 3;
const NOT_WRITTEN: u64 = u64::MAX;
/// The time in which a program has to be through with a row. The timer cannot count much further.
const LIMIT_US: u64 = 4_000_000;

/// The times of a row, in steps of the time stamp counter.
static TIMES: [AtomicU64; TRIES] = [const { AtomicU64::new(NOT_WRITTEN) }; TRIES];
static SORTED: Shared<[u64; TRIES]> = Shared::new([0; TRIES]);

/// Returns the number of rows, and how many of them nothing was wrong with.
pub fn all(protections: Protections) -> [u64; 2] {
    set_gate_for_programs(u64::from(TELL), tell);
    tables::set_for_forms(false);
    let mut rows = Rows::start(protections.smap);
    rows.check_statistics();
    type Part = (bool, fn(&mut Rows));
    let parts: [Part; 7] = [
        (cfg!(feature = "measure-calls"), calls::all),
        (cfg!(feature = "measure-inside"), inside::all),
        (cfg!(feature = "measure-faults"), faults::all),
        (cfg!(feature = "measure-many"), many::all),
        (cfg!(feature = "measure-tables"), tables::all),
        (cfg!(feature = "measure-giving-up"), giving_up::all),
        (cfg!(feature = "measure-buffers"), buffers::all),
    ];
    // `exit=no` is only worth something if work that leaves the machine is seen to do so.
    let job = Job {
        work: Work::Cpuid,
        rounds: 1,
        size: 1,
        tries: 1000,
    };
    let task = Task::new(Way::Interrupt, job);
    let name = format_args!("control way=none");
    if let Some(times) = rows.row(name, &task, "cpuid") {
        let exit = rows.exit_of(&times, job);
        let seen = matches!(exit, "yes" | "none");
        rows.check(name, "leaves the machine", u64::from(seen), 1);
    }
    // If the clock were read before the work is done, one alone would seem to be shorter than in one go.
    let work = Work::Chain;
    let task = Task::new(Way::Interrupt, Job { work, ..job });
    let what = "200 multiplications that wait for each other";
    rows.row(format_args!("clock way=none"), &task, what);
    let one_alone = parts.iter().any(|(chosen, _)| *chosen);
    for (chosen, part) in parts {
        if chosen || !one_alone {
            part(&mut rows);
        }
    }
    entries::set_swaps(false);
    rows.end()
}

/// What a program is to do.
#[derive(Clone, Copy)]
struct Task {
    way: Way,
    swaps: bool,
    /// Instead of the entry that the kernel has for this way.
    form: Option<Form>,
    job: Job,
    /// For an access.
    address: u64,
}

impl Task {
    /// With the entry of the kernel, without `SWAPGS`.
    fn new(way: Way, job: Job) -> Task {
        Task {
            way,
            swaps: false,
            form: None,
            job,
            address: 0,
        }
    }
}

/// What it has said beside the times.
#[derive(Clone, Copy)]
struct Said {
    total: u64,
    done: u64,
    wrong: u64,
    registers: [u64; 9],
    behind: u64,
    /// How often all partners together gave up the CPU.
    by_partners: u64,
    /// The address of the last page fault while the times were taken.
    fault: u64,
    /// Of the address in the task, while its program runs.
    last_entry: LastEntry,
    /// The other base of `gs` while the program runs.
    base: u64,
}

const NOTHING_SAID: Said = Said {
    total: 0,
    done: 0,
    wrong: 0,
    registers: [0; 9],
    behind: 0,
    by_partners: 0,
    fault: 0,
    last_entry: LastEntry { level: 0, value: 0 },
    base: 0,
};

static SAID: Shared<Said> = Shared::new(NOTHING_SAID);
/// What the running program does.
static TASK: Shared<Option<Task>> = Shared::new(None);

/// 5 words and one more: aligned. The program expects that the registers change which a call can change.
#[unsafe(naked)]
extern "C" fn tell() {
    naked_asm!(
        clear_alignment_check!(),
        "cld",
        "sub rsp, 8",
        "call {told}",
        "add rsp, 8",
        "iretq",
        told = sym told,
    )
}

/// Interrupts are off, and `gs` has the base of the program: nothing here uses it.
extern "C" fn told(what: u64, first: u64, second: u64) {
    let mut said = SAID.borrow();
    match Tell::from_number(what).expect("one of them") {
        Tell::Begin => {
            open_only(TASK.borrow().as_ref().expect("a task"));
            faults::forget_address();
            tables::map_together();
            tables::set_for_forms(true);
            // SAFETY: every x86_64 CPU has the register.
            said.base = unsafe { timer::read(entries::OTHER_GS_BASE) };
        }
        Tell::Time => TIMES[first as usize].store(second, Relaxed),
        Tell::Total => said.total = first,
        Tell::Done => {
            said.done = first;
            said.wrong |= second;
            said.fault = faults::last_address();
            let address = TASK.borrow().as_ref().expect("a task").address;
            said.last_entry = tables::last_entry(address);
        }
        Tell::Partner => {
            said.by_partners += first;
            said.wrong |= second;
        }
        Tell::Register => said.registers[first as usize] = second,
        Tell::Behind => said.behind = first,
        Tell::Finished => {
            drop(said);
            turns::end(End::Asked(FINISHED));
        }
    }
}

/// With which a program ends that is through.
const FINISHED: u64 = 0x600d;

/// A program that takes another way than the row says is stopped, or stops the kernel.
fn open_only(task: &Task) {
    let instruction = task.way.instruction();
    if let Some(form) = task.form {
        let entry = form.entry;
        match instruction {
            Instruction::Interrupt => set_gate_for_programs(u64::from(VECTOR), entry),
            // SAFETY: an entry for `SYSCALL`. The next program begins with the one of the kernel.
            Instruction::Syscall => unsafe { timer::write(entries::LSTAR, entry as usize as u64) },
            Instruction::Access => set_handler(PAGE_FAULT, entry),
            _ => unreachable!("no forms for this way"),
        }
    }
    if instruction != Instruction::Interrupt {
        set_handler(u64::from(VECTOR), never);
    }
    if instruction != Instruction::Syscall {
        // SAFETY: nobody executes `SYSCALL`. If the program does it all the same, the kernel goes on
        // at address 0 and reports that.
        unsafe { timer::write(entries::LSTAR, 0) };
    }
    if instruction != Instruction::Gate {
        segments::set_call_gate(None);
    }
}

#[unsafe(naked)]
extern "C" fn never() {
    naked_asm!("ud2")
}

fn forget_times() {
    TIMES
        .iter()
        .for_each(|time| time.store(NOT_WRITTEN, Relaxed));
}

/// Of the work in the row, by the program that is measured.
fn expected_count(job: Job) -> u64 {
    match job.work {
        // It has no part in one go.
        Work::GiveUpOnce => job.warm() + job.tries,
        _ => job.all(),
    }
}

struct Rows {
    smap: bool,
    /// `None` until it is measured.
    empty: Option<Times>,
    /// How long it takes to leave the virtual machine and to come back, for `CPUID`. In steps of the
    /// time stamp counter, `None` if there is nothing to leave.
    exit: Option<u64>,
    count: u64,
    failed: u64,
}

/// In steps of the time stamp counter, for the whole try.
#[derive(Clone, Copy)]
struct Times {
    tries: usize,
    smallest: u64,
    p1: u64,
    median: u64,
    p99: u64,
    largest: u64,
    /// In thousandths of a step.
    mean: u64,
}

impl Rows {
    fn start(smap: bool) -> Rows {
        let mut rows = Rows {
            smap,
            empty: None,
            exit: None,
            count: 0,
            failed: 0,
        };
        let task = |work, tries| {
            let job = Job {
                work,
                rounds: 1,
                size: 1,
                tries,
            };
            Task::new(Way::Interrupt, job)
        };
        let mut times = |name, task| {
            rows.run(name, &task);
            Times::take(task.job.tries as usize).expect("all tries")
        };
        let empty = times(format_args!("empty"), task(Work::Empty, 5000));
        let resolution = SORTED
            .borrow()
            .iter()
            .copied()
            .fold(0, greatest_common_divisor);
        let cpuid = times(format_args!("cpuid"), task(Work::Cpuid, 1000));
        let is_kvm = !cpu::is_emulated();
        println!(
            "MEASURE resolution={} empty: median={} p1={} p99={} largest={} mean={} cpuid: smallest={} median={} p99={} kvm={is_kvm}",
            Ns::of(resolution, 1),
            Ns::of(empty.median, 1),
            Ns::of(empty.p1, 1),
            Ns::of(empty.p99, 1),
            Ns::of(empty.largest, 1),
            Ns::of(empty.mean, 1000),
            Ns::of(cpuid.smallest, 1),
            Ns::of(cpuid.median, 1),
            Ns::of(cpuid.p99, 1),
        );
        // If it were left for reading the time, an empty try would take about as long.
        let longer = cpuid.smallest.saturating_sub(empty.smallest);
        assert!(
            !is_kvm || longer > 10 * empty.smallest,
            "no difference between leaving the virtual machine and staying"
        );
        rows.empty = Some(empty);
        rows.exit = is_kvm.then_some(longer);
        rows
    }

    /// Runs a program, and checks what does not depend on the times.
    fn run(&mut self, name: fmt::Arguments, task: &Task) -> Said {
        let Task {
            way,
            swaps,
            form,
            job,
            address,
        } = *task;
        entries::set_swaps(swaps);
        *TASK.borrow() = Some(*task);
        *SAID.borrow() = NOTHING_SAID;
        forget_times();
        tables::clear_together();
        let (programs, partner) = match job.work {
            Work::GiveUp => (job.size, Work::Partner),
            Work::GiveUpOnce => (job.size, Work::GiveUpOnce),
            _ => (1, job.work),
        };
        for number in 0..programs {
            let work = if number == 0 { job.work } else { partner };
            let second = if programs == 1 { address } else { number };
            let arguments = [Job { work, ..job }.to_word(), second];
            turns::start(&Start::new(Program::Measure, way, arguments));
        }
        let ran = turns::run(LIMIT_US, LIMIT_US);
        let said = *SAID.borrow();
        for end in ran.ends.into_iter().flatten() {
            if end != End::Asked(FINISHED) {
                self.fail(name, format_args!("a program ended with {end}"));
            }
        }
        let by_partners = match job.work {
            Work::GiveUp => (job.size - 1) * job.all(),
            _ => 0,
        };
        self.check(name, "ticks", ran.counts.ticks, 0);
        self.check(name, "how often", said.done, expected_count(job));
        self.check(name, "by partners", said.by_partners, by_partners);
        self.check(name, "bits in the answers", said.wrong, 0);
        if job.work == Work::Access {
            self.check(name, "address of the last page fault", said.fault, address);
        }
        if let Some(form) = form {
            let as_named = form.is_as_named(self.smap);
            self.check(name, "code as named", u64::from(as_named), 1);
            if form.parts.has(forms::TABLES) {
                let [kernel, program] = forms::PAGE_TABLES.each_ref().map(|top| top.load(Relaxed));
                self.check(name, "one table for both", u64::from(kernel == program), 0);
            }
        }
        if job.work == Work::Request {
            let parts = form.map_or(forms::of_kernel(way, swaps), |form| form.parts);
            let expected = parts.after(way.instruction(), BEFORE, said.behind);
            for (number, (found, expected)) in said.registers.into_iter().zip(expected).enumerate()
            {
                if let Some(expected) = expected {
                    let what =
                        ["rax", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11"][number];
                    self.check(name, what, found, expected);
                }
            }
            self.check(
                name,
                "the base is exchanged",
                u64::from(said.base != 0),
                u64::from(swaps),
            );
        }
        said
    }

    /// What a program does.
    fn row(&mut self, name: fmt::Arguments, task: &Task, what: impl fmt::Display) -> Option<Times> {
        let run = |rows: &mut Rows| rows.run(name, task).total;
        self.row_of(name, task.job, what, run)
    }

    /// What the kernel does itself, on the main stack. `work` returns the bits that are wrong. `fault` is
    /// the address of its page fault, or 0.
    fn row_in_kernel(
        &mut self,
        name: fmt::Arguments,
        job: Job,
        what: impl fmt::Display,
        fault: u64,
        mut work: impl FnMut() -> u64,
    ) -> Option<Times> {
        let run = |rows: &mut Rows| {
            let _off = InterruptsOff::new();
            forget_times();
            faults::forget_address();
            let timed = measured::time(job, &TIMES, &mut work);
            let last = faults::last_address();
            rows.check(name, "address of the last page fault", last, fault);
            rows.check(name, "how often", timed.done, job.all());
            rows.check(name, "bits in the answers", timed.wrong, 0);
            timed.total
        };
        self.row_of(name, job, what, run)
    }

    /// Prints the row, and how it compares with the work in one go, which is what `run` returns. The
    /// times are in `TIMES` then.
    fn row_of(
        &mut self,
        name: fmt::Arguments,
        job: Job,
        what: impl fmt::Display,
        mut run: impl FnMut(&mut Rows) -> u64,
    ) -> Option<Times> {
        self.count += 1;
        let empty = self.empty.expect("measured first");
        let (at_once, tries) = (job.at_once(), job.tries);
        let mut attempt = 1;
        let (times, two_ways) = loop {
            let total = run(self);
            let Some(times) = Times::take(tries as usize) else {
                self.fail(name, format_args!("a try is missing"));
                return None;
            };
            let two_ways = [
                (
                    "without_empty",
                    Ns::of(times.without(&empty), at_once * 1000),
                ),
                ("in_one_go", Ns::of(total, at_once * tries)),
            ];
            if attempt == ATTEMPTS || self.is_same(at_once, two_ways) {
                break (times, two_ways);
            }
            attempt += 1;
            let [(_, one), (_, two)] = two_ways;
            println!("AGAIN {name} at_once={at_once} without_empty={one} in_one_go={two}");
        };
        let exit = self.exit_of(&times, job);
        let half = self
            .exit
            .filter(|all| exit == "no" && times.median < 10 * all)
            .map(|all| all / 2);
        let outside = half.map(|half| {
            let sorted = SORTED.borrow();
            let longer = |time: &&u64| **time > times.median + half;
            sorted[..times.tries].iter().filter(longer).count()
        });
        println!(
            "ROW {name} at_once={at_once} tries={tries} median={} p1={} p99={} largest={} mean={} empty={} exit={exit} outside={} | {what}",
            Ns::of(times.median, at_once),
            Ns::of(times.p1, at_once),
            Ns::of(times.p99, at_once),
            Ns::of(times.largest, at_once),
            Ns::of(times.mean, at_once * 1000),
            Ns::of(empty.mean, at_once * 1000),
            OrNone(outside),
        );
        self.same(name, at_once, two_ways);
        Some(times)
    }

    /// With numbers of which the order is known.
    fn check_statistics(&mut self) {
        const COUNT: u64 = 1000;
        for number in 0..COUNT {
            // Each place once, as 7 has no divisor in common with their number.
            TIMES[(number * 7 % COUNT) as usize].store(number, Relaxed);
        }
        let times = Times::take(COUNT as usize).expect("all numbers");
        let empty = Times {
            mean: 100_000,
            ..times
        };
        for (what, found, expected) in [
            ("smallest", times.smallest, 0),
            ("1 %", times.p1, 10),
            ("median", times.median, 500),
            ("99 %", times.p99, 990),
            ("largest", times.largest, 999),
            // From 10 to 990.
            ("mean", times.mean, 500_000),
            // An empty try takes about as long as two ways may be apart, so they do not show it for sure.
            ("mean without empty", times.without(&empty), 400_000),
        ] {
            self.check(format_args!("statistics"), what, found, expected);
        }
    }

    /// Whether the virtual machine is left each time the work is done.
    fn exit_of(&self, times: &Times, job: Job) -> &'static str {
        let empty = self.empty.expect("measured first");
        let time = times.smallest.saturating_sub(empty.smallest) / job.ways_in();
        match self.exit {
            None => "none",
            Some(exit) if time > exit / 2 => "yes",
            Some(exit) if time > exit / 10 => "unclear",
            Some(_) => "no",
        }
    }

    fn check(&mut self, name: fmt::Arguments, what: &str, found: u64, expected: u64) {
        if found != expected {
            self.fail(
                name,
                format_args!("{what}: {found:#x}, expected {expected:#x}"),
            );
        }
    }

    /// Two times, with what they are, that say the same. In a row, one is the mean of the tries and the
    /// other the shortest of three goes, so a part of the ratio is that difference.
    fn same(&mut self, name: fmt::Arguments, at_once: u64, times: [(&str, Ns); 2]) {
        let [(first, one), (second, two)] = times;
        let (less, more) = (one.0.min(two.0), one.0.max(two.0));
        let ratio = more * 100 / less.max(1);
        println!(
            "SAME {name} at_once={at_once} {first}={one} {second}={two} ratio={}.{:02}",
            ratio / 100,
            ratio % 100
        );
        if !self.is_same(at_once, times) {
            self.fail(name, format_args!("{one} and {two} are not the same"));
        }
    }

    /// Not wrong by a factor. A look at the clock waits for all that was before it, so a single short
    /// piece of work can take some ns more alone. Without KVM the times say nothing about a CPU.
    fn is_same(&self, at_once: u64, [(_, one), (_, two)]: [(&str, Ns); 2]) -> bool {
        let (less, more) = (one.0.min(two.0), one.0.max(two.0));
        let allowed = 20_000 / at_once.min(10) as i64;
        self.exit.is_none() || more * 2 <= less * 3 || more - less <= allowed
    }

    fn fail(&mut self, name: fmt::Arguments, why: fmt::Arguments) {
        self.failed += 1;
        println!("FAILED {name}: {why}");
    }

    fn end(mut self) -> [u64; 2] {
        // All times rest on the rate of the counter, which was measured once at the start, and on the
        // way from there to what is printed.
        const NS: i64 = 50_000_000;
        let (start, end) = machine::over_50_ms(cpu::now);
        let found = Ns::of(end - start, 1);
        println!("CLOCK ns_in_50_ms={found}");
        // The real machine can have something else to do at the start or at the end of the 50 ms. Without
        // KVM the end is seen late by more than that.
        let parts = if self.exit.is_some() { 200 } else { 100 };
        if (found.0 - NS * 1000).abs() > NS * 1000 / parts {
            self.fail(format_args!("clock"), format_args!("50 ms are {found} ns"));
        }
        println!("MEASURE_END rows={} failed={}", self.count, self.failed);
        [self.count, self.count.saturating_sub(self.failed)]
    }
}

impl Times {
    /// Sorts what the program has said. `None` if a try is missing.
    fn take(tries: usize) -> Option<Times> {
        let mut sorted = SORTED.borrow();
        let sorted = &mut sorted[..tries];
        for (sorted, time) in sorted.iter_mut().zip(&TIMES) {
            *sorted = time.load(Relaxed);
        }
        sorted.sort_unstable();
        if sorted.last().is_none_or(|last| *last == NOT_WRITTEN) {
            return None;
        }
        let middle = &sorted[tries / 100..=tries * 99 / 100];
        Some(Times {
            tries,
            mean: middle.iter().sum::<u64>() * 1000 / middle.len() as u64,
            smallest: sorted[0],
            p1: sorted[tries / 100],
            median: sorted[tries / 2],
            p99: sorted[tries * 99 / 100],
            largest: sorted[tries - 1],
        })
    }

    /// The mean without that of an empty try, in thousandths of a step.
    fn without(&self, empty: &Times) -> u64 {
        self.mean.saturating_sub(empty.mean)
    }
}

struct OrNone(Option<usize>);

impl fmt::Display for OrNone {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            Some(number) => number.fmt(f),
            None => f.write_str("-"),
        }
    }
}

/// With two digits behind the point. Holds ps. Differences can be below 0.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Ns(i64);

impl Ns {
    const ZERO: Ns = Ns(0);

    fn of(steps: u64, times: u64) -> Ns {
        // us for a million times as many steps are ps.
        Ns((timer::to_us(steps * 1_000_000) / times) as i64)
    }
}

impl Add for Ns {
    type Output = Ns;

    fn add(self, other: Ns) -> Ns {
        Ns(self.0 + other.0)
    }
}

impl Sub for Ns {
    type Output = Ns;

    fn sub(self, other: Ns) -> Ns {
        Ns(self.0 - other.0)
    }
}

impl fmt::Display for Ns {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let ps = self.0.unsigned_abs();
        write!(f, "{sign}{}.{:02}", ps / 1000, ps % 1000 / 10)
    }
}

fn cr4() -> u64 {
    let word;
    // SAFETY: only reads the register.
    unsafe { asm!("mov {}, cr4", out(reg) word, options(nomem, nostack, preserves_flags)) };
    word
}

fn greatest_common_divisor(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
