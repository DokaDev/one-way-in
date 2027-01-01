// SPDX-License-Identifier: GPL-2.0-or-later
//! What the kernel must not do, done on purpose to see what comes of it. The kernel knows these
//! requests only during the tries that are made for them.

use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use syscall_entry::numbers::{ARGUMENTS, Error};
use syscall_entry::{Access, UserRange};

use crate::agreed::{ASK, Careless, LENGTH_WORD};
use crate::copy::{FAULT, LOWER_HALF, copy_in_two_steps, copy_unchecked};
use crate::cpu::{self, InterruptsOff};
use crate::entries::Way;
use crate::pages;
use crate::stacks::Stack;
use crate::turns;

/// Not 0: the kernel knows them.
static KNOWN: AtomicU64 = AtomicU64::new(0);

/// Where the kernel executes the code of a program.
static EXECUTES: AtomicU64 = AtomicU64::new(NOWHERE);
/// In the upper half, so never an address of a program.
const NOWHERE: u64 = u64::MAX;

pub fn set_known(known: bool) {
    KNOWN.store(u64::from(known), Relaxed);
}

/// `None` if it is not one of these requests.
pub fn request(number: u64, arguments: [u64; ARGUMENTS]) -> Option<Result<u64, Error>> {
    if KNOWN.load(Relaxed) == 0 {
        return None;
    }
    let [address, length, ..] = arguments;
    Some(match Careless::from_number(number)? {
        Careless::Use => use_after_copies(address),
        Careless::Execute => {
            EXECUTES.store(address, Relaxed);
            // SAFETY: as above, without `SMEP`. The program has a function there that returns.
            let answer = unsafe { execute_address(address) };
            EXECUTES.store(NOWHERE, Relaxed);
            Ok(answer)
        }
        Careless::PageGone => write_without_page(address, length),
        Careless::LengthOnce => write_with_length_in_page(address, false),
        Careless::LengthTwice => write_with_length_in_page(address, true),
        Careless::GiveUpInside => {
            give_up_inside();
            Ok(0)
        }
        Careless::ReturnTo => {
            return_to(address);
            Ok(0)
        }
    })
}

/// The copy lets the kernel use the addresses, and has to take that back at its end and after a fault.
/// Returns what the kernel finds if one of the uses goes through.
fn use_after_copies(address: u64) -> Result<u64, Error> {
    let mut found = 0;
    for (from, length) in [(address, 8), (ASK, 8)] {
        // The second one is never there.
        let _ = copy_unchecked(Access::Read, UserRange::new(from, length)?);
        // SAFETY: not sound without `SMAP`, which is what the try shows. The program that is made for
        // it hands over an address of its own.
        found = unsafe { use_address(address) };
        if found & !0xffff != FAULT {
            break;
        }
    }
    Ok(found)
}

/// Outside of the copy, and without `stac`.
///
/// # Safety
/// There are 8 bytes at the address, or a page fault that `after_fault` knows.
#[unsafe(naked)]
unsafe extern "C" fn use_address(address: u64) -> u64 {
    naked_asm!(
        ".global careless_use",
        "careless_use:",
        "mov rax, [rdi]",
        ".global careless_use_ends",
        "careless_use_ends:",
        "ret",
    )
}

/// # Safety
/// There is a function at the address, or a page fault that `after_fault` knows.
#[unsafe(naked)]
unsafe extern "C" fn execute_address(address: u64) -> u64 {
    naked_asm!(
        "call rdi",
        "ret",
        // After a page fault at the first instruction there. The call has pushed where it came from.
        ".global careless_execute_ends",
        "careless_execute_ends:",
        "add rsp, 8",
        "ret",
    )
}

unsafe extern "C" {
    /// Only the addresses mean something.
    static careless_use: u8;
    static careless_use_ends: u8;
    static careless_execute_ends: u8;
}

/// As `copy::after_fault`, for the two functions above.
pub fn after_fault(rip: u64, address: u64, error_code: u64) -> Option<(u64, u64)> {
    if address >= LOWER_HALF {
        return None;
    }
    let next = if rip == &raw const careless_use as u64 {
        &raw const careless_use_ends as u64
    } else if rip == EXECUTES.load(Relaxed) && address == rip {
        &raw const careless_execute_ends as u64
    } else {
        return None;
    };
    Some((next, FAULT | error_code))
}

/// The second page of the buffer is no longer there when the kernel copies.
fn write_without_page(address: u64, length: u64) -> Result<u64, Error> {
    let range = UserRange::new(address, length)?;
    let page = address + 4096;
    let entry = pages::entry_of(cpu::page_tables(), page);
    let before = entry.load(Relaxed);
    let set = |value| {
        entry.store(value, Relaxed);
        // SAFETY: only removes a translation.
        unsafe { asm!("invlpg [{}]", in(reg) page, options(nostack, preserves_flags)) };
    };
    let copied = copy_in_two_steps(Access::Write, range, || {
        set(0);
        Ok(range)
    });
    set(before);
    copied
}

/// The length lies where another program can change it, and that one has its turn after the check.
fn write_with_length_in_page(address: u64, twice: bool) -> Result<u64, Error> {
    let page = pages::shared_in_kernel(turns::running());
    let length = || page.0[LENGTH_WORD].load(Relaxed);
    let range = UserRange::new(address, length())?;
    copy_in_two_steps(Access::Write, range, || {
        turns::give_up();
        if twice {
            // Refuses only what does not fit into the buffer of the kernel.
            UserRange::new(address, length())
        } else {
            Ok(range)
        }
    })
}

/// With one stack for the first two programs, the one that comes back first finds what the other has
/// left there. That one must not come back then: its part of the stack is in use again.
fn give_up_inside() {
    let _off = InterruptsOff::new();
    turns::give_up();
    if turns::have_one_stack() {
        turns::end_second();
    }
}

/// Changes the address to which the kernel goes back.
fn return_to(address: u64) {
    let top = Stack::Program(turns::running()).range().end;
    // How many words the entry has pushed up to the address, or the CPU for it.
    let words = match turns::way() {
        Way::SyscallSysret => 2,
        Way::CallGate => 4,
        _ => 5,
    };
    // SAFETY: the word is there as long as the request is not over.
    unsafe { ((top - words * 8) as *mut u64).write_volatile(address) };
}
