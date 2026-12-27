// SPDX-License-Identifier: GPL-2.0-or-later
//! From one program to another: each gives up the CPU with a request.

use crate::measured::{Job, Work};

use super::calls::WAYS;
use super::{Rows, Task};

pub fn all(rows: &mut Rows) {
    for way in WAYS {
        for size in [1, 2, 4] {
            let job = Job {
                work: Work::GiveUp,
                rounds: 48 / size,
                size,
                tries: 1000,
            };
            let what = match size {
                1 => "the request, and nobody else is there",
                _ => "round all programs, divided by their number",
            };
            let name = format_args!("give_up way={way} programs={size}");
            rows.row(name, &Task::new(way, job), what);
        }
        let job = Job {
            work: Work::GiveUpOnce,
            rounds: 1,
            size: 2,
            tries: 5000,
        };
        let what = "from the request of one program until the other one is back from its own";
        let name = format_args!("give_up way={way} programs=2");
        rows.row(name, &Task::new(way, job), what);
    }
}
