// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program gets: page tables of its own, and the pages they lead to. All of it comes from a
//! fixed place in the kernel image, one for each program, from the front to the back.

use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use syscall_entry::PROGRAM_END;

use crate::agreed::{ASK, SHARED, STACK_BOTTOM, STACK_TOP};
use crate::image;
use crate::memory::{self, Page};

/// As many programs can run at the same time.
pub const PROGRAMS: usize = 4;

const PAGE: u64 = 4096;
/// Enough for 4 tables, the shared page, the stack, code and constants, and more than 64 KiB of data.
const EACH: usize = 64;

/// The first two of them.
const TOP: usize = 0;
const SHARED_PAGE: usize = 1;

static PAGES: [[Page; EACH]; PROGRAMS] = [const { [const { Page::empty() }; EACH] }; PROGRAMS];

// Bits of an entry.
pub const PRESENT: u64 = 1 << 0;
pub const WRITABLE: u64 = 1 << 1;
pub const USER: u64 = 1 << 2;
pub const NOT_EXECUTABLE: u64 = 1 << 63;
pub const ADDRESS: u64 = 0x000f_ffff_ffff_f000;

/// The upper half of the highest table, where the kernel and the direct map are.
pub const UPPER_HALF: usize = 256;

pub struct Pages {
    number: usize,
    used: usize,
    top: &'static Page,
    /// The page at `SHARED`.
    pub shared: &'static Page,
}

impl Pages {
    /// The tables of a program with nothing in the lower half. `from` are the tables of the loader.
    ///
    /// The CPU does not use the pages of this number any more. The shared page is that of the program
    /// with the second number, which can be the same.
    pub fn new(number: usize, shared_of: usize, from: u64) -> Self {
        let top = &PAGES[number][TOP];
        let shared = &PAGES[shared_of][SHARED_PAGE];
        let mut pages = Pages {
            number,
            used: 2,
            top,
            shared,
        };
        clear(top);
        clear(shared);
        for (index, own) in pages.top.0.iter().enumerate().skip(UPPER_HALF) {
            // SAFETY: an entry of the highest table that the loader made.
            let entry = unsafe { memory::entry((from & ADDRESS) + index as u64 * 8) };
            // Without the user bit nothing below it is open to programs, whatever it says there.
            own.store(entry.load(Relaxed) & !USER, Relaxed);
        }
        pages.load();
        pages
    }

    /// For `CR3`.
    pub fn top(&self) -> u64 {
        self.top.physical()
    }

    /// Code, constants, data, the shared page and the stack.
    fn load(&mut self) {
        for segment in image::segments() {
            assert!(
                segment.address.is_multiple_of(PAGE) && segment.address + segment.size < ASK,
                "a program at other addresses than agreed"
            );
            for offset in (0..segment.size).step_by(PAGE as usize) {
                let page = self.take();
                let rest = segment.bytes.get(offset as usize..).unwrap_or_default();
                let mut bytes = [0; PAGE as usize];
                let length = rest.len().min(bytes.len());
                bytes[..length].copy_from_slice(&rest[..length]);
                for (word, bytes) in page.0.iter().zip(bytes.as_chunks().0) {
                    word.store(u64::from_le_bytes(*bytes), Relaxed);
                }
                self.map(
                    segment.address + offset,
                    page,
                    segment.writable,
                    segment.executable,
                );
            }
        }
        self.map(SHARED, self.shared, true, false);
        for address in (STACK_BOTTOM..STACK_TOP).step_by(PAGE as usize) {
            let page = self.take();
            self.map(address, page, true, false);
        }
    }

    /// The last page of the lower half, with these two bytes at its end. No other program has it.
    pub fn add_last(&mut self, instruction: [u8; 2]) {
        let page = self.take();
        let [first, second] = instruction;
        let bytes = [0, 0, 0, 0, 0, 0, first, second];
        page.0[511].store(u64::from_le_bytes(bytes), Relaxed);
        self.map(PROGRAM_END, page, false, true);
    }

    /// The next one, full of zeros.
    fn take(&mut self) -> &'static Page {
        let page = &PAGES[self.number][self.used];
        self.used += 1;
        clear(page);
        page
    }

    fn map(&mut self, address: u64, page: &'static Page, writable: bool, executable: bool) {
        let mut table = self.top();
        for level in (1..4).rev() {
            // SAFETY: a table of this program.
            let entry = unsafe { memory::entry(table + index(address, level)) };
            if entry.load(Relaxed) & PRESENT == 0 {
                // The lowest level alone decides what a program may do.
                let next = self.take().physical();
                entry.store(next | PRESENT | WRITABLE | USER, Relaxed);
            }
            table = entry.load(Relaxed) & ADDRESS;
        }
        let writable = if writable { WRITABLE } else { 0 };
        let executable = if executable { 0 } else { NOT_EXECUTABLE };
        // SAFETY: as above.
        let entry = unsafe { memory::entry(table + index(address, 0)) };
        entry.store(
            page.physical() | PRESENT | USER | writable | executable,
            Relaxed,
        );
    }
}

/// Where the kernel has the shared page of the program with this number: a page that belongs to a
/// program, at an address of the kernel.
pub fn shared_in_kernel(number: usize) -> &'static Page {
    &PAGES[number][SHARED_PAGE]
}

/// What maps this page of a program, in the tables with this address.
pub fn entry_of(top: u64, address: u64) -> &'static AtomicU64 {
    let mut table = top & ADDRESS;
    for level in (1..4).rev() {
        // SAFETY: a table of a program.
        let entry = unsafe { memory::entry(table + index(address, level)) }.load(Relaxed);
        assert!(entry & PRESENT != 0, "no table for {address:#x}");
        table = entry & ADDRESS;
    }
    // SAFETY: as above.
    unsafe { memory::entry(table + index(address, 0)) }
}

/// Offset of the entry in a table of this level. The lowest is 0.
fn index(address: u64, level: u32) -> u64 {
    (address >> (12 + 9 * level)) % 512 * 8
}

fn clear(page: &Page) {
    page.0.iter().for_each(|word| word.store(0, Relaxed));
}
