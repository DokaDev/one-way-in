// SPDX-License-Identifier: GPL-2.0-or-later
//! Requests in the page that the program shares with the kernel.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::agreed::{ANSWER_WRONG, FINISHED, SHARED};
use crate::buffers;
use crate::call::Calls;
use crate::numbers::ring::{
    ANSWER, ANSWERED, ASKED, FIRST_ARGUMENT, FIRST_PLACE, NUMBER, PLACE_SIZE, PLACES,
};
use crate::numbers::{ARGUMENTS, Error, LARGEST, REFUSED, Request};
use crate::time;

/// At this offset in bytes.
pub fn word(offset: usize) -> &'static AtomicU64 {
    // SAFETY: all offsets are those of the layout, inside the page, which is there as long as the
    // program is. Both sides use only atomic words of it.
    unsafe { &*((SHARED as usize + offset) as *const AtomicU64) }
}

pub fn place(request: u64) -> usize {
    FIRST_PLACE + request as usize % PLACES * PLACE_SIZE
}

pub fn put(request: u64, number: u64, arguments: [u64; ARGUMENTS]) {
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

fn announced(calls: Calls, asked: u64) -> u64 {
    word(ASKED).store(asked, Ordering::Release);
    calls.request(Request::LookAtPage, [0; 6])
}

/// Between the wrong numbers the kernel has carried out nothing, and with a right one it goes on where
/// it was.
pub fn announce(calls: Calls) -> u64 {
    const PLACE_COUNT: u64 = PLACES as u64;
    let refused = REFUSED | Error::Announced as u64;
    let taken = 5;
    let mut right = true;
    (0..PLACE_COUNT).for_each(|request| put(request, Request::Nothing as u64, [0; 6]));
    right &= announced(calls, taken) == taken;
    // An answer that the kernel never gives here.
    let untouched = 1 << 40;
    (0..PLACES).for_each(|n| word(place(n as u64) + ANSWER).store(untouched, Ordering::Relaxed));
    for wrong in [
        taken + PLACE_COUNT + 1,
        taken - 1,
        0,
        1 << 32,
        1 << 63,
        u64::MAX,
    ] {
        right &= announced(calls, wrong) == refused;
        right &= word(ANSWERED).load(Ordering::Acquire) == taken;
    }
    right &=
        (0..PLACES).all(|n| word(place(n as u64) + ANSWER).load(Ordering::Relaxed) == untouched);
    // All places at once is the most that is allowed.
    right &= announced(calls, taken + PLACE_COUNT) == PLACE_COUNT;
    right &= (0..PLACES).all(|n| word(place(n as u64) + ANSWER).load(Ordering::Relaxed) == 0);
    if right { FINISHED } else { 0 }
}

/// Never comes back from the request.
pub fn end(calls: Calls) -> u64 {
    put(0, Request::Nothing as u64, [0; 6]);
    put(1, Request::End as u64, [FINISHED, 0, 0, 0, 0, 0]);
    put(2, Request::End as u64, [0; 6]);
    announced(calls, 3)
}

/// The answer is always the number of requests or that error, whatever is in the page. Can also end by
/// a request that it finds there.
pub fn look(calls: Calls, time_left: u64) -> u64 {
    let end = time() + time_left;
    let mut carried_out = 0;
    while time() < end {
        let answer = calls.request(Request::LookAtPage, [0; 6]);
        if (1..=PLACES as u64).contains(&answer) {
            carried_out += answer;
        } else if answer == 0 || answer == REFUSED | Error::Announced as u64 {
            // Nothing more to find before the other one has changed it.
            calls.request(Request::GiveUp, [0; 6]);
        } else {
            return ANSWER_WRONG;
        }
    }
    FINISHED | carried_out << 32
}

/// With numbers that lead somewhere more often than any number would.
pub fn change(calls: Calls, time_left: u64, kernel: u64) -> u64 {
    let end = time() + time_left;
    let mut state = end | 1;
    let mut random = || {
        // Any sequence that does not repeat soon.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state >> 8
    };
    // What the kernel has written last, and what this program has written over it.
    let mut answered = 0;
    let mut over_it = 0;
    while time() < end {
        let found = word(ANSWERED).load(Ordering::Acquire);
        if found != over_it {
            answered = found;
        }
        for offset in (0..4096).step_by(8) {
            let any = random();
            let value = match any % 16 {
                0 => any,
                1 => u64::MAX - any % 64,
                2 => LARGEST,
                3 => any % 5000,
                4 => buffers::area() + any % 4096,
                5 => SHARED + any % 4096,
                6 => kernel + any % 4096,
                7 => answered + any % 40,
                // Rarely the end.
                8 => any / 16 % 512,
                _ => [0, 1, 2, 3, 4, 6][any as usize / 16 % 6],
            };
            word(offset).store(value, Ordering::Relaxed);
        }
        over_it = word(ANSWERED).load(Ordering::Relaxed);
        // Mostly a number that fits.
        word(ASKED).store(answered + random() % 40, Ordering::Release);
        calls.request(Request::GiveUp, [0; 6]);
    }
    FINISHED
}
