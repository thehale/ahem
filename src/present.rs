// Copyright (c) 2026 Joseph Hale
// SPDX-License-Identifier: MPL-2.0

use std::path::Path;

const STDIN: &str = "-";

pub fn present<'a>(paths: impl IntoIterator<Item = &'a str>, action: impl Fn() -> i32) -> i32 {
	match paths
		.into_iter()
		.find(|path| *path != STDIN && !Path::new(path).exists())
	{
		Some(path) => absent(path),
		None => action(),
	}
}

fn absent(path: &str) -> i32 {
	eprintln!("ahem: nothing at {path}; name a file or directory, or run `ahem --help` for the commands");
	4
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn refuses_a_path_with_nothing_at_it_as_not_found() {
		assert_eq!(present(["src", "nowhere"], || 0), 4);
	}

	#[test]
	fn runs_when_every_path_is_there_or_names_stdin() {
		assert_eq!(present(["src", "-"], || 0), 0);
	}
}
