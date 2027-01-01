// SPDX-License-Identifier: GPL-2.0-or-later
//! Programs with a shared page in real memory: one that keeps to the rules, and one that writes
//! everywhere from another thread.

use std::array;
use std::collections::VecDeque;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::thread;
use std::time::{Duration, Instant};

use syscall_entry::numbers::{Error, Request};
use syscall_entry::{Call, Ring, Taken, WORDS};

use crate::page::answer_to;
use crate::rng::Rng;

type SharedWords = [AtomicU64; WORDS];

fn new_page() -> SharedWords {
    array::from_fn(|_| AtomicU64::new(0))
}

/// Without buffers: there is no memory of a program here.
fn carry_out(taken: &Taken<SharedWords>) -> Result<u64, Error> {
    match taken.request()? {
        Request::Sum => Ok(taken.call.arguments.into_iter().fold(0, u64::wrapping_add)),
        _ => Ok(0),
    }
}

fn any_call(rng: &mut Rng) -> Call {
    Call {
        number: [0, 1, 4, 6, 7, rng.next() | 8][rng.below(6) as usize],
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

fn round(ring: &mut Ring<SharedWords>) -> Result<u64, Error> {
    let mut round = ring.round()?;
    let mut count = 0;
    while let Some(taken) = round.take() {
        let answer = carry_out(&taken);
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
    assert_eq!(round(&mut ring), Err(Error::Announced));
    page[0].store(3, Relaxed);
    assert_eq!(round(&mut ring), Ok(3));
    assert_eq!(round(&mut ring), Ok(0));
    page[0].store(2, Relaxed);
    assert_eq!(round(&mut ring), Err(Error::Announced));
    page[0].store(35, Relaxed);
    assert_eq!(round(&mut ring), Ok(32));
}

/// Between two threads, how long something takes depends on what else the machine does. So nothing
/// below counts on a number of rounds, and only a test that gets nowhere reaches this limit.
struct Limit(Instant);

impl Limit {
    fn new() -> Self {
        Self(Instant::now() + Duration::from_secs(30))
    }

    /// Also lets others run.
    fn wait(&self, what: &str) {
        assert!(Instant::now() < self.0, "after 30 s still {what}");
        thread::yield_now();
    }
}

#[test]
fn program_in_another_thread() {
    let limit = Limit::new();
    let page = new_page();
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    thread::scope(|scope| {
        let other = scope.spawn(|| {
            let mut rng = Rng::new(6);
            let mut program = Program::new(&page);
            while program.asked < 1_000_000 {
                while program.ask(any_call(&mut rng)) {}
                if program.look() == 0 {
                    limit.wait("no answers");
                }
            }
            while !program.open.is_empty() {
                program.look();
                limit.wait("requests without an answer");
            }
        });
        let mut taken = 0;
        while !other.is_finished() {
            let count = round(&mut ring).unwrap();
            if count == 0 {
                limit.wait("no requests");
            }
            taken += count;
        }
        assert!(taken >= 1_000_000);
    });
}

/// No answer can be checked here, only that every round ends and none is larger than the page.
#[test]
fn thread_that_writes_everywhere() {
    let limit = Limit::new();
    let page = new_page();
    let mut ring: Ring<SharedWords> = Ring::new(&page);
    // Beside the page, so that the program cannot lose it.
    let taken = AtomicU64::new(0);
    thread::scope(|scope| {
        let kernel = scope.spawn(|| {
            let mut refused = 0;
            let mut rounds = 0;
            while rounds < 1_000_000 || taken.load(Relaxed) < 1000 || refused < 1000 {
                rounds += 1;
                if rounds > 1_000_000 {
                    limit.wait("too few rounds of one kind");
                }
                match round(&mut ring) {
                    Ok(count) => {
                        assert!(count <= 32);
                        taken.fetch_add(count, Relaxed);
                    }
                    Err(_) => refused += 1,
                }
            }
            println!("{rounds} rounds, {refused} refused");
        });
        let mut rng = Rng::new(7);
        while !kernel.is_finished() {
            let word = rng.below(WORDS as u64) as usize;
            page[word].store(rng.next(), Relaxed);
            let asked = taken.load(Relaxed) + rng.below(40);
            page[0].store(asked, Relaxed);
        }
    });
}
