// Copyright (c) 2026 Joseph Hale
// SPDX-License-Identifier: MPL-2.0

use crate::lang::Lang;
use ast_grep_config::{
	GlobalRules, RuleConfig, SerializableRule, SerializableRuleConfig, SerializableRuleCore, Severity,
	from_str,
};
use ast_grep_core::replacer::TemplateFix;
use include_dir::{Dir, include_dir};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;

static RULES: Dir = include_dir!("$CARGO_MANIFEST_DIR/rules");
static TESTS: Dir = include_dir!("$CARGO_MANIFEST_DIR/rule-tests");

#[derive(Deserialize)]
struct Authored {
	id: String,
	severity: Severity,
	message: String,
	rule: SerializableRule,
	except: Option<SerializableRule>,
	#[serde(default)]
	languages: BTreeMap<Lang, Tailored>,
}

#[derive(Deserialize)]
struct Tailored {
	message: Option<String>,
	addendum: Option<String>,
	except: Option<serde_yaml::Value>,
	#[serde(flatten)]
	rule: serde_yaml::Mapping,
}

#[derive(Deserialize)]
#[serde(try_from = "serde_yaml::Mapping")]
pub struct Entry {
	pub invalid: Option<Flagged>,
	pub valid: Option<String>,
	pub misparsed: bool,
}

impl TryFrom<serde_yaml::Mapping> for Entry {
	type Error = String;

	fn try_from(entry: serde_yaml::Mapping) -> Result<Self, String> {
		let keys: Vec<Option<&str>> = entry.keys().map(serde_yaml::Value::as_str).collect();
		match snippet_keys(&keys) {
			[Some("invalid")] | [Some("valid")] | [Some("invalid"), Some("valid")] => Ok(Entry {
				invalid: field(&entry, "invalid")?,
				valid: field(&entry, "valid")?,
				misparsed: field(&entry, "misparsed")?.unwrap_or_default(),
			}),
			[Some("valid"), Some("invalid")] => Err("write invalid before valid in an entry".to_string()),
			_ => Err("an entry holds invalid, valid, or both, then at most misparsed".to_string()),
		}
	}
}

