# Tries

What the kernel tries at every start, and what came out. Each try prints one line that begins with `TRY`. The part before the bar is the same with KVM and without it, but for what is named below.

Beside every program that is tried another one calculates with requests of its own, on the same way. Its result has to be right each time.

## On every way in, with `SWAPGS` and without it

| Tried | Came out |
|---|---|
| known values in all registers, the 256-bit registers, their control registers, the segment registers. Three such programs take turns for 20 ms, and are cut off about 20 times, also inside the kernel | after a request the registers that an ordinary call keeps, the vector registers and the segments are the program's own. The others are 0, the result, or what `SYSRET` needs. Cut off by the timer all are unchanged. Nothing of the kernel or of another program |
| flags set before the call: trap, direction, I/O level, nested task, alignment check, identification, and all at once | the program gets them back, but for the I/O level, which it cannot change, and the trap flag, which the kernel takes away after the exception. That comes exactly once, behind the request |
| stack pointer 0, 8, not aligned, not canonical, or in a page of the kernel | the request is carried out, the stack pointer is the same afterwards, and the page of the kernel is unchanged |

The kernel also looks at its own flags, where a request begins and at the start of the handlers of the timer and of the exceptions: direction, I/O level, nested task and alignment check are never set there.

Without a request:

| Tried | Came out |
|---|---|
| two programs that only count are cut off again and again, with known values in 13 registers and in `ds`, `es`, `fs` and `gs`. One of them has direction, nested task, alignment check and identification set | registers, segments and flags are unchanged |
| four programs that fill registers, vector registers, their memory and the buffer in the kernel, one after the other, then a new one that looks. The same for one that begins when the timer cuts off a program with values in 13 registers and these four segments | everything is 0 or as after a reset, also the buffer in the kernel |

## Requests in the shared page

3169 requests of 7 kinds, 200 rounds of 0 to 32 of them, looked at on every way in: every answer is right. Among them are unknown numbers, buffers, giving up the CPU in the middle of a round, and a look at the page from inside the page, which is refused.

## Addresses from a program

34 ranges, each read and written by the kernel, on each of the three ways to check: lengths 0, 1, 64 KiB, 64 KiB and 1, 2^63, 2^64 - 1; the kernel, the direct map, another program, both sides of the end of the lower half, not canonical, over 2^64, gaps, read-only pages. `SYSCALL` with `SYSRET`, without `SWAPGS`.

| Way to check | A range that belongs to the program | One that does not | A page is missing behind others |
|---|---|---|---|
| page tables, then the addresses of the program | right bytes, nothing else changed | refused with the right error, nothing changed | refused, nothing changed |
| bounds, then the addresses of the program | same | same | refused, **but the bytes before the missing page have been written** |
| page tables, then the direct map | same | same | refused, nothing changed |

- The program looks for changed bytes in its buffer area, the shared page and the lowest page of its stack.
- `STAC` and `CLAC` are around one instruction, `REP MOVSB`. It is also the only one of the kernel that may cause a page fault. If the page tables were looked at before, it should not cause one; whether it ever did was not counted.
- Three programs with buffers of 64 KiB cut each other off, also in the middle of a copy: every program gets its own bytes back.
- A program that is refused a read may have changed the buffer that the kernel keeps for it, with bounds only. No other program sees that.

## What changes between the check and the use

| Tried | Came out |
|---|---|
| the length of a buffer lies in the shared page, 16 bytes are checked, then another program writes 4096 there. The kernel reads the length once | 16 bytes copied |
| the same, and the kernel reads the length again for the copy | **4096 bytes copied** |
| the second page of a buffer is taken away after the check. The kernel uses the addresses of the program | "missing page", and the bytes before it have been written |
| the same, through the direct map | **nobody notices: the kernel writes to a page that is no longer the program's** |
| another program writes over the whole shared page while the kernel looks at it, in turns of 50 µs | the kernel always comes back, no answer that must not be. About 115,000 requests carried out with KVM and 15,000 to 22,000 without, and the kernel was cut off in the middle about 400 and 1,000 times |

