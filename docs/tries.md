# Tries

What the kernel tries at every start, and what came out. Each try prints one line that begins with `TRY`. The part before the bar is the same with KVM and without it, but for three acts named below.

Beside every program that is tried another one calculates with requests of its own, on the same way. Its result has to be right each time.

## On every way in, with `SWAPGS` and without it

| Tried | Came out |
|---|---|
| known values in all registers, the 256-bit registers, their control registers, the segment registers. Three such programs take turns for 20 ms, and are cut off about 20 times, also inside the kernel | every program finds its own values, and nothing of the kernel or of another program |
| flags set before the call: trap, direction, I/O level, nested task, alignment check, identification, and all at once | the program gets them back, but for the I/O level, which it cannot change, and the trap flag, which the kernel takes away after the exception |
| stack pointer 0, 8, not aligned, not canonical, or in a page of the kernel | the request is carried out, the stack pointer is the same afterwards, and the page of the kernel is unchanged |

That the kernel does not work with the flags of the program is only seen from the outside here: nothing goes wrong.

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

## Where the debug exception comes if the program has set the trap flag

| Way back | The exception comes |
|---|---|
| `SYSRET` | before the first instruction of the program |
| far `RET`, after a `POPFQ` that sets the flag | before the first instruction of the program |
| `IRETQ` | after the first instruction of the program |

Through the call gate the flag comes along into the kernel. The first exception is in front of the first instruction of the kernel, with the code segment of the kernel. The handler goes on at a second entry, which remembers the flag for the way back.

## Forbidden

83 acts, 49 with an instruction and 34 with an address, each once with `SWAPGS` and once without it.

| Tried | Came out |
|---|---|
| 27 privileged instructions: `HLT`, `CLI`, `STI`, ports, control and debug registers, model specific registers, tables of the CPU, `INVLPG`, `INVD`, `WBINVD`, `XSETBV`, `SWAPGS`, `SYSRET`, `RDPMC` | general protection fault |
| `SGDT`, `SIDT`, `SLDT`, `STR`, `SMSW` | general protection fault. Without `UMIP` they go through |
| `CLAC`, `STAC`, `WRGSBASE`, `SYSENTER`, `UD2` | invalid opcode |
| `IRETQ`, a far jump, `MOV DS`, `MOV SS` with a selector of the kernel | general protection fault that names the selector |
| `INT n` for a page fault, a debug exception, a breakpoint, the timer, a gate that does not exist | general protection fault that names the gate, not the exception |
| `INT1` | debug exception. This gate cannot be closed to programs |
| a division by 0, with ordinary and with vector registers | division error, vector exception |
| read, write, execute: address 0, code of the kernel, a page of another program, both also through the direct map, the pages between code and constants and around the stack | page fault with that address |
| write to the own code and constants, execute constants, data, stack, shared page | page fault with that address |
| push until the stack is full | page fault below the stack |

The program ends, the one beside it does not. The kernel prints which one it was.

QEMU without KVM lets a program execute `INVD` and `WBINVD`, and has no exceptions of the vector registers. Its source says the same: [cpu-rules.md](cpu-rules.md#without-kvm-what-qemu-does-differently). There the tries expect that the three go through.

Not tried: `VMMCALL`, which KVM answers before the kernel sees it.

## Found on the way

- Loading 0 into `gs` in the kernel set the base of the kernel to 0. The next entry with `SWAPGS` had no stack and ended in a double fault. Now the segment registers of a program are loaded between two `SWAPGS`.
- Setting the segment registers to 0 at a switch changed them for a program that was only cut off. They are kept for each program now.
- `UD2` as a request is far slower than the other ways with KVM, by a factor of about 50 to 100, and not without KVM. It fits what [cpu-rules.md](cpu-rules.md#in-a-virtual-machine-kvm-on-amd) says: KVM takes every invalid opcode itself. The page fault does not show this.
