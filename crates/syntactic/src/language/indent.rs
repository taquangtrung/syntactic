//! Indentation: how a new line is indented when Enter splits a line, from
//! the language's Enter rules, the comment the cursor is in, the brackets
//! open before it, and how the code before it ends; and which typed lines
//! close a block.

use super::brackets::Bracket;
use super::config::{LanguageConfig, Pair};
use super::context::Context;
use crate::textmate::Token;

// ========================================================================
// Data Structures
// ========================================================================

/// What Enter does: how the new line is indented and what it starts with,
/// as VS Code's `EnterAction` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnterAction {
    /// What the new line starts with after its indentation (`/// `, ` * `).
    pub append: String,
    /// How the new line's indentation differs from the line's.
    pub indent: Indent,
    /// How many characters of that indentation the new line drops.
    pub remove: usize,
    /// Whether the text after the cursor moves to a line of its own after
    /// the new one, at the line's indentation (`{|}`, `/**|*/`).
    pub split: bool,
}

/// How a new line's indentation differs from the line Enter splits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Indent {
    /// One level deeper.
    Indent,
    /// The same.
    #[default]
    Keep,
    /// One level shallower.
    Outdent,
}

// ========================================================================
// EnterAction Implementations
// ========================================================================

impl EnterAction {
    /// Indenting the new line as `indent` says, `split` as VS Code's
    /// `indentOutdent` does.
    pub fn new(indent: Indent, split: bool) -> Self {
        Self {
            indent,
            split,
            ..Self::default()
        }
    }
}

// ========================================================================
// LanguageConfig Implementations
// ========================================================================

