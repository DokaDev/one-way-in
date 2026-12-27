// SPDX-License-Identifier: GPL-2.0-or-later
//! Many requests for nothing: each with a way in of its own, or all in the shared page with one.

use crate::measured::{Job, Work};

use super::calls::WAYS;
use super::{Rows, Task};

/// Requests in one try, for all rows.
const AT_ONCE: u64 = 96;

pub fn all(rows: &mut Rows) {
    for way in WAYS {
        let job = |work, size| Job {
            work,
            rounds: AT_ONCE / size,
            size,
            tries: 1000,
        };
        let name = format_args!("many way={way} in=calls");
        let what = "a way in for each";
        let calls = rows.row(name, &Task::new(way, job(Work::Request, 1)), what);
        let mut faster_from = None;
        for size in [1, 2, 4, 8, 16, 32] {
            let name = format_args!("many way={way} in=page requests={size}");
            let what = "written into the page, one way in, answers read";
            let page = rows.row(name, &Task::new(way, job(Work::Page, size)), what);
            if let (Some(calls), Some(page)) = (calls, page)
                && page.median < calls.median
            {
                faster_from = faster_from.or(Some(size));
            }
        }
        match faster_from {
            Some(size) => println!("MANY way={way} page_is_faster_from={size}"),
            None => println!("MANY way={way} page_is_faster_from=never"),
        }
    }
}
