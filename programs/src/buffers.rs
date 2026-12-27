// SPDX-License-Identifier: GPL-2.0-or-later
//! Buffers for the kernel, and what is in memory afterwards.

use core::cell::UnsafeCell;
use core::ops::Range;
use core::ptr;

use crate::agreed::{
    AREA_SIZE, BYTES_BEGUN, BYTES_RIGHT, BYTES_UNCHANGED, BYTES_WRONG, FINISHED, SHARED,
    STACK_BOTTOM,
};
use crate::call::Calls;
use crate::numbers::{LARGEST, REFUSED, Request};
use crate::time;

const PAGE: u64 = 4096;

#[repr(align(4096))]
struct Area(UnsafeCell<[u8; AREA_SIZE as usize]>);

// SAFETY: a program does one thing at a time.
unsafe impl Sync for Area {}

#[unsafe(link_section = ".area")]
static AREA: Area = Area(UnsafeCell::new([0; AREA_SIZE as usize]));

/// All that a program can write and that nothing else uses: the area, the shared page, and the end of
/// the stack that is reached last.
fn own_memory() -> [Range<u64>; 3] {
    let area = area();
    [
        area..area + AREA_SIZE,
        SHARED..SHARED + PAGE,
        STACK_BOTTOM..STACK_BOTTOM + PAGE,
    ]
}

/// The end of the stack that is reached last, the area and the shared page.
pub fn is_memory_new() -> bool {
    own_memory()
        .into_iter()
        .all(|mut memory| memory.all(|address| get(address) == 0))
}

/// What the kernel gives if it has not taken anything from this program.
pub fn is_kernel_buffer_new(calls: Calls) -> bool {
    fill(LARGEST, 0xff);
    request(calls, Request::WriteBuffer, area(), LARGEST) == LARGEST && count(LARGEST, 0) == LARGEST
}

/// The first bytes of the area.
pub fn fill(length: u64, value: u8) {
    (0..length).for_each(|offset| put(area() + offset, value));
}

/// How many of them have this value.
pub fn count(length: u64, value: u8) -> u64 {
    (0..length)
        .filter(|offset| get(area() + offset) == value)
        .count() as u64
}

/// What is in memory at first. The highest bit is 0, so it is never what the kernel writes there.
fn before(address: u64) -> u8 {
    (address % 127) as u8
}

/// What the kernel has in its buffer.
fn in_kernel(offset: u64) -> u8 {
    (offset % 113) as u8 | 0x80
}

fn get(address: u64) -> u8 {
    // SAFETY: the callers have memory there. Volatile, because the kernel writes it too.
    unsafe { ptr::read_volatile(address as *const u8) }
}

fn put(address: u64, value: u8) {
    // SAFETY: as in `get`, and nothing else uses it.
    unsafe { ptr::write_volatile(address as *mut u8, value) };
}

fn request(calls: Calls, request: Request, address: u64, length: u64) -> u64 {
    calls.request(request, [address, length, 0, 0, 0, 0])
}

/// For what fits into the area.
pub fn area() -> u64 {
    AREA.0.get() as u64
}

fn result(answer: u64, length: u64, bytes: u64) -> u64 {
    match answer & REFUSED {
        0 if answer != length => BYTES_WRONG,
        0 => bytes,
        _ => (answer & !REFUSED) << 8 | bytes,
    }
}

pub fn read(calls: Calls, address: u64, length: u64) -> u64 {
    let area = area();
    for memory in own_memory() {
        memory.for_each(|address| put(address, before(address)));
    }
    let answer = request(calls, Request::ReadBuffer, address, length);
    if answer & REFUSED != 0 {
        return result(answer, length, BYTES_UNCHANGED);
    }
    // The buffer may lie in the area, where the bytes come back. They are the same then.
    let back = request(calls, Request::WriteBuffer, area, length);
    let right = (0..length).all(|offset| {
        let from = address + offset;
        let own = own_memory().iter().any(|memory| memory.contains(&from));
        let expected = if own { before(from) } else { get(from) };
        get(area + offset) == expected
    });
    let bytes = if back == length && right {
        BYTES_RIGHT
    } else {
        BYTES_WRONG
    };
    result(answer, length, bytes)
}

/// `number` is that of `WriteBuffer`, or of one that does the same.
pub fn write(calls: Calls, number: u64, address: u64, length: u64) -> u64 {
    let area = area();
    (0..LARGEST).for_each(|offset| put(area + offset, in_kernel(offset)));
    if request(calls, Request::ReadBuffer, area, LARGEST) != LARGEST {
        return BYTES_WRONG;
    }
    for memory in own_memory() {
        memory.for_each(|address| put(address, before(address)));
    }
    let answer = calls.number(number, [address, length, 0, 0, 0, 0]);
    // How many bytes of the buffer have changed, and whether they are the first ones.
    let mut changed = 0;
    let mut wrong = false;
    for memory in own_memory() {
        for at in memory {
            let value = get(at);
            if value == before(at) {
                continue;
            }
            let offset = at.wrapping_sub(address);
            wrong |= offset >= length || value != in_kernel(offset) || offset != changed;
            changed += 1;
        }
    }
    let bytes = match changed {
        _ if wrong => BYTES_WRONG,
        0 => BYTES_UNCHANGED,
        _ if changed == length => BYTES_RIGHT,
        _ => BYTES_BEGUN,
    };
    result(answer, length, bytes)
}

/// Every turn has other bytes, and starts at another place.
pub fn often(calls: Calls, argument: u64) -> u64 {
    let area = AREA.0.get().cast::<u64>();
    // SAFETY: inside the area, and only this function uses it now.
    let word = |word: u64| unsafe { area.add(word as usize) };
    let words = AREA_SIZE / 8;
    let end = time() + (argument >> 8);
    let mut turn = 0;
    loop {
        turn += 1;
        let value = |word: u64| (turn << 32 | argument & 0xff).wrapping_mul(word * 2 + 1);
        let start = area as u64 + turn % PAGE;
        // SAFETY: as above. Volatile, because the kernel uses it too.
        (0..words).for_each(|n| unsafe { word(n).write_volatile(value(n)) });
        let there = request(calls, Request::ReadBuffer, start, LARGEST);
        // SAFETY: as above.
        (0..words).for_each(|n| unsafe { word(n).write_volatile(0) });
        let back = request(calls, Request::WriteBuffer, start, LARGEST);
        let first = (turn % PAGE).div_ceil(8);
        let last = (turn % PAGE + LARGEST) / 8;
        // SAFETY: as above.
        let right = (first..last).all(|n| unsafe { word(n).read_volatile() } == value(n));
        let mut outside = (0..turn % PAGE / 8).chain(last + 1..words);
        // SAFETY: as above.
        let clean = outside.all(|n| unsafe { word(n).read_volatile() } == 0);
        if [there, back] != [LARGEST; 2] || !right || !clean {
            return turn << 32;
        }
        if time() > end {
            return FINISHED | turn << 32;
        }
    }
}
