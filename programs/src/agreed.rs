// SPDX-License-Identifier: GPL-2.0-or-later
//! What the kernel and the programs agree on beside the numbers of the requests. The kernel includes
//! this file too. Numbers only: no address of the kernel is among them.

/// The page that a program shares with the kernel.
pub const SHARED: u64 = 0x5f_0000;
/// The stack of a program. The pages below and above it are not mapped.
pub const STACK_BOTTOM: u64 = 0x5f_8000;
pub const STACK_TOP: u64 = 0x5f_c000;

/// The gate of `INT n` for programs.
pub const VECTOR: u8 = 0x80;

/// The instruction with which a program makes its requests. The number is in `rax`, the arguments are
/// in `rdi`, `rsi`, `rdx`, `r10`, `r8` and `r9`, the answer comes in `rax`. `rbx`, `rbp`, `rsp` and
/// `r12` to `r15` stay as they are, the others are lost.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u64)]
pub enum Instruction {
    Interrupt = 0,
}

impl Instruction {
    const ALL: [Self; 1] = [Self::Interrupt];

    pub fn from_number(number: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|way| *way as u64 == number)
    }
}

/// What a program does.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u64)]
pub enum Program {
    /// One request for nothing, then the end with the number [`FINISHED`].
    Nothing = 0,
}

impl Program {
    const ALL: [Self; 1] = [Self::Nothing];

    pub fn from_number(number: u64) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|program| *program as u64 == number)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
        }
    }
}

/// The argument of the last request of a program that has nothing else to say.
pub const FINISHED: u64 = 1;
