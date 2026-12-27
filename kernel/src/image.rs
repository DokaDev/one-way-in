// SPDX-License-Identifier: GPL-2.0-or-later
//! The file with the programs, as the linker wrote it. It is part of the kernel, and is copied from
//! there for each program that starts.

use core::ops::Range;

/// In a type of its own, for the alignment.
#[repr(C, align(8))]
struct Aligned<T: ?Sized>(T);

static FILE: &Aligned<[u8]> = &Aligned(*include_bytes!(env!("PROGRAMS")));

/// One piece of the file, with the same rights for all of it.
pub struct Segment {
    /// The start of a page.
    pub address: u64,
    pub bytes: &'static [u8],
    /// Behind the bytes comes 0.
    pub size: u64,
    pub writable: bool,
    pub executable: bool,
}

/// Where a program begins.
pub fn entry() -> u64 {
    number::<8>(24)
}

pub fn segments() -> impl Iterator<Item = Segment> {
    const LOAD: u64 = 1;
    let table = number::<8>(32) as usize;
    let size = number::<2>(54) as usize;
    let count = number::<2>(56) as usize;
    (0..count)
        .map(move |segment| table + segment * size)
        .filter(|header| number::<4>(*header) == LOAD)
        .map(|header| {
            let flags = number::<4>(header + 4);
            let offset = number::<8>(header + 8) as usize;
            let length = number::<8>(header + 32) as usize;
            Segment {
                address: number::<8>(header + 16),
                bytes: &FILE.0[offset..offset + length],
                size: number::<8>(header + 40),
                writable: flags & 2 != 0,
                executable: flags & 1 != 0,
            }
        })
}

fn number<const LEN: usize>(offset: usize) -> u64 {
    let mut bytes = [0; 8];
    bytes[..LEN].copy_from_slice(&FILE.0[offset..offset + LEN]);
    u64::from_le_bytes(bytes)
}

/// How many times 8 bytes of what a program gets are an address in this range, at any offset.
pub fn addresses_in(range: &Range<u64>) -> usize {
    segments()
        .flat_map(|segment| segment.bytes.windows(8))
        .map(|bytes| u64::from_le_bytes(bytes.try_into().expect("8 bytes")))
        .filter(|number| range.contains(number))
        .count()
}
