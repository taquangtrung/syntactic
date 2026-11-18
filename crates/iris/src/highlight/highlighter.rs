//! Highlight names: a small vocabulary, after tree-sitter's, that tokens'
//! scopes resolve to, so a host styles a few names instead of matching
//! TextMate scopes the way a theme does.

use rustc_hash::FxHashMap as HashMap;

use crate::textmate::Scopes;

// ========================================================================
// Constants
// ========================================================================

/// Every name a token can resolve to.
pub const HIGHLIGHT_NAMES: &[&str] = &[
    "attribute",
    "comment",
    "comment.documentation",
    "constant",
    "constant.builtin",
    "diff.delta",
    "diff.minus",
    "diff.plus",
    "escape",
    "function",
    "function.builtin",
    "function.macro",
    "keyword",
    "keyword.control",
    "label",
    "markup.bold",
    "markup.heading",
    "markup.italic",
    "markup.link",
    "markup.list",
    "markup.quote",
    "markup.raw",
    "markup.strikethrough",
    "module",
    "number",
    "operator",
    "property",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.special",
    "string",
    "string.special",
    "tag",
    "type",
    "type.builtin",
    "variable",
    "variable.builtin",
    "variable.parameter",
];

/// The name each TextMate scope resolves to, by scope prefix. A scope
/// takes the rule of its longest prefix listed; a scope no rule lists, such
/// as `meta.function` or `punctuation.definition.string`, takes the name of
/// the scope around it, so a string's quotes are part of the string.
const RULES: &[(&str, &str)] = &[
    ("comment", "comment"),
    ("comment.block.documentation", "comment.documentation"),
    ("comment.line.documentation", "comment.documentation"),
    ("constant", "constant"),
    ("constant.character.entity", "escape"),
    ("constant.character.escape", "escape"),
    ("constant.language", "constant.builtin"),
    ("constant.numeric", "number"),
    ("constant.other.placeholder", "string.special"),
    ("entity.name.class", "type"),
    ("entity.name.function", "function"),
    ("entity.name.function.decorator", "attribute"),
    ("entity.name.function.macro", "function.macro"),
    ("entity.name.function.preprocessor", "function.macro"),
    ("entity.name.label", "label"),
    ("entity.name.module", "module"),
    ("entity.name.namespace", "module"),
    ("entity.name.tag", "tag"),
    ("entity.name.type", "type"),
    ("entity.other.attribute-name", "attribute"),
    ("entity.other.inherited-class", "type"),
    ("keyword", "keyword"),
    ("keyword.control", "keyword.control"),
    ("keyword.operator", "operator"),
    ("keyword.operator.expression", "keyword"),
    ("keyword.operator.new", "keyword"),
    ("markup.bold", "markup.bold"),
    ("markup.changed", "diff.delta"),
    ("markup.deleted", "diff.minus"),
    ("markup.heading", "markup.heading"),
    ("markup.inline.raw", "markup.raw"),
    ("markup.inserted", "diff.plus"),
    ("markup.italic", "markup.italic"),
    ("markup.quote", "markup.quote"),
    ("markup.raw", "markup.raw"),
    ("markup.strikethrough", "markup.strikethrough"),
    ("markup.underline.link", "markup.link"),
    ("meta.attribute", "attribute"),
    ("meta.brace", "punctuation.bracket"),
    ("meta.function-call.generic", "function"),
    ("meta.object-literal.key", "property"),
    ("punctuation.accessor", "punctuation.delimiter"),
    ("punctuation.brackets", "punctuation.bracket"),
    ("punctuation.comma", "punctuation.delimiter"),
    ("punctuation.definition.arguments", "punctuation.bracket"),
    ("punctuation.definition.block", "punctuation.bracket"),
    ("punctuation.definition.list", "markup.list"),
    ("punctuation.definition.parameters", "punctuation.bracket"),
    ("punctuation.definition.tag", "punctuation.bracket"),
    (
        "punctuation.definition.template-expression",
        "punctuation.special",
    ),
    (
        "punctuation.definition.typeparameters",
        "punctuation.bracket",
    ),
    ("punctuation.parenthesis", "punctuation.bracket"),
    ("punctuation.section", "punctuation.bracket"),
    ("punctuation.section.embedded", "punctuation.special"),
    ("punctuation.separator", "punctuation.delimiter"),
    ("punctuation.terminator", "punctuation.delimiter"),
    ("storage", "keyword"),
    ("storage.type.built-in", "type.builtin"),
    ("storage.type.primitive", "type.builtin"),
    ("string", "string"),
    ("string.regexp", "string.special"),
    ("support.class", "type.builtin"),
    ("support.constant", "constant.builtin"),
    ("support.function", "function.builtin"),
    ("support.type", "type.builtin"),
    ("support.type.property-name", "property"),
    ("support.variable", "variable.builtin"),
    ("support.variable.property", "property"),
    ("variable", "variable"),
    ("variable.language", "variable.builtin"),
    ("variable.other.constant", "constant"),
    ("variable.other.member", "property"),
    ("variable.other.object.property", "property"),
    ("variable.other.property", "property"),
    ("variable.parameter", "variable.parameter"),
];

// ========================================================================
// Data Structures
// ========================================================================

/// Resolves tokens' scopes to the highlight names a host styles, given as
/// a list: a token resolves to an index into it.
#[derive(Debug)]
pub struct Highlighter {
    /// The host's names.
    names: Vec<String>,
    /// The host's name each rule resolves to, `None` when the host styles
    /// no name the rule's could fall back to, by the rule's scope prefix.
    rules: HashMap<&'static str, Option<usize>>,
}

// ========================================================================
// Highlighter Implementations
// ========================================================================

