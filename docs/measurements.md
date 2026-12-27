# Measurements

`make measure` at commit 1bfd40d on 2026-12-27. 10 boots, 643 rows in each, with KVM on an AMD CPU. The kernel uses one CPU of a virtual machine, and that one runs in another virtual machine. Other programs there used about half of one of its 12 CPUs.

Times are ns for one time. Each cell is the middle one of the medians of the 10 boots, and in brackets the smallest and the largest of them if they differ. A median is over 500 to 5000 tries. Short work was done 4 to 100 times in a row and the time divided.

- What was done only once in a try has the two looks at the clock in it, 20 ns, and the clock moves in steps of 10. That is only the column "one alone".
- One boot alone misleads. About one of ten medians is at least 1.25 times that of the fastest boot in the same row, up to 2.3 times. It is not a slow boot: in every boot it is 46 to 80 other rows, often some in a row, and none is slow in more than 5 boots. So the middle one says more than the range. In nine of ten rows it is less than 5 % above the fastest, at most 19 %.
- What makes a row slow was not found. The logs have no time of day and no single tries, and the row that only computes is measured once in a boot. It was the same in all 10.
- Every row was found in a second way in the same boot: the same work in one go, without a look at the clock in between. If the two do not agree the row is measured again, three times at most. That happened 31 times in the 10 boots, and no row was left without agreement.
- The clock was compared with a timer. With KVM that comparison is allowed to be off by 1 in 200, so all times could be too long or too short by that.
- Which mistakes in the measuring code would be noticed: [mistakes.md](mistakes.md#measuring).

## One request

The request for nothing, as the kernel carries it out: the registers are saved or cleared, interrupts are on while it runs, the table of requests is used.

| Way | 100 in a row | the same with `SWAPGS` | one alone |
|---|---|---|---|
| a call inside of the program | 1.5 (1.5 to 2.4) |  |  |
| `SYSCALL`, back by `SYSRET` | 24.5 (24.3 to 39.0) | 30.4 (30.1 to 47.4) | 40.1 (40.1 to 70.1) |
| `SYSCALL`, back by `IRETQ` | 52.7 (52.3 to 68.9) | 62.6 (62.3 to 64.2) | 70.1 (70.1 to 90.1) |
| call gate | 72.5 (71.4 to 87.5) |  | 90.1 (80.1 to 100) |
| software interrupt | 96.4 (92.5 to 103) | 102 (101 to 105) | 110 (110 to 120) |
| page fault at an agreed address | 156 (153 to 166) | 163 (155 to 174) | 170 (160 to 190) |
| `UD2` |  |  | 11000 (10900 to 13800) |

- `SYSCALL` with `SYSRET` is about 4 times faster than the software interrupt, and 16 times slower than a call.
- 28 ns of the difference are only the way back: `IRETQ` instead of `SYSRET`, with the same way in.
- `UD2` leaves the virtual machine each time. An instruction that always does, `CPUID`, takes 8260 (8160 to 10900) alone. None of the others leaves it. The page fault at an address that was agreed on is an exception too, and stays inside.
- `SWAPGS` twice makes a request 6 to 10 ns longer. The entry that swaps also finds its stack through `gs`, the other one does not.
- The call gate has no entry that swaps.

## What is in it

Entries for `SYSCALL` and `SYSRET` that have one part more or less than others. "Alone" is the part added to an entry with nothing but the change of the stack. "Next to all others" is the entry of the kernel with and without it.

| Part | In the entry of the kernel | Alone | Next to all others |
|---|---|---|---|
| interrupts on for the request, and off again | yes | 1.9 (1.8 to 2.1) | 0.5 (0.2 to 0.6) |
| the arguments put in place, call, the kernel finds the request, return | yes | 3.4 (3.3 to 3.5) | 2.7 (2.3 to 3.2) |
| registers cleared on the way back | yes | 0.3 (0.1 to 0.3) | 0.2 (0.1 to 0.5) |
| `SWAPGS` twice | with `gs` swapped | 7.7 (7.4 to 7.7) | 2.2 (2.1 to 2.5) |
| all registers saved and loaded instead of cleared | no | 3.5 (2.8 to 3.6) | 2.2 (1.9 to 2.3) |
| a frame as an interrupt has it | no | 0.0 (-0.2 to 0.1) | 0.1 (-0.1 to 1.3) |
| the same, and back by `IRETQ` | for `SYSCALL` with `IRETQ` | 29.8 (29.5 to 31.6) | 28.7 (28.3 to 30.2) |

- With nothing but the change of the stack a request takes 19.0 ns, with all that the kernel does 24.5. The parts alone add up to 5.5 of these 5.4, next to all others to 3.5. The CPU does some of them at the same time as others.
- Clearing the registers that a program must not see takes less than half a ns.
- The part `SWAPGS` is shorter here than in the table above, where the stack is found through `gs` too.
- The software interrupt and the page fault have no such table. Their entries change between two speeds about 9 ns apart, also with the same parts, and that is more than most parts take.

## Many requests

Requests for nothing, each with a way in of its own, or written into a page that program and kernel share, with one way in for all of them. Time for one request.

|  | `SYSRET` | `IRETQ` | call gate | interrupt | page fault |
|---|---|---|---|---|---|
| each on its own | 24.5 (24.4 to 37.5) | 52.8 (52.3 to 69.3) | 72.9 (71.9 to 86.5) | 95.4 (91.8 to 97.7) | 156 (149 to 167) |
| 1 in the page | 43.3 (42.7 to 62.6) | 64.5 (63.9 to 86.7) | 86.0 (84.7 to 114) | 106 (104 to 108) | 167 (164 to 184) |
| 2 in the page | 26.2 (25.8 to 35.6) | 38.3 (37.8 to 50.3) | 47.9 (47.5 to 64.4) | 56.5 (55.2 to 66.0) | 87.5 (82.1 to 99.0) |
| 4 in the page | 16.6 (16.2 to 24.1) | 22.1 (21.4 to 33.7) | 31.3 (26.8 to 37.9) | 32.3 (32.0 to 39.0) | 47.9 (47.0 to 54.6) |
| 8 in the page | 12.0 (11.3 to 18.5) | 14.8 (14.0 to 19.4) | 17.6 (17.0 to 25.4) | 19.5 (18.8 to 20.1) | 27.5 (26.8 to 32.3) |
| 16 in the page | 9.4 (9.1 to 15.4) | 11.2 (10.4 to 17.1) | 12.7 (12.3 to 17.8) | 13.6 (13.0 to 17.6) | 17.2 (16.5 to 22.2) |
| 32 in the page | 8.8 (8.0 to 16.3) | 9.6 (8.8 to 13.9) | 9.9 (9.6 to 14.5) | 10.2 (9.8 to 15.2) | 12.4 (12.0 to 12.9) |

- The page is worth it from 2 requests on, for `SYSRET` from 2 in two boots and from 4 in eight.
- With 32 in the page the way in hardly matters any more: 9 to 12 ns for each.
- For a single request the page costs 11 to 19 ns more than the registers.
- A request for nothing is the best case for the page. The longer the work of a request, the less there is to save.

## Bytes from a program

One request by `SYSCALL` and `SYSRET` in which the kernel checks the address and copies the bytes to its own memory. The request for nothing takes 24.5 of that. "Bounds only" compares with the end of the lower half and lets the copy fault. "Page tables first" looks at every page before the first byte. "Through the kernel's own address" does the same, and then copies from where the kernel has the page itself. `SMAP` is on unless something else is said.

| Read from the program | bounds only | page tables first | through the kernel's own address |
|---|---|---|---|
| 8 bytes | 51.5 (50.9 to 68.5) | 113 (112 to 148) | 128 (127 to 130) |
| 64 bytes | 51.8 (51.0 to 83.4) | 113 (112 to 117) | 129 (128 to 201) |
| 512 bytes | 55.1 (54.9 to 76.4) | 117 (116 to 168) | 135 (135 to 170) |
| 4 KiB | 81.4 (80.8 to 146) | 143 (142 to 236) | 162 (160 to 263) |
| 8 KiB | 110 (110 to 184) | 179 (175 to 240) | 213 (212 to 313) |
| 16 KiB | 187 (183 to 343) | 265 (260 to 398) | 319 (316 to 501) |
| 64 KiB | 1010 (1000 to 1050) | 1120 (1110 to 1240) | 1260 (1250 to 1650) |

| Read across the border of a page | bounds only | page tables first | through the kernel's own address |
|---|---|---|---|
| 8 bytes | 83.2 (82.9 to 84.8) | 147 (146 to 184) | 214 (211 to 216) |
| 64 bytes | 51.5 (51.0 to 68.1) | 115 (114 to 166) | 146 (145 to 199) |
| 4 KiB | 80.8 (80.1 to 135) | 145 (145 to 240) | 182 (182 to 237) |

| `SMAP` off, start of a page | bounds only | page tables first | through the kernel's own address |
|---|---|---|---|
| 8 bytes | 37.3 (36.9 to 59.0) | 99.2 (98.1 to 138) | 128 (127 to 173) |
| 4 KiB | 68.2 (67.6 to 110) | 130 (128 to 163) | 160 (160 to 162) |

| 8 bytes, the page is missing | bounds only | page tables first | through the kernel's own address |
|---|---|---|---|
| `SMAP` on | 311 (308 to 327) | 50.1 (49.8 to 50.4) | 50.1 (49.8 to 50.2) |
| `SMAP` off | 294 (291 to 318) | 50.2 (49.8 to 66.8) | 49.8 (49.3 to 68.4) |

- Looking into the page tables first takes about 61 ns more than comparing with the bounds, with the copy through the kernel's own address 76 to 80. That is for one page, for 8 bytes as for 4 KiB.
- For a page that is missing it is the other way round: 311 instead of 50. Only with the bounds alone there is a page fault then. Calculated from these numbers, the bounds are the faster way for 8 bytes as long as less than about one in five addresses is wrong.
- `SMAP` costs 12 to 16 ns for each copy, for `STAC` and `CLAC`. Copying through the kernel's own address needs neither and takes the same with and without it.
- Bytes to a program take the same as bytes from it, within 9 %. Only 8 to 32 bytes across a border are faster to a program, by 17 to 40 %. The kernel's memory begins at the start of a page and the program's does not, see below.
- From 16 to 32 KiB the time is about three times as long, not twice. The cause was not looked for.

### Where the copy begins

The same request with the bounds only. One of the two places is at the start of a page, and the destination begins further in its page than the source:

| Destination further in its page than the source by | 64 bytes | 4096 bytes |
|---|---|---|
| 0 | 52.6 (51.3 to 72.0) | 81.1 (79.5 to 126) |
| 1 | 95.8 (95.2 to 97.0) | 1090 (1080 to 1950) |
| 8 | 96.7 (95.2 to 97.7) | 1040 (1030 to 1050) |
| 16 | 96.4 (95.8 to 97.7) | 1040 (1030 to 1530) |
| 24 | 96.7 (95.8 to 98.9) | 1090 (1090 to 1100) |
| 31 | 98.0 (95.8 to 116) | 1070 (1060 to 1620) |
| 32 | 52.3 (52.0 to 74.5) | 81.4 (81.4 to 82.6) |
| 64 | 52.3 (52.0 to 53.2) | 80.8 (80.1 to 123) |
| 2048 | 52.0 (52.0 to 70.7) | 80.8 (80.1 to 131) |

- With 1 to 31 bytes further 4096 bytes take about 13 times as long. From 32 on they take the same as with none. Seen in `rep movsb`, no other way to copy was tried. All buffers of the kernel begin at the start of a page, so that it does not depend on chance.

## Page faults

| What | ns |
|---|---|
| a program: a software interrupt and back, for comparison | 88.2 (87.4 to 89.7) |
| a program: the page is missing in the lowest table | 150 (149 to 153) |
| a program: it is missing in the highest table | 122 (120 to 131) |
| a program: the page is there, but not for programs | 151 (150 to 167) |
| the kernel: copy of 1 byte, no fault | 19.1 (19.0 to 21.4) |
| the kernel: one access, and a handler that only skips it | 154 (152 to 154) |
| the kernel: a fault in the copy, and a handler that only leaves the copy | 246 (244 to 252) |
| the kernel: the same with the handler of the kernel | 260 (259 to 284) |

- The CPU stops at the first table where something is missing. If that is the highest one it takes 28 ns less than at the lowest.
- A fault of the kernel in a copy takes about 90 ns more than one of a single access: 246 against 154. The interrupted `rep movsb` is in that.

## Other page tables

The kernel and the program with tables of their own: `CR3` is written on the way in and on the way out. Then the program reads one word from each of some pages. "Kernel global": the pages of the kernel stay in the TLB. This CPU has no process numbers (`PCID`).

| Pages read afterwards | `SYSRET`, same tables | other tables | other, kernel global | interrupt, same tables | other tables | other, kernel global |
|---|---|---|---|---|---|---|
| 0 | 26.4 (25.1 to 40.3) | 235 (230 to 258) | 142 (141 to 161) | 88.3 (80.0 to 101) | 284 (278 to 308) | 216 (210 to 242) |
| 1 | 27.1 (25.8 to 29.9) | 264 (252 to 277) | 160 (153 to 174) | 91.6 (89.0 to 103) | 312 (297 to 324) | 227 (222 to 262) |
| 8 | 29.7 (29.4 to 49.1) | 266 (258 to 293) | 167 (164 to 176) | 94.0 (93.2 to 103) | 324 (307 to 343) | 246 (240 to 273) |
| 64 | 57.1 (56.1 to 88.1) | 352 (335 to 402) | 245 (238 to 286) | 125 (119 to 153) | 399 (385 to 445) | 319 (314 to 364) |
| 512 | 340 (333 to 464) | 1030 (946 to 1280) | 850 (843 to 1060) | 408 (401 to 487) | 1010 (994 to 1210) | 923 (916 to 1220) |

- Two writes of `CR3` make a request about 200 ns longer, with global pages of the kernel 115 to 127. `SYSRET` is then 5 to 9 times slower than with the same tables.
- Every page that the program uses afterwards has to be looked up again: with 512 pages that is another 390 to 480 ns.
- Whether the rows with 512 pages and other tables leave the virtual machine cannot be told from their times.

## From one program to another

A request to give up the CPU, until the next program is back from its own request.

| Way | back to the same program | 2 programs in turn | 4 programs in turn |
|---|---|---|---|
| `SYSCALL`, back by `SYSRET` | 31.3 (30.9 to 33.4) | 305 (297 to 324) | 313 (303 to 345) |
| `SYSCALL`, back by `IRETQ` | 58.8 (58.4 to 72.4) | 325 (323 to 342) | 331 (326 to 347) |
| call gate | 75.6 (71.2 to 97.2) | 356 (339 to 401) | 350 (342 to 414) |
| software interrupt | 98.8 (87.2 to 114) | 358 (354 to 438) | 362 (358 to 449) |
| page fault at an agreed address | 150 (148 to 176) | 431 (427 to 455) | 438 (429 to 497) |

- The other program has other tables, so `CR3` is written once. That and the switch take 260 to 280 ns, and the way in matters less than in the first table.
