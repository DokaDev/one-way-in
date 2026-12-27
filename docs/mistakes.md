# Mistakes on purpose

A single mistake is put into a copy of the code, the tests run, and the result says whether one of them fails. 2026-12-27. The kernel and the programs follow later.

## Requests, ranges, page tables, shared page

`./dev tests/mistakes.py`, or with a part of a name to run only some. The tests are those of `make check` that run outside the kernel.

| Part of `src/` | Mistakes | Noticed | No effect |
|---|---|---|---|
| numbers and layout of requests and answers | 25 | 25 | 0 |
| address and length from a program | 19 | 18 | 1 |
| looking into the page tables | 53 | 52 | 1 |
| shared page | 38 | 34 | 4 |
| all | 135 | 129 | 6 |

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
