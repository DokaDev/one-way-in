// SPDX-License-Identifier: GPL-2.0-or-later
//! Programs with a shared page in real memory: one that keeps to the rules, and one that writes
//! everywhere from another thread.

use std::array;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::thread;

use one_way_in::numbers::{Error, Request};
use one_way_in::{Call, Ring, TooMany, WORDS};

use crate::page::answer_to;
use crate::rng::Rng;

type SharedWords = [AtomicU64; WORDS];

fn new_page() -> SharedWords {
    array::from_fn(|_| AtomicU64::new(0))
}

/// Without buffers: there is no memory of a program here.
fn carry_out(call: Call) -> Result<u64, Error> {
    match Request::from_number(call.number)? {
        Request::Sum => Ok(call.arguments.into_iter().fold(0, u64::wrapping_add)),
        _ => Ok(0),
    }
}

fn any_call(rng: &mut Rng) -> Call {
    Call {
        number: [0, 1, 4, 6, rng.next() | 8][rng.below(5) as usize],
        arguments: array::from_fn(|_| rng.next()),
    }
}

/// Written from the comment on the layout, with numbers instead of names.
struct Program<'p> {
    page: &'p SharedWords,
    asked: u64,
    /// Those without an answer.
    open: VecDeque<Call>,
}

impl<'p> Program<'p> {
    fn new(page: &'p SharedWords) -> Self {
        Self {
            page,
            asked: 0,
            open: VecDeque::new(),
        }
    }

    /// False if there is no free place.
    fn ask(&mut self, call: Call) -> bool {
        if self.open.len() == 32 {
            return false;
        }
        let place = 8 + (self.asked % 32) as usize * 8;
        self.page[place].store(call.number, Relaxed);
        for (word, argument) in self.page[place + 1..].iter().zip(call.arguments) {
            word.store(argument, Relaxed);
        }
        self.asked += 1;
        self.page[0].store(self.asked, Release);
        self.open.push_back(call);
        true
    }

    /// Looks at the answers that are new. Returns how many.
    fn look(&mut self) -> usize {
        let answered = self.page[1].load(Acquire);
        let mut new = 0;
        while self.asked - (self.open.len() as u64) < answered {
            let request = self.asked - self.open.len() as u64;
            let call = self.open.pop_front().expect("answers without requests");
            let answer = self.page[8 + (request % 32) as usize * 8 + 7].load(Relaxed);
            assert_eq!(answer, answer_to(call), "{call:x?}");
            new += 1;
        }
        new
    }
}

fn round(ring: &mut Ring<SharedWords>) -> Result<u64, TooMany> {
    let mut round = ring.round()?;
    let mut count = 0;
    while let Some(taken) = round.take() {
        let answer = carry_out(taken.call);
        taken.answer(answer);
        count += 1;
    }
    Ok(count)
}

/// One request after the other and many at once, with a full page now and then.
#[test]
fn all_answers_in_order() {
    let mut rng = Rng::new(5);
    let page = new_page();
    let mut program = Program::new(&page);
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    let mut full = 0;
    for _ in 0..100_000 {
        for _ in 0..rng.below(40) {
            full += u32::from(!program.ask(any_call(&mut rng)));
        }
        let waiting = program.open.len();
        if rng.below(3) > 0 {
            assert_eq!(round(&mut ring), Ok(waiting as u64));
            assert_eq!(program.look(), waiting);
        } else {
            assert_eq!(program.look(), 0);
        }
    }
    assert!(full > 1000);
}

/// The kernel writes the answers and their count, nothing else.
#[test]
fn nothing_else_changes() {
    let page = new_page();
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    let marks = |word: usize| 0x5555_0000 + word as u64;
    for (word, content) in page.iter().enumerate().skip(1) {
        content.store(marks(word), Relaxed);
    }
    page[0].store(32, Relaxed);
    assert_eq!(round(&mut ring), Ok(32));
    for (word, content) in page.iter().enumerate() {
        let expected = match word {
            0 | 1 => 32,
            8..264 if word % 8 == 7 => (1 << 63) + 1,
            _ => marks(word),
        };
        assert_eq!(content.load(Relaxed), expected, "word {word}");
    }
}

/// The program ends inside a request: no answer, and nothing is taken twice or left out after it.
#[test]
fn request_without_an_answer() {
    let page = new_page();
    let mut program = Program::new(&page);
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    for number in 0..4 {
        program.ask(Call {
            number: 1,
            arguments: [number; 6],
        });
    }
    let mut unfinished = ring.round().unwrap();
    unfinished.take().unwrap().answer(Ok(0));
    assert_eq!(unfinished.take().unwrap().call.arguments[0], 1);
    assert_eq!(page[1].load(Relaxed), 1);
    let mut next = ring.round().unwrap();
    assert_eq!(next.take().unwrap().call.arguments[0], 2);
    assert_eq!(next.take().unwrap().call.arguments[0], 3);
    assert!(next.take().is_none());
}

#[test]
fn too_many_or_taken_back() {
    let page = new_page();
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    page[0].store(33, Relaxed);
    assert_eq!(round(&mut ring), Err(TooMany(33)));
    page[0].store(3, Relaxed);
    assert_eq!(round(&mut ring), Ok(3));
    assert_eq!(round(&mut ring), Ok(0));
    page[0].store(2, Relaxed);
    assert_eq!(round(&mut ring), Err(TooMany(u64::MAX)));
    page[0].store(35, Relaxed);
    assert_eq!(round(&mut ring), Ok(32));
}

#[test]
fn program_in_another_thread() {
    let page = new_page();
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    let ended = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut rng = Rng::new(6);
            let mut program = Program::new(&page);
            while program.asked < 1_000_000 {
                while program.ask(any_call(&mut rng)) {}
                program.look();
            }
            while !program.open.is_empty() {
                program.look();
            }
            ended.store(true, Release);
        });
        let mut taken = 0;
        while !ended.load(Acquire) {
            taken += round(&mut ring).unwrap();
        }
        assert!(taken >= 1_000_000);
    });
}

/// No answer can be checked here, only that every round ends and none is larger than the page.
#[test]
fn thread_that_writes_everywhere() {
    let page = new_page();
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    // Beside the page, so that the other thread cannot lose it.
    let taken = AtomicU64::new(0);
    let ended = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut rng = Rng::new(7);
            while !ended.load(Relaxed) {
                let word = rng.below(WORDS as u64) as usize;
                page[word].store(rng.next(), Relaxed);
                let asked = taken.load(Relaxed) + rng.below(40);
                page[0].store(asked, Relaxed);
            }
        });
        let mut refused = 0;
        for _ in 0..1_000_000 {
            match round(&mut ring) {
                Ok(count) => {
                    assert!(count <= 32);
                    taken.fetch_add(count, Relaxed);
                }
                Err(TooMany(count)) => {
                    assert!(count > 32);
                    refused += 1;
                }
            }
        }
        ended.store(true, Relaxed);
        println!("{} requests, {refused} rounds refused", taken.load(Relaxed));
        assert!(taken.load(Relaxed) > 1000 && refused > 1000);
    });
}
