// SPDX-License-Identifier: GPL-2.0-or-later
//! Bytes from a program and to it. The kernel has one buffer for each program, which is what a program
//! reads when it asks for bytes.

use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::Ordering::Relaxed;

use one_way_in::numbers::{Error, LARGEST};
use one_way_in::{Access, UserRange, look_up};

use crate::cpu;
use crate::memory;
use crate::pages::PROGRAMS;
use crate::turns;

struct Buffer(UnsafeCell<[u8; LARGEST as usize]>);

// SAFETY: only the requests of one program use it, one after the other, and `clear` before there are
// any.
unsafe impl Sync for Buffer {}

static BUFFERS: [Buffer; PROGRAMS] =
    [const { Buffer(UnsafeCell::new([0; LARGEST as usize])) }; PROGRAMS];

/// So that no program reads what an earlier one has left.
///
/// # Safety
/// There is no program with this number.
pub unsafe fn clear(number: usize) {
    // SAFETY: the caller answers for it.
    unsafe { BUFFERS[number].0.get().write_bytes(0, 1) };
}

/// Between the buffer of the running program and its memory at this address. Both numbers are as the
/// program gave them. Returns the length.
pub fn copy(access: Access, address: u64, length: u64) -> Result<u64, Error> {
    let range = UserRange::new(address, length)?;
    let mut buffer = BUFFERS[turns::running()].0.get().cast::<u8>();
    let read = |entry| {
        // SAFETY: `look_up` follows the tables in use.
        unsafe { memory::entry(entry) }.load(Relaxed)
    };
    for piece in look_up(range, access, cpu::page_tables(), read)?.iter() {
        let program = memory::direct(piece.physical) as *mut u8;
        let length = piece.length as usize;
        // SAFETY: the pieces together are as long as the range, which is not longer than the buffer.
        // They belong to the program, whose pages nobody takes away while it is in a request.
        unsafe {
            match access {
                Access::Read => ptr::copy_nonoverlapping(program, buffer, length),
                Access::Write => ptr::copy_nonoverlapping(buffer, program, length),
            }
            buffer = buffer.add(length);
        }
    }
    Ok(range.length())
}
