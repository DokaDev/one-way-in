// SPDX-License-Identifier: GPL-2.0-or-later
//! Requests in the page that the program shares with the kernel.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::agreed::{FINISHED, SHARED};
use crate::call::Calls;
use crate::numbers::ring::{
    ANSWER, ANSWERED, ASKED, FIRST_ARGUMENT, FIRST_PLACE, NUMBER, PLACE_SIZE, PLACES,
};
use crate::numbers::{ARGUMENTS, Error, REFUSED, Request};

/// At this offset in bytes.
fn word(offset: usize) -> &'static AtomicU64 {
    // SAFETY: all offsets are those of the layout, inside the page, which is there as long as the
    // program is. Both sides use only atomic words of it.
    unsafe { &*((SHARED as usize + offset) as *const AtomicU64) }
}

fn place(request: u64) -> usize {
    FIRST_PLACE + request as usize % PLACES * PLACE_SIZE
}

fn put(request: u64, number: u64, arguments: [u64; ARGUMENTS]) {
    let place = place(request);
    word(place + NUMBER).store(number, Ordering::Relaxed);
    for (n, argument) in arguments.into_iter().enumerate() {
        word(place + FIRST_ARGUMENT + n * 8).store(argument, Ordering::Relaxed);
    }
}

/// Puts in a request that depends on its place in the row, and returns the right answer.
fn put_some(request: u64) -> u64 {
    let refused = |error: Error| REFUSED | error as u64;
    let (number, arguments, answer) = match request % 7 {
        0 => {
            let arguments = [1, 2, 3, 4, 5, request << 32];
            (Request::Sum as u64, arguments, 15 + (request << 32))
        }
        1 => (Request::Nothing as u64, [request; 6], 0),
        2 => (request << 8, [0; 6], refused(Error::NoSuchRequest)),
        // A look from inside the look.
        3 => (
            Request::LookAtPage as u64,
            [0; 6],
            refused(Error::NoSuchRequest),
        ),
        4 => (Request::GiveUp as u64, [0; 6], 0),
        5 => (Request::ReadBuffer as u64, [SHARED, 4096, 0, 0, 0, 0], 4096),
        _ => {
            let arguments = [u64::MAX, 1, 0, 0, 0, 0];
            (
                Request::WriteBuffer as u64,
                arguments,
                refused(Error::Bounds),
            )
        }
    };
    put(request, number, arguments);
    answer
}

/// 0 to all places at a time, so that they begin at every place.
pub fn rounds(calls: Calls, rounds: u64) -> u64 {
    let mut asked = 0;
    for round in 0..rounds {
        let count = round % (PLACES as u64 + 1);
        let mut answers = [0; PLACES];
        for answer in &mut answers[..count as usize] {
            *answer = put_some(asked);
            asked += 1;
        }
        word(ASKED).store(asked, Ordering::Release);
        let looked = calls.request(Request::LookAtPage, [0; 6]);
        let answered = word(ANSWERED).load(Ordering::Acquire);
        let right = (asked - count..asked)
            .zip(answers)
            .all(|(request, answer)| {
                word(place(request) + ANSWER).load(Ordering::Relaxed) == answer
            });
        if looked != count || answered != asked || !right {
            return round << 32;
        }
    }
    FINISHED | asked << 32
}
