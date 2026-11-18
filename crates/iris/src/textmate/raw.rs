//! Grammars as written: the rule tree of a TextMate grammar read from its
//! JSON (or a property list turned into the same JSON value), before any
//! include is resolved. Reading is lenient, as VS Code's is: a field of the
//! wrong type is ignored rather than failing the grammar.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::error::Error;

// ========================================================================
// Data Structures
// ========================================================================

/// A grammar as written.
#[derive(Debug)]
pub(crate) struct RawGrammar {
    /// The selector of the scopes this grammar injects itself into, for a
    /// grammar added as an injection.
    pub injection_selector: Option<String>,
    /// The rules injected into this grammar's scopes, by selector, in the
    /// order written.
    pub injections: Vec<(String, Arc<RawRule>)>,
    /// The grammar's named rules.
    pub repository: Arc<Repository>,
    /// The grammar's top-level patterns as one rule, named with the
    /// grammar's scope: what `$self` names.
    pub root: Arc<RawRule>,
    /// The grammar's scope, by which others include it (`source.rust`).
    pub scope_name: Arc<str>,
}

/// Named rules, as a grammar's or a rule's `repository`.
pub(crate) type Repository = HashMap<String, Arc<RawRule>>;

/// The captures of a pattern, by group number.
pub(crate) type RawCaptures = Vec<(usize, Arc<RawRule>)>;

/// One rule as written. Which fields are set says which kind it is: `match`
/// for a single match, `begin` with `end` or `while` for a region, and
/// otherwise a list of `patterns` or an `include`.
#[derive(Debug, Default)]
pub(crate) struct RawRule {
    /// Whether the region's own patterns are tried before its `end`.
    pub apply_end_pattern_last: bool,
    /// The `begin` pattern, set even when empty.
    pub begin: Option<String>,
    /// The scopes of the `begin` match's groups.
    pub begin_captures: Option<RawCaptures>,
    /// The scopes of the groups of every match of this rule.
    pub captures: Option<RawCaptures>,
    /// The scope of the text between a region's `begin` and `end`.
    pub content_name: Option<String>,
    /// The `end` pattern.
    pub end: Option<String>,
    /// The scopes of the `end` match's groups.
    pub end_captures: Option<RawCaptures>,
    /// A rule to include in place of this one (`#name`, `$self`,
    /// `source.js`, `source.js#name`).
    pub include: Option<String>,
    /// The `match` pattern, when not empty.
    pub match_: Option<String>,
    /// The scope of the text the rule matches.
    pub name: Option<String>,
    /// The rules tried inside a region, or the list this rule stands for.
    pub patterns: Option<Vec<Arc<RawRule>>>,
    /// Named rules visible to this rule's patterns, over the grammar's.
    pub repository: Option<Arc<Repository>>,
    /// The `while` pattern, when not empty.
    pub while_: Option<String>,
    /// The scopes of the `while` match's groups.
    pub while_captures: Option<RawCaptures>,
}

// ========================================================================
// RawGrammar Implementations
// ========================================================================

impl RawGrammar {
    /// The grammar written as `value`, a JSON object.
    pub(crate) fn from_value(value: &Value) -> Result<Self, Error> {
        let object = value.as_object().ok_or(Error::MissingScopeName)?;
        let scope_name: Arc<str> = string(object, "scopeName")
            .ok_or(Error::MissingScopeName)?
            .into();
        let root = Arc::new(RawRule {
            name: Some(scope_name.to_string()),
            patterns: Some(patterns(object.get("patterns"))),
            ..RawRule::default()
        });
        let injections = object
            .get("injections")
            .and_then(Value::as_object)
            .map(|injections| {
                injections
                    .iter()
                    .filter_map(|(selector, rule)| Some((selector.clone(), rule_of(rule)?)))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            injection_selector: string(object, "injectionSelector"),
            injections,
            repository: Arc::new(repository(object.get("repository")).unwrap_or_default()),
            root,
            scope_name,
        })
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The string at `key` of `object`, if it is one.
fn string(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The rule written as `value`, if it is an object.
fn rule_of(value: &Value) -> Option<Arc<RawRule>> {
    let object = value.as_object()?;
    Some(Arc::new(RawRule {
        apply_end_pattern_last: object.get("applyEndPatternLast").is_some_and(is_truthy),
        begin: string(object, "begin"),
        begin_captures: captures(object.get("beginCaptures")),
        captures: captures(object.get("captures")),
        content_name: string(object, "contentName"),
        end: string(object, "end"),
        end_captures: captures(object.get("endCaptures")),
        include: string(object, "include"),
        match_: string(object, "match").filter(|source| !source.is_empty()),
        name: string(object, "name"),
        patterns: object.get("patterns").map(|value| patterns(Some(value))),
        repository: repository(object.get("repository")).map(Arc::new),
        while_: string(object, "while").filter(|source| !source.is_empty()),
        while_captures: captures(object.get("whileCaptures")),
    }))
}

/// The rules of a `patterns` array, skipping entries that are not rules.
fn patterns(value: Option<&Value>) -> Vec<Arc<RawRule>> {
    value
        .and_then(Value::as_array)
        .map(|patterns| patterns.iter().filter_map(rule_of).collect())
        .unwrap_or_default()
}

/// The named rules of a `repository` object.
fn repository(value: Option<&Value>) -> Option<Repository> {
    let object = value?.as_object()?;
    Some(
        object
            .iter()
            .filter_map(|(name, rule)| Some((name.clone(), rule_of(rule)?)))
            .collect(),
    )
}

/// The captures of a `captures` object keyed by group number, or of an
/// array indexed by it.
fn captures(value: Option<&Value>) -> Option<RawCaptures> {
    match value? {
        Value::Object(object) => Some(
            object
                .iter()
                .filter_map(|(group, rule)| Some((group.trim().parse().ok()?, rule_of(rule)?)))
                .collect(),
        ),
        Value::Array(array) => Some(
            array
                .iter()
                .enumerate()
                .filter_map(|(group, rule)| Some((group, rule_of(rule)?)))
                .collect(),
        ),
        _ => None,
    }
}

/// Whether `value` counts as set, as JavaScript reads a flag.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Null => false,
        Value::Array(_) | Value::Object(_) => true,
    }
}
