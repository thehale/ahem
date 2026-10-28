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

#[derive(Deserialize, Default)]
pub struct Snippets {
	#[serde(default)]
	pub valid: Vec<String>,
	#[serde(default)]
	pub invalid: Vec<Flagged>,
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
	pub tests: BTreeMap<Lang, Snippets>,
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

fn tests(name: &std::ffi::OsStr) -> Result<BTreeMap<Lang, Snippets>, String> {
	let file = TESTS
		.get_file(name)
		.ok_or_else(|| format!("rule-tests/{} is missing", name.to_string_lossy()))?;
	let text = file.contents_utf8().ok_or("test file is not utf-8")?;
	from_str(text).map_err(|error| format!("{}: {error}", file.path().display()))
}

fn assemble(definition: Authored, tests: BTreeMap<Lang, Snippets>) -> Result<Rule, String> {
	let mut matchers = BTreeMap::new();
	for (lang, snippets) in &tests {
		check_evidence(&definition.id, *lang, snippets)?;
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

fn check_evidence(id: &str, lang: Lang, snippets: &Snippets) -> Result<(), String> {
	match snippets.invalid.is_empty() || snippets.valid.is_empty() {
		true => Err(format!(
			"{id}.{lang}: a language needs a snippet the rule flags and one it leaves alone"
		)),
		false => Ok(()),
	}
}

fn check_tailoring(id: &str, lang: Lang, tests: &BTreeMap<Lang, Snippets>) -> Result<(), String> {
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

	fn sample() -> Authored {
		from_str(AUTHORED).unwrap()
	}
}
