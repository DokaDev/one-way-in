# syscall-entry

Research notes: programs that run outside the kernel, and the ways they get into it, x86_64.
All ways lead into the same kernel, with the same requests.

## Questions

- Which ways lead from a program into the kernel, and what does one call take on each of them, against an ordinary call?
- What does the CPU do by itself on each way, and what is left to the kernel? What goes wrong if a part of that is missing?
- What can still come between the first instruction of the kernel and the moment when its own stack is in use?
- A program hands over an address. How does the kernel find out whether the memory belongs to the program, and what does each way of finding out take?
- What if the memory changes between the check and the use?
- What does a program learn that it should not: registers, flags, memory that the kernel leaves behind?
- What does a program do that it must not, and is it the only one that ends?
- Do many small requests have to go in one by one?

Not looked at: more than one CPU, loading programs from a disk, what speculative execution gives away, several tasks in one program.

## Known before the start

From the notes of [uefi-elf-loader](https://github.com/DokaDev/uefi-elf-loader), [page-table-protection](https://github.com/DokaDev/page-table-protection) and [context-switching](https://github.com/DokaDev/context-switching):

- The loader enters the kernel in 64-bit mode with its own page tables. The lower half of the addresses is empty but for what the loader itself needs, and no page is open to programs.
- An access of a program needs the user bit in the entries of all levels, one of the kernel does not. Two bits of `CR4` turn round what the kernel may do with pages of a program.
- An exception that finds no usable stack ends in a double fault. The task state segment names stacks that the CPU changes to by itself.
- An interrupt can come after any instruction while interrupts are on. The trap flag makes it possible to try all these places one after the other.
- A task that gives up saves 6 registers and its stack pointer, one that is cut off all 15 and the flags. Giving up by a call takes 23 ns here, a tick of the timer 33 to 36 µs, most of it for leaving the virtual machine.

What was to be tried and how: [plan.md](docs/plan.md). The rules of the CPU: [cpu-rules.md](docs/cpu-rules.md).

Other kernels, read in their sources: [existing-kernels.md](docs/existing-kernels.md). Seven of the nine enter by `SYSCALL`. Linux, FreeBSD, Redox, SerenityOS and Zircon only compare an address with the bounds and let the copy fault, ToaruOS looks into the page tables first, seL4 takes no addresses.

## From trying

All tries run in one boot, with KVM and without: [tries.md](docs/tries.md).

- Six ways lead to the same requests: software interrupt, `SYSCALL` with `SYSRET` or with `IRETQ`, call gate, `UD2`, and a page fault at an address that was agreed on. All but the call gate also with `SWAPGS`.
- Over a request a program keeps the registers that an ordinary call keeps, its vector registers, segments and flags. The other registers hold nothing of the kernel. If the timer cuts it off it finds all of them as they were. A new program finds nothing of the ones before it.
- 89 acts that a program must not do, 255 interrupt numbers that are no way in. With KVM the program ends each time, but for two acts that do no harm: reading at an odd address with the alignment check flag set, and `VMMCALL`, which KVM answers before the kernel sees it. Without KVM `VMMCALL` ends it too, and three others go through. The program beside it goes on and calculates right.
- With `SYSCALL` the kernel has 2 to 5 instructions during which the stack pointer is still that of the program. An `NMI` was put before every instruction of the entries for requests, 248 places, but not in the function that carries them out. It needs a stack of its own. A handler that believes the saved code segment, whether `SWAPGS` was already done, is wrong at 2 places with `SYSCALL` and at up to 14 with the page fault.
- If the mask of `SYSCALL` leaves the trap flag on and the debug exception has no stack of its own, a program gets the CPU to write into the memory of the kernel.
- With 34 ranges of addresses, checking only the bounds protects the kernel and other programs as well as looking into the page tables. But the bytes before a missing page have been written when the request is refused.
- A length in shared memory that is read again after the check: 4096 bytes copied, 16 were checked. Reading it once is enough.
- A page that is taken from the program after the check: with the addresses of the program the copy faults, through the direct map nobody notices.
- If two programs give up the CPU inside a request and share one stack in the kernel, the first comes back with the registers of the second.
- An address that is not canonical for the way back: `SYSRET` faults in the program on this CPU by AMD, `IRETQ` and the far `RET` fault in the kernel, `IRETQ` with the base of the program in `gs` if the entry uses `SWAPGS`. QEMU without KVM raises all of them in the program.
- Mistakes were put in on purpose, one at a time. 129 of 134 in the code that looks at requests and addresses were noticed, 205 of 213 in the kernel (198 without KVM), 71 of 84 in the code that measures. What about the others: [mistakes.md](docs/mistakes.md).

## Measurements

KVM on an AMD CPU, one CPU of a virtual machine that runs in another one. Ten boots, all numbers and how they were taken: [measurements.md](docs/measurements.md).

| One request for nothing | ns |
|---|---|
| a call inside of the program, for comparison | 1.5 |
| `SYSCALL`, back by `SYSRET` | 24.5 |
| `SYSCALL`, back by `IRETQ` | 53 |
| call gate | 73 |
| software interrupt | 96 |
| page fault at an agreed address | 156 |
| `UD2`, leaves the virtual machine each time | 11000 |

| What | ns |
|---|---|
| entries with `SWAPGS` | 6 to 10 more |
| 32 requests in the shared page with one way in, each | 9 to 12 |
| look into the page tables before a copy, instead of the bounds only | 61 more in one page, 64 in two |
| a page is missing: page tables first | 50 |
| a page is missing: bounds only | 311 |
| `SMAP`, a copy of up to 16 KiB from the start of a page | 12 to 16 more |
| other page tables for the kernel | 200 more, with global pages of the kernel 115 to 127, and later each page is looked up again |
| from one program to another by a request | 305 to 431 |

- Many small requests do not have to go in one by one: the shared page is worth it from 2 on, with `SYSRET` mostly from 4.
- Bounds only is the faster check as long as fewer than about one in five addresses lead to a missing page, calculated for 8 bytes.
- What the kernel does in an entry besides changing the stack makes 5.4 ns of the 24.5.
- A request that copies 4 KiB with `rep movsb` takes 13 times as long if the destination begins 1, 8, 16, 24 or 31 bytes further in its page than the source, one with 64 bytes 1.8 times.

## Open

- What all this takes without a virtual machine.
- More than one CPU: another one can change memory and page tables between check and use at any time.
- `SYSRET` to an address that is not canonical on a CPU where the kernel gets the fault. The try is left out there.
- What process numbers (`PCID`) save if the kernel has page tables of its own. This CPU has none.
- Why the times of the entries for the software interrupt and the page fault jump by 7 to 11 ns with the same instructions.
- Why in every boot some rows are slower for a short time, other ones each time.
- An `NMI` at every place was not done for the entry of the timer, the common entry of the exceptions, the first way into a program and the second entry of the call gate.
- What a program can learn from times and from speculative execution.

## To repeat

Needs podman, make, python3 and the submodule: `git submodule update --init`. The first start of the container needs the network, `make boot` and the measurements need `/dev/kvm`. `make check` runs the tests and builds every run of the kernel, `make boot` starts all but the measurements in QEMU, `tools/boot.sh tcg` does it without KVM. `make measure` prints times instead of tries, one line for each row: [mod.rs](kernel/src/measure/mod.rs) says what is in it. `make measurements` makes ten boots of that and one table over all of them, on a machine that has nothing else to do. The mistakes are put in by `./dev tests/mistakes.py`, `tools/kernel_mistakes.py` and `tools/measuring_mistakes.py`.

GPL-2.0-or-later.
