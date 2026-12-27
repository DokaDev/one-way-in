// SPDX-License-Identifier: GPL-2.0-or-later
//! Requests in a page that the program can change at any time, also between any two reads of the
//! kernel. The layout is in [`crate::numbers::ring`].
//!
//! What the program can reach with that:
//! - It changes a request while the kernel copies it: the kernel gets a mixture of old and new
//!   numbers. They are checked like those in registers, where the program can put any mixture too.
//! - It announces requests that it has not written: what is in the places is taken as requests. It
//!   could have asked for the same in registers.
//! - It announces more than there are places, or takes some back: the round is refused, until the
//!   number fits again.
//! - It overwrites answers or their count: it misleads itself. The kernel never reads them.
//!
//! Nothing else, because only two things that the kernel does depend on the page: how many requests
//! it takes, at most [`PLACES`] in a round, and the numbers in the copy of a request. Which place
//! comes next, and so every address that it uses, follows from a count that the program cannot reach.
//!
//! What the kernel does with a request that was taken:
//! - "End": it ends the program and takes nothing more. The request is not answered.
//! - "Give up": it answers first and then gives the others their turn. The round goes on afterwards.
//! - Everything else, also an error: it carries out what [`Taken::request`] says and answers.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::numbers::ring::{
    ANSWER, ANSWERED, ASKED, FIRST_ARGUMENT, FIRST_PLACE, NUMBER, PLACE_SIZE, PLACES,
};
use crate::numbers::{ARGUMENTS, Error, Request, to_word};
use crate::range::PAGE_SIZE;

/// Numbers of 8 bytes in a page.
pub const WORDS: usize = PAGE_SIZE as usize / 8;

/// `word` is 0 to [`WORDS`] - 1. Each call has to be exactly one access to the memory.
pub trait SharedPage {
    fn read(&self, word: usize) -> u64;
    fn write(&self, word: usize, value: u64);
}

/// Atomic, because the compiler may read an ordinary number twice instead of keeping it. The order
/// matters as well: requests are read after their count, answers written before theirs.
impl SharedPage for [AtomicU64; WORDS] {
    #[inline]
    fn read(&self, word: usize) -> u64 {
        self[word].load(Ordering::Acquire)
    }

    #[inline]
    fn write(&self, word: usize, value: u64) {
        self[word].store(value, Ordering::Release);
    }
}

/// A request as it came, on any way. Nothing in it is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub number: u64,
    pub arguments: [u64; ARGUMENTS],
}

/// The kernel's side of a shared page. `N` is the number of places, a power of two. All programs
/// have [`PLACES`]; tests also use fewer.
#[derive(Debug)]
pub struct Ring<'p, P: ?Sized, const N: usize = PLACES> {
    page: &'p P,
    /// Since the start.
    taken: u64,
}

impl<'p, P: SharedPage + ?Sized, const N: usize> Ring<'p, P, N> {
    pub const fn new(page: &'p P) -> Self {
        const {
            assert!(N.is_power_of_two());
            assert!(FIRST_PLACE + N * PLACE_SIZE <= PAGE_SIZE as usize);
        }
        Self { page, taken: 0 }
    }

    /// Looks how many requests there are. The ones that the program puts in later are for the next
    /// round. 1 read.
    pub fn round(&mut self) -> Result<Round<'_, 'p, P, N>, Error> {
        let asked = self.page.read(ASKED / 8);
        // A program that takes requests back has nearly 2^64 waiting.
        let waiting = asked.wrapping_sub(self.taken);
        if waiting > N as u64 {
            return Err(Error::Announced);
        }
        Ok(Round {
            ring: self,
            left: waiting,
        })
    }
}

#[derive(Debug)]
pub struct Round<'r, 'p, P: ?Sized, const N: usize = PLACES> {
    ring: &'r mut Ring<'p, P, N>,
    left: u64,
}

impl<P: SharedPage + ?Sized, const N: usize> Round<'_, '_, P, N> {
    /// The next request. It counts as taken from now on, answered or not: it is never taken again.
    /// 7 reads.
    pub fn take(&mut self) -> Option<Taken<'_, P>> {
        self.left = self.left.checked_sub(1)?;
        let page = self.ring.page;
        let place = (FIRST_PLACE + (self.ring.taken % N as u64) as usize * PLACE_SIZE) / 8;
        self.ring.taken += 1;
        let call = Call {
            number: page.read(place + NUMBER / 8),
            arguments: core::array::from_fn(|n| page.read(place + FIRST_ARGUMENT / 8 + n)),
        };
        Some(Taken {
            call,
            page,
            place,
            answered: self.ring.taken,
        })
    }
}

/// One request that was taken. The next one can be taken when this one is answered or dropped.
/// Dropped without an answer only if the program has ended: the count of the next answer would
/// include this one.
#[derive(Debug)]
pub struct Taken<'r, P: ?Sized> {
    /// The copy. Whoever carries out the request has nothing else to look at.
    pub call: Call,
    page: &'r P,
    place: usize,
    /// What `ANSWERED` is after the answer.
    answered: u64,
}

impl<P: SharedPage + ?Sized> Taken<'_, P> {
    /// A look at the page from inside the page would be a round inside a round, so it is refused like
    /// an unknown number.
    pub fn request(&self) -> Result<Request, Error> {
        match Request::from_number(self.call.number)? {
            Request::LookAtPage => Err(Error::NoSuchRequest),
            request => Ok(request),
        }
    }

    /// 2 writes.
    pub fn answer(self, answer: Result<u64, Error>) {
        self.page.write(self.place + ANSWER / 8, to_word(answer));
        self.page.write(ANSWERED / 8, self.answered);
    }
}
