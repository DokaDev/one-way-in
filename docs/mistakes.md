# Mistakes on purpose

A single mistake is put into a copy of the code, the tests run, and the result says whether one of them fails. 2026-12-27.

## Requests, ranges, page tables, shared page

`./dev tests/mistakes.py`, or with a part of a name to run only some. The tests are those of `make check` that run outside the kernel.

| Part of `src/` | Mistakes | Noticed | No effect |
|---|---|---|---|
| numbers and layout of requests and answers | 25 | 25 | 0 |
| address and length from a program | 19 | 18 | 1 |
| looking into the page tables | 53 | 52 | 1 |
| shared page | 38 | 34 | 4 |
| all | 135 | 129 | 6 |

One of the 135 is the control, a change that is no mistake.

No effect, and no test failed:

| Mistake | Why nothing changes |
|---|---|
| the control: a change that is not a mistake | Put in to see that a change alone is not taken for one |
| room for one more page in the list of pieces | The pieces end with the length, not with the room |
| reads of the shared page not in order | This CPU keeps the order of reads by itself, and the compiler made the same instructions of both |
| writes to the shared page not in order | The same for writes |
| any number of places allowed | A check while building. All numbers in use are powers of two |
| places may lie outside the page | A check while building. All numbers in use fit |

- The two about the order would matter on a CPU that changes it, or with a compiler that does. No test here can show that.
- Two of the 129 do not build any more, because of the checks while building. That counts as noticed.
- Four mistakes in the shared page make the tests with a program that writes at the same time run for ever. They are stopped after 90 s of processor time, and the other groups of tests notice these four too.
- The page tables are noticed by one group of tests only, all 52 of them. Nothing else looks at them outside the kernel.

## Kernel

`tools/kernel_mistakes.py`, or with numbers or a part of a name to run only some; `tools/kernel_mistakes.py list` prints all. Each mistake gets a boot of its own with all tries, 675 in the first run and 688 now, and a second boot if only the limit in time or the program beside the tries notices it. 90 of the 205 boots that noticed something ended before the last try. The mistake with the stack of the double fault is booted with an overflow of the main stack instead. All with KVM. Without KVM not done yet.

| Part | Mistakes | Noticed | No effect | No try for it | Most often noticed first by |
|---|---|---|---|---|---|
| registers and arguments of a request | 16 | 16 | 0 | 0 | registers |
| interrupts and flags at the entries | 19 | 18 | 1 | 0 | `NMI` at every place |
| base of `gs` | 15 | 15 | 0 | 0 | `NMI` at every place |
| way back that fails | 4 | 3 | 0 | 1 | an exception in the kernel |
| the two exceptions as ways in | 8 | 7 | 1 | 0 | forbidden acts |
| what changes with the running program | 13 | 13 | 0 | 0 | registers |
| registers over the switch | 7 | 7 | 0 | 0 | several |
| entry of the timer | 12 | 12 | 0 | 0 | registers |
| a new program | 14 | 14 | 0 | 0 | a new program that looks for what is left |
| pages, protections of the CPU | 15 | 13 | 2 | 0 | forbidden acts |
| gates and segments | 45 | 44 | 1 | 0 | `INT` with every number |
| exceptions and their stacks | 24 | 22 | 0 | 2 | `NMI` at every place |
| addresses, lengths, the copy | 19 | 19 | 0 | 0 | buffers |
| the timer | 2 | 2 | 0 | 0 | the end of a turn, the limit |
| all | 213 | 205 | 5 | 3 | |

In the first run 199 were noticed. The other six were gaps in the tries, which are closed now:

| Mistake | Why no try noticed it |
|---|---|
| trap flag of the program lost in the call gate | The number of debug exceptions was printed, but not judged |
| programs have the base of the kernel in `gs` | The first program that loaded a segment took the wrong base away before anything looked at it |
| `r9` not cleared for a new program | The program that looks for what is left ran only after programs that had ended, never right after the timer had cut off another one. Then a second gap: the kernel uses `r9` last for the segment `fs` of the program that it leaves, and that was always 0 |
| `r11` not cleared for a new program | The first of these two. It is also noticed by the same program at the very start of the tries, which is new there too |
| alignment check counts for programs | No program read at an odd address with the flag set |
| last page of the lower half allowed | What was expected came from the same file as the mistake, and moved with it |

No effect. The boots show only that nothing noticed these five. The reasons come from reading the code and the rules of the CPU:

| Mistake | Why nothing changes |
|---|---|
| level for ports left out of the mask of `SYSCALL` | No program can change its level, so it is 0 before the call too |
| `#UD` does not look where it comes from | The kernel has no such instruction in what it executes |
| user bit in the highest table not taken away | The loader sets it nowhere. It is a second protection |
| user bit for the half of the kernel, in the highest table only | The tables below do not have it, and the CPU wants it at every level |
| task state segment open to programs | In 64-bit mode nothing that a program may execute uses it |

Could show, but no try looks there. This too is from reading:

| Mistake | What it would take |
|---|---|
| way back of the timer not written down | An interrupt between `SYSRET` to the end of the lower half and the exception there |
| machine check without a stack of its own | A machine check |
| an `NMI` ends the program that it comes in | An `NMI` outside of the walk. It would end the machine |

- 199 of the 205 were noticed with the tries of `8c61420`, the other six only after the tries had changed. Not all 213 were booted again with the last state of the tries. 25 were, the six above among them: 23 noticed, 2 without effect, as expected.
- The timer that is not set again is noticed by the limit of 45 s alone, in all four boots that are in the logs. Nothing says what is wrong.
- 11 are noticed only because the program that works beside each try ends in another way than it should. Each was booted twice for that, once more with the present tries. Both boots ended in the same way, after the same try. For two of them, the gates that are closed to programs, the code of the exception names the gate.
- Two are noticed by the check of an index in a list that is full, which was not made for them: the status of the debug exception not taken back, and any length allowed.
- With the table of allowed ports inside the task state segment a program ended the whole machine, through the port that is there for the end of the tries.
- `r9` and `r11` show only because of what this compiler leaves in them. Another one may leave 0.
