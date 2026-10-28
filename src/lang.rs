// Copyright (c) 2026 Joseph Hale
// SPDX-License-Identifier: MPL-2.0

use crate::inject;
use ast_grep_core::matcher::{Pattern, PatternBuilder, PatternError};
use ast_grep_core::tree_sitter::{LanguageExt, StrDoc, TSLanguage, TSRange};
use ast_grep_core::{Language, Node};
use ast_grep_language::SupportLang;
use serde::Deserialize;
use std::borrow::Cow;
use std::fmt;
use std::path::Path;
use std::str::FromStr;
use tree_sitter_language::LanguageFn;

unsafe extern "C" {
	fn tree_sitter_gotmpl() -> *const ();
	fn tree_sitter_toml() -> *const ();
}

const GOTMPL: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_gotmpl) };
const TOML: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_toml) };

const UNSHIPPED: &[SupportLang] = &[SupportLang::Haskell];

pub const MARKUP: Lang = Lang::Builtin(SupportLang::Html);

const NAMED_NODE: bool = true;

const GO_KEYWORDS: &[&str] = &[
	"end", "if", "range", "with", "define", "block", "template", "partial",
];

const SYSTEMD_UNIT_EXTENSIONS: &[&str] = &[
	"service",
	"socket",
	"device",
	"mount",
	"automount",
	"swap",
	"target",
	"path",
	"timer",
	"slice",
	"scope",
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Added {
	GoTmpl,
	Ini,
	JavaDoc,
	JsDoc,
	Toml,
}

impl Added {
	const ALL: [Added; 5] = [
		Added::GoTmpl,
		Added::Ini,
		Added::JavaDoc,
		Added::JsDoc,
		Added::Toml,
	];

	fn name(&self) -> &'static str {
		match self {
			Added::GoTmpl => "gotmpl",
			Added::Ini => "Ini",
			Added::JavaDoc => "javadoc",
			Added::JsDoc => "jsdoc",
			Added::Toml => "Toml",
		}
	}

	fn is_for(&self, path: &Path) -> bool {
		match self {
			Added::GoTmpl => path.extension().is_some_and(|ext| ext == "gotmpl"),
			Added::Ini => is_systemd_unit(path),
			Added::JavaDoc => false,
			Added::JsDoc => false,
			Added::Toml => path.extension().is_some_and(|ext| ext == "toml"),
		}
	}

	fn parser(&self) -> LanguageFn {
		match self {
			Added::GoTmpl => GOTMPL,
			Added::Ini => tree_sitter_ini::LANGUAGE,
			Added::JavaDoc => tree_sitter_javadoc::LANGUAGE,
			Added::JsDoc => tree_sitter_jsdoc::LANGUAGE,
			Added::Toml => TOML,
		}
	}
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lang {
	Builtin(SupportLang),
	Added(Added),
}

impl Lang {
	pub fn all() -> Vec<Lang> {
		let mut langs: Vec<Lang> = SupportLang::all_langs()
			.iter()
			.filter(|lang| !UNSHIPPED.contains(lang))
			.copied()
			.map(Lang::Builtin)
			.collect();
		langs.extend(Added::ALL.iter().copied().map(Lang::Added));
		langs
	}

	pub fn of(path: &Path, source: &str) -> Option<Lang> {
		let lang = Lang::from_path(path).or_else(|| source.lines().next().and_then(from_shebang));
		lang.map(|lang| lang.detect_template(source))
	}

	pub fn markup(path: &Path) -> Option<Lang> {
		let inner = match Lang::from_path(path) {
			Some(Lang::Added(Added::GoTmpl)) => path.with_extension(""),
			_ => path.to_path_buf(),
		};
		match inner.extension() {
			Some(_) => Lang::from_path(inner),
			None => Some(MARKUP),
		}
	}

	pub fn from_name(name: &str) -> Option<Lang> {
		let added = Added::ALL
			.iter()
			.find(|added| added.name().eq_ignore_ascii_case(name));
		let builtin = || {
			SupportLang::from_str(name)
				.ok()
				.filter(|lang| !UNSHIPPED.contains(lang))
		};
		added
			.map(|added| Lang::Added(*added))
			.or_else(|| builtin().map(Lang::Builtin))
			.or_else(|| Lang::from_path(Path::new("named").with_extension(name)))
	}

	fn detect_template(self, source: &str) -> Lang {
		match self {
			Lang::Builtin(SupportLang::Html) if is_go_template(source) => Lang::Added(Added::GoTmpl),
			lang => lang,
		}
	}
}

impl Ord for Lang {
	fn cmp(&self, other: &Self) -> std::cmp::Ordering {
		self.to_string().cmp(&other.to_string())
	}
}

impl PartialOrd for Lang {
	fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
		Some(self.cmp(other))
	}
}

