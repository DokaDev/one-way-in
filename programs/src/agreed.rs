// SPDX-License-Identifier: GPL-2.0-or-later
//! What the kernel and the programs agree on beside the numbers of the requests. The kernel includes
//! this file too. No address of the kernel is in it.

/// The page that a program shares with the kernel.
pub const SHARED: u64 = 0x5f_0000;
/// The stack of a program. The pages below and above it are not mapped.
pub const STACK_BOTTOM: u64 = 0x5f_8000;
pub const STACK_TOP: u64 = 0x5f_c000;

/// Whole pages at the end of the data of a program, for buffers.
pub const AREA_SIZE: u64 = 18 * 4096;

/// Never mapped. An access to it can mean a request.
pub const ASK: u64 = 0x5e_0000;
/// The instruction that does it has to be `test [ASK], al` with this many bytes.
pub const ASK_LENGTH: u64 = 7;

/// The gate of `INT n` for programs.
pub const VECTOR: u8 = 0x80;
/// The call gate, as a program has to name it.
pub const GATE: u16 = 0x40 | 3;

/// One of these, by its number.
macro_rules! numbered {
    ($(#[$doc:meta])* $name:ident { $($(#[$each:meta])* $variant:ident = $number:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Debug)]
        #[repr(u64)]
        pub enum $name {
            $($(#[$each])* $variant = $number,)*
        }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            pub fn from_number(number: u64) -> Option<Self> {
                Self::ALL.iter().copied().find(|one| *one as u64 == number)
            }
        }
    };
}

numbered! {
    /// The instruction with which a program makes its requests. The number is in `rax`, the arguments
    /// are in `rdi`, `rsi`, `rdx`, `r10`, `r8` and `r9`, the answer comes in `rax`. `rbx`, `rbp`,
    /// `rsp` and `r12` to `r15` stay as they are, the others are lost.
    Instruction {
        /// `INT n`.
        Interrupt = 0,
        Syscall = 1,
        /// A far `CALL` through the call gate.
        Gate = 2,
        /// `UD2`, which is not allowed. The program has to have said before that it means a request.
        Undefined = 3,
        /// An access to [`ASK`]. This too the program has to have said before.
        Access = 4,
    }
}

numbered! {
    /// What a program does. The arguments that it is started with are in brackets.
    Program {
        /// One request for nothing.
        Nothing = 0,
        /// Calculates, every step with a request, and ends with the result. (How many steps.)
        Work = 1,
        /// Requests with known values in all registers. (From bit 8 on for how long, in steps of the
        /// time stamp counter, and below a number that makes the values different.)
        Registers = 2,
        /// Requests with these flags set. (The flags.)
        Flags = 3,
        /// Requests with this stack pointer. (The stack pointer.)
        StackPointer = 4,
        /// Something that it must not. (Which [`Forbidden`], and an address.)
        Forbidden = 5,
        /// Asks the kernel to read a buffer. (Address, length.)
        ReadBuffer = 6,
        /// Asks the kernel to write a buffer, and looks at all memory around it. (Address, length.)
        WriteBuffer = 7,
        /// The largest buffers to the kernel and back. (As for `Registers`.)
        Buffers = 8,
        /// Requests in the shared page. (How many rounds.)
        Page = 9,
        /// Requests with numbers that are none.
        Unknown = 10,
        /// Announces more requests in the shared page than there are places, and takes some back.
        Announce = 11,
        /// Ends with a request in the shared page, with others before and behind it.
        EndInPage = 12,
        /// Asks the kernel to look at the shared page, again and again. (For how long.)
        Look = 13,
        /// Changes all words of the shared page, again and again. (For how long, an address in the
        /// kernel.)
        Change = 14,
        /// One of [`Careless`], with the alignment check flag set. Ends with the answer. (Which one.)
        Careless = 15,
        /// As `WriteBuffer`, with `Careless::PageGone`. (Address, length.)
        PageGone = 16,
        /// Asks for a buffer of `LENGTH` bytes. Ends with the number of bytes that have changed. (Which
        /// of [`Careless`].)
        Length = 17,
        /// Writes `OTHER_LENGTH` over it.
        ChangeLength = 18,
        /// Gives up the CPU inside a request. Ends with what is in a preserved register then. (What it
        /// puts there.)
        GiveUpInside = 19,
        /// Makes a request with the last two bytes of the lower half.
        LastPage = 20,
        /// Requests with these flags set, as many as there are to be. (The flags, how many.)
        FlagsOften = 21,
        /// A request with the trap flag set and this stack pointer. (The stack pointer.)
        Trapped = 22,
        /// Runs with known values in the registers and these flags set, without a request. (The flags,
        /// for how long.)
        Spin = 23,
        /// Looks whether it finds anything of the kernel or of an earlier program.
        Fresh = 24,
        /// Times what it does. (A `Job`, see measured.rs, and a number for some of them.)
        Measure = 99,
    }
}

numbered! {
    /// What a program must not do.
    Forbidden {
        /// At the address that is the second argument, as the next two.
        Read = 0,
        Write = 1,
        Execute = 2,
        /// Pushes until the stack is full.
        OverStack = 3,
        Hlt = 4,
        Cli = 5,
        Sti = 6,
        In = 7,
        Out = 8,
        Rdmsr = 9,
        Wrmsr = 10,
        ReadCr0 = 11,
        ReadCr3 = 12,
        WriteCr3 = 13,
        WriteCr4 = 14,
        ReadCr8 = 15,
        ReadDr7 = 16,
        WriteDr7 = 17,
        Lgdt = 18,
        Lidt = 19,
        Lldt = 20,
        Ltr = 21,
        Lmsw = 22,
        Clts = 23,
        Invlpg = 24,
        Invd = 25,
        Wbinvd = 26,
        Xsetbv = 27,
        Swapgs = 28,
        Sysretq = 29,
        Rdpmc = 30,
        Sgdt = 31,
        Sidt = 32,
        Sldt = 33,
        Str = 34,
        Smsw = 35,
        Clac = 36,
        Stac = 37,
        Wrgsbase = 38,
        Sysenter = 39,
        /// With a frame that has the code segment of the kernel.
        IretToKernel = 40,
        JumpToKernel = 41,
        /// Into `ds`.
        LoadKernelData = 42,
        /// Into `ss`.
        LoadKernelStack = 43,
        /// `INT n` with the numbers of two exceptions, of the timer, and one without a gate.
        IntPageFault = 44,
        IntDebug = 45,
        IntTimer = 46,
        IntNoGate = 47,
        Int3 = 48,
        Int1 = 49,
        Undefined = 50,
        Divide = 51,
        /// A division by 0 with vector registers, after turning that exception on.
        VectorError = 52,
        /// Ends with what is in `rax` afterwards.
        Vmmcall = 53,
        /// Through the call gate, with the request for nothing.
        CallGate = 54,
        /// `INT` with the number that is the second argument.
        Int = 55,
        /// Reads 4 bytes at an odd address with the alignment check flag set.
        Misaligned = 56,
    }
}

numbered! {
    /// Requests with which the kernel does something wrong on purpose. It knows them only during the
    /// tries that are made for them.
    Careless {
        /// Reads memory of the program outside of the copy. (Address.)
        Use = 0x100,
        /// Calls a function of the program. (Address.)
        Execute = 0x101,
        /// `WriteBuffer`, and between check and copy the second page is taken away.
        PageGone = 0x102,
        /// `WriteBuffer` with the length in the shared page. Another program has its turn between check
        /// and copy. (Address.)
        LengthOnce = 0x103,
        /// The same, and the length is read again for the copy.
        LengthTwice = 0x104,
        /// `GiveUp`, also with one stack for two programs.
        GiveUpInside = 0x105,
        /// Goes back to this address.
        ReturnTo = 0x106,
    }
}

/// What `Careless::Use` finds, if it finds something.
pub const KNOWN: u64 = 0x1234_5678_9abc_def0;
/// What the function returns that `Careless::Execute` calls: the code segment.
pub const KERNEL_CODE: u64 = 0x08;

/// `Program::Look` ends with this if the kernel gave an answer that it must not give. `Program::Change`
/// never puts it into the page.
pub const ANSWER_WRONG: u64 = 1 << 63;

/// Word of the shared page with the length for `Careless::LengthOnce` and `LengthTwice`.
pub const LENGTH_WORD: usize = 511;
pub const LENGTH: u64 = 16;
pub const OTHER_LENGTH: u64 = 4096;

/// The lowest 32 bits of the number with which a program ends say what came out. The others are a
/// count that is only printed.
pub const FINISHED: u64 = 1;
/// Above this bit, one bit for each register that was wrong, in the order of [`REGISTERS`].
pub const WRONG: u32 = 8;

pub const REGISTERS: [&str; 20] = [
    "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15", "rsp", "rflags", "vectors", "segments", "gs_base",
];

/// The programs with one buffer end with the number of the error from bit 8 on, and one of these.
pub const BYTES_RIGHT: u64 = 2;
/// Nothing was copied.
pub const BYTES_UNCHANGED: u64 = 3;
/// The first bytes of the buffer were copied, and the others not.
pub const BYTES_BEGUN: u64 = 4;
/// Something else, or memory outside of the buffer has changed.
pub const BYTES_WRONG: u64 = 5;
