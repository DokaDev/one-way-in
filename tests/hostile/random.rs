// SPDX-License-Identifier: GPL-2.0-or-later
//! As many places as a page really has, and a program that answers every read with something else.

use syscall_entry::numbers::ring::PLACES;

use crate::by_hand::{Kernel, Mistake, failure, rounds};
use crate::rng::Rng;

/// Mostly numbers that let the kernel go on, sometimes any.
fn any_word(rng: &mut Rng, word: usize, taken: u64) -> u64 {
    if rng.below(200) == 0 {
        return rng.next();
    }
    let near = |rng: &mut Rng, edge: u64| edge.wrapping_add(rng.below(5)).wrapping_sub(2);
    match word {
        // Now and then more than there are places, or fewer than were taken.
        0 => taken
            .wrapping_add(rng.below(PLACES as u64 + 4))
            .wrapping_sub(1),
        1 => taken.wrapping_add(rng.below(3)),
        _ => match word % 8 {
            0 => rng.below(8),
            1 => match rng.below(4) {
                0 => near(rng, 0x7fff_ffff_f000 - 65536),
                1 => near(rng, 0x7fff_ffff_f000),
                2 => near(rng, 0),
                _ => rng.below(1 << 46),
            },
            2 => match rng.below(3) {
                0 => near(rng, 0),
                1 => near(rng, 65536),
                _ => rng.below(65536),
            },
            _ => rng.next(),
        },
    }
}

fn run(kernel: Kernel, seed: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let mut taken = 0;
    for _ in 0..200 {
        let count = rng.below(1000) as usize;
        let mut program = |word: usize, taken: u64| any_word(&mut rng, word, taken);
        taken += rounds::<PLACES>(kernel, count, &mut program);
    }
    taken
}

#[test]
fn random_answers() {
    let taken = run(Kernel::Library, 2);
    println!("{taken} requests");
    assert!(taken > 1_000_000);
}

#[test]
fn random_by_hand_without_a_mistake() {
    assert!(run(Kernel::ByHand(None), 3) > 1_000_000);
}

#[test]
fn random_mistakes_are_seen() {
    for (mistake, _) in Mistake::ALL {
        let kernel = Kernel::ByHand(Some(mistake));
        let said = failure(|| {
            run(kernel, 4);
        });
        println!("{mistake:?}: {said}");
        assert!(said.starts_with("HARM"), "{mistake:?}: {said}");
    }
}
