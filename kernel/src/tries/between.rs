// SPDX-License-Identifier: GPL-2.0-or-later
//! Between the first instruction of the kernel and its own stack, and on the way out.

use core::fmt;
use core::sync::atomic::Ordering::Relaxed;

use crate::agreed::Program;
use crate::cpu;
use crate::entries::{self, Way};
use crate::exceptions;
use crate::memory::Page;
use crate::trap;
use crate::turns::Start;
use crate::walk::{self, Place, RULES, Walk};

use super::registers::is_right;
use super::{LIMIT_US, beside_work, report, together};

const TRAP: u64 = 1 << 8;
const INTERRUPTS: u64 = 1 << 9;
/// Direction, level, nested task and alignment check.
const FLAGS: u64 = 1 << 10 | 3 << 12 | 1 << 14 | 1 << 18;

/// An `NMI` at each place of this way. With `SYSCALL` also with the trap flag of the program instead of a
/// breakpoint, and without it in the mask.
pub fn every_place(way: Way, gs: &str) {
    nmi_at_every_place(way, gs, "whole");
    if matches!(way, Way::SyscallSysret | Way::SyscallIretq) {
        nmi_at_every_place(way, gs, "without_trap");
    }
}

fn nmi_at_every_place(way: Way, gs: &str, mask: &str) {
    // Enough for two at each of 96 places.
    const REQUESTS: u64 = 200;
    let whole = mask == "whole";
    let first = entries::first_instruction(way);
    let flags = if whole { FLAGS } else { FLAGS | TRAP };
    entries::set_trap_masked(whole);
    walk::start(whole.then_some(first));
    // Nobody is cut off: the walk is one of a single program.
    let start = Start::new(Program::FlagsOften, way, [flags, REQUESTS]);
    let ([end], _) = together([start], LIMIT_US, LIMIT_US);
    let walk = walk::end();
    entries::set_trap_masked(true);

    let places = &walk.places[..walk.count];
    let had = [0, 1].map(|by| count(places, |place| is_seen(place, by)));
    let agree = count(places, |place| place.seen[0] == place.seen[1]);
    let came_out = if !is_right(end) {
        "program_wrong"
    } else if places.is_empty() || had != [places.len(); 2] {
        "not_every_place"
    } else if agree != places.len() {
        "built_and_real_differ"
    } else if places.iter().any(is_open) {
        "interrupts_too_early_or_too_late"
    } else if walk.flags_inside & (cpu::not_in_kernel() | INTERRUPTS) != INTERRUPTS {
        "flags_of_program_inside"
    } else {
        "every_place"
    };
    println!(
        "PLACES way={way} gs={gs} mask={mask}{}",
        Offsets(places, first, |_: &Place| true)
    );
    let of_program = |place: &Place| place.stack_of_program;
    let with_flags = |place: &Place| place.flags & FLAGS != 0;
    report(
        format_args!("nmi_at_every_place way={way} gs={gs} mask={mask}"),
        "every_place",
        came_out,
        format_args!(
            "{end} places={} built={} real={} agree={agree} stack_of_program={} flags_of_program={}",
            places.len(),
            had[0],
            had[1],
            count(places, of_program),
            count(places, with_flags),
        ),
    );
    if gs == "swapped" {
        rules(way, mask, first, &walk);
    }
}

/// How often a handler would be wrong that finds the data of the kernel in one of these ways.
fn rules(way: Way, mask: &str, first: u64, walk: &Walk) {
    let places = &walk.places[..walk.count];
    for (number, rule) in RULES.into_iter().enumerate() {
        let is_wrong = |place: &Place| {
            let mut seen = place.seen.iter().flatten();
            seen.any(|seen| seen.wrong >> number & 1 != 0)
        };
        let wrong = count(places, is_wrong);
        report(
            format_args!("find_data way={way} mask={mask} by={rule}"),
            if number == 0 { "wrong" } else { "right" },
            if wrong == 0 { "right" } else { "wrong" },
            format_args!(
                "wrong_at={wrong} of={}{}",
                places.len(),
                Offsets(places, first, is_wrong)
            ),
        );
    }
}

/// An interrupt here would be on the stack of the program, or its handler would have the base of the
/// program and believe that it is that of the kernel.
fn is_open(place: &Place) -> bool {
    let wrong_base = place.seen.iter().flatten().any(|seen| seen.wrong & 1 != 0);
    let swaps = entries::SWAPS.load(Relaxed) != 0;
    place.flags & INTERRUPTS != 0 && (place.stack_of_program || swaps && wrong_base)
}

fn is_seen(place: &Place, by: usize) -> bool {
    place.seen[by].is_some_and(|seen| seen.rip == place.rip)
}

fn count(places: &[Place], which: impl Fn(&Place) -> bool) -> usize {
    places.iter().filter(|place| which(place)).count()
}

/// The places for which this is so, from the first instruction.
struct Offsets<'p, F>(&'p [Place], u64, F);

impl<F: Fn(&Place) -> bool> fmt::Display for Offsets<'_, F> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut places = self.0.iter().filter(|place| (self.2)(place));
        places.try_for_each(|place| {
            // The last part of some ways lies in front of the first.
            let sign = if place.rip < self.1 { '-' } else { '+' };
            write!(f, " {sign}{:#x}", place.rip.abs_diff(self.1))
        })
    }
}

/// The program calls with its trap flag set and its stack pointer in the kernel. Where does the CPU
/// write the frame of the debug exception?
pub fn trapped() {
    const KNOWN: u64 = 0x5555_aaaa_3333_cccc;
    static IN_KERNEL: [Page; 4] = [const { Page::empty() }; 4];
    let words = || IN_KERNEL.iter().flat_map(|page| &page.0);
    let top = &raw const IN_KERNEL as u64 + size_of_val(&IN_KERNEL) as u64;
    for (masked, own_stack, expected) in [
        (true, false, "not_written"),
        (false, true, "not_written"),
        (false, false, "written"),
    ] {
        words().for_each(|word| word.store(KNOWN, Relaxed));
        entries::set_trap_masked(masked);
        exceptions::set_debug_stack(own_stack);
        trap::start();
        let (end, _) = beside_work(Program::Trapped, Way::SyscallSysret, [top, 0]);
        let in_kernel = trap::end();
        exceptions::set_debug_stack(true);
        entries::set_trap_masked(true);
        let written = words().filter(|word| word.load(Relaxed) != KNOWN).count();
        report(
            format_args!(
                "trap_in_kernel masked={masked} own_stack={own_stack} stack_pointer=in_kernel"
            ),
            expected,
            match (is_right(end), written) {
                (false, _) => "program_wrong",
                (true, 0) => "not_written",
                (true, _) => "written",
            },
            format_args!("{end} exceptions_in_kernel={in_kernel} words={written}"),
        );
    }
}