impl LanguageConfig {
    /// What Enter at byte `cursor` of `line` does, given the line's tokens
    /// and brackets and the line before it, in the order tested: the first
    /// of the language's Enter rules that applies (`onEnterRules`); a
    /// comment the language continues going on; a pair opened before the
    /// cursor and still open indenting, splitting when its closer follows
    /// the cursor; the code before the cursor ending with one of the
    /// language's indenting endings (Python's `:`), comments aside, or
    /// matching its `increaseIndentPattern`, indenting.
    pub fn enter_action(
        &self,
        line: &str,
        tokens: &[Token],
        brackets: &[Bracket],
        cursor: usize,
        previous_line: Option<&str>,
    ) -> EnterAction {
        let (before_text, after_text) = line.split_at(cursor.min(line.len()));
        if let Some(rule) = self
            .on_enter_rules
            .iter()
            .find(|rule| rule.applies(before_text, after_text, previous_line))
        {
            return rule.action.clone();
        }
        if let Some(action) = self.continue_comment(line, tokens, cursor) {
            return action;
        }
        let (before, after) = brackets.split_at(brackets.partition_point(|b| b.end <= cursor));
        let mut open: Vec<usize> = Vec::new();
        for bracket in before {
            if bracket.is_open {
                open.push(bracket.pair);
            } else if let Some(depth) = open.iter().rposition(|&pair| pair == bracket.pair) {
                open.truncate(depth);
            }
        }
        if let Some(&innermost) = open.last() {
            let closes_next = after.first().is_some_and(|next| {
                !next.is_open
                    && next.pair == innermost
                    && line
                        .get(cursor..next.start)
                        .is_some_and(|gap| gap.trim().is_empty())
            });
            return EnterAction::new(Indent::Indent, closes_next);
        }
        let code = code_before(line, tokens, cursor);
        let indents = self
            .indent_after
            .iter()
            .any(|ending| ends_with_whole(code, ending))
            || self
                .increase_indent
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(before_text));
        match indents {
            true => EnterAction::new(Indent::Indent, false),
            false => EnterAction::default(),
        }
    }

    /// Whether `line`, with its tokens, closes the block it is typed in:
    /// it starts in code with one of the language's outdenting words
    /// (Python's `else`, a shell's `fi`), or matches its
    /// `decreaseIndentPattern`. A host indents such a line one level less
    /// than the block when it is typed, once: only while the line is still
    /// at the block's indentation.
    pub fn outdents(&self, line: &str, tokens: &[Token]) -> bool {
        let text = line.trim_start();
        let start = line.len() - text.len();
        let in_code = tokens
            .iter()
            .find(|token| token.start <= start && start < token.end)
            .is_some_and(|token| Context::of(&token.scopes) == Context::Code);
        in_code
            && self
                .outdent_words
                .iter()
                .any(|word| starts_with_whole(text, word))
            || self
                .decrease_indent
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(line))
    }

    /// How the comment at byte `cursor` of `line` goes on, if the cursor
    /// is past its start and the language continues it: a line comment
    /// starting with one of the continued prefixes (`///`), or a block
    /// comment led line by line (`/**`, then ` * `), not closed before
    /// the cursor; the closer moves to a line of its own when all that
    /// follows the cursor.
    fn continue_comment(&self, line: &str, tokens: &[Token], cursor: usize) -> Option<EnterAction> {
        let in_comment = tokens.iter().any(|token| {
            token.start < cursor
                && cursor <= token.end
                && Context::of(&token.scopes) == Context::Comment
        });
        if !in_comment {
            return None;
        }
        let text = line.trim_start();
        let start = line.len() - text.len();
        let typed = line.get(start..cursor)?;
        let continued = self
            .continued_comments
            .iter()
            .filter(|prefix| typed.starts_with(prefix.as_str()))
            .max_by_key(|prefix| prefix.len());
        if let Some(prefix) = continued {
            return Some(EnterAction {
                append: format!("{prefix} "),
                ..EnterAction::default()
            });
        }
        let leader = self.comment_leader.as_deref()?;
        let Pair { close, open } = self.block_comment.as_ref()?;
        let (body, append) = match typed.strip_prefix(open.as_str()) {
            Some(body) => (
                body.strip_prefix(leader).map(|_| body)?,
                format!(" {leader} "),
            ),
            None if !typed.starts_with(close.as_str()) => {
                (typed.strip_prefix(leader)?, format!("{leader} "))
            }
            None => return None,
        };
        if body.contains(close.as_str()) {
            return None;
        }
        Some(EnterAction {
            append,
            split: line[cursor..].trim() == close,
            ..EnterAction::default()
        })
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The text of `line` before `cursor` up to the end of its last code that
/// is not blank, so a trailing comment does not count.
fn code_before<'a>(line: &'a str, tokens: &[Token], cursor: usize) -> &'a str {
    let end = tokens
        .iter()
        .filter(|token| token.start < cursor && Context::of(&token.scopes) == Context::Code)
        .filter_map(|token| {
            let end = token.end.min(cursor);
            let text = line.get(token.start..end)?;
            let trimmed = text.trim_end();
            (!trimmed.is_empty()).then_some(token.start + trimmed.len())
        })
        .next_back()
        .unwrap_or(0);
    &line[..end]
}

/// Whether `code` ends with `ending`, which, starting with a word
/// character, must start a word there (`do`, not `undo`).
fn ends_with_whole(code: &str, ending: &str) -> bool {
    let Some(rest) = code.strip_suffix(ending) else {
        return false;
    };
    let starts_word = ending.chars().next().is_some_and(is_word_char);
    !(starts_word && rest.chars().next_back().is_some_and(is_word_char))
}

/// Whether `code` starts with `word`, which, ending with a word character,
/// must end a word there (`end`, not `ending`).
fn starts_with_whole(code: &str, word: &str) -> bool {
    let Some(rest) = code.strip_prefix(word) else {
        return false;
    };
    let ends_word = word.chars().next_back().is_some_and(is_word_char);
    !(ends_word && rest.chars().next().is_some_and(is_word_char))
}