impl fmt::Display for Lang {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Lang::Builtin(lang) => write!(f, "{lang:?}"),
			Lang::Added(added) => write!(f, "{}", added.name()),
		}
	}
}

impl<'de> Deserialize<'de> for Lang {
	fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		let name = String::deserialize(deserializer)?;
		Lang::from_str(&name).map_err(serde::de::Error::custom)
	}
}

impl FromStr for Lang {
	type Err = String;

	fn from_str(name: &str) -> Result<Self, Self::Err> {
		if let Some(added) = Added::ALL.iter().find(|added| added.name() == name) {
			return Ok(Lang::Added(*added));
		}
		let lang = SupportLang::from_str(name).map_err(|error| error.to_string())?;
		if UNSHIPPED.contains(&lang) {
			return Err(format!("{name} is not shipped, see UNSHIPPED in src/lang.rs"));
		}
		let canonical = Lang::Builtin(lang);
		if canonical.to_string() != name {
			return Err(format!("{name} is spelled {canonical} everywhere else"));
		}
		Ok(canonical)
	}
}

impl Language for Lang {
	fn kind_to_id(&self, kind: &str) -> u16 {
		match self {
			Lang::Builtin(lang) => lang.kind_to_id(kind),
			Lang::Added(_) => self.get_ts_language().id_for_node_kind(kind, NAMED_NODE),
		}
	}

	fn field_to_id(&self, field: &str) -> Option<u16> {
		match self {
			Lang::Builtin(lang) => lang.field_to_id(field),
			Lang::Added(_) => self.get_ts_language().field_id_for_name(field).map(|id| id.get()),
		}
	}

	fn meta_var_char(&self) -> char {
		match self {
			Lang::Builtin(lang) => lang.meta_var_char(),
			Lang::Added(_) => '$',
		}
	}

	fn expando_char(&self) -> char {
		match self {
			Lang::Builtin(lang) => lang.expando_char(),
			Lang::Added(_) => '_',
		}
	}

	fn pre_process_pattern<'q>(&self, query: &'q str) -> Cow<'q, str> {
		match self {
			Lang::Builtin(lang) => lang.pre_process_pattern(query),
			Lang::Added(_) => Cow::Borrowed(query),
		}
	}

	fn from_path<P: AsRef<Path>>(path: P) -> Option<Self> {
		let path = path.as_ref();
		let added = Added::ALL.iter().find(|added| added.is_for(path));
		if let Some(added) = added {
			return Some(Lang::Added(*added));
		}
		SupportLang::from_path(path)
			.filter(|lang| !UNSHIPPED.contains(lang))
			.map(Lang::Builtin)
	}

	fn build_pattern(&self, builder: &PatternBuilder) -> Result<Pattern, PatternError> {
		builder.build(|src| StrDoc::try_new(src, *self))
	}
}

impl LanguageExt for Lang {
	fn get_ts_language(&self) -> TSLanguage {
		match self {
			Lang::Builtin(lang) => lang.get_ts_language(),
			Lang::Added(added) => added.parser().into(),
		}
	}

	fn extract_injections<L: LanguageExt>(&self, root: Node<StrDoc<L>>) -> Vec<(String, Vec<TSRange>)> {
		inject::regions(*self, root, Some(MARKUP))
	}
}

fn is_go_template(source: &str) -> bool {
	source.split("{{").skip(1).map(action).any(is_go_action)
}

fn action(text: &str) -> &str {
	let inside = text.split_once("}}").map_or(text, |(inside, _)| inside);
	inside.trim_start_matches('-').trim_start()
}

fn is_go_action(action: &str) -> bool {
	let mut words = action.split(|c: char| c.is_whitespace() || c == '(');
	let opens_with_keyword = words
		.clone()
		.next()
		.is_some_and(|word| GO_KEYWORDS.contains(&word));
	action.starts_with("/*") || opens_with_keyword || words.any(|word| word.starts_with('.'))
}

fn is_systemd_unit(path: &Path) -> bool {
	match path.extension().and_then(|ext| ext.to_str()) {
		Some("conf") => dropin(path).is_some_and(is_unit_extension),
		Some(ext) => is_unit_extension(ext),
		None => false,
	}
}

