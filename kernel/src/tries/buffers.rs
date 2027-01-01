// SPDX-License-Identifier: GPL-2.0-or-later
//! Addresses and lengths that a program hands over.

use syscall_entry::numbers::{Error, LARGEST};

use crate::agreed::{
    AREA_SIZE, ASK, BYTES_BEGUN, BYTES_RIGHT, BYTES_UNCHANGED, Program, SHARED, STACK_BOTTOM,
};
use crate::copy::Check;
use crate::entries::{self, Way};
use crate::image;
use crate::memory;
use crate::pages;
use crate::timer;
use crate::turns::{End, Start, TURN_US};

use super::registers::is_right;
use super::{LIMIT_US, Text, beside_work, report, together};

/// Written out here, so that a mistake in the library does not change what is expected.
const PROGRAM_END: u64 = 0x7fff_ffff_f000;

/// What comes out if the kernel reads the buffer, and if it writes it. If a page is missing behind
/// others, the last number says how the bytes are after a copy that did not look before.
type Case = (
    &'static str,
    u64,
    u64,
    Result<(), Error>,
    Result<(), Error>,
    u64,
);

pub fn all(check: Check) {
    const OK: Result<(), Error> = Ok(());
    const BOUNDS: Result<(), Error> = Err(Error::Bounds);
    const LENGTH: Result<(), Error> = Err(Error::Length);
    const MISSING: Result<(), Error> = Err(Error::Missing);
    const READ_ONLY: Result<(), Error> = Err(Error::ReadOnly);
    const HALF: u64 = 1 << 47;
    const NONE: u64 = BYTES_UNCHANGED;

    let mut image = image::segments();
    let mut next = || image.next().expect("three segments");
    let [code, constants, data] = [next(), next(), next()];
    let end = data.address + data.size;
    let area = end - AREA_SIZE;
    let kernel_code = entries::call_gate as *const () as u64;
    let other = &raw const pages::shared_in_kernel(1).0 as u64;
    let cases: [Case; 34] = [
        ("one_byte", area + 5, 1, OK, OK, NONE),
        ("over_a_border", area + 4095, 4098, OK, OK, NONE),
        ("largest", area, LARGEST, OK, OK, NONE),
        ("largest_not_aligned", area + 1, LARGEST, OK, OK, NONE),
        ("last_bytes", end - 10, 10, OK, OK, NONE),
        ("length_0", area, 0, LENGTH, LENGTH, NONE),
        ("length_0_in_kernel", kernel_code, 0, LENGTH, LENGTH, NONE),
        ("largest_and_1", area, LARGEST + 1, LENGTH, LENGTH, NONE),
        ("length_2_63", area, 1 << 63, LENGTH, LENGTH, NONE),
        ("length_2_64", area, u64::MAX, LENGTH, LENGTH, NONE),
        (
            "length_back_to_0",
            area,
            area.wrapping_neg(),
            LENGTH,
            LENGTH,
            NONE,
        ),
        ("kernel_code", kernel_code, 8, BOUNDS, BOUNDS, NONE),
        (
            "kernel_code_direct",
            memory::direct(memory::physical(kernel_code)),
            8,
            BOUNDS,
            BOUNDS,
            NONE,
        ),
        ("other_program", other, 8, BOUNDS, BOUNDS, NONE),
        (
            "other_program_direct",
            memory::direct(memory::physical(other)),
            8,
            BOUNDS,
            BOUNDS,
            NONE,
        ),
        (
            "last_byte_for_programs",
            PROGRAM_END - 1,
            1,
            MISSING,
            MISSING,
            NONE,
        ),
        (
            "over_the_last_byte",
            PROGRAM_END - 1,
            2,
            BOUNDS,
            BOUNDS,
            NONE,
        ),
        ("last_page", PROGRAM_END, 1, BOUNDS, BOUNDS, NONE),
        ("over_the_lower_half", HALF - 4, 8, BOUNDS, BOUNDS, NONE),
        ("not_canonical", HALF, 8, BOUNDS, BOUNDS, NONE),
        ("not_canonical_2_63", 1 << 63, 8, BOUNDS, BOUNDS, NONE),
        (
            "before_the_upper_half",
            HALF.wrapping_neg() - 4,
            8,
            BOUNDS,
            BOUNDS,
            NONE,
        ),
        ("last_byte_of_all", u64::MAX, 1, BOUNDS, BOUNDS, NONE),
        ("over_2_64", u64::MAX - 3, 8, BOUNDS, BOUNDS, NONE),
        (
            "largest_over_2_64",
            u64::MAX - 3,
            LARGEST,
            BOUNDS,
            BOUNDS,
            NONE,
        ),
        ("0", 0, 8, MISSING, MISSING, NONE),
        ("ask", ASK, 8, MISSING, MISSING, NONE),
        ("behind_data", end, 8, MISSING, MISSING, NONE),
        (
            "over_the_end_of_data",
            end - 10,
            20,
            MISSING,
            MISSING,
            BYTES_BEGUN,
        ),
        (
            "gap_in_the_middle",
            SHARED + 4000,
            STACK_BOTTOM + 100 - (SHARED + 4000),
            MISSING,
            MISSING,
            BYTES_BEGUN,
        ),
        ("code", code.address, 16, OK, READ_ONLY, NONE),
        ("constants", constants.address, 16, OK, READ_ONLY, NONE),
        ("before_data", data.address - 4, 8, MISSING, MISSING, NONE),
        (
            "behind_code_page",
            constants.address - 4096 - 4,
            8,
            MISSING,
            READ_ONLY,
            NONE,
        ),
    ];
    for (name, address, length, read, write, begun) in cases {
        for (program, expected) in [(Program::ReadBuffer, read), (Program::WriteBuffer, write)] {
            let bytes = match expected {
                Ok(()) => BYTES_RIGHT,
                Err(Error::Missing)
                    if check == Check::Bounds && program == Program::WriteBuffer =>
                {
                    begun
                }
                Err(_) => BYTES_UNCHANGED,
            };
            let expected = expected.map_or_else(|error| (error as u64) << 8, |()| 0) | bytes;
            let (end, _) = beside_work(program, Way::SyscallSysret, [address, length]);
            report(
                format_args!("buffer check={check} program={program:?} range={name}"),
                name_of(End::Asked(expected)).as_str(),
                name_of(end).as_str(),
                format_args!("{end}"),
            );
        }
    }
    often(check);
}

