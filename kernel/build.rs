// SPDX-License-Identifier: GPL-2.0-or-later
//! Builds the programs, which are a crate of their own, so that nothing of the kernel can get into
//! them. The kernel takes the finished file.

use std::env;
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
}
