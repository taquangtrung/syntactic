//! Language configurations: what an editor knows about a language besides
//! its grammar, read from VS Code's `language-configuration.json`: comment
//! tokens, brackets, and the pairs typing closes or a selection is wrapped in.

use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use super::context::Context;
use super::folding::Folding;
use super::indent::{EnterAction, Indent};
use crate::error::Error;
use crate::textmate::{Groups, Regex, Scratch};

// ========================================================================
// Constants
// ========================================================================

/// The characters an auto-closing pair closes before when a configuration
/// names none: VS Code's default.
const DEFAULT_AUTO_CLOSE_BEFORE: &str = ";:.,=}])> \n\t";

// ========================================================================
// Data Structures
// ========================================================================

/// One language's configuration. Reading is lenient, as VS Code's is: a
/// field of the wrong type is left out rather than failing the whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageConfig {
    /// The characters a pair closes before; it always closes at a line's end.
    pub auto_close_before: String,
    /// The pairs typing an opener closes.
    pub auto_closing_pairs: Vec<AutoClosingPair>,
    /// The block comment's delimiters.
    pub block_comment: Option<Pair>,
    /// The pairs that nest and match, as brackets.
    pub brackets: Vec<Pair>,
    /// What leads each line of a block comment opened by the block
    /// comment's opener and it (`*` in `/**`), which Enter continues.
    pub comment_leader: Option<String>,
    /// The line comments Enter continues, by what they start with (`///`).
    pub continued_comments: Vec<String>,
    /// What a line closing a block matches: `decreaseIndentPattern`.
    pub(crate) decrease_indent: Option<TextPattern>,
    /// How its code is folded.
    pub folding: Folding,
    /// What the text before the cursor matches when Enter indents:
    /// `increaseIndentPattern`.
    pub(crate) increase_indent: Option<TextPattern>,
    /// What code ending a line indents the next (`:` in Python); a
    /// pair left open always does.
    pub indent_after: Vec<String>,
    /// The token starting a line comment.
    pub line_comment: Option<String>,
    /// What Enter does where each applies, the first that does deciding:
    /// `onEnterRules`.
    pub(crate) on_enter_rules: Vec<OnEnterRule>,
    /// The words that, starting a line, close the block it is in
    /// (`else`, `end`).
    pub outdent_words: Vec<String>,
    /// The pairs a selection is wrapped in when one half is typed over it.
    pub surrounding_pairs: Vec<Pair>,
}

/// A pair typing `open` closes, except in the contexts listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoClosingPair {
    /// What closes the pair.
    pub close: String,
    /// Where typing `open` does not close it.
    pub not_in: Vec<Context>,
    /// What opens the pair.
    pub open: String,
}

/// A rule of what Enter does, as `onEnterRules` write one: it applies when
/// the text before the cursor, and the text after it and the line before
/// as far as it says, match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OnEnterRule {
    /// What Enter does where it applies.
    pub action: EnterAction,
    /// What the text after the cursor matches, if it says.
    after: Option<TextPattern>,
    /// What the text before the cursor matches.
    before: TextPattern,
    /// What the line before matches, if it says.
    previous: Option<TextPattern>,
}

/// A pattern a language configuration writes, compiled once.
#[derive(Clone)]
pub(crate) struct TextPattern {
    /// The pattern compiled.
    regex: Arc<Regex>,
    /// The pattern as written, with its flags.
    source: Arc<str>,
}

/// An opening and a closing delimiter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    /// What closes the pair.
    pub close: String,
    /// What opens the pair.
    pub open: String,
}

// ========================================================================
// AutoClosingPair Implementations
// ========================================================================

impl AutoClosingPair {
    /// Whether the pair opens and closes with one same character, as
    /// quotes do.
    fn is_quote(&self) -> bool {
        self.open == self.close && self.open.chars().count() == 1
    }
}

