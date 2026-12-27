// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program must not do.

use core::arch::asm;

use crate::agreed::Forbidden;

/// Returns only if the program is not stopped.
pub fn act(which: u64) -> u64 {
    // SAFETY: not sound if it goes through, and then the number says so.
    unsafe {
        match Forbidden::from_number(which).expect("one of them") {
            Forbidden::Sysenter => asm!("sysenter"),
        }
    }
    0
}