- With one CPU and nobody who takes pages away the second pair cannot happen here by itself. The kernel takes the page away for the try. Through the direct map a page must not be given to anybody else while a request uses it.
- In the last row the page changes only when the timer comes at that moment. How often that was between two reads for the same request was not counted. The tests outside the kernel cover each of these places.

## Requests that the kernel must refuse

- On every way in 430 numbers that are no requests: each one that exists with one of the bits 3 to 63 set as well, and three others. All are refused.
- More requests announced in the shared page than it has places, or fewer than were announced before: the whole call is refused and nothing is carried out. With a right number the kernel goes on where it was.

## Programs that end inside the kernel

| Tried | Came out |
|---|---|
| a program ends by a request in the shared page, with others before and behind it | the next program with the same number is right |
| the time is over while the kernel copies for a program, 10 times | the same |
| two programs give up the CPU inside a request, each with a stack of its own in the kernel | each comes back to its own call |
| the same, and both have one stack | **the first one comes back with the registers of the second** |

## Mistakes of the kernel that the CPU stops

The kernel uses an address of a program outside of the copy, on every way in. The program has set the alignment check flag before, which would open `SMAP` if the kernel kept it.

| Tried | With `SMAP` and `SMEP` | Without |
|---|---|---|
| read 8 bytes | page fault | the kernel gets the bytes |
| call a function | page fault | it runs with the code segment of the kernel |

## A way back that fails

The kernel puts 2^47, the first address that is not canonical, into the frame just before it goes back to the program.

| Way back | The general protection fault comes |
|---|---|
| `SYSRET` | in the program. This is a CPU by AMD. Others raise it in the kernel ([cpu-rules.md](cpu-rules.md)), and there the kernel leaves this try out |
| `IRETQ`, far `RET` | in the kernel, at this instruction, with the code segment of the kernel and, with `SWAPGS`, the base of the program |

Only this program ends. The kernel knows the instruction by its address, and exchanges the base before it does anything else. QEMU without KVM does not look at the address: there all of them come in the program.

Without KVM a program also gets there by itself, with a `SYSCALL` in the last two bytes of the lower half. With KVM no program has that page, because some CPUs do not bear code in it.

## An `NMI` at every place

