// SPDX-License-Identifier: GPL-2.0-or-later
//! For the tries in which a program goes into the kernel with its trap flag set, and nobody takes the
//! flag away from it.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::exceptions::Frame;

static ALLOWED: AtomicBool = AtomicBool::new(false);
/// How often the exception came in the kernel.
static IN_KERNEL: AtomicU64 = AtomicU64::new(0);

const TRAP: u64 = 1 << 8;

pub fn start() {
    IN_KERNEL.store(0, Relaxed);
    ALLOWED.store(true, Relaxed);
}

/// Returns how often the exception came in the kernel.
pub fn end() -> u64 {
    ALLOWED.store(false, Relaxed);
    IN_KERNEL.load(Relaxed)
}

/// Returns whether the exception belongs to this.
pub fn debug(frame: &mut Frame) -> bool {
    if !ALLOWED.load(Relaxed) {
        return false;
    }
    if frame.cs & 3 == 0 {
        frame.rflags &= !TRAP;
        IN_KERNEL.fetch_add(1, Relaxed);
    }
    true
}
