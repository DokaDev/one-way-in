// SPDX-License-Identifier: GPL-2.0-or-later
//! What is tried, see docs/plan.md. Each try prints one line. Up to the bar it is the same in every
//! boot if nothing is wrong; the numbers behind it are not.

use core::fmt;

use crate::agreed::{FINISHED, Instruction, Program};
use crate::turns::{self, End, Start};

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
    count(nothing(Instruction::Interrupt));
    (tries, as_expected)
}

fn report(name: fmt::Arguments, expected: &str, came_out: &str, numbers: fmt::Arguments) -> bool {
    println!("TRY {name} expected={expected} came_out={came_out} | {numbers}");
    expected == came_out
}

/// One request for nothing, then the end.
fn nothing(instruction: Instruction) -> bool {
    let number = turns::start(&Start {
        program: Program::Nothing,
        instruction,
        argument: 0,
    });
    let ran = turns::run(LIMIT_US);
    let came_out = match ran.ends[number] {
        Some(End::Asked(FINISHED)) => "finished",
        _ => "something_else",
    };
    report(
        format_args!("nothing instruction={instruction:?}"),
        "finished",
        came_out,
        format_args!("end={:x?} cuts={}", ran.ends[number], ran.cuts),
    )
}
