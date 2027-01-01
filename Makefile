# SPDX-License-Identifier: GPL-2.0-or-later
.PHONY: check test boot measure measurements clean

# Runs that end in the report of an exception, each a feature of the kernel.
RUNS = page-fault main-overflow

# Everything except the boot.
check:
	./dev sh -c 'cargo fmt --check && \
	    cargo clippy --all-targets -- -D warnings && \
	    cargo build --lib --target x86_64-unknown-none && \
	    cargo test && \
	    cd programs && cargo fmt --check && \
	    cargo clippy --release --target-dir /work/build/target-programs -- -D warnings && \
	    cd ../kernel && cargo fmt --check && \
	    for run in "" $(RUNS) measure; do \
	        cargo clippy --target-dir /work/build/target-kernel --features "$$run" -- -D warnings && \
	        cargo build --release --target-dir /work/build/target-kernel --features "$$run" || exit 1; \
	    done'

test:
	./dev cargo test

# In QEMU with the loader of uefi-elf-loader. Needs /dev/kvm; tools/boot.sh tcg does not.
boot:
	tools/boot.sh kvm
	for run in $(RUNS); do tools/boot.sh kvm 256 $$run || exit 1; done

# Times instead of tries. The machine should have nothing else to do.
measure:
	tools/boot.sh kvm 256 measure

# Ten boots of that and one table over all of them, as in docs/measurements.md.
measurements:
	mkdir -p build
	for boot in 01 02 03 04 05 06 07 08 09 10; do \
	    tools/boot.sh kvm 256 measure > build/measure-$$boot.log || exit 1; \
	done
	tools/join.py build/measure-??.log

clean:
	rm -rf build
