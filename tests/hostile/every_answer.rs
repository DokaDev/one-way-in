// SPDX-License-Identifier: GPL-2.0-or-later
//! Few places, and every way in which a program can answer the reads of the kernel, from few values
//! for each word.

use crate::by_hand::{Kernel, Mistake, failure, rounds};

/// Goes through all sequences of choices. How many there are, and between how many values, may
/// depend on the earlier ones.
#[derive(Default)]
struct Choices {
    /// What is chosen, and from how many.
    chosen: Vec<(usize, usize)>,
    next: usize,
}

impl Choices {
    fn choose(&mut self, count: usize) -> usize {
        if self.next == self.chosen.len() {
            self.chosen.push((0, count));
        }
        let (choice, before) = self.chosen[self.next];
        assert_eq!(count, before);
        self.next += 1;
        choice
    }

    /// The next sequence. False after the last one.
    fn advance(&mut self) -> bool {
        self.next = 0;
        while let Some((choice, count)) = self.chosen.last_mut() {
            *choice += 1;
            if choice < count {
                return true;
            }
            self.chosen.pop();
        }
        false
    }
}

const PROGRAM_END: u64 = 0x7fff_ffff_f000;

fn every<const N: usize>(kernel: Kernel, count: usize) {
    let mut choices = Choices::default();
    let mut runs = 0_u64;
    let mut taken = 0;
    loop {
        let mut reads = 0;
        let mut program = |word: usize, taken: u64| {
            reads += 1;
            let mut any = |values: &[u64]| values[choices.choose(values.len())];
            match word {
                // All that fit, and one too many, one taken back, half of all numbers.
                0 => {
                    let too_many = [N as u64 + 1, u64::MAX, 1 << 63];
                    let more: Vec<u64> = (0..=N as u64).chain(too_many).collect();
                    taken.wrapping_add(any(&more))
                }
                1 => any(&[taken, u64::MAX, taken + 1]),
                _ => match word % 8 {
                    // The second one is a request, but not in here.
                    0 => any(&[2, 6]),
                    // Each address fits with one of the lengths, one with both.
                    1 => any(&[4096, PROGRAM_END - 8]),
                    2 => any(&[8, 16]),
                    // Different for every read, to see which one was used.
                    _ => word as u64 * 1000 + reads,
                },
            }
        };
        taken += rounds::<N>(kernel, count, &mut program);
        runs += 1;
        if !choices.advance() {
            break;
        }
    }
    println!("{N} places, {count} rounds: {runs} programs, {taken} requests");
}

#[test]
fn every_answer_one_place() {
    every::<1>(Kernel::Library, 5);
}

#[test]
fn every_answer_two_places() {
    every::<2>(Kernel::Library, 3);
}

#[test]
fn every_answer_four_places() {
    every::<4>(Kernel::Library, 1);
}

#[test]
fn by_hand_without_a_mistake() {
    every::<1>(Kernel::ByHand(None), 4);
    every::<2>(Kernel::ByHand(None), 2);
}

/// Otherwise the tests above say nothing.
#[test]
fn mistakes_are_seen() {
    for (mistake, harm) in Mistake::ALL {
        let kernel = Kernel::ByHand(Some(mistake));
        let said = failure(|| every::<2>(kernel, 2));
        println!("{mistake:?}: {said}");
        assert!(said.starts_with(harm), "{mistake:?}: {said}");
    }
}