impl From<&Pair> for AutoClosingPair {
    fn from(pair: &Pair) -> Self {
        Self {
            close: pair.close.clone(),
            not_in: Vec::new(),
            open: pair.open.clone(),
        }
    }
}

// ========================================================================
// LanguageConfig Implementations
// ========================================================================

impl LanguageConfig {
    /// A configuration with `brackets` and `quotes`, each pair of both
    /// closing on typing and wrapping a selection; quotes close only in
    /// code. Comments are left for the caller to set.
    pub fn with_pairs(brackets: Vec<Pair>, quotes: &[&str]) -> Self {
        let quoting = quotes.iter().map(|&quote| AutoClosingPair {
            close: quote.to_owned(),
            not_in: vec![Context::Comment, Context::String],
            open: quote.to_owned(),
        });
        let auto_closing_pairs: Vec<AutoClosingPair> = brackets
            .iter()
            .map(AutoClosingPair::from)
            .chain(quoting)
            .collect();
        Self {
            surrounding_pairs: auto_closing_pairs.iter().map(Pair::from).collect(),
            auto_closing_pairs,
            brackets,
            ..Self::default()
        }
    }

    /// The configuration written as JSON (a `language-configuration.json`).
    /// Pairs fall back as in VS Code: auto-closing pairs to the brackets,
    /// surrounding pairs to the auto-closing pairs. An off-side language
    /// folds by indentation.
    pub fn from_json(json: &str) -> Result<Self, Error> {
        let value: Value = serde_json::from_str(json)?;
        let comments = &value["comments"];
        let brackets: Vec<Pair> = read_list(&value["brackets"], read_pair);
        let auto_closing_pairs = match value["autoClosingPairs"].as_array() {
            Some(_) => read_list(&value["autoClosingPairs"], read_auto_closing_pair),
            None => brackets.iter().map(AutoClosingPair::from).collect(),
        };
        let surrounding_pairs = match value["surroundingPairs"].as_array() {
            Some(_) => read_list(&value["surroundingPairs"], read_pair),
            None => auto_closing_pairs.iter().map(Pair::from).collect(),
        };
        Ok(Self {
            auto_close_before: value["autoCloseBefore"]
                .as_str()
                .unwrap_or(DEFAULT_AUTO_CLOSE_BEFORE)
                .to_owned(),
            auto_closing_pairs,
            block_comment: read_pair(&comments["blockComment"]),
            brackets,
            comment_leader: None,
            continued_comments: Vec::new(),
            decrease_indent: read_pattern(&value["indentationRules"]["decreaseIndentPattern"]),
            folding: match value["folding"]["offSide"].as_bool() {
                Some(true) => Folding::Indentation,
                _ => Folding::Brackets,
            },
            increase_indent: read_pattern(&value["indentationRules"]["increaseIndentPattern"]),
            indent_after: Vec::new(),
            line_comment: read_line_comment(&comments["lineComment"]),
            on_enter_rules: read_list(&value["onEnterRules"], read_on_enter_rule),
            outdent_words: Vec::new(),
            surrounding_pairs,
        })
    }

    /// The pair to close after typing, if any: `before` is the line up to
    /// the cursor with the typed text, `context` where the text was typed,
    /// and `after` the character after the cursor. A longer opener wins
    /// (`/**` over `/*`), and a quote never closes after a word character,
    /// so an apostrophe stays one.
    pub fn auto_close(
        &self,
        before: &str,
        context: Context,
        after: Option<char>,
    ) -> Option<&AutoClosingPair> {
        if after.is_some_and(|next| !self.auto_close_before.contains(next)) {
            return None;
        }
        self.auto_closing_pairs
            .iter()
            .filter(|pair| before.ends_with(&pair.open) && !pair.not_in.contains(&context))
            .filter(|pair| !(pair.is_quote() && is_after_word(before, &pair.open)))
            .max_by_key(|pair| pair.open.len())
    }

