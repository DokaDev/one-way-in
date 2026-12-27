// SPDX-License-Identifier: GPL-2.0-or-later
//! The stacks. Each is a segment of the image, and the page below it is not mapped.

use core::fmt;
use core::ops::Range;

use crate::pages::PROGRAMS;

const PROGRAM_STACK: u64 = 16 << 10;
const GUARD: u64 = 4096;

unsafe extern "C" {
    /// Set by link.ld, as the names below. Only the addresses mean something.
    static double_fault_stack_bottom: u8;
    static double_fault_stack_top: u8;
    static debug_stack_bottom: u8;
    static debug_stack_top: u8;
    static nmi_stack_bottom: u8;
    static nmi_stack_top: u8;
    static main_stack_bottom: u8;
    static main_stack_top: u8;
    static program_stacks_bottom: u8;
    static program_stacks_top: u8;
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stack {
    Main,
    DoubleFault,
    Debug,
    /// Also for the machine check, which ends the machine.
    Nmi,
    /// The one in the kernel, for the program with this number.
    Program(usize),
}

impl Stack {
    pub fn all() -> impl Iterator<Item = Stack> {
        [Stack::Main, Stack::DoubleFault, Stack::Debug, Stack::Nmi]
            .into_iter()
            .chain((0..PROGRAMS).map(Stack::Program))
    }

    pub fn range(self) -> Range<u64> {
        match self {
            Stack::Main => &raw const main_stack_bottom as u64..&raw const main_stack_top as u64,
            Stack::DoubleFault => {
                &raw const double_fault_stack_bottom as u64
                    ..&raw const double_fault_stack_top as u64
            }
            Stack::Debug => &raw const debug_stack_bottom as u64..&raw const debug_stack_top as u64,
            Stack::Nmi => &raw const nmi_stack_bottom as u64..&raw const nmi_stack_top as u64,
            Stack::Program(number) => {
                let first = &raw const program_stacks_bottom as u64;
                let bottom = first + number as u64 * (PROGRAM_STACK + GUARD);
                bottom..bottom + PROGRAM_STACK
            }
        }
    }

    pub fn guard(self) -> Range<u64> {
        let bottom = self.range().start;
        bottom - GUARD..bottom
    }
}

impl fmt::Display for Stack {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Stack::Main => f.write_str("main"),
            Stack::DoubleFault => f.write_str("double_fault"),
            Stack::Debug => f.write_str("debug"),
            Stack::Nmi => f.write_str("nmi"),
            Stack::Program(number) => write!(f, "program_{number}"),
        }
    }
}

/// The distances above are the ones of link.ld.
pub fn check() {
    let top = &raw const program_stacks_top as u64;
    assert!(
        Stack::Program(PROGRAMS - 1).range().end == top,
        "link.ld has other stacks for the programs"
    );
}

/// Calls itself until the stack is full.
#[cfg(feature = "main-overflow")]
#[inline(never)]
#[allow(unconditional_recursion)]
pub fn fill(depth: u64) -> u64 {
    core::hint::black_box(fill(core::hint::black_box(depth) + 1)) + depth
}
