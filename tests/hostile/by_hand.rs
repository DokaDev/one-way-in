// SPDX-License-Identifier: GPL-2.0-or-later
//! Kernels for the hostile page: one with the library, and one written by hand, which also exists
//! with mistakes. The mistakes show what the tests can see.

use std::panic::{UnwindSafe, catch_unwind};

use syscall_entry::numbers::{Error, Request};
use syscall_entry::{Call, Ring, SharedPage, UserRange};

use crate::page::{Page, Program};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Library,
    ByHand(Option<Mistake>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mistake {
    /// How many requests there are: read for the check, and again for the loop.
    CountTwice,
    CountNotChecked,
    /// Read for the check, and again for the call.
    NumberTwice,
    /// Read for the check, and again for the copy.
    AddressTwice,
    LengthTwice,
    /// The count of answers in the page says which place is next, instead of a count of its own.
    PlaceFromPage,
    /// The same without staying below the number of places.
    PlaceFromPageNotChecked,
}

impl Mistake {
    /// With the harm that it does first.
    pub const ALL: [(Self, &str); 7] = [
        (Self::CountTwice, "HARM: more requests than places"),
        (Self::CountNotChecked, "HARM: more requests than places"),
        (Self::NumberTwice, "HARM: no request here has the number"),
        (Self::AddressTwice, "HARM: copied"),
        (Self::LengthTwice, "HARM: copied"),
        (Self::PlaceFromPage, "HARM: place"),
        (Self::PlaceFromPageNotChecked, "HARM: read outside the page"),
    ];
}

/// So many rounds, one after the other, with a page that is new at the start. Returns how many
/// requests were taken.
pub fn rounds<'a, const N: usize>(
    kernel: Kernel,
    rounds: usize,
    program: &'a mut Program<'a>,
) -> u64 {
    let page = Page::new(program, N);
    match kernel {
        Kernel::Library => {
            let mut ring = Ring::<_, N>::new(&page);
            for _ in 0..rounds {
                page.end_round(with_library(&page, &mut ring), true);
            }
        }
        Kernel::ByHand(mistake) => {
            for _ in 0..rounds {
                // Only by the harm that it does, not by reading more often than needed.
                page.end_round(by_hand::<N>(&page, mistake), mistake.is_none());
            }
        }
    }
    page.taken()
}

/// What a test says that has to fail.
pub fn failure(test: impl FnOnce() + UnwindSafe) -> String {
    let caught = catch_unwind(test).expect_err("the mistake was not seen");
    match caught.downcast::<String>() {
        Ok(said) => *said,
        Err(other) => (*other.downcast::<&str>().unwrap()).to_owned(),
    }
}

/// Whether the round was refused.
fn with_library<const N: usize>(page: &Page, ring: &mut Ring<Page, N>) -> bool {
    let mut round = match ring.round() {
        Ok(round) => round,
        Err(error) => {
            assert_eq!(error, Error::Announced);
            return true;
        }
    };
    while let Some(taken) = round.take() {
        page.take(taken.call);
        let answer = taken.request();
        let answer = answer.and_then(|request| carry_out(page, request, taken.call.arguments));
        taken.answer(answer);
    }
    false
}

fn carry_out(page: &Page, request: Request, arguments: [u64; 6]) -> Result<u64, Error> {
    page.call(request as u64);
    match request {
        Request::Nothing | Request::GiveUp | Request::End | Request::LookAtPage => Ok(0),
        Request::Sum => Ok(arguments.into_iter().fold(0, u64::wrapping_add)),
        Request::ReadBuffer | Request::WriteBuffer => {
            let range = UserRange::new(arguments[0], arguments[1])?;
            page.copy(range.start(), range.length());
            Ok(range.length())
        }
    }
}

fn by_hand<const N: usize>(page: &Page, mistake: Option<Mistake>) -> bool {
    let has = |other| mistake == Some(other);
    let places = N as u64;
    let own_count = page.taken();

    let mut waiting = page.read(0).wrapping_sub(own_count);
    if waiting > places && !has(Mistake::CountNotChecked) {
        return true;
    }
    if has(Mistake::CountTwice) {
        waiting = page.read(0).wrapping_sub(own_count);
    }
    for request in 0..waiting {
        let place = if has(Mistake::PlaceFromPage) {
            page.read(1) % places
        } else if has(Mistake::PlaceFromPageNotChecked) {
            page.read(1)
        } else {
            (own_count + request) % places
        };
        let first = (place as usize).saturating_mul(8).saturating_add(8);
        let mut number = page.read(first);
        let mut arguments = [1, 2, 3, 4, 5, 6].map(|n| page.read(first + n));
        page.take(Call { number, arguments });

        let answer = if number >= 6 {
            (1 << 63) + 1
        } else {
            if has(Mistake::NumberTwice) {
                number = page.read_again(first);
            }
            page.call(number);
            match number {
                1 => arguments.into_iter().fold(0, u64::wrapping_add) & !(1 << 63),
                2 | 3 => match UserRange::new(arguments[0], arguments[1]) {
                    Err(error) => (1 << 63) + error as u64,
                    Ok(_) => {
                        if has(Mistake::AddressTwice) {
                            arguments[0] = page.read_again(first + 1);
                        }
                        if has(Mistake::LengthTwice) {
                            arguments[1] = page.read_again(first + 2);
                        }
                        page.copy(arguments[0], arguments[1]);
                        arguments[1]
                    }
                },
                _ => 0,
            }
        };
        page.write(first + 7, answer);
        page.write(1, own_count + request + 1);
    }
    false
}
