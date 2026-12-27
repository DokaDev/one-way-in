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

`tools/kernel_mistakes.py`, or with numbers or a part of a name to run only some; `tools/kernel_mistakes.py list` prints all. Each mistake gets a boot of its own with all tries, 675 in the first run and 688 now (690 without KVM), and a second boot if only the limit in time or the program beside the tries notices it. With KVM 91 of the 205 boots that noticed something ended before the last try. The mistake with the stack of the double fault is booted with an overflow of the main stack instead. All 213 were booted with KVM and without, with the present tries.

| Part | Mistakes | Noticed | No effect | No try for it | Noticed without KVM | Most often noticed first by, with KVM |
|---|---|---|---|---|---|---|
| registers and arguments of a request | 16 | 16 | 0 | 0 | 16 | registers |
| interrupts and flags at the entries | 19 | 18 | 1 | 0 | 17 | `NMI` at every place |
| base of `gs` | 15 | 15 | 0 | 0 | 14 | `NMI` at every place |
| way back that fails | 4 | 3 | 0 | 1 | 0 | an exception in the kernel |
| the two exceptions as ways in | 8 | 7 | 1 | 0 | 7 | forbidden acts |
| what changes with the running program | 13 | 13 | 0 | 0 | 13 | registers |
| registers over the switch | 7 | 7 | 0 | 0 | 7 | several |
| entry of the timer | 12 | 12 | 0 | 0 | 12 | registers |
| a new program | 14 | 14 | 0 | 0 | 14 | a new program that looks for what is left |
| pages, protections of the CPU | 15 | 13 | 2 | 0 | 12 | forbidden acts |
| gates and segments | 45 | 44 | 1 | 0 | 43 | `INT` with every number |
| exceptions and their stacks | 24 | 22 | 0 | 2 | 22 | `NMI` at every place |
| addresses, lengths, the copy | 19 | 19 | 0 | 0 | 19 | buffers |
| the timer | 2 | 2 | 0 | 0 | 2 | the end of a turn, the limit |
| all | 213 | 205 | 5 | 3 | 198 | |

In the first run, with KVM, 199 were noticed. The other six were gaps in the tries, which are closed now:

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

Noticed with KVM only. What is noticed without KVM is noticed with it too. For these seven a run without KVM in which everything comes out right says nothing:

| Mistake | Without KVM |
|---|---|
| direction flag left out of the mask of `SYSCALL` | `SYSCALL` always clears it |
| alignment check counts for programs | An access at an odd address is not checked |
| `SYSRET` without the level in the selectors | `SYSRET` puts the level in by itself |
| way back that fails: no `SWAPGS`; way back not written down, for the interrupt, `SYSCALL` with `IRETQ` and the call gate | The exception comes in the program, not at the instruction of the kernel |

More on these in [cpu-rules.md](cpu-rules.md).

Could show, but no try looks there. This too is from reading:

| Mistake | What it would take |
|---|---|
| way back of the timer not written down | An interrupt between `SYSRET` to the end of the lower half and the exception there |
| machine check without a stack of its own | A machine check |
| an `NMI` ends the program that it comes in | An `NMI` outside of the walk. It would end the machine |

- Two are noticed by the limit in time alone, 45 s with KVM: the timer that is not set again, where nothing says what is wrong, and the user bit for code of the kernel. There the entry of the page fault lies in the same page as the code that got the bit, and so does what prints the name of a stack. The kernel may not execute either of them any more. The report of the double fault comes as far as the name of the stack and begins again, without end. In an earlier kernel what prints the name lay in another page, and the report came to its end after 0.1 s.
- 12 are noticed only because the program that works beside each try ends in another way than it should, 15 without KVM. Each was booted twice for that, and noticed both times. With KVM both boots ended in the same way, after the same try. For two of them, the gates that are closed to programs, the code of the exception names the gate.
- Two are noticed by the check of an index in a list that is full, which was not made for them: the status of the debug exception not taken back, and any length allowed.
- With the table of allowed ports inside the task state segment a program ended the whole machine, through the port that is there for the end of the tries.
- `r9` and `r11` show only because of what this compiler leaves in them. Another one may leave 0.

## Measuring

`tools/measuring_mistakes.py`, or with numbers or a part of a name to run only some; `tools/measuring_mistakes.py list` prints all. A mistake in code that measures gives a number that looks like any other. Each one was put in alone, and the part of the measurements that has it was booted with KVM, at 1bfd40d.

| Part of `kernel/src/measure/` | Mistakes | Noticed by the boot | Noticed by `tools/join.py` | Not noticed |
|---|---|---|---|---|
| one request, and what all parts use | 38 | 25 | 4 | 9 |
| what is in it | 12 | 8 | 2 | 2 |
| page faults | 6 | 6 | 0 | 0 |
| many requests | 5 | 2 | 1 | 2 |
| other page tables | 9 | 8 | 1 | 0 |
| from one program to another | 5 | 4 | 1 | 0 |
| bytes from a program | 9 | 9 | 0 | 0 |
| all | 84 | 62 | 9 | 13 |

- 61 of the 71 are noticed by one kind of check only. None of the checks in the boot needs to know how long a request takes. Among them: the same work timed in two ways, bits in the answers of the requests, how often something was done, registers that the entry leaves behind, whether the code has the instructions of its name, known times in, known median out.
- `tools/join.py` notices 9 because a row has another name or is missing, next to a boot without a mistake.
- Three are noticed only because the two ways do not agree: something leaves the virtual machine before each try, and two about where a time from one program to another begins and ends. Each was booted twice, with the same result.
- That the slowest of three passes is taken instead of the fastest was noticed only by chance, in 2 of 8 runs. Then a check was added that does not rest on time. With it the mistake was noticed in both runs; the other 83 were not run again with it.

Not noticed, and a number in the table would be wrong or could be:

| Mistake | What changes |
|---|---|
| no fence before reading the clock, behind it, or none of the two | Every single try gets shorter on this CPU, not only the empty one. 200 multiplications that wait for each other take 113 to 125 ns with the empty try taken away, instead of 131 to 134. In one go they take 119 to 123 ns with the fences and without |
| the compiler knows how often the work is done | The empty try gets shorter, and the loop of the comparison a little. The requests do not |
| the longest of three goes instead of the shortest | The times in one go get about 12 % longer, too little for the check that compares the two ways. The medians stay |
| every try longer than the median counts as "outside" | The column says how many tries something came into from outside. No check knows how many there should be |
| the loop of the comparison is empty | The first row, the one without a request, gets shorter |
| the difference for a part the other way round | The sign. Some parts really make no entry longer |
| parts that the kernel does not have in the sum of the parts | The sum in the notes on what an entry consists of |
| the page counts as faster when it is slower | The line that says from how many requests on the page is worth it. The rows themselves are right |

Not noticed, and nothing in the logs is different:

| Mistake | Why |
|---|---|
| the answers of the requests are not looked at in a try | Shows only if an answer is wrong too |
| no tries to warm up | A few slow ones among so many move neither the median nor the 99 % |
| the answers in the shared page are not read | The rows are not further apart than two boots |

For the ten boots of [measurements.md](measurements.md) all 1470 lines that the kernel makes from rows were calculated again from the rows, outside the kernel: differences, sums, from how many requests on the page is worth it. All are right. So the last three mistakes of the first table are not in these numbers.