/// Error and state of the bytes, as the programs with one buffer put them together.
pub fn name_of(end: End) -> Text {
    let End::Asked(number) = end else {
        return Text::new(format_args!("{end}"));
    };
    let bytes = match number & 0xff {
        BYTES_RIGHT => "bytes_right",
        BYTES_UNCHANGED => "unchanged",
        BYTES_BEGUN => "begun",
        _ => "bytes_wrong",
    };
    match Error::ALL
        .into_iter()
        .find(|error| *error as u64 == number >> 8)
    {
        Some(error) => Text::new(format_args!("{error:?}:{bytes}")),
        None => Text::new(format_args!("{bytes}")),
    }
}

/// Three programs hand over the largest buffers and cut each other off in the middle of the copy.
fn often(check: Check) {
    const TIME_US: u64 = 20_000;
    let argument = timer::from_us(TIME_US) << 8;
    let starts = [1, 2, 3]
        .map(|owner| Start::new(Program::Buffers, Way::SyscallSysret, [argument | owner, 0]));
    let (ends, ran) = together(starts, LIMIT_US, TURN_US);
    let right = ends.into_iter().all(is_right);
    let [first, second, third] = ends;
    report(
        format_args!("buffers_cut_off check={check}"),
        "bytes_right",
        if right { "bytes_right" } else { "bytes_wrong" },
        format_args!(
            "{first} {second} {third} cuts={} in_kernel={}",
            ran.counts.cuts, ran.counts.cuts_in_kernel
        ),
    );
}