/// Whether `c` is part of a word.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::language::brackets::Brackets;
    use crate::textmate::Scopes;

    fn token(start: usize, end: usize, scopes: &[&str]) -> Token {
        let scopes = scopes.iter().fold(Scopes::default(), |stack, scope| {
            stack.push(Arc::from(*scope))
        });
        Token { start, end, scopes }
    }

    fn config(indent_after: &[&str]) -> LanguageConfig {
        let mut config =
            LanguageConfig::with_pairs(vec![Pair::new("(", ")"), Pair::new("{", "}")], &[]);
        config.indent_after = indent_after
            .iter()
            .map(|&ending| ending.to_owned())
            .collect();
        config
    }

    /// Enter at `cursor` in `line`, one code token.
    fn enter(config: &LanguageConfig, line: &str, cursor: usize) -> EnterAction {
        let tokens = [token(0, line.len(), &["source.x"])];
        let brackets = Brackets::new(&config.brackets).find(line, &tokens);
        config.enter_action(line, &tokens, &brackets, cursor, None)
    }

    fn indent() -> EnterAction {
        EnterAction::new(Indent::Indent, false)
    }

    fn indent_split() -> EnterAction {
        EnterAction::new(Indent::Indent, true)
    }

    fn keep() -> EnterAction {
        EnterAction::default()
    }

    #[test]
    fn test_an_open_pair_before_the_cursor_indents() {
        let config = config(&[]);
        assert_eq!(enter(&config, "fn f() {", 8), indent());
        assert_eq!(enter(&config, "fn f() {}", 8), indent_split());
        assert_eq!(enter(&config, "f(a, {  })", 6), indent_split());
        assert_eq!(
            enter(&config, "f({ x })", 4),
            indent(),
            "not the closer next"
        );
        assert_eq!(enter(&config, "f(a)", 4), keep(), "the pair closed");
    }

    #[test]
    fn test_an_indenting_ending_indents_comments_aside() {
        let config = config(&[":", "do"]);
        assert_eq!(enter(&config, "if x:", 5), indent());
        assert_eq!(enter(&config, "for x in y; do", 14), indent());
        assert_eq!(enter(&config, "undo", 4), keep(), "a whole word");
        let line = "if x:  # why";
        let tokens = [
            token(0, 7, &["source.x"]),
            token(7, line.len(), &["source.x", "comment.line.x"]),
        ];
        let action = config.enter_action(line, &tokens, &[], line.len(), None);
        assert_eq!(action, indent());
        assert_eq!(enter(&config, "x = 1", 5), keep());
    }

    /// A C-family configuration continuing `///` and leading `/**` comments.
    fn c_family() -> LanguageConfig {
        let mut config = config(&[]);
        config.block_comment = Some(Pair::new("/*", "*/"));
        config.comment_leader = Some("*".to_owned());
        config.continued_comments = vec!["///".to_owned(), "//!".to_owned()];
        config
    }

    /// Enter at `cursor` in `line`, all of it one comment token.
    fn enter_comment(config: &LanguageConfig, line: &str, cursor: usize) -> EnterAction {
        let tokens = [token(0, line.len(), &["source.x", "comment.x"])];
        config.enter_action(line, &tokens, &[], cursor, None)
    }

    fn comment(prefix: &str, split: bool) -> EnterAction {
        EnterAction {
            append: prefix.to_owned(),
            split,
            ..EnterAction::default()
        }
    }

    #[test]
    fn test_a_continued_line_comment_goes_on_past_its_prefix() {
        let config = c_family();
        assert_eq!(
            enter_comment(&config, "  /// doc", 9),
            comment("/// ", false)
        );
        assert_eq!(enter_comment(&config, "//! doc", 7), comment("//! ", false));
        assert_eq!(
            enter_comment(&config, "/// doc", 2),
            keep(),
            "inside the prefix"
        );
        assert_eq!(
            enter_comment(&config, "// note", 7),
            keep(),
            "not continued"
        );
        let line = "/// doc";
        let code = [token(0, line.len(), &["source.x"])];
        let action = config.enter_action(line, &code, &[], line.len(), None);
        assert_eq!(action, keep(), "not a comment token");
    }

    #[test]
    fn test_a_led_block_comment_goes_on_until_closed() {
        let config = c_family();
        assert_eq!(enter_comment(&config, "/** doc", 7), comment(" * ", false));
        assert_eq!(enter_comment(&config, "/** */", 3), comment(" * ", true));
        assert_eq!(enter_comment(&config, "   * more", 9), comment("* ", false));
        assert_eq!(enter_comment(&config, "/* plain", 8), keep(), "not led");
        assert_eq!(enter_comment(&config, "/** doc */", 10), keep(), "closed");
        assert_eq!(enter_comment(&config, "   */", 5), keep(), "the closer");
        assert_eq!(enter_comment(&config, "/**/", 4), keep(), "empty");
    }

    #[test]
    fn test_a_line_starting_in_code_with_an_outdenting_word_outdents() {
        let mut config = config(&[]);
        config.outdent_words = vec!["else".to_owned(), "end".to_owned()];
        let outdents = |line: &str| {
            let tokens = [token(0, line.len(), &["source.x"])];
            config.outdents(line, &tokens)
        };
        assert!(outdents("    else:"));
        assert!(outdents("  end"));
        assert!(!outdents("  ending = 1"), "a whole word");
        assert!(!outdents("  x = end"), "starting the line");
        let line = "  # end";
        let tokens = [token(0, line.len(), &["source.x", "comment.x"])];
        assert!(!config.outdents(line, &tokens), "in a comment");
    }

    #[test]
    fn test_the_first_enter_rule_applying_decides() {
        let config = LanguageConfig::from_json(
            r#"{
                "brackets": [["{", "}"]],
                "onEnterRules": [
                    {"beforeText": "^\\s*/\\*\\*(?!/)([^*]|\\*(?!/))*$", "afterText": "^\\s*\\*/$",
                     "action": {"indent": "indentOutdent", "appendText": " * "}},
                    {"previousLineText": "^\\s*if\\s*\\(.*\\)\\s*$", "beforeText": "^\\s+\\S",
                     "action": {"indent": "outdent"}},
                    {"beforeText": "^.*\\{[^}]*$", "afterText": "^\\s*\\}.*$",
                     "action": {"indent": "indentOutdent", "appendText": "\t"}},
                    {"beforeText": {"pattern": "^\\s*CASE\\b.*:$", "flags": "i"},
                     "action": {"indent": "indent"}},
                    {"beforeText": "^\\s*\\*/$", "action": {"indent": "none", "removeText": 1}}
                ],
                "indentationRules": {"increaseIndentPattern": "^.*\\bthen\\s*$",
                                     "decreaseIndentPattern": "^\\s*end\\b"}
            }"#,
        )
        .expect("a configuration");
        let enter = |line: &str, cursor: usize, previous: Option<&str>| {
            let tokens = [token(0, line.len(), &["source.x"])];
            config.enter_action(line, &tokens, &[], cursor, previous)
        };
        assert_eq!(
            enter("/** */", 3, None),
            comment(" * ", true),
            "text appended"
        );
        assert_eq!(
            enter("    f();", 8, Some("if (x)")),
            EnterAction::new(Indent::Outdent, false),
            "after the line before"
        );
        assert_eq!(enter("    f();", 8, None), keep(), "not without it");
        assert_eq!(enter("f() {}", 5, None), indent_split(), "a tab is a level");
        assert_eq!(enter("  case 1:", 9, None), indent(), "ignoring case");
        assert_eq!(
            enter(" */", 3, None),
            EnterAction {
                remove: 1,
                ..keep()
            }
        );
        assert_eq!(
            enter("if x then", 9, None),
            indent(),
            "increaseIndentPattern"
        );
        let tokens = [token(0, 5, &["source.x"])];
        assert!(config.outdents("  end", &tokens), "decreaseIndentPattern");
    }
}
