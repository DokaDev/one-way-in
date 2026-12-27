# CPU rules: x86_64, 64-bit mode, one CPU, from a program into the kernel and back

Sources, retrieved 2026-12-26 and 2026-12-27. Nothing here was tried on a machine.

| Short | Source |
|---|---|
| AMD 1 | [AMD64 Architecture Programmer's Manual, volume 1](https://docs.amd.com/api/khub/documents/OdDzCKsU4uf~KbI1htdPvA/content), 24592, revision 3.25, May 2026 |
| AMD 2 | [volume 2](https://docs.amd.com/api/khub/documents/LNBl5evreogi0r25VIFF2g/content), 24593, revision 3.46, October 2026 |
| AMD 3 | [volume 3](https://docs.amd.com/api/khub/documents/BqEoC2FadIAgbrUdEzDJIg/content), 24594, revision 3.39, October 2026 |
| Intel 1 | [Software Developer's Manual, volume 1](https://cdrdv2.intel.com/v1/dl/getContent/671436), 253665, revision 093, September 2026 |
| Intel 2 | [volume 2](https://cdrdv2.intel.com/v1/dl/getContent/671110), 325383, revision 093, September 2026 |
| Intel 3A | [volume 3A](https://cdrdv2.intel.com/v1/dl/getContent/671190), 253668, revision 093, September 2026 |
| Intel 3B | [volume 3B](https://cdrdv2.intel.com/v1/dl/getContent/671427), 253669, revision 093, September 2026 |
| Linux, KVM | [Linux](https://github.com/torvalds/linux/tree/a79543c10b2022bbe6bc557a4c2f945f3b959e9e), KVM in arch/x86/kvm, commit of 2026-12-24 |
| QEMU | [QEMU 10.0.13](https://github.com/qemu/qemu/tree/98f88efe8f07067667b8d9b1a5ce9551d34036c1), without KVM |

`§` is a section number, a name in capitals after a volume is the page of that instruction. Lines starting with "Conclusion:" are not statements of a source.

Not repeated here:

- [whose-turn-is-it](https://github.com/DokaDev/whose-turn-is-it/blob/main/docs/cpu-rules.md): frame of an interrupt, IST, interrupts on and off, trap flag, x2APIC, what a call preserves, vector registers, base of FS and GS.
- [fault-on-purpose](https://github.com/DokaDev/fault-on-purpose/blob/main/docs/cpu-rules.md): entries of the page tables, page fault and its error code, non-canonical addresses, removing old translations.

## Segments

`SYSCALL` and `SYSRET` compute their selectors from two fields of the register `STAR`. That fixes the order in the GDT. AMD 2 §6.1.1; AMD 3 SYSCALL, SYSRET; Intel 2 SYSCALL, SYSRET; Intel 3A §6.8.8.

| Entry | Selector | Used by |
|---|---|---|
| kernel code, 64-bit | K = `STAR`[47:32] | `SYSCALL`: CS |
| kernel data | K + 8 | `SYSCALL`: SS |
| code for programs, 32-bit, or unused | U = `STAR`[63:48] | `SYSRET` with 32-bit operand size: CS |
| data for programs | U + 8 | `SYSRET`: SS |
| code for programs, 64-bit | U + 16 | `SYSRET` with 64-bit operand size: CS |

- `STAR`[31:0] is an address for a CPU that is not in long mode. It is not used here.
- U has to contain the RPL 3, K the RPL 0. AMD 2 §6.1.1 asks for both. `SYSRET` on AMD forces the RPL of CS to 3, but not the one of SS (AMD 3 SYSRET). Intel forces both (Intel 2 SYSRET).
- K + 8 = U is possible when the 32-bit entry is not needed: then the kernel data entry stands at U. Conclusion: the selector U itself is never loaded as long as nobody uses the 32-bit `SYSRET`.
- Neither instruction reads the GDT. The hidden parts get fixed values, and the entries have to agree with them. Nobody checks that. AMD 3 SYSCALL, SYSRET; Intel 3A §6.8.8.
- The entries are read by `IRETQ`, far `RET` and interrupt delivery. If they are missing or wrong, `SYSRET` works and the first `IRETQ` faults. (Conclusion.)

What counts in an entry in 64-bit mode, AMD 2 §4.8.1, §4.8.2, §4.5.3; Intel 3A §3.4.5:

| | Counts | Ignored |
|---|---|---|
| code | P, DPL, conforming, L = 1, D = 0 | base, limit, readable |
| data in DS, ES, SS | P, and on loading: type and DPL | base, limit; the DPL plays no part in an access |

The CPU sets the accessed bit in an entry when it loads it (Intel 3A §3.4.5.1, AMD 2 §4.7.2, §4.7.3). Conclusion: with the bit already set, the GDT can lie in a page that is read-only.

SS after each way:

| Way | SS selector | Hidden part | Source |
|---|---|---|---|
| interrupt, exception, `INT n` from CPL 3 | null, RPL 0 | | AMD 2 §8.9.3; Intel 3A §7.14.4 |
| far `CALL` through a gate from CPL 3 | null, RPL 0 | | AMD 2 §4.11.2; Intel 3A §6.8.5.1 |
| `SYSCALL` | K + 8 | fixed: base 0, limit 4 GiB, writable, DPL 0 | AMD 3, Intel 2 SYSCALL |
| `IRETQ`, far `RET` to CPL 3 | from the stack | from the GDT, checked | below |
| `SYSRET`, Intel | (U + 8) with RPL 3 | fixed: base 0, limit 4 GiB, writable, DPL 3 | Intel 2 SYSRET |
| `SYSRET`, AMD | U + 8 as it stands in `STAR` | **not changed** | AMD 3 SYSRET |

- AMD: if SS was null before `SYSRET`, the program runs with a selector that looks right and a hidden part that is not usable. Linux loads SS again at a task switch for that reason: [process_64.c L678-L704](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kernel/process_64.c#L678-L704), set for every AMD CPU in [amd.c L1153-L1155](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kernel/cpu/amd.c#L1153-L1155).
- Conclusion: a kernel here meets that case when a task was entered by `INT n` or an interrupt, and another one leaves with `SYSRET` after a switch. In 64-bit mode nothing looks at the hidden part of SS, so a 64-bit program does not notice. An interrupt pushes the selector only.

### Task state segment

AMD 2 §12.2.5, figure 12-8; Intel 3A §10.7.

| Offset | |
|---|---|
| 04h, 0Ch, 14h | RSP0, RSP1, RSP2 |
| 24h to 5Ch | IST1 to IST7 |
| 66h, 16 bits | offset of the I/O map |

- RSP0 is loaded at every entry from CPL 3 through an interrupt, trap or call gate, unless the interrupt or trap gate names an IST. It is read from memory each time: writing it is enough, `LTR` is not needed again. (Conclusion. FreeBSD does it with a plain store at every task switch: [cpu_switch.S L193-L198](https://github.com/freebsd/freebsd-src/blob/cf678cafceedbc4029c506edec5c6f793ea26655/sys/amd64/amd64/cpu_switch.S#L193-L198).)
- `SYSCALL` does not look at it.
- The fields of 8 bytes are not aligned: RSP0 lies at 4 modulo 8.
- `LTR` sets the type of the entry to "busy". The entry has 16 bytes, also with a base in the upper half. AMD 2 §4.8.3; AMD 3 LTR.

I/O map, AMD 2 §12.2.4; Intel 1 §20.5.2:

- It is looked at when CPL > IOPL. One bit for each port, 0 = allowed. Two bytes are read for each access, so a byte FFh has to follow the last one within the limit.
- If its offset is not below the limit of the TSS, there is no map, and every port instruction with CPL > IOPL gives `#GP`. With a limit of 67h an offset of 68h does that.
- Conclusion: offset 0, as in a TSS filled with zeros, is a map. It begins with the reserved field at 0 and then RSP0: ports are then open or closed according to the bits of a stack address.

## `INT n` and exceptions from a program

The frame, IST and IF: [whose-turn-is-it](https://github.com/DokaDev/whose-turn-is-it/blob/main/docs/cpu-rules.md#interrupt-entry). In addition, AMD 2 §8.7.4, §8.9.3; AMD 3 INT; Intel 2 INT n; Intel 3A §7.12.1.2:

| Case | Result |
|---|---|
| `INT n`, `INT3` with CPL > DPL of the gate | `#GP`, error code n × 8 + 2 |
| entry n behind the limit of the IDT, or not an interrupt or trap gate | `#GP`, error code n × 8 + 2 |
| gate not present | `#NP`, error code n × 8 + 2 |
| interrupt from outside, exception, NMI | the DPL is not looked at |

- The error code is the number in bits 15:3, bit 1 for "IDT", and bit 0 ("came from outside") is 0. For the page fault gate, 14 × 8 + 2 = 72h.
- The saved RIP of that `#GP` points at the `INT` instruction. After an `INT n` that works it points behind it.
- An exception that a program causes with `INT 14` through an open gate would come without an error code, and the handler would read a wrong frame. The DPL 0 of the gates prevents it. (Conclusion.)
- `INT1` (F1h) is not subject to the DPL check (Intel 2 INT n; Intel 3A §7.12.1.2). Conclusion: any program can cause a `#DB` with it, also when the gate has DPL 0.
- TF, NT, RF and VM are cleared after RFLAGS was pushed. IF only by an interrupt gate.
- **AC, DF and IOPL keep the values of the program.** AMD 3 INT and Intel 2 INT n name no others. The kernel has to clear DF itself, and AC if it relies on `SMAP`.
- DS, ES, FS, GS and all general registers keep the values of the program.

QEMU: checks [L950-L972](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L950-L972), stack [L1009-L1021](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1009-L1021), flags [L1038-L1042](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1038-L1042), SS [L1044-L1047](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1044-L1047). No difference found.

## `IRETQ` to a program

AMD 2 §8.9.5, AMD 3 IRET; Intel 3A §7.14.3, Intel 2 IRET.

| Checked, in the kernel, before anything of the program is in use | Otherwise |
|---|---|
| NT = 0 | `#GP(0)` |
| CS not null, RPL ≥ CPL, code, present, L and D not both 1, DPL = RPL if not conforming | `#GP`, `#NP` with the selector |
| SS: writable data, present, RPL and DPL equal to the RPL of CS | `#GP`, `#SS` with the selector |
| SS null: only for a target in 64-bit mode with CPL below 3 | `#GP(0)` |
| RIP canonical | `#GP(0)` |

RSP is not on the list. A non-canonical one faults when the program uses it (`#SS`, conclusion).

Flags, with CPL 0 before:

| Flag | |
|---|---|
| CF, PF, AF, ZF, SF, TF, DF, OF, NT, AC, ID | from the frame |
| IF | from the frame (CPL ≤ IOPL is always true at CPL 0) |
| IOPL | from the frame |
| RF | from the frame. Intel 2 IRET; AMD 2 §3.1.6. The pseudocode in AMD 3 IRET has the remark "RF cleared", the table on the same page does not |
| VM | not in 64-bit mode |

- Nothing is filtered: what the frame holds in IOPL, IF and NT, the program gets. Conclusion: if a program can influence the saved RFLAGS (a frame changed by a request, a frame for a new program), the kernel has to force IF = 1, IOPL = 0, NT = 0.
- With TF in the frame the `#DB` comes after the first instruction of the program.
- ES, DS, FS, GS: a selector whose entry has a DPL below the new CPL is set to null (data and non-conforming code). Conclusion: a kernel data selector left in DS is gone after the first return; null in all four from the start costs nothing in 64-bit mode.
- Whether the base of FS and GS stays when the selector is set to null is not said there. QEMU leaves FS and GS alone if the selector is null already, with a remark that the behaviour of a real CPU was not known: [seg_helper.c L1978-L2002](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1978-L2002).
- NMI: after the end of `IRETQ` they are let in again, on Intel also if it faults (see [whose-turn-is-it](https://github.com/DokaDev/whose-turn-is-it/blob/main/docs/cpu-rules.md#interrupt-entry)).

QEMU does not check RIP: [seg_helper.c L2187](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L2187). A non-canonical one faults at the first fetch, in the program, and not in the kernel as the manuals say.

## `SYSCALL`

AMD 3 SYSCALL; Intel 2 SYSCALL; AMD 2 §6.1.1; Intel 3A §6.8.8.

| | |
|---|---|
| switched on | `EFER` (C0000080h) bit 0, SCE; CPUID 80000001h EDX bit 11 |
| RCX | address of the next instruction |
| R11 | RFLAGS; AMD: with RF = 0 |
| RIP | `LSTAR` (C0000082h) |
| RFLAGS | every bit that is 1 in `SFMASK` (C0000084h) becomes 0; AMD: RF as well |
| CS, SS | from `STAR`, table above; CPL 0 |
| not touched | RSP, all other registers, base of GS, memory |
| `#UD` | SCE = 0, `LOCK` prefix |

- The CPL is not checked: in the kernel it works as well, and then RCX, R11 and the flags are gone. (Conclusion.)
- `WRMSR` of a non-canonical `LSTAR` gives `#GP` (AMD 2 §6.1.1).
- `CSTAR` (C0000083h) is for programs in compatibility mode, on AMD only. On Intel `SYSCALL` outside 64-bit mode gives `#UD`. If the GDT has no 32-bit code entry for programs, none can get there. (Conclusion.)
- RCX and R11 are lost for the program. The compiler of the program has to know it.

`SFMASK`, with 1 = cleared:

| Flag | Bit | Why |
|---|---|---|
| TF | 8 | see below |
| IF | 9 | RSP and GS still belong to the program |
| DF | 10 | the compiler expects 0 |
| IOPL | 12, 13 | |
| NT | 14 | otherwise an `IRETQ` in the kernel gives `#GP` |
| AC | 18 | otherwise `SMAP` is off |

Linux clears CF, PF, AF, ZF, SF, OF, RF and ID besides these: [common.c L2296-L2305](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kernel/cpu/common.c#L2296-L2305).

**Trap flag.** The change of privilege does not clear TF as such; `INT n` and `INT3` do (Intel 3B §20.3.1.4, AMD 2 §13.1.4). The manuals do not name `SYSCALL` there. Conclusion, with the [table in whose-turn-is-it](https://github.com/DokaDev/whose-turn-is-it/blob/main/docs/cpu-rules.md#trap-flag): with TF = 1 in the program and bit 8 of `SFMASK` 0, the `#DB` comes after `SYSCALL`, at CPL 0, with the first instruction of the kernel as saved RIP. The CPL does not change at that exception, so without an IST the frame goes to the RSP of the program. QEMU looks at TF after the mask was applied: [emit.c.inc L4099-L4104](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/emit.c.inc#L4099-L4104).

**Breakpoint and MOV SS.** A data breakpoint on a `MOV SS` is held back until after the next instruction. If that is `SYSCALL`, the `#DB` comes at the first instruction of the kernel, and `SFMASK` does not help, because it is not the trap flag that causes it. [CVE-2018-8897](https://www.cve.org/CVERecord?id=CVE-2018-8897), [XSA-260](https://xenbits.xen.org/xsa/advisory-260.html), [VU#631579](https://www.kb.cert.org/vuls/id/631579). A program cannot write the debug registers itself. Conclusion: an IST for `#DB` helps in every case, whoever sets them.

QEMU: [seg_helper.c L30-L65](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/system/seg_helper.c#L30-L65). Takes `CSTAR` for every CPU model once it gets there, but the decoder refuses `SYSCALL` outside 64-bit mode for Intel models ([decode-new.c.inc L1165](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/decode-new.c.inc#L1165)).

## `SYSRET`

AMD 3 SYSRET; Intel 2 SYSRET. With 64-bit operand size (`SYSRETQ`):

| | AMD | Intel |
|---|---|---|
| RIP | RCX | RCX |
| RCX not canonical | not checked. The exception comes in the program | **`#GP(0)` from `SYSRET` itself, at CPL 0** |
| RFLAGS | R11, RF and VM 0 | R11, RF, VM and reserved bits 0 |
| CS | U + 16, RPL 3, fixed hidden part | same |
| SS | selector only | selector with RPL 3 and fixed hidden part |
| TF set by it | `#DB` before the first instruction of the program (AMD 2 §13.1.4) | not found in the manual. Linux names the same for all CPUs: [syscall_64.c L138-L144](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/entry/syscall_64.c#L138-L144) |
| not touched | RSP, base of GS | same |
| `#UD` | SCE = 0 | SCE = 0, not in 64-bit mode |
| `#GP(0)` | CPL not 0 | same |

- IOPL, NT, IF, DF, AC come from R11 without a check. Conclusion: the kernel has to hand back a filtered value, not the register as it finds it, as soon as anything can have changed the saved one.
- With 32-bit operand size (`SYSRET` without REX.W) the return goes to compatibility mode, with CS = U. An assembler that is given `sysret` without a size may choose that one. (Conclusion: write `sysretq`.)
- RSP has to be loaded with the value of the program before `SYSRET`. From there on every exception, NMI or machine check without an IST writes to an address that the program has chosen. Intel 2 SYSRET and Intel 3A §6.8.8 say so and name the means: IF = 0, an IST for NMI and machine check, and a check of RCX or an IST for `#GP`.
- `IRETQ` gives the program everything back (RCX and R11 as well) and can go to any address with any flags. `SYSRET` can only be used where RCX = RIP and R11 = RFLAGS is acceptable.

Known faults:

| Fault | What happened | Source |
|---|---|---|
| Intel, RCX not canonical | `#GP` in the kernel, on the stack pointer and often the GS of the program | [CVE-2006-0744](https://www.cve.org/CVERecord?id=CVE-2006-0744) (Linux), [CVE-2012-0217](https://www.cve.org/CVERecord?id=CVE-2012-0217) (several systems), [XSA-7](https://xenbits.xen.org/xsa/advisory-7.html), [FreeBSD-SA-12:04](https://www.freebsd.org/security/advisories/FreeBSD-SA-12:04.sysret.asc), [VU#649219](https://www.kb.cert.org/vuls/id/649219) |
| Intel, RIP not canonical after a change of the saved registers through a debugger | the way back with `SYSRET` was taken all the same | [CVE-2014-4699](https://www.cve.org/CVERecord?id=CVE-2014-4699) |
| AMD, RCX not canonical | no `#GP` at CPL 0, by a statement of AMD that is quoted there | [XSA-7](https://xenbits.xen.org/xsa/advisory-7.html) |
| AMD, first 64-bit CPUs, erratum 121 | the CPU can lock up; may overlap with the case above | [XSA-9](https://xenbits.xen.org/xsa/advisory-9.html), CVE-2012-2934 |
| AMD, SS | see "Segments" | [process_64.c L678-L704](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kernel/process_64.c#L678-L704) |

**How a program gets RCX there:** the last two bytes of the lower half are a `SYSCALL`. The next address is 0000_8000_0000_0000h. Linux never gives out the last page: [page_64.h L120-L134](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/include/asm/page_64.h#L120-L134). The same remark names a second reason: some AMD CPUs malfunction when they execute code in that page. FreeBSD moves its page there down by one, for families 17h and 18h: [initcpu.c L174-L195](https://github.com/freebsd/freebsd-src/blob/cf678cafceedbc4029c506edec5c6f793ea26655/sys/amd64/amd64/initcpu.c#L174-L195). No statement of AMD was found for that.

What Linux asks before it takes `SYSRET` and not `IRETQ`: RCX = RIP, R11 = RFLAGS, CS and SS as in `STAR`, RIP below the end of the lower half, RF and TF not set ([syscall_64.c L119-L144](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/entry/syscall_64.c#L119-L144)).

QEMU, [seg_helper.c L1059-L1105](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1059-L1105), against a real AMD CPU:

| | QEMU | AMD CPU |
|---|---|---|
| RCX not canonical | checked if the CPU model has the vendor Intel ([L1074-L1081](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1074-L1081)), otherwise `#GP` at the first fetch, in the program ([excp_helper.c L588-L596](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/system/excp_helper.c#L588-L596)) | in the program |
| SS | always loaded in full, with RPL 3 ([L1097-L1101](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1097-L1101)) | selector only |

Conclusion: a missing RPL 3 in `STAR`, and a hidden part of SS that is not usable, do not show without KVM.
