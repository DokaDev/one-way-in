// SPDX-License-Identifier: GPL-2.0-or-later
//! Bytes from a program and to it. The kernel has one buffer for each program, which is what a program
//! reads when it asks for bytes.

use core::arch::naked_asm;
use core::cell::UnsafeCell;
use core::fmt;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use syscall_entry::numbers::{Error, LARGEST};
use syscall_entry::{Access, Pieces, UserRange, look_up};

use crate::cpu;
use crate::entries::{clear_alignment_check, smap_place};
use crate::memory;
use crate::pages::PROGRAMS;
use crate::turns;

/// At the start of a page, so that it does not depend on the linker how far it is from the start of one.
/// If the destination begins 1, 8, 16, 24 or 31 bytes further in its page than the source, `rep movsb`
/// took more than ten times as long for 4096 bytes on the CPU of the measurements.
#[repr(align(4096))]
struct Buffer(UnsafeCell<[u8; LARGEST as usize]>);

// SAFETY: only the requests of one program use it, one after the other, and `clear` before there are
// any.
unsafe impl Sync for Buffer {}

static BUFFERS: [Buffer; PROGRAMS] =
    [const { Buffer(UnsafeCell::new([0; LARGEST as usize])) }; PROGRAMS];

/// How the kernel finds out whether the memory belongs to the program. All begin with the bounds.
#[derive(Clone, Copy, PartialEq)]
pub enum Check {
    /// Looks into the page tables, then uses the addresses of the program.
    Tables,
    /// Uses the addresses at once. If a page is missing, the copy ends in the middle.
    Bounds,
    /// Looks into the page tables, and copies through the direct map.
    DirectMap,
}

impl Check {
    pub const ALL: [Check; 3] = [Check::Tables, Check::Bounds, Check::DirectMap];
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Check::Tables => "tables",
            Check::Bounds => "bounds",
            Check::DirectMap => "direct_map",
        })
    }
}

/// The number of the one in use.
static CHECK: AtomicU64 = AtomicU64::new(Check::Tables as u64);

/// For the requests from now on.
pub fn set_check(check: Check) {
    CHECK.store(check as u64, Relaxed);
}

/// So that no program reads what an earlier one has left.
///
/// # Safety
/// There is no program with this number.
pub unsafe fn clear(number: usize) {
    // SAFETY: the caller answers for it.
    unsafe { BUFFERS[number].0.get().write_bytes(0, 1) };
}

/// Where the kernel keeps the bytes of the program with this number.
pub fn buffer(number: usize) -> *mut u8 {
    BUFFERS[number].0.get().cast()
}

/// Between the buffer of the running program and its memory at this address. Both numbers are as the
/// program gave them. Returns the length.
pub fn copy(access: Access, address: u64, length: u64) -> Result<u64, Error> {
    let range = UserRange::new(address, length)?;
    copy_in_two_steps(access, range, || Ok(range))
}

/// Checks this range, and copies the one that `between` returns.
pub fn copy_in_two_steps(
    access: Access,
    range: UserRange,
    between: impl FnOnce() -> Result<UserRange, Error>,
) -> Result<u64, Error> {
    let check = CHECK.load(Relaxed);
    let pieces = if check == Check::Bounds as u64 {
        None
    } else {
        Some(find(access, range)?)
    };
    let range = between()?;
    match pieces {
        Some(pieces) if check == Check::DirectMap as u64 => {
            through_direct_map(access, &pieces);
        }
        _ => copy_unchecked(access, range)?,
    }
    Ok(range.length())
}

fn find(access: Access, range: UserRange) -> Result<Pieces, Error> {
    look_up(range, access, cpu::page_tables(), |entry| {
        // SAFETY: `look_up` follows the tables in use.
        unsafe { memory::entry(entry) }.load(Relaxed)
    })
}

fn through_direct_map(access: Access, pieces: &Pieces) {
    let mut buffer = BUFFERS[turns::running()].0.get().cast::<u8>();
    for piece in pieces.iter() {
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
}

/// At the addresses of the running program. Finds out itself if there is nothing.
pub fn copy_unchecked(access: Access, range: UserRange) -> Result<(), Error> {
    let buffer = buffer(turns::running());
    let program = range.start() as *mut u8;
    let (to, from) = match access {
        Access::Read => (buffer, program),
        Access::Write => (program, buffer),
    };
    // SAFETY: the range is not longer than the buffer, and lies where only programs have memory. What
    // is missing there ends the copy.
    match unsafe { copy_bytes(to, from, range.length()) } {
        0 => Ok(()),
        // The page is there, but does not allow it.
        fault if fault & 1 != 0 => Err(Error::ReadOnly),
        _ => Err(Error::Missing),
    }
}

/// Set in what `copy_bytes` returns if it did not come to the end.
pub const FAULT: u64 = 1 << 32;

/// The only place where the kernel uses addresses of a program, and where `SMAP` lets it. Returns 0,
/// or `FAULT` and the error code of the page fault that has ended it.
///
/// # Safety
/// The range on the side of the kernel is valid, the other one below the end of the lower half.
#[unsafe(naked)]
pub unsafe extern "C" fn copy_bytes(to: *mut u8, from: *const u8, length: u64) -> u64 {
    naked_asm!(
        "mov rcx, rdx",
        smap_place!("stac"),
        ".global copy_may_fault",
        "copy_may_fault:",
        "rep movsb",
        "xor eax, eax",
        // After a page fault the kernel goes on here, with the result in `rax`.
        ".global copy_ends",
        "copy_ends:",
        clear_alignment_check!(),
        "ret",
    )
}

unsafe extern "C" {
    /// Only the addresses mean something.
    static copy_may_fault: u8;
    static copy_ends: u8;
}

/// Its end.
pub const LOWER_HALF: u64 = 1 << 47;

/// For a page fault of the kernel at `rip`. If it was the copy, and the address one of a program,
/// returns where the kernel goes on, and what is in `rax` then.
pub fn after_fault(rip: u64, address: u64, error_code: u64) -> Option<(u64, u64)> {
    (rip == &raw const copy_may_fault as u64 && address < LOWER_HALF)
        .then_some((&raw const copy_ends as u64, FAULT | error_code))
}
