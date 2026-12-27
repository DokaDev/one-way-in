// SPDX-License-Identifier: GPL-2.0-or-later
//! A range against the page tables of the program, 4 levels.
//!
//! Only pages of 4 KiB count as pages of a program. Larger ones are refused: programs are given
//! none, so one that is found here is not theirs.

use crate::numbers::{Error, LARGEST};
use crate::range::{PAGE_SIZE, UserRange};

/// A range that does not start at a page border touches one page more.
const MOST_PAGES: usize = (LARGEST / PAGE_SIZE) as usize + 1;

// Bits of an entry.
const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
/// In the lowest level this bit has another meaning, in the highest it has to be 0.
const LARGE: u64 = 1 << 7;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;

/// What the kernel is going to do with the range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// Bytes next to each other in physical memory, all in one page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub physical: u64,
    pub length: u64,
}

/// Where the bytes of a range are. Kept from the one time that the tables were read: reading them
/// again for the copy could find something else than what was checked.
#[derive(Clone, Debug)]
pub struct Pieces {
    range: UserRange,
    /// Physical addresses of the pages. Those after the last page of the range mean nothing.
    pages: [u64; MOST_PAGES],
}

impl Pieces {
    /// In the order of the range, one for each page.
    pub fn iter(&self) -> impl Iterator<Item = Piece> {
        let mut offset = self.range.start() % PAGE_SIZE;
        let mut left = self.range.length();
        self.pages.iter().map_while(move |page| {
            let piece = Piece {
                physical: page + offset,
                length: left.min(PAGE_SIZE - offset),
            };
            offset = 0;
            left -= piece.length;
            (piece.length > 0).then_some(piece)
        })
    }
}

/// Whether the program itself could do this with every byte of the range. The first page with which
/// it could not decides about the error.
///
/// `cr3` is the physical address of the highest table, the lowest 12 bits do not count. `read` gets
/// the physical address of an entry and returns the entry. It is called 4 times for each page, and
/// only for tables that an entry with both the present and the user bit leads to.
pub fn look_up(
    range: UserRange,
    access: Access,
    cr3: u64,
    mut read: impl FnMut(u64) -> u64,
) -> Result<Pieces, Error> {
    let mut pages = [0; MOST_PAGES];
    let first = range.start() / PAGE_SIZE;
    let last = (range.start() + range.length() - 1) / PAGE_SIZE;
    for page in first..=last {
        pages[(page - first) as usize] = find_page(page, access, cr3, &mut read)?;
    }
    Ok(Pieces { range, pages })
}

/// The physical address of the page with this number.
fn find_page(
    page: u64,
    access: Access,
    cr3: u64,
    read: &mut impl FnMut(u64) -> u64,
) -> Result<u64, Error> {
    let mut address = cr3 & ADDRESS;
    let mut writable = true;
    for level in (0..4).rev() {
        let index = (page >> (9 * level)) % 512;
        let entry = read(address + index * 8);
        if entry & PRESENT == 0 || entry & USER == 0 || (level > 0 && entry & LARGE != 0) {
            return Err(Error::Missing);
        }
        writable &= entry & WRITABLE != 0;
        address = entry & ADDRESS;
    }
    if access == Access::Write && !writable {
        return Err(Error::ReadOnly);
    }
    Ok(address)
}
