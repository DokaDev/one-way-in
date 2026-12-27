// SPDX-License-Identifier: GPL-2.0-or-later
//! Bytes from a program and to it, for each way to check its addresses, and with and without `SMAP`.

use core::arch::asm;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

use one_way_in::PAGE_SIZE;
use one_way_in::numbers::LARGEST;

use crate::agreed::ASK;
use crate::copy::{self, Check};
use crate::entries::Way;
use crate::measured::{Job, TOGETHER, Work};
use crate::memory;

use super::{Ns, Rows, SAID, Task};

const SMALLEST: u64 = 8;

pub fn all(rows: &mut Rows) {
    distances(rows);
    if rows.smap {
        with_smap(rows, "on");
        set_smap(false);
    }
    // As on a CPU that does not have it: without the instructions as well.
    with_smap(rows, "off");
    if rows.smap {
        set_smap(true);
    }
}

/// By how many bytes further in its page the destination begins than the source. The buffer of the kernel
/// begins at the start of a page.
fn distances(rows: &mut Rows) {
    copy::set_check(Check::Bounds);
    for size in [64, PAGE_SIZE] {
        for ahead in [0, 1, 8, 16, 24, 31, 32, 64, PAGE_SIZE / 2] {
            for (work, direction, address) in [
                (Work::ReadBuffer, "from", TOGETHER + PAGE_SIZE - ahead),
                (Work::WriteBuffer, "to", TOGETHER + ahead),
            ] {
                let job = Job {
                    work,
                    rounds: 16,
                    size,
                    tries: 500,
                };
                let name = format_args!(
                    "distance {direction}=program bytes={size} destination_ahead_by={ahead}"
                );
                let task = Task {
                    address,
                    ..Task::new(Way::SyscallSysret, job)
                };
                rows.row(name, &task, "the request, the bounds, the copy");
            }
        }
    }
    copy::set_check(Check::Tables);
}

fn with_smap(rows: &mut Rows, smap: &str) {
    for (work, direction) in [(Work::ReadBuffer, "from"), (Work::WriteBuffer, "to")] {
        for size in (SMALLEST.ilog2()..=LARGEST.ilog2()).map(|bits| 1 << bits) {
            // Half of it on each side, but not more than half a page before the border.
            let across = TOGETHER + PAGE_SIZE - (size / 2).min(PAGE_SIZE / 2);
            for (place, address) in [("start_of_page", TOGETHER), ("across_border", across)] {
                let job = Job {
                    work,
                    rounds: (LARGEST / size).clamp(4, 64),
                    size,
                    tries: 500,
                };
                let name = format_args!("{direction}=program bytes={size} place={place}");
                let what = "the request, the check, the copy";
                each_check(rows, name, smap, job, address, what);
            }
        }
    }
    let job = Job {
        work: Work::Refused,
        rounds: 64,
        size: SMALLEST,
        tries: 1000,
    };
    let name = format_args!("from=program bytes={SMALLEST} place=missing");
    each_check(
        rows,
        name,
        smap,
        job,
        ASK,
        "until the kernel has refused it",
    );
}

fn each_check(
    rows: &mut Rows,
    name: core::fmt::Arguments,
    smap: &str,
    job: Job,
    address: u64,
    what: &str,
) {
    let medians = Check::ALL.map(|check| {
        copy::set_check(check);
        let name = format_args!("buffer {name} check={check} smap={smap}");
        let task = Task {
            address,
            ..Task::new(Way::SyscallSysret, job)
        };
        let times = rows.row(name, &task, what);
        if job.work == Work::Refused {
            // Only the copy that does not look before finds out by a page fault.
            let faulted = SAID.borrow().fault == address;
            let expected = check == Check::Bounds;
            rows.check(name, "page fault", u64::from(faulted), u64::from(expected));
        }
        // A row that failed makes the boot fail, whatever is in this line then.
        times.map_or(Ns::ZERO, |times| Ns::of(times.median, job.rounds))
    });
    copy::set_check(Check::Tables);
    let [tables, bounds, direct_map] = medians;
    println!("CHECK {name} smap={smap} tables={tables} bounds={bounds} direct_map={direct_map}");
}

unsafe extern "C" {
    /// Set by link.ld. Between them are the addresses of all `clac` and `stac`.
    static smap_places_start: u64;
    static smap_places_end: u64;
}

const MOST_PLACES: usize = 64;
/// The last byte of each instruction, which is the only one that differs between the two.
static LAST_BYTES: [AtomicU8; MOST_PLACES] = [const { AtomicU8::new(0) }; MOST_PLACES];

/// The bit in `CR4`, and `stac` and `clac`: an instruction of the same length that does nothing is
/// there instead, or they are there again.
fn set_smap(on: bool) {
    const NOTHING: [u8; 3] = [0x0f, 0x1f, 0x00];
    const SMAP: u64 = 1 << 21;
    let mut place = &raw const smap_places_start;
    let mut number = 0;
    while place != &raw const smap_places_end {
        // SAFETY: the linker has put one address after the other here. Each is one of 3 bytes in the
        // code, which can be written through the direct map. No program runs and no copy.
        unsafe {
            let code = memory::direct(memory::physical(place.read())) as *mut [u8; 3];
            if on {
                code.write_volatile([0x0f, 0x01, LAST_BYTES[number].load(Relaxed)]);
            } else {
                let [first, second, last] = code.read_volatile();
                assert!([first, second] == [0x0f, 0x01], "stac or clac");
                LAST_BYTES[number].store(last, Relaxed);
                code.write_volatile(NOTHING);
            }
            place = place.add(1);
        }
        number += 1;
    }
    // SAFETY: the bit only says what the kernel may do with pages of programs. Without it the flag for
    // alignment checks means nothing to the kernel.
    unsafe {
        asm!(
            "mov {word}, cr4",
            "and {word}, {others}",
            "or {word}, {bit}",
            "mov cr4, {word}",
            word = out(reg) _,
            others = in(reg) !SMAP,
            bit = in(reg) if on { SMAP } else { 0 },
            options(nostack),
        );
    }
}
