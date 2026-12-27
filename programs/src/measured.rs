// SPDX-License-Identifier: GPL-2.0-or-later
//! What the kernel and the program that measures agree on, and how both take times. The kernel includes
//! this file too.

use core::arch::asm;
use core::hint::black_box;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The gate of `INT n` with which the program says what it has measured. It is there only while the
/// kernel measures.
pub const TELL: u8 = 0x81;

/// The most tries that a program can keep.
pub const TRIES: usize = 5000;

/// Memory that all programs of a row have together, in pages after each other. Full of zeros at the
/// start of a row.
pub const TOGETHER: u64 = 1 << 39;
pub const PAGES_TOGETHER: usize = 512;

/// What is timed.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u64)]
pub enum Work {
    /// Nothing: what is left is looking at the clock.
    Empty = 0,
    /// Leaves the virtual machine each time.
    Cpuid = 1,
    /// Going round and counting, as in the ones below, with the registers set as for a request.
    Loop = 2,
    /// A call of a function that returns 1.
    Call = 3,
    /// The request for nothing.
    Request = 4,
    /// An access that leads to a page fault, at the address in the second argument.
    Access = 5,
    /// So many (`size`) requests for nothing in the shared page, and one to look at it.
    Page = 6,
    /// Reading from so many pages. A 1 is where it is to read.
    Read = 7,
    /// The request for nothing, then the same.
    RequestAndRead = 8,
    /// Giving up the CPU, with so many programs in all, until it is back.
    GiveUp = 9,
    /// Giving up the CPU, until the next program is back from doing that. All programs time it.
    GiveUpOnce = 10,
    /// Giving up the CPU until `GiveUp` is through.
    Partner = 11,
    /// The kernel reads so many bytes from the address in the second argument.
    ReadBuffer = 12,
    /// The kernel writes so many bytes there.
    WriteBuffer = 13,
    /// The kernel is to read so many bytes there, but has to refuse it because a page is missing.
    Refused = 14,
    /// Many multiplications, each of which needs the result of the one before.
    Chain = 15,
}

impl Work {
    const ALL: [Self; 16] = [
        Self::Empty,
        Self::Cpuid,
        Self::Loop,
        Self::Call,
        Self::Request,
        Self::Access,
        Self::Page,
        Self::Read,
        Self::RequestAndRead,
        Self::GiveUp,
        Self::GiveUpOnce,
        Self::Partner,
        Self::ReadBuffer,
        Self::WriteBuffer,
        Self::Refused,
        Self::Chain,
    ];

    pub fn from_number(number: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|work| *work as u64 == number)
    }
}

/// What is in `rax`, `rcx`, `rdx`, `rsi`, `rdi`, `r8`, `r9`, `r10` and `r11` when a program asks for the
/// sum of its arguments. The first one is the number of that request.
pub const BEFORE: [u64; 9] = [
    1,
    0x20,
    0x300,
    0x4000,
    0x50000,
    0x600000,
    7 << 24,
    8 << 28,
    9 << 32,
];

/// What the program says, in `rdi`. Two numbers follow in `rsi` and `rdx`.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u64)]
pub enum Tell {
    /// From here on everything is to be as it is measured.
    Begin = 0,
    /// The number of a try, and its time in steps of the time stamp counter.
    Time = 1,
    /// [`Timed::total`].
    Total = 2,
    /// [`Timed::done`] and [`Timed::wrong`].
    Done = 3,
    /// After a request for a sum: the number of a register as in [`BEFORE`], and what it holds.
    Register = 4,
    /// The address behind the instruction of that request.
    Behind = 5,
    /// How often a partner has given up the CPU, and all bits that were wrong in an answer.
    Partner = 6,
    /// Nothing follows. The program ends with this.
    Finished = 7,
}

impl Tell {
    const ALL: [Self; 8] = [
        Self::Begin,
        Self::Time,
        Self::Total,
        Self::Done,
        Self::Register,
        Self::Behind,
        Self::Partner,
        Self::Finished,
    ];

    pub fn from_number(number: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|tell| *tell as u64 == number)
    }
}

/// The first argument of the program.
#[derive(Clone, Copy)]
pub struct Job {
    pub work: Work,
    /// How often the work is done in one try.
    pub rounds: u64,
    /// Of what, `work` says.
    pub size: u64,
    /// At most [`TRIES`].
    pub tries: u64,
}

impl Job {
    pub fn to_word(self) -> u64 {
        self.work as u64 | self.rounds << 8 | self.tries << 24 | self.size << 40
    }

    pub fn from_word(word: u64) -> Option<Self> {
        Some(Self {
            work: Work::from_number(word & 0xff)?,
            rounds: word >> 8 & 0xffff,
            tries: word >> 24 & 0xffff,
            size: word >> 40,
        })
    }

    /// By what the time of a try is divided.
    pub fn at_once(self) -> u64 {
        match self.work {
            Work::Page | Work::GiveUp => self.rounds * self.size,
            _ => self.rounds,
        }
    }

    /// How often a try goes into the kernel, if the work does.
    pub fn ways_in(self) -> u64 {
        match self.work {
            Work::GiveUp => self.rounds * self.size,
            _ => self.rounds,
        }
    }

    /// Before those that count. They bring code and data into the caches.
    pub fn warm(self) -> u64 {
        (self.tries / 100).max(3)
    }

    /// How often the work is done in all: the tries, and three times as much work in one go.
    pub fn all(self) -> u64 {
        (self.warm() + 4 * self.tries) * self.rounds
    }
}

/// What comes out beside the times of the tries.
pub struct Timed {
    /// The time of as much work as in all tries that count, in one go.
    pub total: u64,
    /// How often the work was done.
    pub done: u64,
    /// All bits that were wrong in an answer.
    pub wrong: u64,
}

/// `work` returns the bits that are wrong in its answer. The times are in steps of the counter.
#[inline(always)]
pub fn time(job: Job, times: &[AtomicU64], mut work: impl FnMut() -> u64) -> Timed {
    let mut done = 0;
    let mut wrong = 0;
    let mut time = |count| {
        let start = time_stamp();
        for _ in 0..black_box(count) {
            wrong |= work();
            done += 1;
        }
        time_stamp() - start
    };
    for number in 0..job.warm() {
        times[number as usize].store(time(job.rounds), Relaxed);
    }
    for place in &times[..job.tries as usize] {
        place.store(time(job.rounds), Relaxed);
    }
    // What comes from outside only makes it longer.
    let total = (0..3).map(|_| time(job.rounds * job.tries)).min();
    Timed {
        total: total.expect("three"),
        done,
        wrong,
    }
}

/// The CPU has finished all instructions before the first `LFENCE`, and starts none behind the second
/// one before the time is read.
#[inline(always)]
pub fn time_stamp() -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: reads a counter that is open to programs. No `nomem`, so the compiler moves no access to
    // memory over it.
    unsafe {
        asm!("lfence", "rdtsc", "lfence", out("eax") low, out("edx") high, options(nostack, preserves_flags));
    }
    u64::from(high) << 32 | u64::from(low)
}
