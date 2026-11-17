// Copyright (c) 2026 Joseph Hale
// SPDX-License-Identifier: MPL-2.0

use crate::check::{self, Scope, findings, root, spoken, tell};
use crate::rules::Rule;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const REMOVED: &str = "/dev/null";

struct Touched {
	path: PathBuf,
	lines: BTreeSet<usize>,
	added: Vec<(usize, String)>,
}

pub fn check(rules: &[Rule], args: &[String]) -> usize {
	match args.split_first() {
		Some((source, paths)) if source == "-" => check_stdin(rules, paths),
		_ => check_uncommitted(rules, args),
	}
}

pub fn check_file(rules: &[Rule], source: &str, paths: &[String]) -> usize {
	match std::fs::read_to_string(source) {
		Ok(patch) => examine(rules, &touched_files(&patch), paths),
		Err(error) => report_read_error(source, error),
	}
}

fn check_stdin(rules: &[Rule], paths: &[String]) -> usize {
	let mut patch = String::new();
	match std::io::stdin().read_to_string(&mut patch) {
		Ok(_) => examine(rules, &touched_files(&patch), paths),
		Err(error) => report_read_error("-", error),
	}
}

fn check_uncommitted(rules: &[Rule], paths: &[String]) -> usize {
	let Some(patch) = spoken(&["diff", "--unified=0", "HEAD"]) else {
		return report_no_repository();
	};
	let files = touched_files(&patch);
	match paths.is_empty() {
		true => inspect_each(rules, &files) + ask_each(rules, &files, &list_untracked()),
		false => ask_each(rules, &files, paths),
	}
}

fn list_untracked() -> Vec<String> {
	let untracked = spoken(&["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
	untracked.lines().map(str::to_string).collect()
}

fn report_no_repository() -> usize {
	eprintln!(
		"ahem: no git repository here to read a diff from; run it inside one, or pipe a diff in, as in `git show HEAD | ahem check --diff -`"
	);
	1
}

fn examine(rules: &[Rule], files: &[Touched], paths: &[String]) -> usize {
	match paths.is_empty() {
		true => inspect_each(rules, files),
		false => ask_each(rules, files, paths),
	}
}

fn inspect_each(rules: &[Rule], files: &[Touched]) -> usize {
	files.iter().map(|file| inspect(rules, file)).sum()
}

fn ask_each(rules: &[Rule], files: &[Touched], paths: &[String]) -> usize {
	paths.iter().map(|path| ask(rules, files, path)).sum()
}

fn ask(rules: &[Rule], files: &[Touched], path: &str) -> usize {
	match find_covering(files, path) {
		Some(file) => inspect(rules, file),
		None => check::check(rules, std::slice::from_ref(&path.to_string())),
	}
}

fn find_covering<'a>(files: &'a [Touched], path: &str) -> Option<&'a Touched> {
	let target = std::fs::canonicalize(path).ok()?;
	files
		.iter()
		.find(|file| resolve(&file.path) == Some(target.clone()))
}

fn resolve(path: &Path) -> Option<PathBuf> {
	std::fs::canonicalize(locate(path)?).ok()
}

fn touched_files(patch: &str) -> Vec<Touched> {
	let mut files: Vec<Touched> = vec![];
	let mut line = 0;
	for text in patch.lines() {
		if let Some(path) = destination(text) {
			files.push(Touched::new(path));
		} else if let Some(start) = hunk_start(text) {
			line = start;
		} else if let Some(file) = files.last_mut() {
			line = file.absorb(text, line);
		}
	}
	files.retain(|file| file.path != Path::new(REMOVED));
	files
}

fn destination(text: &str) -> Option<PathBuf> {
	let path = text.strip_prefix("+++ ")?.split('\t').next()?;
	Some(PathBuf::from(path))
}

fn hunk_start(text: &str) -> Option<usize> {
	let after = text.strip_prefix("@@ ")?.split(" @@").next()?;
	let arriving = after.split_whitespace().find(|side| side.starts_with('+'))?;
	arriving.trim_start_matches('+').split(',').next()?.parse().ok()
}

impl Touched {
	fn new(path: PathBuf) -> Self {
		Touched {
			path,
			lines: BTreeSet::new(),
			added: vec![],
		}
	}

	fn absorb(&mut self, text: &str, line: usize) -> usize {
		match text.chars().next() {
			Some('+') => self.add(text, line),
			Some(' ') => line + 1,
			_ => line,
		}
	}

	fn add(&mut self, text: &str, line: usize) -> usize {
		self.lines.insert(line);
		self.added.push((line, text[1..].to_string()));
		line + 1
	}
}

