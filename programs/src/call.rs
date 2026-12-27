// SPDX-License-Identifier: GPL-2.0-or-later
//! Requests to the kernel.

use core::arch::asm;

use crate::agreed::{ASK, Instruction, VECTOR};
use crate::numbers::{ARGUMENTS, Request};

/// All requests of a program go in with the same instruction.
#[derive(Clone, Copy)]
pub struct Calls(pub Instruction);

macro_rules! call {
    ($number:expr, $arguments:expr, $instruction:literal $(, $name:ident = $value:expr)*) => {{
        let [first, second, third, fourth, fifth, sixth] = $arguments;
        let answer: u64;
        // SAFETY: the kernel changes only the registers named here, and memory only where the
        // arguments say so: no `nomem`.
        unsafe {
            asm!(
                $instruction,
                $($name = const $value,)*
                inlateout("rax") $number => answer,
                inlateout("rdi") first => _,
                inlateout("rsi") second => _,
                inlateout("rdx") third => _,
                inlateout("r10") fourth => _,
                inlateout("r8") fifth => _,
                inlateout("r9") sixth => _,
                lateout("rcx") _,
                lateout("r11") _,
                options(nostack),
            );
        }
        answer
    }};
}

impl Calls {
    #[inline(always)]
    pub fn request(self, request: Request, arguments: [u64; ARGUMENTS]) -> u64 {
        self.number(request as u64, arguments)
    }

    /// Any number, also one that is no request.
    #[inline(always)]
    pub fn number(self, number: u64, arguments: [u64; ARGUMENTS]) -> u64 {
        match self.0 {
            Instruction::Interrupt => {
                call!(number, arguments, "int {vector}", vector = VECTOR)
            }
            Instruction::Syscall => call!(number, arguments, "syscall"),
            Instruction::Gate => call!(number, arguments, "call fword ptr [rip + GATE_ADDRESS]"),
            Instruction::Undefined => call!(number, arguments, "ud2"),
            Instruction::Access => call!(number, arguments, "test [{ask}], al", ask = ASK),
        }
    }

    pub fn end(self, result: u64) -> ! {
        self.request(Request::End, [result, 0, 0, 0, 0, 0]);
        unreachable!("the kernel came back from the last request")
    }
}
