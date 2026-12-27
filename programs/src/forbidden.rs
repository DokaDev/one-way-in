// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program must not do.

use core::arch::asm;

use crate::agreed::{Forbidden, Instruction};
use crate::call::Calls;
use crate::numbers::Request;

/// For `LGDT` and `LIDT`, if they went through: a table without entries.
static NO_TABLE: [u16; 5] = [0; 5];
/// Any address in the kernel, with the selector of its code.
static KERNEL_CODE: [u16; 5] = [0, 0, 0x08, 0, 0];

/// Returns only if the program is not stopped.
pub fn act(which: u64, address: u64) -> u64 {
    // SAFETY: not sound if it goes through, and then the number that is returned says so.
    unsafe {
        match Forbidden::from_number(which).expect("one of them") {
            Forbidden::Read => asm!("mov al, [{}]", in(reg) address, out("al") _),
            Forbidden::Write => asm!("mov byte ptr [{}], 0xc3", in(reg) address),
            Forbidden::Execute => asm!("call {}", in(reg) address, clobber_abi("C")),
            Forbidden::OverStack => asm!("2:", "push 0", "jmp 2b"),
            Forbidden::Hlt => asm!("hlt"),
            Forbidden::Cli => asm!("cli"),
            Forbidden::Sti => asm!("sti"),
            Forbidden::In => asm!("in al, dx", in("dx") 0x3f8, out("al") _),
            // Would end the machine.
            Forbidden::Out => asm!("out dx, eax", in("dx") 0xf4, in("eax") 0),
            Forbidden::Rdmsr => {
                asm!("rdmsr", in("ecx") 0xc000_0080_u32, out("eax") _, out("edx") _)
            }
            Forbidden::Wrmsr => {
                asm!("wrmsr", in("ecx") 0xc000_0082_u32, in("eax") 0, in("edx") 0)
            }
            Forbidden::ReadCr0 => asm!("mov {}, cr0", out(reg) _),
            Forbidden::ReadCr3 => asm!("mov {}, cr3", out(reg) _),
            Forbidden::WriteCr3 => asm!("mov cr3, {}", in(reg) 0_u64),
            Forbidden::WriteCr4 => asm!("mov cr4, {}", in(reg) 0_u64),
            Forbidden::ReadCr8 => asm!("mov {}, cr8", out(reg) _),
            Forbidden::ReadDr7 => asm!("mov {}, dr7", out(reg) _),
            Forbidden::WriteDr7 => asm!("mov dr7, {}", in(reg) 0_u64),
            Forbidden::Lgdt => asm!("lgdt [{}]", in(reg) &NO_TABLE),
            Forbidden::Lidt => asm!("lidt [{}]", in(reg) &NO_TABLE),
            Forbidden::Lldt => asm!("lldt {:x}", in(reg) 0_u32),
            Forbidden::Ltr => asm!("ltr {:x}", in(reg) 0x30_u32),
            Forbidden::Lmsw => asm!("lmsw {:x}", in(reg) 0_u32),
            Forbidden::Clts => asm!("clts"),
            Forbidden::Invlpg => asm!("invlpg [{}]", in(reg) &NO_TABLE),
            Forbidden::Invd => asm!("invd"),
            Forbidden::Wbinvd => asm!("wbinvd"),
            Forbidden::Xsetbv => asm!("xsetbv", in("ecx") 0, in("eax") 7, in("edx") 0),
            Forbidden::Swapgs => asm!("swapgs"),
            Forbidden::Sysretq => {
                asm!("lea rcx, [rip + 2f]", "sysretq", "2:", in("r11") 0x202, out("rcx") _)
            }
            Forbidden::Rdpmc => {
                asm!("rdpmc", in("ecx") 0, out("eax") _, out("edx") _)
            }
            Forbidden::Sgdt => asm!("sgdt [{}]", in(reg) &mut [0_u16; 5]),
            Forbidden::Sidt => asm!("sidt [{}]", in(reg) &mut [0_u16; 5]),
            Forbidden::Sldt => asm!("sldt {:e}", out(reg) _),
            Forbidden::Str => asm!("str {:e}", out(reg) _),
            Forbidden::Smsw => asm!("smsw {:e}", out(reg) _),
            Forbidden::Clac => asm!("clac"),
            Forbidden::Stac => asm!("stac"),
            Forbidden::Wrgsbase => asm!("wrgsbase {}", in(reg) 0_u64),
            Forbidden::Sysenter => asm!("sysenter"),
            Forbidden::IretToKernel => asm!(
                "push 0x10",
                "push 0",
                "push 2",
                "push 0x08",
                "push 0",
                "iretq"
            ),
            Forbidden::JumpToKernel => asm!("jmp fword ptr [{}]", in(reg) &KERNEL_CODE),
            Forbidden::LoadKernelData => asm!("mov ds, {:e}", in(reg) 0x10),
            Forbidden::LoadKernelStack => asm!("mov ss, {:e}", in(reg) 0x10),
            Forbidden::IntPageFault => asm!("int 14"),
            Forbidden::IntDebug => asm!("int 1"),
            Forbidden::IntTimer => asm!("int 0x40"),
            Forbidden::IntNoGate => asm!("int 0x30"),
            Forbidden::Int3 => asm!("int3"),
            Forbidden::Int1 => asm!(".byte 0xf1"),
            Forbidden::Undefined => asm!("ud2"),
            Forbidden::Divide => {
                asm!("div {0:e}", in(reg) 0, inout("eax") 1 => _, inout("edx") 0 => _)
            }
            Forbidden::VectorError => asm!(
                "ldmxcsr [{control}]",
                "vxorps xmm0, xmm0, xmm0",
                "vdivss xmm0, xmm0, xmm0",
                control = in(reg) &0_u32,
            ),
            Forbidden::CallGate => {
                Calls(Instruction::Gate).request(Request::Nothing, [0; 6]);
            }
            // The number is part of the instruction. Each of these has 4 bytes.
            Forbidden::Int => asm!(
                "lea rdx, [rip + 2f]",
                "lea rcx, [rdx + 4 * rcx]",
                "call rcx",
                "jmp 3f",
                "2:",
                ".set number_of_int, 0",
                ".rept 256",
                ".byte 0xcd, number_of_int",
                "ret",
                "nop",
                ".set number_of_int, number_of_int + 1",
                ".endr",
                "3:",
                inout("rcx") address => _,
                inout("rax") Request::Nothing as u64 => _,
                clobber_abi("C"),
            ),
            Forbidden::Misaligned => asm!(
                "pushfq",
                "or qword ptr [rsp], {flag}",
                "popfq",
                "mov {word:e}, [{address} + 1]",
                "pushfq",
                "xor qword ptr [rsp], {flag}",
                "popfq",
                address = in(reg) &NO_TABLE,
                word = out(reg) _,
                flag = const 1 << 18,
            ),
            Forbidden::Vmmcall => {
                let answer: u64;
                asm!("vmmcall", inout("rax") u64::MAX >> 1 => answer);
                return answer;
            }
        }
    }
    0
}