    /// The pair to wrap a selection in when `typed` is typed over it.
    pub fn surrounding_pair(&self, typed: &str) -> Option<&Pair> {
        self.surrounding_pairs
            .iter()
            .find(|pair| pair.open == typed)
    }
}

impl Default for LanguageConfig {
    /// No comments and no pairs, closing before VS Code's default characters.
    fn default() -> Self {
        Self {
            auto_close_before: DEFAULT_AUTO_CLOSE_BEFORE.to_owned(),
            auto_closing_pairs: Vec::new(),
            block_comment: None,
            brackets: Vec::new(),
            comment_leader: None,
            continued_comments: Vec::new(),
            decrease_indent: None,
            folding: Folding::default(),
            increase_indent: None,
            indent_after: Vec::new(),
            line_comment: None,
            on_enter_rules: Vec::new(),
            outdent_words: Vec::new(),
            surrounding_pairs: Vec::new(),
        }
    }
}

// ========================================================================
// OnEnterRule Implementations
// ========================================================================

impl OnEnterRule {
    /// Whether the rule applies with `before` the cursor and `after` it,
    /// and `previous` the line before, if there is one.
    pub(crate) fn applies(&self, before: &str, after: &str, previous: Option<&str>) -> bool {
        self.before.is_match(before)
            && self
                .after
                .as_ref()
                .is_none_or(|pattern| pattern.is_match(after))
            && self
                .previous
                .as_ref()
                .is_none_or(|pattern| pattern.is_match(previous.unwrap_or("")))
    }
}

// ========================================================================
// Pair Implementations
// ========================================================================

impl Pair {
    /// The pair opened by `open` and closed by `close`.
    pub fn new(open: impl Into<String>, close: impl Into<String>) -> Self {
        Self {
            close: close.into(),
            open: open.into(),
        }
    }
}

// ========================================================================
// TextPattern Implementations
// ========================================================================

impl TextPattern {
    /// `source`, ignoring case when `ignore_case` says; `None` when no
    /// engine reads it.
    fn new(source: &str, ignore_case: bool) -> Option<Self> {
        let source = match ignore_case {
            true => format!("(?i){source}"),
            false => source.to_owned(),
        };
        let regex = Regex::without_g(&source, false, false).ok()?;
        Some(Self {
            regex: Arc::new(regex),
            source: source.into(),
        })
    }

    /// Whether `text` holds a match.
    pub(crate) fn is_match(&self, text: &str) -> bool {
        self.regex
            .find(text, 0, &mut Scratch::default(), &mut Groups::new(), false)
            .is_some()
    }
}

impl fmt::Debug for TextPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TextPattern").field(&self.source).finish()
    }
}