fn snippet_keys<'a>(keys: &'a [Option<&'a str>]) -> &'a [Option<&'a str>] {
	match keys.split_last() {
		Some((Some("misparsed"), snippets)) => snippets,
		_ => keys,
	}
}

fn field<T: DeserializeOwned>(entry: &serde_yaml::Mapping, key: &str) -> Result<Option<T>, String> {
	entry
		.get(key)
		.cloned()
		.map(serde_yaml::from_value)
		.transpose()
		.map_err(|error| format!("{key}: {error}"))
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Flagged {
	Anywhere(String),
	At { line: usize, source: String },
}

impl Flagged {
	pub fn source(&self) -> &str {
		match self {
			Flagged::Anywhere(source) | Flagged::At { source, .. } => source,
		}
	}

	pub fn line(&self) -> Option<usize> {
		match self {
			Flagged::Anywhere(_) => None,
			Flagged::At { line, .. } => Some(*line),
		}
	}
}

pub struct Rule {
	pub id: String,
	pub severity: Severity,
	pub matchers: BTreeMap<Lang, RuleConfig<Lang>>,
	pub tests: BTreeMap<Lang, Vec<Entry>>,
}

pub fn compile() -> Result<Vec<Rule>, String> {
	let mut rules = vec![];
	for file in RULES.files() {
		let name = file.path().file_name().ok_or("rule file has no name")?;
		let stem = file.path().file_stem().ok_or("rule file has no name")?;
		let text = file.contents_utf8().ok_or("rule file is not utf-8")?;
		let definition: Authored =
			from_str(text).map_err(|error| format!("{}: {error}", file.path().display()))?;
		check_name(&definition.id, stem)?;
		rules.push(assemble(definition, tests(name)?)?);
	}
	rules.sort_by(|a, b| a.id.cmp(&b.id));
	Ok(rules)
}

fn check_name(id: &str, stem: &std::ffi::OsStr) -> Result<(), String> {
	let stem = stem.to_string_lossy();
	if id == stem {
		return Ok(());
	}
	Err(format!(
		"rules/{stem}.yml declares the id {id}, which is the name it has to go by"
	))
}

fn tests(name: &std::ffi::OsStr) -> Result<BTreeMap<Lang, Vec<Entry>>, String> {
	let file = TESTS
		.get_file(name)
		.ok_or_else(|| format!("rule-tests/{} is missing", name.to_string_lossy()))?;
	let text = file.contents_utf8().ok_or("test file is not utf-8")?;
	from_str(text).map_err(|error| format!("{}: {error}", file.path().display()))
}

fn assemble(definition: Authored, tests: BTreeMap<Lang, Vec<Entry>>) -> Result<Rule, String> {
	let mut matchers = BTreeMap::new();
	for (lang, entries) in &tests {
		check_evidence(&definition.id, *lang, entries)?;
		let rule_config =
			matcher(&definition, *lang).map_err(|error| format!("{}.{lang}: {error}", definition.id))?;
		matchers.insert(*lang, rule_config);
	}
	for lang in definition.languages.keys() {
		check_tailoring(&definition.id, *lang, &tests)?;
	}
	Ok(Rule {
		id: definition.id.clone(),
		severity: definition.severity.clone(),
		matchers,
		tests,
	})
}

fn check_evidence(id: &str, lang: Lang, entries: &[Entry]) -> Result<(), String> {
	let flags = entries.iter().any(|entry| entry.invalid.is_some());
	let passes = entries.iter().any(|entry| entry.valid.is_some());
	match flags && passes {
		true => Ok(()),
		false => Err(format!(
			"{id}.{lang}: each language needs an invalid snippet and a valid one"
		)),
	}
}

fn check_tailoring(id: &str, lang: Lang, tests: &BTreeMap<Lang, Vec<Entry>>) -> Result<(), String> {
	match tests.contains_key(&lang) {
		true => Ok(()),
		false => Err(format!("{id}: {lang} is tailored but has no snippets")),
	}
}

fn matcher(definition: &Authored, lang: Lang) -> Result<RuleConfig<Lang>, String> {
	let config = SerializableRuleConfig {
		core: SerializableRuleCore {
			rule: body(definition, lang)?,
			constraints: None,
			utils: None,
			transform: None,
		},
		fix: None,
		rewriters: None,
		id: definition.id.clone(),
		language: lang,
		message: message(definition, lang),
		note: None,
		severity: definition.severity.clone(),
		labels: None,
		files: None,
		ignores: None,
		url: None,
		metadata: None,
	};
	let rule_config =
		RuleConfig::try_from(config, &GlobalRules::default()).map_err(|error| error.to_string())?;
	check_captures(&rule_config)?;
	Ok(rule_config)
}

fn check_captures(rule_config: &RuleConfig<Lang>) -> Result<(), String> {
	let variables = rule_config.matcher.defined_vars();
	let message = TemplateFix::with_transform(&rule_config.message, &rule_config.language, &[]);
	let missing: Vec<&str> = message
		.used_vars()
		.into_iter()
		.filter(|name| !variables.contains(name))
		.collect();
	match missing.is_empty() {
		true => Ok(()),
		false => Err(format!(
			"the message names ${}, which the matcher does not capture",
			missing.join(", $")
		)),
	}
}

fn message(definition: &Authored, lang: Lang) -> String {
	let tailoring = definition.languages.get(&lang);
	let message = tailoring
		.and_then(|tailoring| tailoring.message.clone())
		.unwrap_or_else(|| definition.message.clone());
	match tailoring.and_then(|tailoring| tailoring.addendum.as_ref()) {
		Some(addendum) => format!("{message} {addendum}"),
		None => message,
	}
}

fn body(definition: &Authored, lang: Lang) -> Result<SerializableRule, String> {
	let tailoring = definition.languages.get(&lang);
	let base = match tailoring.filter(|tailoring| !tailoring.rule.is_empty()) {
		Some(tailoring) => reparse(serde_yaml::Value::Mapping(tailoring.rule.clone()))?,
		None => definition.rule.clone(),
	};
	let exception = tailoring
		.and_then(|tailoring| tailoring.except.clone())
		.map(reparse)
		.transpose()?;
	let exceptions: Vec<SerializableRule> = [definition.except.clone(), exception]
		.into_iter()
		.flatten()
		.map(negate)
		.collect();
	match exceptions.is_empty() {
		true => Ok(base),
		false => Ok(compose(base, exceptions)),
	}
}

fn reparse(body: serde_yaml::Value) -> Result<SerializableRule, String> {
	let text = serde_yaml::to_string(&body).map_err(|error| error.to_string())?;
	from_str(&text).map_err(|error| error.to_string())
}

fn negate(rule: SerializableRule) -> SerializableRule {
	SerializableRule {
		not: Some(Box::new(rule)).into(),
		..Default::default()
	}
}

fn compose(base: SerializableRule, exceptions: Vec<SerializableRule>) -> SerializableRule {
	let mut all = vec![base];
	all.extend(exceptions);
	SerializableRule {
		all: Some(all).into(),
		..Default::default()
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use ast_grep_language::SupportLang;

	const AUTHORED: &str = "
id: example
severity: hint
message: Say it plainly.
rule:
  kind: comment
languages:
  Go:
    addendum: Go says it with a doc comment.
  Rust:
    message: Rust says it differently.
";

	#[test]
	fn keeps_the_message_for_a_language_that_does_not_tailor_it() {
		assert_eq!(
			message(&sample(), Lang::Builtin(SupportLang::Python)),
			"Say it plainly."
		);
	}

	#[test]
	fn appends_a_languages_addendum_to_the_message() {
		assert_eq!(
			message(&sample(), Lang::Builtin(SupportLang::Go)),
			"Say it plainly. Go says it with a doc comment."
		);
	}

	#[test]
	fn replaces_the_message_with_a_languages_own() {
		assert_eq!(
			message(&sample(), Lang::Builtin(SupportLang::Rust)),
			"Rust says it differently."
		);
	}

	#[test]
	fn refuses_a_message_naming_what_the_matcher_does_not_capture() {
		let definition: Authored =
			from_str("id: example\nseverity: hint\nmessage: Rename $N.\nrule:\n  kind: comment\n").unwrap();
		assert_eq!(
			matcher(&definition, Lang::Builtin(SupportLang::Go)).err(),
			Some("the message names $N, which the matcher does not capture".to_string())
		);
	}

	#[test]
	fn reads_a_pair_as_the_flagged_snippet_and_its_rewrite() {
		let entry: Entry = from_str("invalid: f(true)\nvalid: f(retry)\n").unwrap();
		assert_eq!(
			entry.invalid.map(|flagged| flagged.source().to_string()),
			Some("f(true)".to_string())
		);
		assert_eq!(entry.valid, Some("f(retry)".to_string()));
	}

	#[test]
	fn reads_a_misparsed_entry() {
		let entry: Entry = from_str("valid: f(retry)\nmisparsed: true\n").unwrap();
		assert!(entry.misparsed);
	}

	#[test]
	fn refuses_an_entry_holding_only_misparsed() {
		assert_eq!(
			entry_error("misparsed: true\n"),
			"an entry holds invalid, valid, or both, then at most misparsed"
		);
	}

	#[test]
	fn refuses_an_entry_writing_valid_before_invalid() {
		assert_eq!(
			entry_error("valid: f(retry)\ninvalid: f(true)\n"),
			"write invalid before valid in an entry"
		);
	}

	#[test]
	fn refuses_an_entry_holding_another_key() {
		assert_eq!(
			entry_error("invalid: f(true)\nnote: why\n"),
			"an entry holds invalid, valid, or both, then at most misparsed"
		);
	}

	#[test]
	fn refuses_an_empty_entry() {
		assert_eq!(
			entry_error("{}"),
			"an entry holds invalid, valid, or both, then at most misparsed"
		);
	}

	#[test]
	fn refuses_an_entry_with_an_empty_snippet() {
		assert!(from_str::<Entry>("invalid: f(true)\nvalid:\n").is_err());
	}

	fn entry_error(text: &str) -> String {
		from_str::<Entry>(text).err().unwrap().to_string()
	}

	fn sample() -> Authored {
		from_str(AUTHORED).unwrap()
	}
}