fn inspect(rules: &[Rule], file: &Touched) -> usize {
	let Some(path) = locate(&file.path) else {
		return report_missing(&file.path);
	};
	let source = match std::fs::read_to_string(&path) {
		Ok(source) => source,
		Err(error) => return report_open_error(&path, error),
	};
	match is_stale(file, &source) {
		true => report_stale(&path),
		false => tell(&findings(
			rules,
			&path,
			&source,
			&Scope::Lines(file.lines.clone()),
		)),
	}
}

fn locate(path: &Path) -> Option<PathBuf> {
	candidates(path).into_iter().find(|candidate| candidate.is_file())
}

fn candidates(path: &Path) -> Vec<PathBuf> {
	let bare = bare_path(path);
	let mut paths = vec![path.to_path_buf(), bare.clone()];
	if let Some(root) = root() {
		paths.push(root.join(path));
		paths.push(root.join(bare));
	}
	paths
}

fn bare_path(path: &Path) -> PathBuf {
	let mut parts = path.components();
	match parts.next().is_some() {
		true => parts.as_path().to_path_buf(),
		false => path.to_path_buf(),
	}
}

fn report_missing(path: &Path) -> usize {
	eprintln!("ahem: {} is in the diff but not on disk", path.display());
	1
}

fn is_stale(file: &Touched, source: &str) -> bool {
	let lines: Vec<&str> = source.lines().collect();
	file.added
		.iter()
		.any(|(number, text)| lines.get(number - 1) != Some(&text.as_str()))
}

fn report_stale(path: &Path) -> usize {
	eprintln!("ahem: {} has moved on from the diff it was given", path.display());
	1
}

fn report_open_error(path: &Path, error: std::io::Error) -> usize {
	eprintln!("ahem: {}: {error}", path.display());
	1
}

fn report_read_error(source: &str, error: std::io::Error) -> usize {
	eprintln!("ahem: the diff at {source} could not be read: {error}");
	1
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn collects_the_lines_a_hunk_adds() {
		let files = touched_files("+++ b/a.ts\n@@ -1,0 +1,2 @@\n+one\n+two\n");

		assert_eq!(files.len(), 1);
		assert_eq!(files[0].path, PathBuf::from("b/a.ts"));
		assert_eq!(files[0].lines, BTreeSet::from([1, 2]));
	}

	#[test]
	fn counts_context_lines_and_skips_removed_ones() {
		let files = touched_files("+++ b/a.ts\n@@ -4,3 +4,3 @@\n keep\n-gone\n+fresh\n");

		assert_eq!(files[0].lines, BTreeSet::from([5]));
	}

	#[test]
	fn reads_a_hunk_header_that_names_no_count() {
		let files = touched_files("+++ b/a.ts\n@@ -7 +9 @@\n+only\n");

		assert_eq!(files[0].lines, BTreeSet::from([9]));
	}

	#[test]
	fn keeps_each_file_in_a_diff_apart() {
		let files = touched_files("+++ b/a.ts\n@@ -1 +1 @@\n+first\n+++ b/b.ts\n@@ -9 +9 @@\n+second\n");

		assert_eq!(files.len(), 2);
		assert_eq!(files[0].lines, BTreeSet::from([1]));
		assert_eq!(files[1].lines, BTreeSet::from([9]));
	}

	#[test]
	fn keeps_whatever_prefix_the_diff_used() {
		let files = touched_files("+++ w/a.ts\n@@ -1 +1 @@\n+one\n");

		assert_eq!(files[0].path, PathBuf::from("w/a.ts"));
		assert_eq!(bare_path(&files[0].path), PathBuf::from("a.ts"));
	}

	#[test]
	fn leaves_a_path_that_carries_no_prefix_whole() {
		assert_eq!(candidates(Path::new("a.ts"))[0], PathBuf::from("a.ts"));
	}

	#[test]
	fn drops_a_deleted_file_without_losing_the_next_one() {
		let files =
			touched_files("+++ /dev/null\n@@ -1,2 +0,0 @@\n-one\n-two\n+++ b/b.ts\n@@ -3 +3 @@\n+kept\n");

		assert_eq!(files.len(), 1);
		assert_eq!(files[0].path, PathBuf::from("b/b.ts"));
		assert_eq!(files[0].lines, BTreeSet::from([3]));
	}

	#[test]
	fn remembers_what_each_added_line_said() {
		let files = touched_files("+++ b/a.ts\n@@ -1 +1 @@\n+let count = 1;\n");

		assert_eq!(files[0].added, vec![(1, "let count = 1;".to_string())]);
	}
}
