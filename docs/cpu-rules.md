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

- [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md): frame of an interrupt, IST, interrupts on and off, trap flag, x2APIC, what a call preserves, vector registers, base of FS and GS.
- [page-table-protection](https://github.com/DokaDev/page-table-protection/blob/main/docs/cpu-rules.md): entries of the page tables, page fault and its error code, non-canonical addresses, removing old translations.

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

The frame, IST and IF: [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#interrupt-entry). In addition, AMD 2 §8.7.4, §8.9.3; AMD 3 INT; Intel 2 INT n; Intel 3A §7.12.1.2:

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
- NMI: after the end of `IRETQ` they are let in again, on Intel also if it faults (see [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#interrupt-entry)).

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

**Trap flag.** The change of privilege does not clear TF as such; `INT n` and `INT3` do (Intel 3B §20.3.1.4, AMD 2 §13.1.4). The manuals do not name `SYSCALL` there. Conclusion, with the [table in context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#trap-flag): with TF = 1 in the program and bit 8 of `SFMASK` 0, the `#DB` comes after `SYSCALL`, at CPL 0, with the first instruction of the kernel as saved RIP. The CPL does not change at that exception, so without an IST the frame goes to the RSP of the program. QEMU looks at TF after the mask was applied: [emit.c.inc L4099-L4104](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/emit.c.inc#L4099-L4104).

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

## Call gates

AMD 2 §4.8.4, §4.8.5, §4.11.2; AMD 3 CALL (Far), RET (Far); Intel 3A §6.8.3.1, §6.8.5.1; Intel 2 CALL, RET.

Descriptor in the GDT, 16 bytes:

| Bytes | |
|---|---|
| 0, 1 | target, bits 15:0 |
| 2, 3 | selector of the code |
| 4 | 0 (no IST, no count of parameters) |
| 5 | type 0Ch, bit 4 = 0, DPL in bits 6:5, P in bit 7 |
| 6, 7 | target, bits 31:16 |
| 8 to 11 | target, bits 63:32 |
| 12 to 15 | bits 12:8 have to be 0, so that the upper half is not taken for an entry of its own |

The call:

- Only the indirect form, with an address in memory: opcode FF /3. The direct one (9Ah) gives `#UD` in 64-bit mode.
- In memory: 4 bytes offset, 2 bytes selector (32-bit operand size). The offset is not used when the selector names a gate. Intel has a form with 8 bytes of offset (REX.W), AMD does not list one.
- CPL and the RPL of the selector have to be ≤ the DPL of the gate, otherwise `#GP` with the selector of the gate. The target has to be 64-bit code (L = 1, D = 0), otherwise `#GP` with its selector.

What happens from CPL 3 to CPL 0:

| | |
|---|---|
| RSP | RSP0 of the TSS. **Not rounded down**: AMD 3 has the rounding only for interrupts, Intel 2 CALL does not name one. RSP0 with 16 as a factor makes the question go away |
| pushed, 8 bytes each | SS, RSP, CS, RIP. 32 bytes, RIP at the lowest address |
| SS | null, RPL 0 |
| flags | **none is saved, none is changed** (AMD 3 CALL: "None", apart from a task switch) |
| other registers | not touched |

Conclusions from "no flag is changed":

- IF stays 1. An interrupt can come before the first instruction of the kernel. It finds CS of the kernel, but GS is still the one of the program if the kernel uses `SWAPGS`. That is the case for which a handler cannot trust the saved CS. Without `SWAPGS` it is harmless: the stack is already the one of the kernel.
- TF stays 1. The `#DB` comes after the `CALL`, at CPL 0, on the stack of the kernel. A `#DB` handler that takes one from the kernel for a fault of the kernel can be set off by any program this way.
- NT stays 1. An `IRETQ` in the kernel, also the one of an interrupt that comes later in the same call, does not see it (the interrupt clears NT and restores it), but one that ends the call does: `#GP(0)`.
- DF and AC stay. The first instructions have to be a `CLD` and, with `SMAP`, a `CLAC`; or `PUSHFQ` and a `POPFQ` of a fixed value, which does all at once.
- The program expects its flags back. Only what the kernel saves itself can be restored.

The way back, far `RET` with 64-bit operand size (`RETFQ`, REX.W CB):

- Takes RIP, CS, RSP, SS, with the same checks of CS, SS and RIP as `IRETQ`. The faults come in the kernel.
- Changes no flags. IF, DF and the rest are what the kernel leaves in them. `STI; RETFQ` leaves no gap: no interrupt comes between the two (Intel 2 STI, AMD 3 STI).
- Selectors in DS, ES, FS, GS that need a higher privilege are set to null, as with `IRETQ`.
- Conclusion: does not look at NT, and does not end the holding back of NMIs. The manuals name only `IRET` for both.
- `IRETQ` can end such a call as well, with a frame that the kernel builds.

QEMU: [seg_helper.c L1720-L1816](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1720-L1816), pushes [L1856-L1861](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1856-L1861), [L1894-L1897](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1894-L1897). No rounding of RSP and no change of flags, as above. It does not check whether the target is canonical ([L1930-L1931](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L1930-L1931)).

## `SYSENTER`

- AMD: `#UD` in long mode, in 64-bit mode as in compatibility mode. AMD 2 §6.1.2; AMD 3 SYSENTER.
- Intel: allowed in 64-bit mode (Intel 2 SYSENTER).
- QEMU: `#UD` in 64-bit mode for every CPU model whose vendor is not Intel: [decode-new.c.inc L2737-L2739](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/decode-new.c.inc#L2737-L2739), [L1192](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/decode-new.c.inc#L1192). The model `max` has the vendor AMD without KVM: [cpu.c L5733-L5738](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/cpu.c#L5733-L5738).
- KVM on AMD: the `#UD` leaves the machine. KVM looks whether it is an instruction that it carries out itself, refuses `SYSENTER` in 64-bit mode and gives the program the `#UD`: [svm.c L2133-L2136](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L2133-L2136), [emulate.c L2441-L2443](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/emulate.c#L2441-L2443), [x86.c L6155-L6162](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/x86.c#L6155-L6162).

## GS, `SWAPGS` and the FSGSBASE instructions

`SWAPGS`: AMD 2 §6.1.3, AMD 3 SWAPGS, Intel 2 SWAPGS.

- Exchanges the base of GS with the register C0000102h. No other register, no memory, no flag. 64-bit mode only. `#GP(0)` with CPL not 0.
- It does not know which of the two values belongs to the kernel. Two in a row change nothing. So every entry has to know whether the exchange has been made already.
- No way in does it by itself, except event delivery with FRED (Intel 2 SWAPGS).

Setting the base of GS from a program:

| Way | Which values |
|---|---|
| `WRGSBASE`, if CR4 bit 16 is 1 | every canonical one, addresses of the kernel as well |
| `MOV GS`, `POP GS` with a selector of the GDT | the base of the entry, 32 bits |
| null selector | older AMD CPUs: the base stays (AMD 2 §4.5.3). CPUs with CPUID 8000_0021h EAX bit 6: it becomes 0. Linux asks for the bit and tries it out on some CPUs that do not have it: [common.c L1936-L1990](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kernel/cpu/common.c#L1936-L1990). The CPU used here has the bit |

- With CR4 bit 16 = 0 the four instructions `RDFSBASE`, `RDGSBASE`, `WRFSBASE`, `WRGSBASE` give `#UD` at every CPL (AMD 3, Intel 2 RDFSBASE).
- Conclusion: "the base of GS is in the upper half, so the exchange has been made" holds only as long as programs cannot use `WRGSBASE`. With it, a handler has to find its data without GS: from a stack of its own (IST), or from the number of the CPU.
- A program that loads a selector into GS changes the base that the kernel finds in C0000102h after the exchange, nothing else.

A CPU can run ahead past a `SWAPGS` that depends on a condition, in both directions: [CVE-2019-1125](https://www.cve.org/CVERecord?id=CVE-2019-1125). Linux puts an `LFENCE` on both ways: [calling.h L353-L368](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/entry/calling.h#L353-L368). An entry without a condition (`SYSCALL`) does not have the question. (Conclusion.)

## NMI

Holding back until `IRET`: [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#interrupt-entry). In addition:

- **Only an NMI holds back NMIs.** A `#DB`, `#PF` or `#MC` handler can be interrupted by one at every instruction. AMD 2 §8.1.4, §8.2.3; Intel 3A §7.7.2.
- How many NMIs are kept while they are held back was not found in the manuals. KVM keeps one: [x86.c L7844-L7867](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/x86.c#L7844-L7867).
- An exception inside the NMI handler that ends with `IRETQ` lets the next NMI in, although the first handler has not ended. If both use the same IST, the second frame overwrites the first. (Conclusion from the same sections; it is the reason for the long NMI entry of Linux.)
- On AMD an `IRETQ` that faults keeps them back (AMD 2 §8.1.4), on Intel not (Intel 3A §7.7.2).
- The stack: IST if the gate names one; otherwise RSP0 from CPL 3, and the current RSP from CPL 0. In the instructions after `SYSCALL` the current one belongs to the program. So the gate needs an IST. (Conclusion.)

Sending one to itself, x2APIC mode: `WRMSR` to 830h with bits 10:8 = 100b (NMI) and bits 19:18 = 01b (self), 0004_0400h. The vector is ignored. Intel 3A §13.6.1; AMD 2 §16.5, §16.13.

- The self register 83Fh sends only ordinary interrupts (AMD 2 §16.15; Intel 3A §13.12.11).
- The AMD text describes the NMI message as one "to another" CPU in a list and allows the destination "self" in the field. Not said clearly. KVM and QEMU take it.
- `WRMSR` to the x2APIC registers does not wait for earlier writes to memory (Intel 3A §13.12.3; AMD 2 §16.11.2).

**An NMI at a chosen place of an entry.** Sent from a `#DB` handler it comes in that handler, not at the place that was interrupted. Conclusion, for a way that leads to the place:

1. The `#DB` handler sends the first NMI. It comes at once.
2. Its handler sends a second one, which waits.
3. It goes back without `IRETQ`, so that NMIs stay held back.
4. The `IRETQ` of the `#DB` handler lets the second one in. Its saved RIP is the place.

Under KVM on AMD without a virtual NMI, the end of that `IRETQ` is found by a trap flag that KVM sets itself. It removes TF afterwards if it was not set before the `IRETQ`: [svm.c L4287-L4293](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L4287-L4293), [svm.c L913-L924](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L913-L924). Conclusion: the frame of the second NMI has TF = 0 even if the `IRETQ` loaded a 1. QEMU without KVM only clears its mark at the end of `IRETQ` ([seg_helper.c L2256](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/seg_helper.c#L2256)).

Holding back by `MOV SS` and `STI`: KVM on AMD keeps an NMI back too ([svm.c L4136](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L4136)). QEMU without KVM does not, it looks at that mark only for ordinary interrupts ([cpu.c L8661-L8672](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/cpu.c#L8661-L8672)).

## `MOV SS` before an entry

Rules of holding back: [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#interrupts-on-and-off). Intel 3A §7.8.3 adds: a data breakpoint on the `MOV SS` itself comes after the next instruction; a single step after it is dropped.

| Next instruction | Where the held back `#DB` comes | On which stack without an IST |
|---|---|---|
| `INT n` | first instruction of the handler, CPL 0 | stack of the kernel |
| `SYSCALL` | first instruction of the kernel, CPL 0 | **stack pointer of the program** |

- [CVE-2018-8897](https://www.cve.org/CVERecord?id=CVE-2018-8897), [XSA-260](https://xenbits.xen.org/xsa/advisory-260.html). A handler that was entered with CS of the kernel took GS for its own.
- [CVE-2018-1087](https://www.cve.org/CVERecord?id=CVE-2018-1087) is the same in KVM: a guest could make use of it against its own kernel.
- It needs a breakpoint in DR0 to DR3, which only CPL 0 can set. The `MOV SS` itself is open to a program: with the data selector for programs it works at CPL 3, a null selector gives `#GP` there. AMD 3 MOV.
- `POP SS` is not there in 64-bit mode. AMD 3 POP.

## Pages of programs

U/S over the levels, error code of the page fault: [page-table-protection](https://github.com/DokaDev/page-table-protection/blob/main/docs/cpu-rules.md). A page belongs to programs if U/S is 1 in every level.

| | Switched on by | What is refused | Exception |
|---|---|---|---|
| `SMEP` | CR4 bit 20, CPUID 7 EBX bit 7 | fetch at CPL < 3 from a page of a program, always | `#PF` |
| `SMAP` | CR4 bit 21, CPUID 7 EBX bit 20 | reading and writing at CPL < 3 with AC = 0 | `#PF` |
| `SMAP`, implicit access | same | reading and writing GDT, IDT, TSS in a page of a program, whatever AC and CPL are | `#PF` |

AMD 2 §5.6.5, §5.6.6; Intel 3A §5.6.1.

- `STAC` sets AC, `CLAC` clears it. Nothing else changes. CPL not 0: **`#UD`**, not `#GP`. AMD 3, Intel 2 STAC, CLAC.
- `SMAP` looks at the page and not at the address. The same page through the direct map (U/S = 0 there) is not covered: a kernel that copies through the direct map needs no `STAC`, and a mistake there is not noticed. (Conclusion.)
- With CR0.WP = 0 the kernel writes to read-only pages of a program (AMD 2 §5.8.1). A copy into a program relies on WP = 1.

AC on each way:

| Way | AC afterwards |
|---|---|
| `INT n`, interrupt, exception | as before |
| far `CALL` through a gate | as before |
| `SYSCALL` | 0 if bit 18 of `SFMASK` is 1 |
| `IRETQ`, `SYSRET` | from the frame, from R11 |
| far `RET` | as before |

- A program can set AC with `POPFQ`. If the kernel is entered with AC = 1, `SMAP` does nothing until somebody clears it.
- An exception inside a copy (AC = 1) enters its handler with AC = 1. (Conclusion: `CLAC` belongs into every entry and not only into the one from a program. `IRETQ` brings the 1 back.)
- At CPL 3, AC with CR0 bit 18 (AM) turns on the alignment check, `#AC`. With AM = 0 it has no effect there. AMD 2 §3.1.1, §3.1.6.
- `CLAC` is not known to a CPU without `SMAP`: `#UD`. The entry has to be written for both or refuse to run.

QEMU without KVM has `SMEP`, `SMAP`, `UMIP` and FSGSBASE ([cpu.c L877-L892](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/cpu.c#L877-L892)) and looks at AC as above ([cpu.c L8693-L8697](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/cpu.c#L8693-L8697)).

## What a program may execute

AMD 2 table 6-1 and AMD 3 at each instruction; Intel 3A §6.9. "Privileged" means CPL 0.

| Instructions | At CPL 3 |
|---|---|
| `LGDT`, `LIDT`, `LLDT`, `LTR`, `LMSW`, `CLTS`, `MOV` from and to CR0, CR2, CR3, CR4, CR8, `MOV` from and to DR, `RDMSR`, `WRMSR`, `HLT`, `INVD`, `WBINVD`, `INVLPG`, `INVPCID`, `XSETBV`, `SWAPGS`, `SYSRET` | `#GP(0)` |
| `MOV` with CR1, CR5 to CR7, CR9 to CR15 | `#UD` (AMD 2 §3.1.3, §3.1.4) |
| `STAC`, `CLAC` | `#UD` |
| `MONITOR`, `MWAIT` | `#UD`, unless AMD's register C0010015h allows them |
| `VMRUN`, `VMLOAD`, `VMSAVE`, `CLGI`, `INVLPGA` | `#UD` with EFER.SVME = 0, otherwise `#GP(0)`. KVM runs a guest with SVME = 1, so that the CPU may give `#GP` there: [svm.c L1083-L1087](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1083-L1087) |
| `VMMCALL` | `#UD`. **In a machine under KVM no exception**: it leaves the machine, and KVM returns an error in RAX ([x86.c L7424-L7427](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/x86.c#L7424-L7427)) |
| `CLI`, `STI` | `#GP(0)` if CPL > IOPL |
| `IN`, `OUT`, `INS`, `OUTS` | `#GP(0)` if CPL > IOPL and the I/O map does not allow the port |
| `POPFQ` | no exception. IOPL stays, IF stays if CPL > IOPL. AC, DF, TF, NT, ID change |
| `SGDT`, `SIDT`, `SLDT`, `STR`, `SMSW` | allowed; with CR4 bit 11 (`UMIP`) `#GP(0)` |
| `RDTSC`, `RDTSCP` | allowed; with CR4 bit 2 (`TSD`) `#GP(0)` |
| `RDPRU` (AMD) | allowed; with `TSD` **`#UD`**. In a machine under KVM always `#UD`: [svm.c L3480](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L3480) |
| `RDPMC` | `#GP(0)`; with CR4 bit 8 (`PCE`) allowed |
| `CPUID` | allowed. Newer AMD CPUs can forbid it (HWCR bit 35): `#GP(0)`. AMD 2 §3.2.10 |
| `RDPID`, `XGETBV`, `PUSHFQ`, `LAR`, `LSL`, `VERR`, `VERW` | allowed |

What a program learns without asking the kernel:

- `SGDT`, `SIDT`: addresses in the kernel. `UMIP` closes that. Presence: CPUID 7 ECX bit 2.
- `RDTSCP`, `RDPID`: the value in C0000103h, whatever the kernel puts there.
- `PUSHFQ`: IF and IOPL. `MOV` from a segment register: the selectors.
- `LAR`, `LSL`, `VERR`: which entries of the GDT with DPL 3 exist.
- `RDTSC`: time, exact enough to tell a cached line from another. (Conclusion: with `TSD` a program that measures itself does not work any more.)

## Process numbers and pages that stay

AMD 2 §5.5.1, §5.5.2; Intel 3A §5.10.1, §5.10.2.4, §5.10.4.1. The table for writes of `CR3`: [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#fs-gs-and-cr3).

- `PCID`: CPUID 1 ECX bit 17, switched on by CR4 bit 17. Only in long mode and only while CR3[11:0] = 0, otherwise `#GP`.
- The number is CR3[11:0]. Bit 63 = 1 in the value written to CR3 keeps the translations of that number, 0 removes them. The bit is not stored.
- `INVPCID` is a feature of its own (CPUID 7 EBX bit 10). A CPU can have it without `PCID`.
- Translations with the G bit (page table entry bit 8, CR4 bit 7) stay at every write of `CR3` and count for every number (Intel 3A §5.10.2.4).
- Conclusion for page tables without the kernel: its pages must not have the G bit, otherwise they stay reachable for the CPU after the change. What has to be there with both tables: IDT, GDT, TSS, the first stack and the code of the entry until `CR3` is written. The CPU reads the first three itself at every entry, with the `CR3` of the program.
- QEMU without KVM has no `PCID` ([cpu.c L809-L814](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/cpu.c#L809-L814)).

## In a virtual machine: KVM on AMD

With nested page tables. What is not set in [svm.c L1133-L1304](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1133-L1304) or by CPU features in [svm.c L1051-L1125](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1051-L1125) does not leave the machine.

| | Leaves the machine | |
|---|---|---|
| `INT n`, `SYSCALL`, `SYSRET`, far `CALL`, far `RET` | no | not in the list |
| `IRETQ` | no; the first one after an NMI yes | [L3912-L3915](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L3912-L3915), [L2577-L2591](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L2577-L2591) |
| `SWAPGS`, `STAC`, `CLAC`, `WRGSBASE`, `POPFQ`, `CLI`, `STI` | no | AMD 2 table 15-7 has no intercept for the first four |
| write of `CR3`, with and without `PCID` | no | [L1230-L1239](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1230-L1239) |
| write of CR4 | yes | [L1145](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1145) |
| `#PF`, `#GP` | no | [L1234](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1234); `#GP` only with a special parameter, [L1155-L1162](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1155-L1162) |
| `#UD`, `#DB`, `#AC`, `#MC` | **yes**, and it is put in again | [L1151-L1154](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1151-L1154) |
| `INT1` | yes | [L1189](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1189) |
| `INT3` | no | not in the list, except with a debugger |
| `STAR`, `LSTAR`, `SFMASK`, bases of FS and GS, C0000102h | no | [L793-L802](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L793-L802) |
| `EFER` | yes | not in that list |
| `WRMSR` to the x2APIC, NMI to itself | yes | [lapic.c L1472-L1476](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/lapic.c#L1472-L1476); [context-switching](https://github.com/DokaDev/context-switching/blob/main/docs/cpu-rules.md#in-a-virtual-machine-kvm-on-amd) |
| `CPUID`, `HLT`, ports, `WBINVD`, `INVD` | yes | [L1172-L1202](https://github.com/torvalds/linux/blob/a79543c10b2022bbe6bc557a4c2f945f3b959e9e/arch/x86/kvm/svm/svm.c#L1172-L1202) |
| `RDTSC`, `SGDT`, `SIDT` | no | not in the list |
| first use of a page of memory | yes, once | nested page fault |

- An intercepted `CPUID` leaves before any exception is looked at. For ports, `HLT`, `INVD` and the control registers the `#GP` of a program comes first, and the machine is not left (AMD 2 table 15-7).
- Conclusion for measurements: the ways in and out, `CR3`, `SWAPGS` and a page fault that the kernel answers can be measured in a machine. `SYSENTER`, `UD2`, single steps and NMIs cannot: they contain the way to KVM and back.
- The KVM that runs on a machine may be older than the commit read here.

## Without KVM: what QEMU does differently

| | A CPU | QEMU |
|---|---|---|
| `SYSRET`, RCX not canonical | AMD: in the program; Intel: in the kernel | same, by the vendor of the CPU model |
| SS after `SYSRET` | AMD: selector only, RPL as in `STAR` | always complete with RPL 3 |
| `IRETQ`, RIP not canonical | `#GP(0)` in the kernel | `#GP(0)` in the program |
| far `CALL`, target of the gate not canonical | `#GP(0)` before the change | at the first fetch |
| NMI after `MOV SS`, `STI` | held back (AMD 2 §8.1.4, for `MOV SS`) | comes |
| `VMMCALL` | `#UD` | `#UD` |
| `RDPMC` where it is allowed | value | `#UD`, not implemented: [misc_helper.c L78-L89](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/misc_helper.c#L78-L89) |
| `INVD`, `WBINVD` at CPL 3 | `#GP(0)` | do nothing, no check of the level: [decode-new.c.inc L1301-L1302](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/decode-new.c.inc#L1301-L1302) |
| exceptions of the vector registers, turned on in MXCSR | `#XM` | none. The number 19 is not in its list: [cpu.h L1356-L1373](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/cpu.h#L1356-L1373) |
| direction flag at `SYSCALL` | cleared only if the mask says so | always cleared. It is kept apart from the other flags, and what is loaded does not have it: [seg_helper.c L47-L48](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/system/seg_helper.c#L47-L48), [misc_helper.c L31-L38](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/misc_helper.c#L31-L38) |
| alignment check flag, access of a program at an odd address | `#AC` | none, the flag does not count. Only some vector instructions report such an address, as `#GP`: [excp_helper.c L163-L174](https://github.com/qemu/qemu/blob/98f88efe8f07067667b8d9b1a5ce9551d34036c1/target/i386/tcg/excp_helper.c#L163-L174) |
| times | | mean nothing |

## Open

- Whether FS and GS keep their base when `IRETQ` or far `RET` sets the selector to null, is not in the manuals.
- Whether a `#DB` by TF after `SYSCALL` comes as concluded, is not in the manuals for `SYSCALL`.
- AMD on code in the last page of the lower half: no document found.
- RF after `IRETQ`: AMD 3 contradicts itself.
- Whether AMD CPUs take an NMI with the destination "self": the list in AMD 2 §16.5 names only other CPUs.
