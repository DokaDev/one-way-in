# Plan

## Parts used

- The loader and the machine of [uefi-elf-loader](https://github.com/DokaDev/uefi-elf-loader), as a submodule.
- Start, segments, exceptions, timer and the switch "switch inside" of [context-switching](https://github.com/DokaDev/context-switching). Programs take turns in a plain ring. Whose turn it is, is not the question here.
- The page tables of the loader stay in use for the kernel. [page-table-protection](https://github.com/DokaDev/page-table-protection) knows no pages for programs. Each program gets a few tables of its own, at fixed addresses in the lower half: code, constants, data, one page shared with the kernel, stack, and gaps between them.
- The programs are part of the kernel image and are copied from there. They are built for themselves and share only the numbers of the requests with the kernel.

## Ways in

| Way | In | Out | The CPU changes the stack | The CPU turns interrupts off |
|---|---|---|---|---|
| software interrupt | `INT n` | `IRETQ` | yes | yes |
| fast call | `SYSCALL` | `SYSRET` | no | by a mask |
| fast call, slow way back | `SYSCALL` | `IRETQ` | no | by a mask |
| call gate | far `CALL` | far `RET` | yes | no |
| exception, invalid opcode | `UD2` | `IRETQ` | yes | yes |
| exception, page fault | an access to one agreed address that is never mapped | `IRETQ` | yes | yes |
| shared page | nothing, the kernel looks at the requests when it runs anyway | | | |

Each way exists twice, with `SWAPGS` and without it, but for the call gate: it leaves interrupts on, so one can come before the first instruction, with the code segment of the kernel and the base of the program.

`SYSENTER` is to be refused by an AMD CPU in 64-bit mode. That is tried, not used.

The same requests on all ways: nothing, a sum of six numbers, a buffer from the program, a buffer to the program, give up the CPU, end. One more says that the kernel is to look at the shared page now. It is refused inside the shared page.

What stays the same over a call is one rule for all ways: the registers that an ordinary call preserves are unchanged, the result is in one register, and all others hold nothing that comes from the kernel. The highest bit of the result marks an error, so a sum loses that bit.

## Addresses from a program

| Way to check | Before the copy | If a page is missing |
|---|---|---|
| look into the page tables | every page of the range | refused before the first byte |
| only compare with the bounds of the lower half | two comparisons | a page fault in the kernel, which goes on at a place named before |
| look into the page tables and copy through the direct map | every page | refused, and the pages of the program are never used by the kernel |
| no address at all | | the data is in registers or in the shared page |

A buffer has 1 byte to 64 KiB. The last page of the lower half is never given out. Pages of programs have 4 KiB, larger ones are refused.

With `SMAP` a use of such an address outside the copy is an exception. With `SMEP` the kernel cannot execute what belongs to a program.

## What is tried

A program that does what it must not is ended with a report that names it. Another program runs beside it and has to finish its work with the right result, and the kernel has to end by itself.

| Try | Expected |
|---|---|
| each privileged instruction, ports, `CR3`, the tables of the CPU, model specific registers | the exception named in [cpu-rules.md](cpu-rules.md#what-a-program-may-execute), mostly a general protection fault, for some an invalid opcode. Only this program ends |
| `VMMCALL` | without KVM an invalid opcode. With KVM no exception: the answer is an error of KVM, and the program goes on |
| read, write and execute: the kernel image, the direct map, address 0, the pages of another program | page fault with the user bit |
| write to its own code, execute its own data and its stack, run over its stack | page fault |
| `INT` with the number of a gate that is not for programs | general protection fault with that number, not the exception it names |
| request with an unknown number, all 64 bits of it | an error, the program goes on |
| all registers full of known values, on every way | the preserved ones unchanged, the others hold nothing of the kernel, vector registers included |
| flags set before the call: direction, alignment check, trap, nested task, I/O level | the kernel does not work with them, the program gets back only what it may change. Only `SYSCALL` can clear them all by its mask. The software interrupt leaves direction and alignment check, the call gate leaves all of them, so there the entry has to do it |
| the stack pointer is 0, not canonical, or in the kernel, and the program calls | the call works, nothing is written there |
| the call is the last instruction before the end of the lower half | `SYSRET` to an address that is not canonical. Only without KVM: some AMD CPUs malfunction when they execute code in that page ([cpu-rules.md](cpu-rules.md#sysret)). It cannot happen if the page is never given out |
| with KVM instead: the kernel puts such an address into the return address before `SYSRET` | on an AMD CPU the exception comes in the program and not in the kernel |
| address and length: in the kernel, over the end of the lower half, around 2^64, a gap in the middle, read-only, length 0, largest length | refused with an error, no byte outside changed, in all ways to check |
| the length lies in memory and another program changes it between check and use | with two reads the kernel copies more than it checked. With one read it does not |
| the page is taken away between check and use | page fault in the kernel, the call ends with an error |
| the kernel uses an address of the program by mistake | without `SMAP` nobody notices, with it an exception |
| a program ends inside a call, or is cut off inside one | the stack in the kernel is its own, the next one is not disturbed |
| two programs inside a call at the same time, with one stack for both | one returns into the call of the other |
| requests in the shared page, while a program changes every word of it at any time | the kernel never leaves the page and never loops for good |
| more requests announced than the page has places, or some taken back | none is carried out, the call ends with an error, the program goes on |

What goes wrong on purpose ends in the kernel's own report, with a limit in time. Only what comes out differently from what is expected counts as a failure.

## Between the first instruction and the own stack

After `SYSCALL` the kernel runs with the stack pointer of the program. Interrupts are off by the mask, but three things may still come: an exception of the kernel itself, a debug exception if the mask leaves the trap flag on, and an interrupt that cannot be turned off (`NMI`).

- If the program has set its stack pointer to an address in the kernel and the trap flag is not masked, the CPU writes the frame of the debug exception there. With the mask, or with a stack from the task state segment, it does not.
- `NMI`: with the debug exception on a stack of its own the kernel goes through its entry and its way out one instruction at a time. At a chosen place an `NMI` is to come, so that every place has its turn. Two ways, which have to agree:
  - The debug handler builds the frame of an `NMI` for this place and jumps to the `NMI` handler. That tries what the handler decides, not the CPU.
  - A real one. Sent from the debug handler it would come in that handler, because only an `NMI` holds back others. So a first one is sent, whose handler sends the second and goes back to the debug handler without `IRETQ`. The second one waits until the `IRETQ` of the debug handler, and comes at the chosen place.
- With `SWAPGS` the handler cannot tell from the saved code segment whether the exchange has happened yet. At how many places does a handler that believes the code segment have the wrong one? Four other ways to find the data of the kernel are in use elsewhere: the sign of the base, a value above the stack of the handler, the stack pointer of the handler, the address of the descriptor table. Counted at the same places, each should have it wrong at none.
- The `IRETQ` to the program can fail itself. The exception then comes in the kernel, with the code segment of the kernel and the base of the program. The kernel puts an address into the frame that is not canonical, and has to end only this program. QEMU without KVM raises this exception in the program ([cpu-rules.md](cpu-rules.md#without-kvm-what-qemu-does-differently)), so there the two runs differ.

## Checks

- Which range belongs to a program, and the requests in the shared page, are decided by code that touches no hardware. It also runs as an ordinary program, against a second, slow version, with every combination near the edges, and with a shared page that changes between any two reads.
- Every run with KVM and without it.
- Mistakes are put in on purpose, one at a time, to see whether the checks notice.

## Measurements

| What | How |
|---|---|
| one call | the request for nothing on every way, against an ordinary call in the program |
| what is in it | stack, saving registers, clearing registers, `SWAPGS`, each left out or added alone |
| buffers | 8 bytes to 64 KiB on every way to check, `SMAP` on and off |
| many requests | 1 to 32 in the shared page for each way in. A request with its answer takes 64 bytes, and there are 32 places |
| other page tables | the kernel not mapped while the program runs: two writes of `CR3`. The CPU used here has no process numbers (`PCID`), so every write removes the translations that are not global |
| from one program to another | give up the CPU, until the other one is back from its call |
| exceptions | a page fault that the kernel answers, until the program goes on |

In a virtual machine the software interrupt, `SYSCALL`, the call gate, their ways back and a page fault should not leave it. That is to be checked, not believed. Invalid opcodes, debug exceptions, alignment checks and the first `IRETQ` after an `NMI` do leave it, so `SYSENTER`, single steps and `NMI`s are tried but not measured. `UD2` has one row, to see that the check finds a way in that leaves the virtual machine each time.
