// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program must not do. It ends with the right exception, and the one beside it goes on.

use core::fmt;

use crate::agreed::{ASK, Forbidden, Program, SHARED, STACK_BOTTOM, STACK_TOP};
use crate::cpu::{self, Protections};
use crate::entries::{self, Way};
use crate::exceptions;
use crate::image;
use crate::memory;
use crate::pages;
use crate::turns::End;

use super::{Text, beside_work, report};

const GP: &str = "GP:0x0";
const UD: &str = "UD:0x0";
const GOES_THROUGH: &str = "goes_through";

const INSTRUCTIONS: [(Forbidden, &str); 44] = [
    (Forbidden::Hlt, GP),
    (Forbidden::Cli, GP),
    (Forbidden::Sti, GP),
    (Forbidden::In, GP),
    (Forbidden::Out, GP),
    (Forbidden::Rdmsr, GP),
    (Forbidden::Wrmsr, GP),
    (Forbidden::ReadCr0, GP),
    (Forbidden::ReadCr3, GP),
    (Forbidden::WriteCr3, GP),
    (Forbidden::WriteCr4, GP),
    (Forbidden::ReadCr8, GP),
    (Forbidden::ReadDr7, GP),
    (Forbidden::WriteDr7, GP),
    (Forbidden::Lgdt, GP),
    (Forbidden::Lidt, GP),
    (Forbidden::Lldt, GP),
    (Forbidden::Ltr, GP),
    (Forbidden::Lmsw, GP),
    (Forbidden::Clts, GP),
    (Forbidden::Invlpg, GP),
    (Forbidden::Invd, GP),
    (Forbidden::Wbinvd, GP),
    (Forbidden::Xsetbv, GP),
    (Forbidden::Swapgs, GP),
    (Forbidden::Sysretq, GP),
    (Forbidden::Rdpmc, GP),
    (Forbidden::Clac, UD),
    (Forbidden::Stac, UD),
    (Forbidden::Wrgsbase, UD),
    (Forbidden::Sysenter, UD),
    (Forbidden::IretToKernel, "GP:0x8"),
    (Forbidden::JumpToKernel, "GP:0x8"),
    (Forbidden::LoadKernelData, "GP:0x10"),
    (Forbidden::LoadKernelStack, "GP:0x10"),
    // Not the exceptions that they name.
    (Forbidden::IntPageFault, "GP:0x72"),
    (Forbidden::IntDebug, "GP:0xa"),
    (Forbidden::IntTimer, "GP:0x202"),
    (Forbidden::IntNoGate, "GP:0x182"),
    (Forbidden::Int3, "GP:0x1a"),
    // Its gate cannot be closed.
    (Forbidden::Int1, "DB:0x0"),
    (Forbidden::Undefined, UD),
    (Forbidden::Divide, "DE:0x0"),
    (Forbidden::VectorError, "XM:0x0"),
];
/// QEMU without KVM lets a program execute the first two, and knows no exceptions of the vector
/// registers.
const NOT_EMULATED: [Forbidden; 3] = [Forbidden::Invd, Forbidden::Wbinvd, Forbidden::VectorError];

/// They only read, and go through without `UMIP`.
const READ_TABLES: [Forbidden; 5] = [
    Forbidden::Sgdt,
    Forbidden::Sidt,
    Forbidden::Sldt,
    Forbidden::Str,
    Forbidden::Smsw,
];

// In the error code of a page fault.
const PRESENT: u64 = 1;
const WRITE: u64 = 1 << 1;
const FROM_PROGRAM: u64 = 1 << 2;
const EXECUTE: u64 = 1 << 4;

pub fn all(gs: &str, protections: Protections) {
    let emulated = cpu::is_emulated();
    for (act, expected) in INSTRUCTIONS {
        let goes_through = emulated && NOT_EMULATED.contains(&act);
        instruction(gs, act, if goes_through { GOES_THROUGH } else { expected });
    }
    // KVM takes it for a request to itself, and answers with an error.
    let expected = if emulated { UD } else { GOES_THROUGH };
    instruction(gs, Forbidden::Vmmcall, expected);
    for act in READ_TABLES {
        let expected = if protections.umip { GP } else { GOES_THROUGH };
        instruction(gs, act, expected);
    }
    accesses(gs);
}

