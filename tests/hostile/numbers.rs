// SPDX-License-Identifier: GPL-2.0-or-later
//! The numbers that programs are built with.

use syscall_entry::numbers::{Error, Request, ring, to_word};

#[test]
fn requests_have_these_numbers() {
    let expected = [
        (0, Request::Nothing, "nothing"),
        (1, Request::Sum, "sum"),
        (2, Request::ReadBuffer, "read buffer"),
        (3, Request::WriteBuffer, "write buffer"),
        (4, Request::GiveUp, "give up"),
        (5, Request::End, "end"),
        (6, Request::LookAtPage, "look at the shared page"),
    ];
    assert_eq!(expected.map(|(_, request, _)| request), Request::ALL);
    for (number, request, name) in expected {
        assert_eq!(request as u64, number);
        assert_eq!(Request::from_number(number), Ok(request));
        assert_eq!(request.name(), name);
    }
}

#[test]
fn all_other_numbers_are_refused() {
    let refused = |number| assert_eq!(Request::from_number(number), Err(Error::NoSuchRequest));
    (7..100_000).for_each(refused);
    for request in Request::ALL {
        for bit in 3..64 {
            refused(request as u64 | 1 << bit);
            refused(!(request as u64) ^ 1 << bit);
        }
        refused(!(request as u64));
    }
}

#[test]
fn errors_have_these_numbers() {
    let expected = [
        (1, Error::NoSuchRequest, "no such request"),
        (2, Error::Length, "length"),
        (3, Error::Bounds, "bounds"),
        (4, Error::Missing, "missing page"),
        (5, Error::ReadOnly, "read-only page"),
        (6, Error::Announced, "wrong count in the shared page"),
    ];
    assert_eq!(expected.map(|(_, error, _)| error), Error::ALL);
    for (number, error, name) in expected {
        assert_eq!(to_word(Err(error)), 0x8000_0000_0000_0000 + number);
        assert_eq!(error.name(), name);
    }
}

#[test]
fn no_value_looks_like_an_error() {
    for bit in 0..63 {
        assert_eq!(to_word(Ok(1 << bit)), 1 << bit);
    }
    assert_eq!(to_word(Ok(0)), 0);
    assert_eq!(to_word(Ok(1 << 63)), 0);
    assert_eq!(to_word(Ok(u64::MAX)), u64::MAX >> 1);
}

#[test]
fn nothing_in_the_shared_page_overlaps() {
    let mut used = [false; 4096];
    let mut number_at = |offset: usize| {
        assert_eq!(offset % 8, 0);
        for byte in &mut used[offset..offset + 8] {
            assert!(!*byte, "used twice: {offset}");
            *byte = true;
        }
    };
    number_at(ring::ASKED);
    number_at(ring::ANSWERED);
    for place in 0..ring::PLACES {
        let start = ring::FIRST_PLACE + place * ring::PLACE_SIZE;
        number_at(start + ring::NUMBER);
        (0..6).for_each(|n| number_at(start + ring::FIRST_ARGUMENT + 8 * n));
        number_at(start + ring::ANSWER);
    }
}
