// SPDX-License-Identifier: GPL-2.0-or-later
//! The stacks. Each is a segment of the image, and the page below it is not mapped.

use core::fmt;
use core::ops::Range;

const GUARD: u64 = 4096;

unsafe extern "C" {
    /// Set by link.ld, as the names below. Only the addresses mean something.
    static double_fault_stack_bottom: u8;
    static double_fault_stack_top: u8;
    static main_stack_bottom: u8;
    static main_stack_top: u8;
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stack {
    Main,
    DoubleFault,
}

impl Stack {
    pub const ALL: [Stack; 2] = [Stack::Main, Stack::DoubleFault];

    pub fn range(self) -> Range<u64> {
        match self {
            Stack::Main => &raw const main_stack_bottom as u64..&raw const main_stack_top as u64,
            Stack::DoubleFault => {
                &raw const double_fault_stack_bottom as u64
                    ..&raw const double_fault_stack_top as u64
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
        f.write_str(match self {
            Stack::Main => "main",
            Stack::DoubleFault => "double_fault",
        })
    }
}

/// Calls itself until the stack is full.
#[cfg(feature = "main-overflow")]
#[inline(never)]
#[allow(unconditional_recursion)]
pub fn fill(depth: u64) -> u64 {
    core::hint::black_box(fill(core::hint::black_box(depth) + 1)) + depth
}