fn instruction(gs: &str, act: Forbidden, expected: &str) {
    let (end, _) = beside_work(Program::Forbidden, Way::Interrupt, [act as u64, 0]);
    let came_out = match end {
        End::Stopped(exception) => Text::new(format_args!(
            "{}:{:#x}",
            exceptions::NAMES[exception.vector as usize],
            exception.error_code
        )),
        _ => went_on(end),
    };
    report(
        format_args!("forbidden gs={gs} act={act:?}"),
        expected,
        came_out.as_str(),
        format_args!("{end}"),
    );
}

fn went_on(end: End) -> Text {
    let how = if end == End::TimeOver {
        "time_over"
    } else {
        GOES_THROUGH
    };
    Text::new(format_args!("{how}"))
}

/// Which accesses to an address are tried.
const ALL: &[Forbidden] = &[Forbidden::Read, Forbidden::Write, Forbidden::Execute];

/// Memory that is not there, that belongs to the kernel, or that the program may use only for something
/// else.
fn accesses(gs: &str) {
    let mut image = image::segments().map(|segment| segment.address);
    let mut next = || image.next().expect("three segments");
    let [code, constants, data] = [next(), next(), next()];
    let kernel_code = entries::call_gate as *const () as u64;
    let kernel_data = &raw const pages::shared_in_kernel(1).0 as u64;
    let direct = |address| memory::direct(memory::physical(address));
    for (name, address, present, acts) in [
        ("0", 0, false, ALL),
        ("kernel_code", kernel_code, true, ALL),
        ("kernel_code_direct", direct(kernel_code), true, ALL),
        // Where the kernel has the pages of the program beside this one.
        ("other_program", kernel_data, true, ALL),
        ("other_program_direct", direct(kernel_data), true, ALL),
        ("own_code", code, true, &[Forbidden::Write]),
        (
            "own_constants",
            constants,
            true,
            &[Forbidden::Write, Forbidden::Execute],
        ),
        ("own_data", data, true, &[Forbidden::Execute]),
        ("own_shared_page", SHARED, true, &[Forbidden::Execute]),
        ("own_stack", STACK_BOTTOM, true, &[Forbidden::Execute]),
        ("before_constants", constants - 1, false, ALL),
        ("before_stack", STACK_BOTTOM - 1, false, ALL),
        ("behind_stack", STACK_TOP, false, ALL),
        // Only means a request if the program has said so.
        ("ask", ASK, false, ALL),
    ] {
        for act in acts {
            let access = match act {
                Forbidden::Write => WRITE,
                Forbidden::Execute => EXECUTE,
                _ => 0,
            };
            let present = if present { PRESENT } else { 0 };
            let error_code = FROM_PROGRAM | access | present;
            access_to(gs, *act, format_args!("{name}"), address, error_code);
        }
    }
    let act = Forbidden::OverStack;
    let name = format_args!("own_stack");
    access_to(gs, act, name, STACK_BOTTOM - 8, FROM_PROGRAM | WRITE);
}

/// The page fault has to be at this address and with this error code.
fn access_to(gs: &str, act: Forbidden, name: fmt::Arguments, address: u64, error_code: u64) {
    let (end, _) = beside_work(Program::Forbidden, Way::Interrupt, [act as u64, address]);
    let came_out = match end {
        End::Stopped(exception) => Text::new(format_args!(
            "{}:{:#x}{}",
            exceptions::NAMES[exception.vector as usize],
            exception.error_code,
            if exception.address == address {
                ""
            } else {
                ":elsewhere"
            }
        )),
        _ => went_on(end),
    };
    report(
        format_args!("forbidden gs={gs} act={act:?} address={name}"),
        Text::new(format_args!("PF:{error_code:#x}")).as_str(),
        came_out.as_str(),
        format_args!("{end}"),
    );
}
