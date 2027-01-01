// SPDX-License-Identifier: GPL-2.0-or-later
//! The table of requests, the same for all ways into the kernel.

use core::cell::UnsafeCell;
use core::sync::atomic::AtomicU64;

use syscall_entry::numbers::{ARGUMENTS, Error, Request, to_word};
use syscall_entry::{Access, Ring, WORDS};

use crate::careless;
use crate::copy::copy;
use crate::memory::Page;
use crate::pages::PROGRAMS;
use crate::turns::{self, End};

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
    let arguments = [first, second, third, fourth, fifth, sixth];
    to_word(careless::request(number, arguments).unwrap_or_else(|| {
        Request::from_number(number).and_then(|request| carry_out(request, arguments))
    }))
}

fn carry_out(request: Request, arguments: [u64; ARGUMENTS]) -> Result<u64, Error> {
    let [first, second, ..] = arguments;
    match request {
        Request::Nothing => Ok(0),
        Request::Sum => Ok(arguments
            .iter()
            .fold(0, |sum, argument| sum.wrapping_add(*argument))),
        Request::ReadBuffer => copy(Access::Read, first, second),
        Request::WriteBuffer => copy(Access::Write, first, second),
        Request::GiveUp => {
            turns::give_up();
            Ok(0)
        }
        Request::End => turns::end(End::Asked(first)),
        Request::LookAtPage => look_at_page(),
    }
}

/// The kernel's side of the page that each program shares with it.
struct Shared(UnsafeCell<Option<Ring<'static, [AtomicU64; WORDS]>>>);

// SAFETY: only the requests of one program use it, one after the other, and `begin` before there are
// any.
unsafe impl Sync for Shared {}

static SHARED: [Shared; PROGRAMS] = [const { Shared(UnsafeCell::new(None)) }; PROGRAMS];

/// For a new program, whose shared page is full of zeros.
///
/// # Safety
/// There is no program with this number.
pub unsafe fn begin(number: usize, page: &'static Page) {
    // SAFETY: the caller answers for it.
    unsafe { *SHARED[number].0.get() = Some(Ring::new(&page.0)) };
}

/// Carries out what is in the page now. Returns how many requests that were.
fn look_at_page() -> Result<u64, Error> {
    // SAFETY: only the running program gets here, and not a second time before it is back: in the page
    // the request that leads here is refused.
    let ring = unsafe { (*SHARED[turns::running()].0.get()).as_mut() };
    let ring = ring.expect("set when the program began");
    let mut round = ring.round().map_err(|_| Error::Announced)?;
    let mut count = 0;
    while let Some(taken) = round.take() {
        count += 1;
        match taken.request() {
            // The others are to find the answer.
            Ok(Request::GiveUp) => {
                taken.answer(Ok(0));
                turns::give_up();
            }
            request => {
                let arguments = taken.call.arguments;
                taken.answer(request.and_then(|request| carry_out(request, arguments)));
            }
        }
    }
    Ok(count)
}