impl Highlighter {
    /// A highlighter for the host's `names`, each one of
    /// [`HIGHLIGHT_NAMES`] or a prefix of one (`keyword` styles
    /// `keyword.control` too); a name in neither is never resolved to.
    pub fn new(names: &[&str]) -> Self {
        let rules = RULES
            .iter()
            .map(|&(scope, name)| (scope, resolve_name(name, names)))
            .collect();
        Self {
            names: names.iter().map(|&name| name.to_owned()).collect(),
            rules,
        }
    }

    /// The index in the host's names of the highlight name `name` (a
    /// tree-sitter capture's, `function.method`): its own, else its
    /// longest prefix of whole dotted parts there; `None` for neither.
    pub fn resolve(&self, name: &str) -> Option<usize> {
        resolve_name(name, &self.names)
    }

    /// The host's names, in its order.
    #[cfg(feature = "tree-sitter")]
    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    /// The index in the host's names that `scopes` resolve to: from the
    /// innermost scope outward, the first scope a rule lists decides, and
    /// `None` when that rule's name has no host name or no scope is listed.
    pub fn highlight(&self, scopes: &Scopes) -> Option<usize> {
        scopes
            .iter_inner_first()
            .find_map(|scope| self.rule_of(scope))
            .flatten()
    }

    /// The same for a scope stack written out, outermost first: for a host
    /// that has added scopes to a token's own (a keyword it picks out).
    pub fn highlight_stack(&self, stack: &[&str]) -> Option<usize> {
        stack
            .iter()
            .rev()
            .find_map(|scope| self.rule_of(scope))
            .flatten()
    }

    /// The rule of `scope`'s longest listed prefix, if any.
    fn rule_of(&self, scope: &str) -> Option<Option<usize>> {
        let mut prefix = scope;
        loop {
            if let Some(&rule) = self.rules.get(prefix) {
                return Some(rule);
            }
            prefix = &prefix[..prefix.rfind('.')?];
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The index in `names` of `name` or its longest prefix there.
pub(crate) fn resolve_name(name: &str, names: &[impl AsRef<str>]) -> Option<usize> {
    let mut prefix = name;
    loop {
        if let Some(index) = names.iter().position(|host| host.as_ref() == prefix) {
            return Some(index);
        }
        prefix = &prefix[..prefix.rfind('.')?];
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn stack(scopes: &[&str]) -> Scopes {
        scopes.iter().fold(Scopes::default(), |stack, scope| {
            stack.push(Arc::from(*scope))
        })
    }

    fn highlight<'a>(names: &[&'a str], scopes: &[&str]) -> Option<&'a str> {
        Highlighter::new(names)
            .highlight(&stack(scopes))
            .map(|index| names[index])
    }

    #[test]
    fn test_rules_resolve_only_to_listed_names_and_use_every_name() {
        for &(scope, name) in RULES {
            assert!(HIGHLIGHT_NAMES.contains(&name), "{scope} -> {name}");
        }
        for name in HIGHLIGHT_NAMES {
            assert!(
                RULES.iter().any(|&(_, rule)| rule == *name),
                "no rule resolves to {name}"
            );
        }
    }

    #[test]
    fn test_a_scope_takes_the_rule_of_its_longest_prefix() {
        let scopes = ["source.rust", "entity.name.function.macro.rust"];
        assert_eq!(highlight(HIGHLIGHT_NAMES, &scopes), Some("function.macro"));
        let scopes = ["source.rust", "entity.name.function.rust"];
        assert_eq!(highlight(HIGHLIGHT_NAMES, &scopes), Some("function"));
    }

    #[test]
    fn test_unlisted_scopes_take_the_name_of_the_scope_around_them() {
        let quote = [
            "source.rust",
            "string.quoted.double.rust",
            "punctuation.definition.string.begin.rust",
        ];
        assert_eq!(highlight(HIGHLIGHT_NAMES, &quote), Some("string"));
        assert_eq!(highlight(HIGHLIGHT_NAMES, &["source.rust"]), None);
    }

    #[test]
    fn test_a_written_out_stack_resolves_as_the_token_s_own() {
        let scopes = ["source.rust", "comment.line.rust", "keyword.todo"];
        let highlighter = Highlighter::new(HIGHLIGHT_NAMES);
        assert_eq!(
            highlighter.highlight_stack(&scopes),
            highlighter.highlight(&stack(&scopes))
        );
        assert_eq!(highlighter.highlight_stack(&[]), None);
    }

    #[test]
    fn test_the_innermost_listed_scope_decides() {
        let interpolated = [
            "source.js",
            "string.template.js",
            "meta.template.expression.js",
            "variable.other.readwrite.js",
        ];
        assert_eq!(highlight(HIGHLIGHT_NAMES, &interpolated), Some("variable"));
        assert_eq!(
            highlight(&["string"], &interpolated),
            None,
            "a name the host does not style hides the string around it"
        );
    }

    #[test]
    fn test_names_fall_back_to_the_host_prefix() {
        let names = ["keyword", "function"];
        let control = ["source.rust", "keyword.control.rust"];
        assert_eq!(highlight(&names, &control), Some("keyword"));
        let mac = ["source.rust", "entity.name.function.macro.rust"];
        assert_eq!(highlight(&names, &mac), Some("function"));
        let number = ["source.rust", "constant.numeric.rust"];
        assert_eq!(highlight(&names, &number), None);
    }

    #[test]
    fn test_a_name_resolves_to_its_longest_prefix_the_host_styles() {
        let highlighter = Highlighter::new(&["function", "function.method", "string"]);
        assert_eq!(highlighter.resolve("function.method.call"), Some(1));
        assert_eq!(highlighter.resolve("function.builtin"), Some(0));
        assert_eq!(highlighter.resolve("keyword"), None);
    }
}