impl PartialEq for TextPattern {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Eq for TextPattern {}

impl From<&AutoClosingPair> for Pair {
    fn from(pair: &AutoClosingPair) -> Self {
        Self {
            close: pair.close.clone(),
            open: pair.open.clone(),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The entries of the list `value` that `read` accepts.
fn read_list<T>(value: &Value, read: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(read)
        .collect()
}

/// A pair written `["(", ")"]` or `{ "open": "(", "close": ")" }`; both
/// halves must be set.
fn read_pair(value: &Value) -> Option<Pair> {
    let (open, close) = match value {
        Value::Array(halves) => (halves.first()?, halves.get(1)?),
        Value::Object(fields) => (fields.get("open")?, fields.get("close")?),
        _ => return None,
    };
    let (open, close) = (open.as_str()?, close.as_str()?);
    (!open.is_empty() && !close.is_empty()).then(|| Pair {
        close: close.to_owned(),
        open: open.to_owned(),
    })
}

/// An auto-closing pair, a pair with its `notIn` contexts; contexts VS
/// Code knows but Syntactic does not tell apart are left out.
fn read_auto_closing_pair(value: &Value) -> Option<AutoClosingPair> {
    let Pair { close, open } = read_pair(value)?;
    let not_in = read_list(&value["notIn"], |context| match context.as_str()? {
        "comment" => Some(Context::Comment),
        "string" => Some(Context::String),
        _ => None,
    });
    Some(AutoClosingPair {
        close,
        not_in,
        open,
    })
}

/// A pattern, written `"^\\s*end"` or `{ "pattern": "...", "flags": "i" }`;
/// one that does not compile is left out.
fn read_pattern(value: &Value) -> Option<TextPattern> {
    let (source, flags) = match value {
        Value::String(source) => (source.as_str(), ""),
        Value::Object(fields) => (
            fields.get("pattern")?.as_str()?,
            fields.get("flags").and_then(Value::as_str).unwrap_or(""),
        ),
        _ => return None,
    };
    TextPattern::new(source, flags.contains('i'))
}

/// An Enter rule, read as VS Code reads it: text appended in place of the
/// level `indent` and `indentOutdent` add, a lone tab appended standing for
/// that level. One with a pattern that does not compile is left out.
fn read_on_enter_rule(value: &Value) -> Option<OnEnterRule> {
    let action = &value["action"];
    let append = action["appendText"].as_str().unwrap_or("");
    let level = append.is_empty() || append == "\t";
    let (indent, split) = match action["indent"].as_str()? {
        "none" if append == "\t" => (Indent::Indent, false),
        "none" => (Indent::Keep, false),
        "indent" if level => (Indent::Indent, false),
        "indentOutdent" if level => (Indent::Indent, true),
        "indent" => (Indent::Keep, false),
        "indentOutdent" => (Indent::Keep, true),
        "outdent" if append == "\t" => (Indent::Keep, false),
        "outdent" => (Indent::Outdent, false),
        _ => return None,
    };
    let optional = |key: &str| match &value[key] {
        Value::Null => Some(None),
        written => read_pattern(written).map(Some),
    };
    Some(OnEnterRule {
        action: EnterAction {
            append: if append == "\t" { "" } else { append }.to_owned(),
            indent,
            remove: action["removeText"].as_u64().unwrap_or(0) as usize,
            split,
        },
        after: optional("afterText")?,
        before: read_pattern(&value["beforeText"])?,
        previous: optional("previousLineText")?,
    })
}

/// A line comment, written `"//"` or `{ "comment": "#" }`.
fn read_line_comment(value: &Value) -> Option<String> {
    let comment = value.as_str().or_else(|| value["comment"].as_str())?;
    (!comment.is_empty()).then(|| comment.to_owned())
}

/// Whether the character before `open`, at the end of `before`, is a word
/// character.
fn is_after_word(before: &str, open: &str) -> bool {
    before[..before.len() - open.len()]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: &str = r#"{
        "comments": { "lineComment": "//", "blockComment": ["/*", "*/"] },
        "brackets": [["{", "}"], ["[", "]"], ["(", ")"]],
        "autoClosingPairs": [
            ["{", "}"], ["(", ")"],
            { "open": "\"", "close": "\"", "notIn": ["string"] },
            { "open": "'", "close": "'", "notIn": ["string", "comment"] },
            { "open": "/**", "close": " */", "notIn": ["string"] },
            { "open": "/*", "close": " */" }
        ]
    }"#;

    fn closing<'a>(
        config: &'a LanguageConfig,
        before: &str,
        after: Option<char>,
    ) -> Option<&'a str> {
        config
            .auto_close(before, Context::Code, after)
            .map(|pair| pair.close.as_str())
    }

