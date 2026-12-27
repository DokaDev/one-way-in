// SPDX-License-Identifier: GPL-2.0-or-later
//! Programs that end inside a request or are cut off there, and requests that change while the kernel
//! looks at them.

use crate::agreed::{ANSWER_WRONG, Program};
use crate::entries::{self, Way};
use crate::timer;
use crate::turns::{End, Start, TURN_US};

use super::registers::is_right;
use super::{LIMIT_US, beside_work, report, together};

pub fn all(gs: &str) {
    ends(gs);
    cut_off(gs);
    page_changes(gs);
}

/// Programs that fill all they can reach, one after the other, and then one that looks what is left.
pub fn nothing_left(gs: &str) {
    const TIME_US: u64 = 2000;
    let way = Way::SyscallSysret;
    let time = timer::from_us(TIME_US) << 8 | 1;
    let before = [
        (Program::Registers, [time, 0]),
        (Program::Page, [40, 0]),
        // Fills all its memory, wherever the buffer is.
        (Program::WriteBuffer, [0, 1]),
        (Program::Buffers, [time, 0]),
    ];
    for (program, arguments) in before {
        beside_work(program, way, arguments);
    }
    // The first one has the number of those before. The other one begins when the timer cuts off a
    // program that has values in all registers.
    let fresh = Start::new(Program::Fresh, way, [0; 2]);
    let spin = Start::new(Program::Spin, way, [0, timer::from_us(2 * TURN_US)]);
    let (ends, _) = together([fresh, spin, fresh], LIMIT_US, TURN_US);
    report(
        format_args!("new_program gs={gs}"),
        "finds_nothing",
        if ends.into_iter().all(is_right) {
            "finds_nothing"
        } else {
            "finds_something"
        },
        format_args!("{} {} {}", ends[0], ends[1], ends[2]),
    );
}

/// The next program has the same number, and so the same stack in the kernel.
fn next_is_right() -> bool {
    is_right(beside_work(Program::Page, Way::SyscallSysret, [40, 0]).0)
}

fn ends(gs: &str) {
    let (end, _) = beside_work(Program::EndInPage, Way::SyscallSysret, [0; 2]);
    let came_out = match (is_right(end), next_is_right()) {
        (true, true) => "next_is_right",
        (true, false) => "next_is_wrong",
        (false, _) => "ends_otherwise",
    };
    report(
        format_args!("ends_inside gs={gs}"),
        "next_is_right",
        came_out,
        format_args!("{end}"),
    );
}

/// The time is over while a program copies, sooner or later. Then nobody comes back to its stack.
fn cut_off(gs: &str) {
    const RUNS: u64 = 200;
    let mut inside = 0;
    let mut wrong = 0;
    for run in 0..RUNS {
        let argument = timer::from_us(LIMIT_US) << 8;
        let start = Start::new(Program::Buffers, Way::SyscallSysret, [argument, 0]);
        let ([end], ran) = together([start], 20_000 + run * 7, TURN_US);
        inside += u64::from(end == End::TimeOver && ran.counts.over_in_kernel);
        wrong += u64::from(!next_is_right());
        if inside == 10 {
            break;
        }
    }
    let came_out = match (inside, wrong) {
        (0, _) => "never_inside",
        (_, 0) => "next_is_right",
        _ => "next_is_wrong",
    };
    report(
        format_args!("cut_off_inside gs={gs}"),
        "next_is_right",
        came_out,
        format_args!("inside={inside} wrong={wrong}"),
    );
}

/// One program asks for looks at its shared page, and another one changes it. The first can also end by
/// what it finds there. The turns are short, so that the kernel is cut off in the middle.
fn page_changes(gs: &str) {
    const RUNS: usize = 50;
    const TIME_US: u64 = 4000;
    let argument = timer::from_us(TIME_US);
    let kernel = entries::call_gate as *const () as u64;
    let (mut carried_out, mut ended, mut wrong, mut cuts) = (0, 0, 0, 0);
    for _ in 0..RUNS {
        let look = Start::new(Program::Look, Way::SyscallSysret, [argument, 0]);
        let change = Start {
            shared_with: Some(0),
            ..Start::new(Program::Change, Way::SyscallSysret, [argument, kernel])
        };
        let ([look, change], ran) = together([look, change], LIMIT_US, 50);
        match look {
            End::Asked(number) if is_right(look) => carried_out += number >> 32,
            // By a request in the page, with any other number.
            End::Asked(number) if number != ANSWER_WRONG => ended += 1,
            _ => wrong += 1,
        }
        wrong += u64::from(!is_right(change));
        cuts += ran.counts.cuts_in_kernel;
    }
    report(
        format_args!("page_changes gs={gs}"),
        "all_answers_right",
        if wrong == 0 && carried_out > 0 {
            "all_answers_right"
        } else {
            "wrong"
        },
        format_args!(
            "carried_out={carried_out} ended_by_page={ended} wrong={wrong} cuts_in_kernel={cuts}"
        ),
    );
}
