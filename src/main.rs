// Copyright (c) 2026 Joseph Hale
// SPDX-License-Identifier: MPL-2.0

mod check;
mod chunk;
mod diff;
mod hook;
mod inject;
mod lang;
mod pipe;
mod present;
mod remark;
mod rules;
mod say;
mod verify;

use lang::Lang;
use pipe::require_pipe;
use present::present;
use rules::Rule;
use say::say;
use std::iter::once;

const COMMANDS: &[&str] = &["check", "rules", "languages", "test", "help", "version"];

fn main() {
	let args: Vec<String> = std::env::args().skip(1).collect();
	let (command, rest) = split(&args);
	match has_help_flag(&args) {
		true => std::process::exit(help()),
		false => std::process::exit(dispatch(command, rest)),
	}
}

fn has_help_flag(args: &[String]) -> bool {
	args.iter()
		.take_while(|arg| *arg != "--")
		.any(|arg| arg == "--help" || arg == "-h")
}

fn split(args: &[String]) -> (&str, &[String]) {
	match args.split_first() {
		Some((ended, rest)) if ended == "--" => ("check", rest),
		Some((command, rest)) if command == "check" => checking(command, rest),
		Some((command, rest)) if is_command(command) => (command.as_str(), rest),
		Some(_) => ("check", args),
		None => ("check", &[]),
	}
}

fn is_command(command: &str) -> bool {
	COMMANDS.contains(&command) || command.starts_with('-')
}

fn checking<'a>(command: &'a str, rest: &'a [String]) -> (&'a str, &'a [String]) {
	match rest.split_first() {
		Some((ended, tail)) if ended == "--" => (command, tail),
		Some((flag, tail)) if flag.starts_with("--") => (flag.as_str(), tail),
		_ => (command, rest),
	}
}

fn dispatch(command: &str, rest: &[String]) -> i32 {
	match command {
		"check" => present(paths(rest), || run(|rules| check::check(rules, rest))),
		"--diff" if rest.first().is_some_and(|source| source == "-") => require_pipe(
			"check --diff - reads a unified diff",
			"git diff | ahem check --diff -",
			|| present(paths(rest), || run(|rules| diff::check(rules, rest))),
		),
		"--diff" => present(paths(rest), || run(|rules| diff::check(rules, rest))),
		"--hook" => require_pipe(
			"check --hook reads a tool-use payload",
			"ahem check --hook < payload.json",
			|| run(hook::hook),
		),
		named if named.starts_with("--diff=") => {
			let diff = named.trim_start_matches("--diff=");
			present(once(diff).chain(paths(rest)), || {
				run(|rules| diff::check_file(rules, diff, rest))
			})
		}
		"test" => run(verify::verify),
		"rules" => run(|rules| {
			list(rules);
			0
		}),
		"languages" => {
			for lang in Lang::all() {
				say(&listing(lang));
			}
			0
		}
		"--version" | "version" => version(),
		"--help" | "-h" | "help" => help(),
		unknown => usage(unknown),
	}
}

fn paths(args: &[String]) -> impl Iterator<Item = &str> {
	args.iter().map(String::as_str)
}

fn run(action: impl Fn(&[Rule]) -> usize) -> i32 {
	match rules::compile() {
		Ok(rules) => match action(&rules) {
			0 => 0,
			_ => 1,
		},
		Err(error) => crash(&error),
	}
}

fn crash(error: &str) -> i32 {
	eprintln!(
		"ahem: the rules built into {} {} do not compile, which is a bug in ahem: {error}\nReport it at {}/issues",
		env!("CARGO_PKG_NAME"),
		env!("CARGO_PKG_VERSION"),
		env!("CARGO_PKG_REPOSITORY")
	);
	1
}

fn list(rules: &[Rule]) {
	for rule in rules {
		let lang_names = names(&rule.matchers.keys().collect::<Vec<&Lang>>());
		say(&format!("{}  {:?}", rule.id, rule.severity));
		say(&format!(
			"  {:2} languages  {}",
			lang_names.len(),
			lang_names.join(" ")
		));
	}
}

fn listing(lang: Lang) -> String {
	let hosts = inject::hosts(lang);
	match hosts.is_empty() {
		true => lang.to_string(),
		false => format!(
			"{lang} (in {})",
			names(&hosts.iter().collect::<Vec<&Lang>>()).join(", ")
		),
	}
}

fn names(langs: &[&Lang]) -> Vec<String> {
	langs.iter().map(|lang| lang.to_string()).collect()
}

fn version() -> i32 {
	say(&format!(
		"{} {}",
		env!("CARGO_PKG_NAME"),
		env!("CARGO_PKG_VERSION")
	));
	0
}

fn help() -> i32 {
	version();
	say(env!("CARGO_PKG_DESCRIPTION"));
	say("");
	say(&manual());
	0
}

fn usage(unknown: &str) -> i32 {
	eprintln!("ahem: {unknown} is not a command or option ahem knows; run `ahem --help` to list them");
	2
}

fn manual() -> String {
	format!(
		"usage: {} [COMMAND] [PATH...]

  check PATH...  report what the rules find under each path, or under .
  check --diff [PATH...]
                 report on what this repository has not committed, or on each
                 PATH given, narrowed to the lines the diff covers
  check --diff - read the unified diff on stdin instead
  check --diff=FILE
                 read the unified diff in FILE instead
  check --hook   answer a coding agent's tool-use payload on stdin
  rules          list the rules and the languages each one reaches
  languages      list the grammars linked into this binary, and the languages
                 each nested grammar is read inside
  test           run every rule against its own snippets
  version        print the version, as --version does
  help           print this message, as --help does

examples:
  ahem check src/session.js            check one file
  ahem check --diff                    check what is not yet committed
  git show HEAD | ahem check --diff -  check the lines a commit changed

exit status:
  0  nothing found
  1  findings, or a file or diff that could not be read
  2  an unknown option, or stdin left at a terminal where input is expected
  4  a named path or diff file that does not exist

More at {}#readme",
		env!("CARGO_PKG_NAME"),
		env!("CARGO_PKG_REPOSITORY")
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn refuses_an_unknown_option_as_misuse() {
		assert_eq!(dispatch("--bogus", &[]), 2);
	}

	#[test]
	fn reads_help_and_version_as_commands_rather_than_paths() {
		assert_eq!(split(&["help".to_string()]).0, "help");
		assert_eq!(split(&["version".to_string()]).0, "version");
	}

	#[test]
	fn reads_everything_after_a_double_dash_as_a_path() {
		let args = ["check", "--", "--help"].map(String::from);

		assert_eq!(split(&args), ("check", &args[2..]));
		assert!(!has_help_flag(&args));
	}
}