A breakpoint at the first instruction of the entry, then the trap flag, one instruction at a time, to the last one before the program. The function that carries out the request is left out. In front of each instruction an `NMI` comes, in two ways as in [plan.md](plan.md#between-the-first-instruction-and-the-own-stack): built by the debug handler, and a real one. The handler writes down where it came. Without `SWAPGS` / with it:

| Way | Places | On the stack pointer of the program | With flags of the program on | A handler that believes the code segment is wrong |
|---|---|---|---|---|
| `INT n` | 16 / 19 | 0 / 0 | 2 / 3 | - / 2 |
| `SYSCALL`, `SYSRET` | 21 / 23 | 3 / 5 | 0 / 0 | - / 2 |
| `SYSCALL`, `IRETQ` | 21 / 24 | 2 / 3 | 0 / 0 | - / 2 |
| call gate, far `RET` | 18 / - | 0 / - | 4 / - | - |
| `UD2` | 22 / 25 | 0 / 0 | 8 / 9 | - / 8 |
| page fault | 28 / 31 | 0 / 0 | 14 / 15 | - / 14 |

- Both ways came at each of the 248 places, and say the same. The places are the same with KVM and without it.
- The four forms with `SYSCALL` once more with the trap flag left on by the mask instead of the breakpoint: the same places.
- The flags are direction, I/O level, nested task and alignment check.
- The handler that believes the code segment is wrong before the first `SWAPGS` and after the last. `UD2` and the page fault have more such places, because these entries first look whether it is a request at all.
- The sign of the base, a value above the stack of the handler, its stack pointer, and the address of the descriptor table are wrong at none of the 122 places with `SWAPGS`. The sign only holds because no program can set its base here. With one CPU the last two only have to tell it from nothing.

Not gone through: the entry of the timer, the common entry of the exceptions, the first way into a program, the second entry of the call gate for a set trap flag.

The program calls with its trap flag set and its stack pointer in the kernel, by `SYSCALL`:

| Trap flag in the mask | Debug exception has a stack of its own | Memory of the kernel at that address |
|---|---|---|
| yes | no | not written |
| no | yes | not written |
| no | no | **the CPU writes the frame there, and the handler all it keeps on the stack** |

## Where the debug exception comes if the program has set the trap flag

| Way back | The exception comes |
|---|---|
| `SYSRET` | before the first instruction of the program |
| far `RET`, after a `POPFQ` that sets the flag | before the first instruction of the program |
| `IRETQ` | after the first instruction of the program |

Through the call gate the flag comes along into the kernel. The first exception is in front of the first instruction of the kernel, with the code segment of the kernel. The handler goes on at a second entry, which remembers the flag for the way back.

## Forbidden

89 acts, 55 with an instruction and 34 with an address, each once with `SWAPGS` and once without it.

| Tried | Came out |
|---|---|
| 27 privileged instructions: `HLT`, `CLI`, `STI`, ports, control and debug registers, model specific registers, tables of the CPU, `INVLPG`, `INVD`, `WBINVD`, `XSETBV`, `SWAPGS`, `SYSRET`, `RDPMC` | general protection fault |
| `SGDT`, `SIDT`, `SLDT`, `STR`, `SMSW` | general protection fault. Without `UMIP` they go through |
| `CLAC`, `STAC`, `WRGSBASE`, `SYSENTER`, `UD2` | invalid opcode |
| `IRETQ`, a far jump, `MOV DS`, `MOV SS` with a selector of the kernel | general protection fault that names the selector |
| `INT n` for a page fault, a debug exception, a breakpoint, the timer, a gate that does not exist | general protection fault that names the gate, not the exception |
| `INT n` with all 256 numbers, beside the 89 | one is the way in, the other 255 end like that |
| far `CALL` through the call gate, while the kernel has closed it because of `SWAPGS` | general protection fault that names the selector |
| a program whose way in is `UD2` or a page fault causes the same exception at another place, or the other one | the exception, not a request |
| `INT1` | debug exception. This gate cannot be closed to programs |
| a division by 0, with ordinary and with vector registers | division error, vector exception |
| read 4 bytes at an odd address with the alignment check flag set | goes through: the kernel does not let the flag count |
| read, write, execute: address 0, code of the kernel, a page of another program, both also through the direct map, the pages between code and constants and around the stack | page fault with that address |
| write to the own code and constants, execute constants, data, stack, shared page | page fault with that address |
| push until the stack is full | page fault below the stack |

The program ends, the one beside it does not. The kernel prints which one it was.

QEMU without KVM lets a program execute `INVD` and `WBINVD`, and has no exceptions of the vector registers. Its source says the same: [cpu-rules.md](cpu-rules.md#without-kvm-what-qemu-does-differently). There the tries expect that the three go through. With `VMMCALL` it is the other way round: KVM answers it before the kernel sees it, and the program goes on with -1 in `RAX`. Without KVM it is an invalid opcode.

## Found on the way

- Loading 0 into `gs` in the kernel set the base of the kernel to 0. The next entry with `SWAPGS` had no stack and ended in a double fault. Now the segment registers of a program are loaded between two `SWAPGS`.
- Setting the segment registers to 0 at a switch changed them for a program that was only cut off. They are kept for each program now.
- An `NMI`, a double fault or a machine check while a program runs would have ended the program as if it had caused it. Now it ends the machine.
- `UD2` as a request takes 11 µs with KVM, 70 times as long as the page fault and 450 times as long as `SYSCALL` ([measurements.md](measurements.md)). Without KVM it is not far slower than the others. It fits what [cpu-rules.md](cpu-rules.md#in-a-virtual-machine-kvm-on-amd) says: KVM takes every invalid opcode itself. The page fault does not show this.
- Two tries were only right if the timer came at a good moment. In one, a program had to be through within 20 ms beside others. In the other, a program could be cut off between writing the length and its request, and then the other one changed it too early. Seen without KVM on a busy machine, and the first one once with KVM. With 0.4 of a CPU and without KVM the first one failed 3 of 3 times. After the change it is right 3 of 3 times, and with KVM 2 of 2.