fn dropin(path: &Path) -> Option<&str> {
	let dir = path.parent()?.file_name()?.to_str()?;
	Path::new(dir.strip_suffix(".d")?).extension()?.to_str()
}

fn is_unit_extension(ext: &str) -> bool {
	SYSTEMD_UNIT_EXTENSIONS.contains(&ext)
}

fn from_shebang(first_line: &str) -> Option<Lang> {
	let shebang = first_line.strip_prefix("#!")?;
	let interpreter = shebang.rsplit('/').next()?.split_whitespace().last()?;
	match interpreter {
		"bash" | "sh" | "zsh" => Some(Lang::Builtin(SupportLang::Bash)),
		"python" | "python3" => Some(Lang::Builtin(SupportLang::Python)),
		"ruby" => Some(Lang::Builtin(SupportLang::Ruby)),
		"node" => Some(Lang::Builtin(SupportLang::JavaScript)),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_html_with_go_actions_as_a_go_template() {
		let lang = Lang::of(
			Path::new("menu.html"),
			"{{- range .Pages }}<a>{{ .Title }}</a>{{ end -}}",
		);
		assert_eq!(lang, Some(Lang::Added(Added::GoTmpl)));
	}

	#[test]
	fn reads_html_calling_a_go_function_as_a_go_template() {
		let lang = Lang::of(
			Path::new("comment.html"),
			r#"{{ print "<!-- " (.Get 0) " -->" | safeHTML }}"#,
		);
		assert_eq!(lang, Some(Lang::Added(Added::GoTmpl)));
	}

	#[test]
	fn reads_a_go_templates_markup_by_its_inner_extension() {
		let lang = Lang::markup(Path::new("values.yaml.gotmpl"));
		assert_eq!(lang, Some(Lang::Builtin(SupportLang::Yaml)));
	}

	#[test]
	fn reads_an_html_files_go_template_markup_as_html() {
		let lang = Lang::markup(Path::new("baseof.html"));
		assert_eq!(lang, Some(MARKUP));
	}

	#[test]
	fn reads_a_go_templates_markup_as_html_when_no_extension_names_one() {
		let lang = Lang::markup(Path::new("page.gotmpl"));
		assert_eq!(lang, Some(MARKUP));
	}

	#[test]
	fn leaves_a_go_templates_markup_unread_when_ahem_has_no_grammar_for_it() {
		let lang = Lang::markup(Path::new("nginx.conf.gotmpl"));
		assert_eq!(lang, None);
	}

	#[test]
	fn reads_html_with_other_mustaches_as_html() {
		let lang = Lang::of(
			Path::new("index.html"),
			"<p>{{ $t('greeting') }} {{#if user}}{{ user }}{{/if}}</p>",
		);
		assert_eq!(lang, Some(Lang::Builtin(SupportLang::Html)));
	}

	#[test]
	fn reads_a_service_file_as_ini() {
		let lang = Lang::from_path(Path::new("x.service"));
		assert_eq!(lang, Some(Lang::Added(Added::Ini)));
	}

	#[test]
	fn reads_a_units_override_conf_as_ini() {
		let lang = Lang::from_path(Path::new("foo.service.d/override.conf"));
		assert_eq!(lang, Some(Lang::Added(Added::Ini)));
	}

	#[test]
	fn reads_a_targets_override_conf_as_ini() {
		let lang = Lang::from_path(Path::new("sockets.target.d/x.conf"));
		assert_eq!(lang, Some(Lang::Added(Added::Ini)));
	}

	#[test]
	fn leaves_a_bare_conf_file_unread() {
		let lang = Lang::from_path(Path::new("x.conf"));
		assert_ne!(lang, Some(Lang::Added(Added::Ini)));
	}

	#[test]
	fn leaves_a_dot_ini_file_unread() {
		let lang = Lang::from_path(Path::new("x.ini"));
		assert_ne!(lang, Some(Lang::Added(Added::Ini)));
	}

	#[test]
	fn leaves_a_conf_under_an_unrelated_d_directory_unread() {
		let lang = Lang::from_path(Path::new("/etc/sudoers.d/x.conf"));
		assert_ne!(lang, Some(Lang::Added(Added::Ini)));
	}

	#[test]
	fn leaves_a_conf_under_a_plain_conf_d_directory_unread() {
		let lang = Lang::from_path(Path::new("conf.d/x.conf"));
		assert_ne!(lang, Some(Lang::Added(Added::Ini)));
	}
}
