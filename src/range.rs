// SPDX-License-Identifier: GPL-2.0-or-later
//! Address and length from a program, both any 64 bits.

use crate::numbers::{Error, LARGEST};

pub const PAGE_SIZE: u64 = 4096;

/// Programs have memory only below this. It is one page less than the lower half: after a call in
/// the last bytes of that page the program would go on at an address that is not canonical.
pub const PROGRAM_END: u64 = (1 << 47) - PAGE_SIZE;

/// At least one byte, at most [`LARGEST`], all below [`PROGRAM_END`]. There is no other way to get
/// one than [`UserRange::new`]:
///
/// ```compile_fail,E0451
/// let unchecked = syscall_entry::UserRange { start: 0, length: u64::MAX };
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserRange {
    start: u64,
    length: u64,
}

impl UserRange {
    /// The length is looked at first.
    pub const fn new(start: u64, length: u64) -> Result<Self, Error> {
        if length == 0 || length > LARGEST {
            return Err(Error::Length);
        }
        // start + length could be too large for 64 bits. This cannot be less than 0.
        if start > PROGRAM_END - length {
            return Err(Error::Bounds);
        }
        Ok(Self { start, length })
    }

    pub const fn start(self) -> u64 {
        self.start
    }

    /// Never 0.
    pub const fn length(self) -> u64 {
        self.length
    }
}
