// SPDX-License-Identifier: GPL-2.0-or-later
//! What the kernel believes of a program: which memory it may name in a request, and the requests in
//! a page that both can write.
//!
//! Nothing here touches the hardware: the entries of page tables come through a function of the
//! caller, the shared page through a trait. So all of it also runs in an ordinary program.
//!
//! - [`UserRange`]: address and length lie where a program can have memory at all.
//! - [`look_up`]: all pages of the range belong to the program. Also says where they are.
//! - [`Ring`]: requests and answers in a shared page.
//! - [`numbers`]: what the programs have to know too.
//!
//! What the caller has to guarantee:
//! - Each number of a program is read once, and only the copy is checked and used.
//! - A program has no page at or above [`PROGRAM_END`]. No page of the kernel is open to programs.
//! - A [`UserRange`] says nothing about pages. An access to it can still end in a page fault, unless
//!   [`look_up`] has found the pages and nobody has changed them since.
//! - [`look_up`] gets the page tables of the program that asks. From then until the end of the copy
//!   nobody changes them or gives its pages to somebody else.
//! - The shared page belongs to one program and one [`Ring`], is full of zeros at first, and stays
//!   as long as the ring does. The kernel uses it through the direct map.
//! - One round of a [`Ring`] at a time, and one for each time the program comes in or is cut off.
//!   Rounds until nothing is left could go on for ever.
#![no_std]
#![forbid(unsafe_code)]

pub mod numbers;
mod pages;
mod range;
mod ring;

pub use pages::{Access, Piece, Pieces, look_up};
pub use range::{PAGE_SIZE, PROGRAM_END, UserRange};
pub use ring::{Call, Ring, Round, SharedPage, Taken, TooMany, WORDS};
