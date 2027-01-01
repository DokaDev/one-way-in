// SPDX-License-Identifier: GPL-2.0-or-later
//! What is tried, see docs/plan.md. Each try prints one line. Up to the bar it is the same in every
//! boot if nothing is wrong; the numbers behind it are not.

mod between;
mod buffers;
mod forbidden;
mod inside;
mod mistakes;
mod registers;

use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use syscall_entry::numbers::REFUSED;

use crate::agreed::Program;
use crate::copy::{self, Check};
use crate::cpu::Protections;
use crate::entries::{self, Way};
use crate::turns::{self, End, Ran, Start, TURN_US};

/// Long enough for every try that ends by itself.
const LIMIT_US: u64 = 5_000_000;

/// How many lines there are, and how many of them say what was expected.
static TRIES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Returns the number of tries, and how many came out as expected.
pub fn all(protections: Protections) -> [u64; 2] {
    for swaps in [false, true] {
        entries::set_swaps(swaps);
        let gs = if swaps { "swapped" } else { "unused" };
        for way in Way::ALL.into_iter().filter(|way| !swaps || way.can_swap()) {
            by_itself(way, gs);
            registers::known(way, gs);
            registers::flags(way, gs);
            registers::stack_pointers(way, gs);
            mistakes::use_address(way, gs, protections);
            mistakes::return_to(way, gs);
            between::every_place(way, gs);
        }
        if !swaps {
            between::trapped();
        }
        forbidden::all(gs, protections);
        registers::over_a_cut(gs);
        inside::nothing_left(gs);
        inside::all(gs);
    }
    entries::set_swaps(false);
    for check in Check::ALL {
        copy::set_check(check);
        buffers::all(check);
        mistakes::page_gone(check);
    }
    copy::set_check(Check::Tables);
    mistakes::length_changes();
    mistakes::one_stack();
    TRIES.each_ref().map(|count| count.load(Relaxed))
}

fn report(name: fmt::Arguments, expected: &str, came_out: &str, numbers: fmt::Arguments) {
    println!("TRY {name} expected={expected} came_out={came_out} | {numbers}");
    TRIES[0].fetch_add(1, Relaxed);
    TRIES[1].fetch_add(u64::from(expected == came_out), Relaxed);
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
fn beside_work(program: Program, way: Way, arguments: [u64; 2]) -> (End, Ran) {
    let ([end], ran) = together([Start::new(program, way, arguments)], LIMIT_US, TURN_US);
    (end, ran)
}

/// Starts these programs, which get the numbers from 0 on, and one more that works.
fn together<const N: usize>(starts: [Start; N], limit_us: u64, turn_us: u64) -> ([End; N], Ran) {
    let way = starts[0].way;
    let numbers = starts.map(|start| turns::start(&start));
    let work = turns::start(&Start::new(Program::Work, way, [STEPS, 0]));
    let ran = turns::run(limit_us, turn_us);
    // A run that is cut off on purpose can be over before the work is.
    let right = ran.ends[work] == Some(End::Asked(result_of_work(STEPS)))
        || limit_us < LIMIT_US && ran.ends[work] == Some(End::TimeOver);
    // Nothing that is tried goes on when the program beside it is disturbed.
    assert!(
        right,
        "the work beside it ended with {:x?}, limit {limit_us} us",
        ran.ends[work]
    );
    (
        numbers.map(|number| ran.ends[number].expect("was started")),
        ran,
    )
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
            End::Stopped(exception) => exception.fmt(f),
            End::TimeOver => f.write_str("time_over"),
        }
    }
}

/// Programs that say themselves whether all was right.
fn by_itself(way: Way, gs: &str) {
    for (name, program, argument) in [
        // Before another program loads `gs`, which can take away a base that is wrong.
        ("fresh", Program::Fresh, 0),
        ("nothing", Program::Nothing, 0),
        ("shared_page", Program::Page, 200),
        ("announced", Program::Announce, 0),
        ("unknown_numbers", Program::Unknown, 0),
    ] {
        let (end, _) = beside_work(program, way, [argument, 0]);
        report(
            format_args!("{name} way={way} gs={gs}"),
            "finished",
            if registers::is_right(end) {
                "finished"
            } else {
                "something_else"
            },
            format_args!("end={end}"),
        );
    }
}
