// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program must not do. It ends, and the one beside it goes on.

use crate::agreed::{Forbidden, Program};
use crate::entries::Way;
use crate::exceptions;
use crate::turns::End;

use super::{Text, beside_work, report};

/// What is tried, and the exception that it has to lead to, with its error code.
const LIST: [(&str, Forbidden, &str); 1] = [("sysenter", Forbidden::Sysenter, "UD:0x0")];

pub fn all() -> bool {
    LIST.into_iter().fold(true, |right, (name, act, expected)| {
        let (end, _) = beside_work(Program::Forbidden, Way::Interrupt, act as u64);
        let came_out = match end {
            End::Stopped(exception) => Text::new(format_args!(
                "{}:{:#x}",
                exceptions::NAMES[exception.vector as usize],
                exception.error_code
            )),
            End::Asked(_) => Text::new(format_args!("goes_through")),
            End::TimeOver => Text::new(format_args!("time_over")),
        };
        report(
            format_args!("forbidden act={name}"),
            expected,
            came_out.as_str(),
            format_args!("{end}"),
        ) && right
    })
}
