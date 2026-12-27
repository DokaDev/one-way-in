# one-way-in

Research notes: programs that run outside the kernel, and the ways they get into it, x86_64.
All ways lead into the same kernel, with the same requests.

2026-12-27: started. Programs run outside the kernel, get into it on all ways, hand over addresses, and do what they must not. What came out so far: [tries.md](docs/tries.md). No measurements yet.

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

What is to be tried and how: [plan.md](docs/plan.md).

GPL-2.0-or-later.