    #[test]
    fn test_both_pair_shapes_and_comment_shapes_are_read() {
        let config = LanguageConfig::from_json(RUST).unwrap();
        assert_eq!(config.line_comment.as_deref(), Some("//"));
        assert_eq!(
            config.block_comment.as_ref().map(|c| c.open.as_str()),
            Some("/*")
        );
        assert_eq!(config.auto_closing_pairs[2].not_in, [Context::String]);
        let make = LanguageConfig::from_json(r##"{"comments":{"lineComment":{"comment":"#"}}}"##);
        assert_eq!(make.unwrap().line_comment.as_deref(), Some("#"));
    }

    #[test]
    fn test_missing_pairs_fall_back_as_in_vscode() {
        let config = LanguageConfig::from_json(r#"{"brackets":[["(",")"],["", "]"], 3]}"#).unwrap();
        assert_eq!(
            config.brackets.len(),
            1,
            "empty and malformed pairs are dropped"
        );
        assert_eq!(config.auto_closing_pairs[0].open, "(");
        assert_eq!(
            config.surrounding_pair("(").map(|p| p.close.as_str()),
            Some(")")
        );
        assert_eq!(config.auto_close_before, DEFAULT_AUTO_CLOSE_BEFORE);
        assert_eq!(config.folding, Folding::Brackets);
        let python = LanguageConfig::from_json(r#"{"folding":{"offSide":true}}"#).unwrap();
        assert_eq!(python.folding, Folding::Indentation);
    }

    #[test]
    fn test_the_longest_opener_closes() {
        let config = LanguageConfig::from_json(RUST).unwrap();
        assert_eq!(closing(&config, "x /**", None), Some(" */"));
        assert_eq!(closing(&config, "x /*", None), Some(" */"));
        assert_eq!(closing(&config, "f(", None), Some(")"));
    }

    #[test]
    fn test_pairs_close_only_before_listed_characters_and_outside_not_in() {
        let config = LanguageConfig::from_json(RUST).unwrap();
        assert_eq!(closing(&config, "f(", Some(')')), Some(")"));
        assert_eq!(closing(&config, "f(", Some('x')), None);
        let in_string = config.auto_close("\"a\"", Context::String, None);
        assert!(in_string.is_none(), "a quote typed in a string");
    }

    #[test]
    fn test_a_quote_after_a_word_character_does_not_close() {
        let config = LanguageConfig::from_json(RUST).unwrap();
        assert_eq!(closing(&config, "don'", None), None);
        assert_eq!(closing(&config, "x = '", None), Some("'"));
    }

    #[test]
    fn test_every_vscode_enter_rule_compiles() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let (mut failed, mut checked) = (Vec::new(), 0);
        let extensions =
            std::fs::read_dir(root.join("../syntactic-grammars")).expect("bundled grammars");
        for extension in extensions {
            let extension = extension.expect("an entry").path();
            let Ok(entries) = std::fs::read_dir(&extension) else {
                continue;
            };
            for entry in entries {
                let path = entry.expect("an entry").path();
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                if !name.ends_with("configuration.json") {
                    continue;
                }
                let json = std::fs::read_to_string(&path).expect("readable");
                let config = LanguageConfig::from_json(&json).expect("a configuration");
                checked += 1;
                // Comments and trailing commas aside, the JSON the configuration
                // was read from.
                let written: Value = json5ish(&json);
                let rules = written["onEnterRules"].as_array().map_or(0, Vec::len);
                let indentation = &written["indentationRules"];
                if config.on_enter_rules.len() != rules
                    || indentation["increaseIndentPattern"].is_null()
                        != config.increase_indent.is_none()
                    || indentation["decreaseIndentPattern"].is_null()
                        != config.decrease_indent.is_none()
                {
                    failed.push(path.display().to_string());
                }
            }
        }
        assert!(checked > 40, "only {checked} configurations found");
        assert!(failed.is_empty(), "rules left out: {failed:?}");
    }

    /// `json` with its line comments and trailing commas dropped, as VS Code
    /// writes its configurations.
    fn json5ish(json: &str) -> Value {
        let lines: Vec<&str> = json
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect();
        let mut text = lines.join("\n");
        for close in ["}", "]"] {
            while let Some(at) = text.find(&format!(",\n{close}")) {
                text.replace_range(at..at + 1, "");
            }
        }
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }
}
