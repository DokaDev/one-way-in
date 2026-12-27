// SPDX-License-Identifier: GPL-2.0-or-later
//! What the kernel and the programs have to agree on. Uses nothing else of the library, so that a
//! program can be built with this file alone.
//!
//! A request is its number and [`ARGUMENTS`] more numbers, on every way into the kernel. The answer
//! is one number, see [`to_word`].

/// Those that a request does not need are not looked at.
pub const ARGUMENTS: usize = 6;

/// Bytes in the largest buffer that one request can name.
pub const LARGEST: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Request {
    /// The answer is 0.
    Nothing = 0,
    /// The answer is the sum of all arguments, without the bits that do not fit.
    Sum = 1,
    /// Address and length of a buffer that the kernel reads. The answer is the length.
    ReadBuffer = 2,
    /// Address and length of a buffer that the kernel writes. The answer is the length.
    WriteBuffer = 3,
    /// The others have their turn first. The answer is 0.
    GiveUp = 4,
    /// There is no answer.
    End = 5,
    /// The kernel takes what is in the shared page now. The answer is how many requests that were.
    /// Inside the shared page this is no request.
    LookAtPage = 6,
}

impl Request {
    pub const ALL: [Self; 7] = [
        Self::Nothing,
        Self::Sum,
        Self::ReadBuffer,
        Self::WriteBuffer,
        Self::GiveUp,
        Self::End,
        Self::LookAtPage,
    ];

    /// All 64 bits count.
    pub fn from_number(number: u64) -> Result<Self, Error> {
        let mut all = Self::ALL.into_iter();
        all.find(|request| *request as u64 == number)
            .ok_or(Error::NoSuchRequest)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Sum => "sum",
            Self::ReadBuffer => "read buffer",
            Self::WriteBuffer => "write buffer",
            Self::GiveUp => "give up",
            Self::End => "end",
            Self::LookAtPage => "look at the shared page",
        }
    }
}

/// Why a request was refused. Nothing has been copied then, unless the kernel finds a missing page only
/// while it copies: then the bytes before that page may have been.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Error {
    NoSuchRequest = 1,
    /// The length is 0 or more than [`LARGEST`].
    Length = 2,
    /// Not all of the range lies where programs have memory.
    Bounds = 3,
    /// A page is not there, or not open to programs.
    Missing = 4,
    /// The kernel is to write to a page that the program itself cannot write.
    ReadOnly = 5,
    /// In the shared page more requests are announced than there are places, or fewer than were
    /// taken already. None is taken.
    Announced = 6,
}

impl Error {
    pub const ALL: [Self; 6] = [
        Self::NoSuchRequest,
        Self::Length,
        Self::Bounds,
        Self::Missing,
        Self::ReadOnly,
        Self::Announced,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::NoSuchRequest => "no such request",
            Self::Length => "length",
            Self::Bounds => "bounds",
            Self::Missing => "missing page",
            Self::ReadOnly => "read-only page",
            Self::Announced => "wrong count in the shared page",
        }
    }
}

/// Set in the answer to a refused request. The other bits are the number of the [`Error`].
pub const REFUSED: u64 = 1 << 63;

/// The answer as the program gets it, in a register or in the shared page. A value loses its highest
/// bit, so that none looks like an error.
pub const fn to_word(answer: Result<u64, Error>) -> u64 {
    match answer {
        Ok(value) => value & !REFUSED,
        Err(error) => REFUSED | error as u64,
    }
}

/// The page shared with the kernel. All offsets are in bytes, all numbers have 8 bytes.
///
/// Request `n`, counted from 0, is in place `n % PLACES`. The program
/// 1. waits until [`ASKED`](ring::ASKED) - [`ANSWERED`](ring::ANSWERED) is less than
///    [`PLACES`](ring::PLACES),
/// 2. writes number and arguments into the place,
/// 3. adds 1 to `ASKED`, after all of them,
/// 4. finds the answer in the place as soon as `ANSWERED` is more than `n`.
///
/// Requests are carried out and answered in this order. "Give up" is answered before the others have
/// their turn, and the requests after it are carried out when the program has its own again. After
/// "end" nothing more is looked at.
pub mod ring {
    /// How many requests the program has put in since the start. Written by the program.
    pub const ASKED: usize = 0;
    /// How many have been answered since the start. Written by the kernel, which never reads it.
    pub const ANSWERED: usize = 8;

    pub const PLACES: usize = 32;
    pub const FIRST_PLACE: usize = 64;
    /// From one place to the next.
    pub const PLACE_SIZE: usize = 64;

    /// Inside a place.
    pub const NUMBER: usize = 0;
    /// Inside a place, one after the other.
    pub const FIRST_ARGUMENT: usize = 8;
    /// Inside a place. Written by the kernel, which never reads it.
    pub const ANSWER: usize = 56;
}
