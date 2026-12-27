// SPDX-License-Identifier: GPL-2.0-or-later
//! Physical addresses: of the kernel image, which lies in one piece, and of everything through the
//! direct map.

use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::boot_info::BootInfo;

/// Added to a virtual address in the image: its physical address.
static IMAGE: AtomicU64 = AtomicU64::new(0);
/// Added to a physical address: where the direct map has it.
static DIRECT: AtomicU64 = AtomicU64::new(0);

/// 4 KiB, with only words in it. Tables, and all that belongs to programs.
#[repr(C, align(4096))]
pub struct Page(pub [AtomicU64; 512]);

impl Page {
    pub const fn empty() -> Page {
        Page([const { AtomicU64::new(0) }; 512])
    }

    /// Of a page in the image.
    pub fn physical(&'static self) -> u64 {
        physical(self.0.as_ptr() as u64)
    }
}

pub fn start(info: &BootInfo) {
    IMAGE.store(
        info.kernel_phys_base.wrapping_sub(info.kernel_virt_base),
        Relaxed,
    );
    DIRECT.store(info.hhdm_offset, Relaxed);
}

/// Of an address in the image.
pub fn physical(image: u64) -> u64 {
    image.wrapping_add(IMAGE.load(Relaxed))
}

/// The address in the direct map.
pub fn direct(physical: u64) -> u64 {
    physical + DIRECT.load(Relaxed)
}

/// An entry of a page table, by its physical address.
///
/// # Safety
/// It is one of a table in use.
pub unsafe fn entry(physical: u64) -> &'static AtomicU64 {
    // SAFETY: page tables lie in memory that the direct map has, at multiples of 8. The CPU changes
    // the accessed and dirty bits, and nobody has a reference that says otherwise.
    unsafe { &*(direct(physical) as *const AtomicU64) }
}
