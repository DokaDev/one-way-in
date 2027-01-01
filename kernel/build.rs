// SPDX-License-Identifier: GPL-2.0-or-later
//! Builds the programs, which are a crate of their own, so that nothing of the kernel can get into
//! them. The kernel takes the finished file.

use std::env;
use std::ops::Range;
use std::path::Path;
use std::process::Command;

fn main() {
    for path in ["link.ld", "../programs", "../src/numbers.rs"] {
        println!("cargo::rerun-if-changed={path}");
    }
    let variable = |name| env::var(name).expect("set by cargo");
    let target = Path::new(&variable("OUT_DIR")).join("programs");
    let status = Command::new(variable("CARGO"))
        .args(["build", "--release", "--target-dir"])
        .arg(&target)
        .current_dir("../programs")
        // Those of the kernel, and clippy instead of the compiler.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("cargo starts");
    assert!(status.success(), "the programs do not build");
    let file = target.join("x86_64-unknown-none/release/programs");
    println!("cargo::rustc-env=PROGRAMS={}", file.display());
    look_for_addresses(&file);
}

/// An instruction can also name an address of the kernel with 4 bytes, which the CPU extends to 8. The
/// kernel looks for whole ones when it starts, but 4 bytes at any offset look like an address too
/// often.
fn look_for_addresses(programs: &Path) {
    /// Link address and largest size of the kernel (boot-info.md of uefi-elf-loader, section 4).
    const KERNEL: Range<u64> = 0xffff_ffff_8000_0000..0xffff_ffff_9000_0000;

    let listing = Command::new("objdump")
        .args(["-d", "-M", "intel"])
        .arg(programs)
        .output()
        .expect("objdump starts");
    assert!(listing.status.success(), "objdump failed");
    let listing = String::from_utf8(listing.stdout).expect("text");
    assert!(listing.contains("syscall"), "no instructions in the list");
    for line in listing.lines() {
        for (at, _) in line.match_indices("0x") {
            let digits = line[at + 2..]
                .split(|c: char| !c.is_ascii_hexdigit())
                .next();
            let number = u64::from_str_radix(digits.expect("a first part"), 16).expect("a number");
            let negative = line[..at].ends_with('-');
            let number = if negative {
                number.wrapping_neg()
            } else {
                number
            };
            assert!(
                !KERNEL.contains(&number),
                "an address of the kernel: {line}"
            );
        }
    }
}
