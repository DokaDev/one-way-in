// SPDX-License-Identifier: GPL-2.0-or-later
//! What is tried, see docs/plan.md. Each try prints one line. Up to the bar it is the same in every
//! boot if nothing is wrong; the numbers behind it are not.

mod forbidden;
mod registers;

use core::fmt;

use one_way_in::numbers::REFUSED;

use crate::agreed::{FINISHED, Program};
use crate::entries::{self, Way};
use crate::exceptions;
use crate::turns::{self, End, Ran, Start};

/// Long enough for every try that ends by itself.
const LIMIT_US: u64 = 5_000_000;

/// Returns the number of tries, and how many came out as expected.
pub fn all() -> (usize, usize) {
    let mut tries = 0;
    let mut as_expected = 0;
    let mut count = |result: bool| {
        tries += 1;
        as_expected += usize::from(result);
    };
    for swaps in [false, true] {
        entries::set_swaps(swaps);
        let gs = if swaps { "swapped" } else { "unused" };
        for way in Way::ALL.into_iter().filter(|way| !swaps || way.can_swap()) {
            count(nothing(way, gs));
            count(registers::known(way, gs));
            count(registers::flags(way, gs));
            count(registers::stack_pointers(way, gs));
        }
    }
    entries::set_swaps(false);
    count(forbidden::all());
    (tries, as_expected)
}

fn report(name: fmt::Arguments, expected: &str, came_out: &str, numbers: fmt::Arguments) -> bool {
    println!("TRY {name} expected={expected} came_out={came_out} | {numbers}");
    expected == came_out
}

/// Something short, to compare it.
struct Text {
    bytes: [u8; 64],
    length: usize,
}

impl Text {
    fn new(text: fmt::Arguments) -> Self {
        let mut new = Text {
            bytes: [0; 64],
            length: 0,
        };
        fmt::Write::write_fmt(&mut new, text).expect("a short text");
        new
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).expect("whole characters")
    }
}

impl fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.length + text.len();
        let place = self.bytes.get_mut(self.length..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.length = end;
        Ok(())
    }
}

/// Starts this program, and one beside it that works. Both use the same way.
fn beside_work(program: Program, way: Way, argument: u64) -> (End, Ran) {
    let start = |program, argument| {
        turns::start(&Start {
            program,
            way,
            argument,
        })
    };
    let number = start(program, argument);
    let work = start(Program::Work, STEPS);
    let ran = turns::run(LIMIT_US);
    let end = ran.ends[number].expect("was started");
    let right = ran.ends[work] == Some(End::Asked(result_of_work(STEPS)));
    // Nothing that is tried goes on when the program beside it is disturbed.
    assert!(right, "the work beside it ended with {:x?}", ran.ends[work]);
    (end, ran)
}

const STEPS: u64 = 1000;

/// What `Program::Work` calculates with requests.
fn result_of_work(steps: u64) -> u64 {
    (0..steps).fold(0_u64, |value, step| {
        value.wrapping_mul(5).wrapping_add(step + 3) & !REFUSED
    })
}

/// For the numbers behind the bar.
impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            End::Asked(number) => write!(f, "asked:{number:#x}"),
            End::Stopped(exception) => write!(
                f,
                "{}:{:#x} address={:#x} rip={:#x}",
                exceptions::NAMES[exception.vector as usize],
                exception.error_code,
                exception.address,
                exception.rip
            ),
            End::TimeOver => f.write_str("time_over"),
        }
    }
}

/// One request for nothing, then the end.
fn nothing(way: Way, gs: &str) -> bool {
    let (end, _) = beside_work(Program::Nothing, way, 0);
    let came_out = match end {
        End::Asked(FINISHED) => "finished",
        _ => "something_else",
    };
    report(
        format_args!("nothing way={way} gs={gs}"),
        "finished",
        came_out,
        format_args!("end={end}"),
    )
}
