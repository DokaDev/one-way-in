// SPDX-License-Identifier: GPL-2.0-or-later
//! Address and length, against the rules byte by byte.

use syscall_entry::UserRange;
use syscall_entry::numbers::Error;

/// The rules once more, in numbers that cannot overflow.
fn slow(start: u64, length: u64) -> Result<(), Error> {
    let (start, length) = (u128::from(start), u128::from(length));
    if length == 0 || length > 64 * 1024 {
        return Err(Error::Length);
    }
    let lower_half = 1_u128 << 47;
    for byte in start..start + length {
        if byte >= lower_half - 4096 {
            return Err(Error::Bounds);
        }
    }
    Ok(())
}

/// The numbers around all places where something changes, and around their distances to `from`.
fn near_edges(from: u64) -> Vec<u64> {
    let edges: [i128; 12] = [
        0,
        1 << 12,
        1 << 13,
        1 << 16,
        1 << 32,
        (1 << 47) - (1 << 12),
        1 << 47,
        1 << 48,
        (1 << 64) - (1 << 47),
        1 << 63,
        (1 << 64) - (1 << 12),
        1 << 64,
    ];
    let mut found = Vec::new();
    for edge in edges {
        for page_borders in [-65536, -8192, -4096, 0, 4096, 8192, 65536] {
            for bytes in [-9, -8, -7, -2, -1, 0, 1, 2, 7, 8, 9] {
                // What is less than 0 or more than 2^64 - 1 comes out at the other end.
                found.push((edge + page_borders + bytes - i128::from(from)) as u64);
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

#[test]
fn every_combination_near_the_edges() {
    let starts = near_edges(0);
    let mut count = [0_u64; 3];
    for start in &starts {
        // Also those with which the range ends near an edge, or its end is too large for 64 bits.
        for length in starts.iter().copied().chain(near_edges(*start)) {
            let expected = slow(*start, length);
            let found = UserRange::new(*start, length);
            assert_eq!(found.map(|_| ()), expected, "{start:#x}, {length:#x}");
            if let Ok(range) = found {
                assert_eq!((range.start(), range.length()), (*start, length));
            }
            count[match expected {
                Ok(()) => 0,
                Err(Error::Length) => 1,
                _ => 2,
            }] += 1;
        }
    }
    println!("fits, wrong length, out of bounds: {count:?}");
    assert!(count.iter().all(|count| *count > 1000));
}

#[test]
fn by_hand() {
    let end = 0x7fff_ffff_f000;
    let largest = 65536;
    assert!(UserRange::new(0, 1).is_ok());
    assert!(UserRange::new(0, largest).is_ok());
    assert!(UserRange::new(end - 1, 1).is_ok());
    assert!(UserRange::new(end - largest, largest).is_ok());
    for (start, length, error) in [
        (0, 0, Error::Length),
        (0, largest + 1, Error::Length),
        (u64::MAX, u64::MAX, Error::Length),
        (end, 1, Error::Bounds),
        (end - 1, 2, Error::Bounds),
        (end - largest + 1, largest, Error::Bounds),
        (0x7fff_ffff_ffff, 1, Error::Bounds),
        (0xffff_8000_0000_0000, 8, Error::Bounds),
        (u64::MAX, 1, Error::Bounds),
        // The end is 0 or a little more in 64 bits.
        (u64::MAX - 7, 8, Error::Bounds),
        (u64::MAX - 7, 16, Error::Bounds),
    ] {
        assert_eq!(UserRange::new(start, length), Err(error), "{start:#x}");
    }
}
