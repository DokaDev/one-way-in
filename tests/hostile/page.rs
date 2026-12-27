// SPDX-License-Identifier: GPL-2.0-or-later
//! A shared page in which a program chooses the result of every single read. Whatever a program can
//! write between two reads of the kernel is one of these choices.
//!
//! Two kinds of checks:
//! - Harm, at once: what must never happen, no matter how the kernel is written.
//! - Exactness, after each round: the accesses are those that the rules ask for, and no others.

use std::cell::{Cell, RefCell};

use one_way_in::{Call, SharedPage};

/// Gets the word that is read and how many requests were taken so far.
pub type Program<'a> = dyn FnMut(usize, u64) -> u64 + 'a;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Read(usize, u64),
    Write(usize, u64),
    Taken(Call),
    /// Address and length of a buffer.
    Copied(u64, u64),
}

pub struct Page<'a> {
    program: RefCell<&'a mut Program<'a>>,
    /// The number of places.
    places: u64,
    /// Of this round.
    events: RefCell<Vec<Event>>,
    taken: Cell<u64>,
    taken_before_round: Cell<u64>,
}

impl SharedPage for Page<'_> {
    fn read(&self, word: usize) -> u64 {
        assert!(word < 512, "HARM: read outside the page: {word}");
        if word >= 8 {
            let place = (word as u64 - 8) / 8;
            let next = self.taken.get() % self.places;
            assert!(place == next, "HARM: place {place} is not the next one");
        }
        self.read_again(word)
    }

    fn write(&self, word: usize, value: u64) {
        assert!(word < 512, "HARM: write outside the page: {word}");
        self.add(Event::Write(word, value));
    }
}

impl<'a> Page<'a> {
    pub fn new(program: &'a mut Program<'a>, places: usize) -> Self {
        Self {
            program: RefCell::new(program),
            places: places as u64,
            events: RefCell::default(),
            taken: Cell::new(0),
            taken_before_round: Cell::new(0),
        }
    }

    /// For a kernel with a mistake: a word of the request that it has already taken.
    pub fn read_again(&self, word: usize) -> u64 {
        let value = (self.program.borrow_mut())(word, self.taken.get());
        self.add(Event::Read(word, value));
        value
    }

    fn add(&self, event: Event) {
        let mut events = self.events.borrow_mut();
        events.push(event);
        let accesses = events
            .iter()
            .rev()
            .take_while(|e| !matches!(e, Event::Taken(_)));
        // 7 reads for a request, 2 writes for its answer, the count. Twice that is still bounded.
        assert!(accesses.count() <= 20, "HARM: too many steps");
    }

    /// The kernel has a request and is about to carry it out.
    pub fn take(&self, call: Call) {
        self.add(Event::Taken(call));
        self.taken.set(self.taken.get() + 1);
        let in_round = self.taken.get() - self.taken_before_round.get();
        assert!(in_round <= self.places, "HARM: more requests than places");
    }

    /// The kernel calls what belongs to the request with this number.
    pub fn call(&self, number: u64) {
        assert!(number < 6, "HARM: no request has the number {number:#x}");
    }

    /// The kernel uses memory of the program.
    pub fn copy(&self, start: u64, length: u64) {
        self.add(Event::Copied(start, length));
        let fits = buffer_error(start, length).is_none();
        assert!(fits, "HARM: copied {length:#x} bytes at {start:#x}");
    }

    /// `refused` is the number that the kernel gave as the reason for not taking any.
    pub fn end_round(&self, refused: Option<u64>, exact: bool) {
        let events = self.events.take();
        if exact {
            self.check_exact(&events, refused);
        }
        self.taken_before_round.set(self.taken.get());
    }

    /// Requests taken since the start.
    pub fn taken(&self) -> u64 {
        self.taken.get()
    }

    fn check_exact(&self, events: &[Event], refused: Option<u64>) {
        let mut events = events.iter().copied();
        let mut next = || events.next().expect("fewer accesses than needed");
        let Event::Read(0, asked) = next() else {
            panic!("the count is not read first");
        };
        let before = self.taken_before_round.get();
        let waiting = asked.wrapping_sub(before);
        if waiting > self.places {
            assert_eq!(refused, Some(waiting));
            assert_eq!(events.next(), None, "a refused round goes on");
            return;
        }
        assert_eq!(refused, None);
        for request in before..before + waiting {
            let first = 8 + (request % self.places) as usize * 8;
            let mut words = [None; 7];
            for _ in 0..7 {
                let Event::Read(word, value) = next() else {
                    panic!("not all of the request was read");
                };
                assert!(words[word - first].replace(value).is_none(), "read twice");
            }
            let [number, arguments @ ..] = words.map(Option::unwrap);
            let call = Call { number, arguments };
            assert_eq!(next(), Event::Taken(call), "not what was read");
            let answer = answer_to(call);
            if matches!(number, 2 | 3) && answer < 1 << 63 {
                assert_eq!(next(), Event::Copied(arguments[0], arguments[1]));
            }
            assert_eq!(next(), Event::Write(first + 7, answer));
            assert_eq!(next(), Event::Write(1, request + 1));
        }
        assert_eq!(events.next(), None, "more accesses than needed");
    }
}

/// The number of the error for a buffer, from the rules.
fn buffer_error(start: u64, length: u64) -> Option<u64> {
    if length == 0 || length > 65536 {
        Some(2)
    } else if u128::from(start) + u128::from(length) > (1 << 47) - 4096 {
        Some(3)
    } else {
        None
    }
}

/// The word that a program gets for this request, from the rules.
pub fn answer_to(call: Call) -> u64 {
    let refused = |error: u64| (1 << 63) + error;
    let [start, length, ..] = call.arguments;
    match call.number {
        0 | 4 | 5 => 0,
        1 => (call.arguments.map(u128::from).iter().sum::<u128>() % (1 << 63)) as u64,
        2 | 3 => buffer_error(start, length).map_or(length, refused),
        _ => refused(1),
    }
}
