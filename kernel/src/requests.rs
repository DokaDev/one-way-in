// SPDX-License-Identifier: GPL-2.0-or-later
//! The table of requests, the same for all ways into the kernel.

use one_way_in::numbers::{Error, Request, to_word};
use one_way_in::{Access, Call};

use crate::copy::copy;
use crate::turns;

/// Called by all entries, on the stack of the program in the kernel and with interrupts on.
pub extern "C" fn request(
    first: u64,
    second: u64,
    third: u64,
    fourth: u64,
    fifth: u64,
    sixth: u64,
    number: u64,
) -> u64 {
    to_word(carry_out(&Call {
        number,
        arguments: [first, second, third, fourth, fifth, sixth],
    }))
}

fn carry_out(call: &Call) -> Result<u64, Error> {
    match Request::from_number(call.number)? {
        Request::Nothing => Ok(0),
        Request::Sum => Ok(call
            .arguments
            .iter()
            .fold(0, |sum, argument| sum.wrapping_add(*argument))),
        Request::ReadBuffer => copy(Access::Read, call.arguments[0], call.arguments[1]),
        Request::WriteBuffer => copy(Access::Write, call.arguments[0], call.arguments[1]),
        Request::GiveUp => {
            turns::give_up();
            Ok(0)
        }
        Request::End => turns::end(turns::End::Asked(call.arguments[0])),
        // The kernel does not look there yet.
        Request::LookAtPage => Err(Error::NoSuchRequest),
    }
}
