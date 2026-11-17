// Copyright (c) 2026 Joseph Hale
// SPDX-License-Identifier: MPL-2.0

use std::io::IsTerminal;

pub fn require_pipe(reading: &str, example: &str, action: impl Fn() -> i32) -> i32 {
	match std::io::stdin().is_terminal() {
		true => refuse(reading, example),
		false => action(),
	}
}

fn refuse(reading: &str, example: &str) -> i32 {
	eprintln!("ahem: {reading} on stdin, and stdin is a terminal; pipe one in, as in `{example}`");
	2
}
