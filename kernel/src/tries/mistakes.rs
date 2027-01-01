// SPDX-License-Identifier: GPL-2.0-or-later
//! What comes of it when the kernel does something wrong, see `careless`.

use syscall_entry::numbers::Error;

use crate::agreed::{
    AREA_SIZE, BYTES_BEGUN, BYTES_RIGHT, Careless, KERNEL_CODE, KNOWN, LENGTH, OTHER_LENGTH,
    Program,
};
use crate::careless;
use crate::copy::{Check, FAULT};
use crate::cpu::{self, Protections};
use crate::entries::Way;
use crate::exceptions;
use crate::image;
use crate::turns::{self, End, Ran, Start, TURN_US};

use super::buffers::name_of;
use super::{LIMIT_US, Text, beside_work, report, together};

const NOT_CANONICAL: u64 = 1 << 47;

/// During this the kernel knows the wrong requests.
fn known<T>(run: impl FnOnce() -> T) -> T {
    careless::set_known(true);
    let result = run();
    careless::set_known(false);
    result
}

fn careless_beside_work(way: Way, which: Careless) -> (End, Ran) {
    known(|| beside_work(Program::Careless, way, [which as u64, 0]))
}

/// The kernel reads and executes what belongs to a program, which has set the flag that turns `SMAP`
/// off.
pub fn use_address(way: Way, gs: &str, protections: Protections) {
    for (which, on, stopped, found) in [
        (Careless::Use, protections.smap, "PF:0x1", KNOWN),
        (Careless::Execute, protections.smep, "PF:0x11", KERNEL_CODE),
    ] {
        let (end, _) = careless_beside_work(way, which);
        let came_out = match end {
            End::Asked(number) if number == found => Text::new(format_args!("goes_through")),
            End::Asked(number) if number & !0xffff == FAULT => {
                Text::new(format_args!("PF:{:#x}", number & 0xffff))
            }
            _ => Text::new(format_args!("something_else")),
        };
        report(
            format_args!("kernel_uses_program way={way} gs={gs} act={which:?}"),
            if on { stopped } else { "goes_through" },
            came_out.as_str(),
            format_args!("{end}"),
        );
    }
}

/// Back to an address that is not canonical: put there by the kernel, or by a program that has the last
/// page. With KVM no program gets that page, because some CPUs do not bear it.
pub fn return_to(way: Way, gs: &str) {
    const SYSCALL: [u8; 2] = [0x0f, 0x05];
    // An AMD CPU leaves the address to the program. The others check it, but QEMU does not.
    let by_sysret = way == Way::SyscallSysret;
    let expected = if by_sysret || cpu::is_emulated() {
        "GP_in_program"
    } else {
        "GP_in_kernel"
    };
    if by_sysret && !cpu::is_amd() {
        println!("NOT_TRIED return_to gs={gs} | the kernel would be on the stack of the program");
        return;
    }
    let (end, _) = careless_beside_work(way, Careless::ReturnTo);
    report_return(way, gs, "kernel", expected, end);
    if by_sysret && cpu::is_emulated() {
        let start = Start {
            last_page: Some(SYSCALL),
            ..Start::new(Program::LastPage, way, [0; 2])
        };
        let ([end], _) = together([start], LIMIT_US, TURN_US);
        report_return(way, gs, "last_page", expected, end);
    }
}

fn report_return(way: Way, gs: &str, by: &str, expected: &str, end: End) {
    let came_out = match end {
        End::Stopped(exception) if exception.vector == exceptions::PROTECTION => {
            match exception.rip {
                NOT_CANONICAL => "GP_in_program",
                rip if rip > NOT_CANONICAL => "GP_in_kernel",
                _ => "GP_elsewhere",
            }
        }
        _ => "something_else",
    };
    report(
        format_args!("return_to way={way} gs={gs} by={by}"),
        expected,
        came_out,
        format_args!("{end}"),
    );
}

/// The second page of a buffer is taken away between check and copy.
pub fn page_gone(check: Check) {
    let data = image::segments().last().expect("the data");
    let area = data.address + data.size - AREA_SIZE;
    let way = Way::SyscallSysret;
    let (end, _) = known(|| beside_work(Program::PageGone, way, [area, 2 * 4096]));
    let expected = match check {
        // Written to a page that is no longer the program's: nobody notices.
        Check::DirectMap => BYTES_RIGHT,
        _ => (Error::Missing as u64) << 8 | BYTES_BEGUN,
    };
    report(
        format_args!("page_gone check={check}"),
        name_of(End::Asked(expected)).as_str(),
        name_of(end).as_str(),
        format_args!("{end}"),
    );
}

/// The length of a buffer lies in memory, and another program changes it between check and copy.
pub fn length_changes() {
    for (which, expected) in [
        (Careless::LengthOnce, LENGTH),
        (Careless::LengthTwice, OTHER_LENGTH),
    ] {
        let way = Way::SyscallSysret;
        let ask = Start::new(Program::Length, way, [which as u64, 0]);
        let change = Start {
            shared_with: Some(0),
            ..Start::new(Program::ChangeLength, way, [0; 2])
        };
        // Nobody is cut off: the other one has its turn when the kernel gives up the CPU, and only then.
        let ([end, _], _) = known(|| together([ask, change], LIMIT_US, LIMIT_US));
        let came_out = match end {
            End::Asked(count) => Text::new(format_args!("{count}_bytes")),
            _ => Text::new(format_args!("something_else")),
        };
        report(
            format_args!("length_changes checked={LENGTH} act={which:?}"),
            Text::new(format_args!("{expected}_bytes")).as_str(),
            came_out.as_str(),
            format_args!("{end}"),
        );
    }
}

/// Two programs are inside a request at the same time.
pub fn one_stack() {
    const VALUES: [u64; 2] = [0x1111, 0x2222];
    // Nobody is cut off: with one stack that would write over what the others have there.
    const TURN_US: u64 = 1_000_000;
    for one in [false, true] {
        let starts =
            VALUES.map(|value| Start::new(Program::GiveUpInside, Way::SyscallSysret, [value, 0]));
        turns::set_one_stack(one);
        let ([first, second], _) = known(|| together(starts, LIMIT_US, TURN_US));
        turns::set_one_stack(false);
        let came_out = match first {
            End::Asked(value) if value == VALUES[0] => "its_own_call",
            End::Asked(value) if value == VALUES[1] => "call_of_the_other",
            _ => "something_else",
        };
        report(
            format_args!("two_inside stacks={}", if one { 1 } else { 2 }),
            if one {
                "call_of_the_other"
            } else {
                "its_own_call"
            },
            came_out,
            format_args!("{first} {second}"),
        );
    }
}
