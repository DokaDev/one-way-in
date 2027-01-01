// SPDX-License-Identifier: GPL-2.0-or-later
//! Started by the loader of uefi-elf-loader. Runs programs, and lets them in on several ways.
#![no_std]
#![no_main]

#[macro_use]
mod machine;
#[path = "../../programs/src/agreed.rs"]
#[allow(dead_code)]
mod agreed;
mod boot_info;
mod careless;
mod copy;
mod cpu;
mod entries;
mod exceptions;
mod image;
mod measure;
#[path = "../../programs/src/measured.rs"]
#[allow(dead_code)]
mod measured;
mod memory;
mod pages;
mod requests;
mod segments;
mod stacks;
mod switch;
mod timer;
mod trap;
mod tries;
mod turns;
mod vectors;
mod walk;

use core::arch::naked_asm;
use core::panic::PanicInfo;

use boot_info::BootInfo;

/// Leaves the stack of the loader, which has no guard page. BootInfo stays in `rdi`.
#[unsafe(naked)]
#[unsafe(no_mangle)]
extern "C" fn _start(info: *const BootInfo) -> ! {
    naked_asm!(
        "lea rsp, [rip + main_stack_top]",
        "xor ebp, ebp",
        "call {main}",
        "ud2",
        main = sym main,
    )
}

extern "C" fn main(info: *const BootInfo) -> ! {
    machine::Serial::start();
    println!("\nKERNEL_START");
    segments::start();
    exceptions::start();
    stacks::check();
    // SAFETY: the loader passes the mapped, aligned address of BootInfo.
    let info = unsafe { BootInfo::check(info) };
    println!(
        "KERNEL virt={:#x} phys={:#x} size={:#x}",
        info.kernel_virt_base, info.kernel_phys_base, info.kernel_size
    );
    #[cfg(feature = "page-fault")]
    {
        let behind = info.kernel_virt_base + info.kernel_size;
        exceptions::expect(exceptions::PAGE_FAULT, behind..behind + 1);
        // SAFETY: not sound, and meant to be: nothing is mapped behind the image, and the report of
        // the page fault is what this run is for.
        unsafe { (behind as *const u8).read_volatile() };
    }
    #[cfg(feature = "main-overflow")]
    {
        exceptions::expect(exceptions::DOUBLE_FAULT, stacks::Stack::Main.guard());
        stacks::fill(0);
    }
    memory::start(info);
    let protections = cpu::protect();
    println!(
        "PROTECTIONS smep={} smap={} umip={}",
        protections.smep, protections.smap, protections.umip
    );
    entries::start(protections.smap);
    if !timer::start() || !vectors::start() {
        machine::exit(machine::FAILURE);
    }
    let kernel = info.kernel_virt_base..info.kernel_virt_base + info.kernel_size;
    let in_programs = image::addresses_in(&kernel);
    println!("PROGRAMS addresses_of_the_kernel={in_programs}");
    assert!(in_programs == 0, "the programs know the kernel");
    turns::begin();
    let [made, as_expected] = if cfg!(feature = "measure") {
        measure::all(protections)
    } else {
        tries::all(protections)
    };
    println!(
        "KERNEL_END tries={made} as_expected={as_expected} interrupts_nobody_asked_for={}",
        timer::nobody_asked_count()
    );
    // A run that is made for an exception does not get here.
    let made_for_exception = cfg!(any(feature = "page-fault", feature = "main-overflow"));
    machine::exit(if made == as_expected && !made_for_exception {
        machine::SUCCESS
    } else {
        machine::FAILURE
    })
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("\nPANIC {info}");
    machine::exit(machine::FAILURE)
}
