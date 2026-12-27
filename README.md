# one-way-in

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

From the notes of [first-light](https://github.com/DokaDev/first-light), [fault-on-purpose](https://github.com/DokaDev/fault-on-purpose) and [whose-turn-is-it](https://github.com/DokaDev/whose-turn-is-it):

- The loader enters the kernel in 64-bit mode with its own page tables. The lower half of the addresses is empty but for what the loader itself needs, and no page is open to programs.
- An access of a program needs the user bit in the entries of all levels, one of the kernel does not. Two bits of `CR4` turn round what the kernel may do with pages of a program.
- An exception that finds no usable stack ends in a double fault. The task state segment names stacks that the CPU changes to by itself.
- An interrupt can come after any instruction while interrupts are on. The trap flag makes it possible to try all these places one after the other.
- A task that gives up saves 6 registers and its stack pointer, one that is cut off all 15 and the flags. A switch by a call takes 23 ns here, a tick of the timer 33 to 36 µs, most of it for leaving the virtual machine.

What was to be tried and how: [plan.md](docs/plan.md). The rules of the CPU: [cpu-rules.md](docs/cpu-rules.md).

Other kernels, read in their sources: [existing-kernels.md](docs/existing-kernels.md). Seven of the nine enter by `SYSCALL`. Linux, FreeBSD, Redox, SerenityOS and Zircon only compare an address with the bounds and let the copy fault, ToaruOS looks into the page tables first, seL4 takes no addresses.

## From trying

All tries run in one boot, with KVM and without: [tries.md](docs/tries.md).

- Six ways lead to the same requests: software interrupt, `SYSCALL` with `SYSRET` or with `IRETQ`, call gate, `UD2`, and a page fault at an address that was agreed on. All but the call gate also with `SWAPGS`.
- On every one a program finds its registers, vector registers, segments and flags as they were, also when it is cut off inside the kernel. A new program finds nothing of the ones before it.
- 89 acts that a program must not do, 255 interrupt numbers that are no way in: the program that does it ends, the one beside it goes on and calculates right. Two of them go through and do no harm: reading at an odd address with the alignment check flag set, and `VMMCALL`, which KVM answers before the kernel sees it.
- With `SYSCALL` the kernel has 2 to 5 instructions during which the stack pointer is still that of the program. An `NMI` was put before every single instruction of the entries, 248 places. It needs a stack of its own. A handler that believes the saved code segment, whether `SWAPGS` was already done, is wrong at 2 places with `SYSCALL` and at up to 14 with the page fault.
- If the mask of `SYSCALL` leaves the trap flag on and the debug exception has no stack of its own, a program gets the CPU to write into the memory of the kernel.
- Checking only the bounds of an address is enough to protect the kernel, but the bytes before a missing page have been written when the request is refused.
- A length in shared memory that is read again after the check: 4096 bytes copied, 16 were checked. Reading it once is enough.
- A page that is taken from the program after the check: with the addresses of the program the copy faults, through the direct map nobody notices.
- If two programs give up the CPU inside a request and share one stack in the kernel, the first comes back with the registers of the second.
- An address that is not canonical for the way back: `SYSRET` faults in the program on this CPU by AMD, `IRETQ` and the far `RET` fault in the kernel, with the base of the program in `gs`.
- Mistakes were put in on purpose, one at a time. 129 of 135 in the code that looks at requests and addresses were noticed, 205 of 213 in the kernel. What about the others: [mistakes.md](docs/mistakes.md).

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
| `SWAPGS` on the way in and out | 6 to 10 more |
| 32 requests in the shared page with one way in, each | 9 to 12 |
| look into the page tables before a copy, instead of the bounds only | 61 more, for one page |
| a page is missing: page tables first | 50 |
| a page is missing: bounds only | 311 |
| `SMAP` | 12 to 16 more for each copy |
| other page tables for the kernel | 200 more, with global pages of the kernel 115 to 127 |
| from one program to another by a request | 305 to 431 |

- Many small requests do not have to go in one by one: the shared page is worth it from 2 on, with `SYSRET` mostly from 4.
- Bounds only is the faster check as long as fewer than about one in five addresses is wrong, calculated for 8 bytes.
- The parts of an entry overlap: alone they add up to 5.5 ns, in the whole entry to 3.5.
- A copy with `rep movsb` takes 13 times as long if the destination begins 1 to 31 bytes further in its page than the source.

## Open

- What all this takes without a virtual machine.
- More than one CPU: another one can change memory and page tables between check and use at any time.
- `SYSRET` to an address that is not canonical on a CPU where the kernel gets the fault. The try is left out there.
- What process numbers (`PCID`) save if the kernel has page tables of its own. This CPU has none.
- Why the entries for the software interrupt and the page fault change between two speeds about 9 ns apart.
- Why in every boot some rows are slower for a short time, other ones each time.
- An `NMI` at every place was not done for the entry of the timer and the common entry of the exceptions.
- What a program can learn from times and from speculative execution.

## To repeat

Needs podman and make, and the submodule: `git submodule update --init`. `make check` runs the tests and builds every run of the kernel, `make boot` starts them in QEMU, `tools/boot.sh tcg` does it without KVM. `make measure` prints times instead of tries, one line for each row: [mod.rs](kernel/src/measure/mod.rs) says what is in it. `tools/join.py` puts the logs of several boots together. `tests/mistakes.py`, `tools/kernel_mistakes.py` and `tools/measuring_mistakes.py` put in the mistakes.

GPL-2.0-or-later.
