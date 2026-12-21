//! [`TokenizedText`]: a text's lines kept with their tokens and states, so
//! tokenizing the text again after a change re-tokenizes only the lines
//! that changed and those after them whose start state did.

use std::sync::Arc;

use super::grammar::Grammar;
use super::state::LineState;
use super::tokenizer::{Token, Tokenizer};

// ========================================================================
// Data Structures
// ========================================================================

/// A text tokenized line by line and kept: each update re-tokenizes a line
/// only when its text or the state it starts in changed, so a text that
/// grows at its end, as streamed code does, re-tokenizes its last line, and
/// an edit re-tokenizes from the edited line until the states agree again.
/// For a host that holds whole texts rather than tracking each edit.
#[derive(Clone, Debug, Default)]
pub struct TokenizedText {
    /// The grammar the lines were tokenized with.
    grammar: Option<Arc<Grammar>>,
    /// Each line, top first.
    lines: Vec<KeptLine>,
}

/// One tokenized line.
#[derive(Clone, Debug)]
struct KeptLine {
    /// The state the line ends in.
    state: LineState,
    /// The line, without its line break.
    text: String,
    /// The line's tokens.
    tokens: Vec<Token>,
}

// ========================================================================
// TokenizedText Implementations
// ========================================================================

impl TokenizedText {
    /// No lines, before any update.
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the kept lines `lines` (each without its line break), with
    /// `tokenizer`: a line whose text and start state are unchanged keeps
    /// its tokens, and any other is tokenized again. Returns the first line
    /// whose tokens changed, or the line count when none did. A tokenizer
    /// of another grammar than the last update's re-tokenizes every line.
    pub fn update<'l>(
        &mut self,
        tokenizer: &mut Tokenizer,
        lines: impl IntoIterator<Item = &'l str>,
    ) -> usize {
        let same_grammar = self
            .grammar
            .as_ref()
            .is_some_and(|grammar| Arc::ptr_eq(grammar, tokenizer.grammar()));
        if !same_grammar {
            self.lines.clear();
            self.grammar = Some(Arc::clone(tokenizer.grammar()));
        }
        let mut first_changed = None;
        let mut old_start: Option<LineState> = None;
        let mut new_start: Option<LineState> = None;
        let mut count = 0;
        for line in lines {
            let kept = self.lines.get(count);
            let reusable = kept.is_some_and(|kept| kept.text == line) && old_start == new_start;
            old_start = kept.map(|kept| kept.state.clone());
            if !reusable {
                let tokenized = tokenizer.tokenize_line(line, new_start.as_ref());
                let fresh = KeptLine {
                    state: tokenized.state,
                    text: line.to_owned(),
                    tokens: tokenized.tokens,
                };
                match self.lines.get_mut(count) {
                    Some(slot) => *slot = fresh,
                    None => self.lines.push(fresh),
                }
                first_changed.get_or_insert(count);
            }
            new_start = Some(self.lines[count].state.clone());
            count += 1;
        }
        if count < self.lines.len() {
            self.lines.truncate(count);
            first_changed.get_or_insert(count);
        }
        first_changed.unwrap_or(count)
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether there are no lines.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The tokens of line `index`.
    pub fn tokens(&self, index: usize) -> &[Token] {
        &self.lines[index].tokens
    }

    /// The state line `index` ends in.
    pub fn state(&self, index: usize) -> &LineState {
        &self.lines[index].state
    }

    /// Line `index`, without its line break.
    pub fn text(&self, index: usize) -> &str {
        &self.lines[index].text
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;

    /// A grammar scoped `source.t` with block comments and `x` keywords.
    const GRAMMAR: &str = r#"{"scopeName": "source.t", "patterns": [
        {"begin": "/\\*", "end": "\\*/", "name": "comment"},
        {"match": "x", "name": "keyword"}]}"#;

    /// Line variants an edit picks from: one opens a comment, one closes it.
    const VARIANTS: [&str; 4] = ["x a", "/* open", "b */ x", "plain x"];

    /// A tokenizer for `json`, scoped `source.t`.
    fn tokenizer(json: &str) -> Tokenizer {
        let mut registry = Registry::new();
        registry.add_json(json).expect("a grammar");
        Tokenizer::new(registry.grammar("source.t").expect("added"))
    }

    /// The tokens of each of `lines` tokenized from scratch.
    fn fresh(tokenizer: &mut Tokenizer, lines: &[&str]) -> Vec<Vec<Token>> {
        let mut state = None;
        lines
            .iter()
            .map(|line| {
                let tokenized = tokenizer.tokenize_line(line, state.as_ref());
                state = Some(tokenized.state);
                tokenized.tokens
            })
            .collect()
    }

    /// The tokens of every line of `text`.
    fn kept(text: &TokenizedText) -> Vec<Vec<Token>> {
        (0..text.len())
            .map(|index| text.tokens(index).to_vec())
            .collect()
    }

    /// The innermost scope of the token at byte `at` of line `index`.
    fn scope_at(text: &TokenizedText, index: usize, at: usize) -> String {
        let token = text
            .tokens(index)
            .iter()
            .find(|token| token.start <= at && at < token.end);
        let scopes = &token.expect("a token there").scopes;
        scopes.innermost().unwrap_or("").to_owned()
    }

    #[test]
    fn test_appending_a_line_re_tokenizes_only_it() {
        let mut tokenizer = tokenizer(GRAMMAR);
        let mut text = TokenizedText::new();
        assert_eq!(text.update(&mut tokenizer, ["x a", "b"]), 0);
        assert_eq!(text.update(&mut tokenizer, ["x a", "b", "x"]), 2);
        assert_eq!(
            text.update(&mut tokenizer, ["x a", "b", "x"]),
            3,
            "nothing changed"
        );
    }

    #[test]
    fn test_growing_last_line_re_tokenizes_from_it() {
        let mut tokenizer = tokenizer(GRAMMAR);
        let mut text = TokenizedText::new();
        text.update(&mut tokenizer, ["x a", "/* op"]);
        assert_eq!(text.update(&mut tokenizer, ["x a", "/* open", "still"]), 1);
        assert_eq!(scope_at(&text, 2, 0), "comment");
    }

    #[test]
    fn test_opening_a_comment_re_tokenizes_the_lines_after_it() {
        let mut tokenizer = tokenizer(GRAMMAR);
        let mut text = TokenizedText::new();
        text.update(&mut tokenizer, ["a", "x", "x"]);
        assert_eq!(scope_at(&text, 2, 0), "keyword");
        assert_eq!(text.update(&mut tokenizer, ["/* a", "x", "x"]), 0);
        assert_eq!(
            scope_at(&text, 2, 0),
            "comment",
            "line 2 starts in the comment now"
        );
    }

    #[test]
    fn test_shrinking_reports_the_first_line_gone() {
        let mut tokenizer = tokenizer(GRAMMAR);
        let mut text = TokenizedText::new();
        text.update(&mut tokenizer, ["a", "b", "c"]);
        assert_eq!(text.update(&mut tokenizer, ["a"]), 1);
        assert_eq!(text.len(), 1);
    }

    #[test]
    fn test_another_grammar_re_tokenizes_every_line() {
        let mut first = tokenizer(GRAMMAR);
        let mut second = tokenizer(GRAMMAR);
        let mut text = TokenizedText::new();
        text.update(&mut first, ["x", "y"]);
        assert_eq!(text.update(&mut second, ["x", "y"]), 0);
    }

    #[test]
    fn test_every_edit_sequence_matches_tokenizing_from_scratch() {
        let mut tokenizer = tokenizer(GRAMMAR);
        let count = VARIANTS.len();
        for first in 0..count.pow(3) {
            for second in 0..count.pow(4) {
                let before: Vec<&str> = (0..3)
                    .map(|at| VARIANTS[first / count.pow(at) % count])
                    .collect();
                let after: Vec<&str> = (0..4)
                    .map(|at| VARIANTS[second / count.pow(at) % count])
                    .collect();
                let mut text = TokenizedText::new();
                text.update(&mut tokenizer, before.iter().copied());
                let changed = text.update(&mut tokenizer, after.iter().copied());
                let expected = fresh(&mut tokenizer, &after);
                assert_eq!(kept(&text), expected, "{before:?} then {after:?}");
                let unchanged = before.len().min(after.len());
                let same_prefix = (0..unchanged)
                    .take_while(|&at| before[at] == after[at])
                    .count();
                assert!(
                    changed >= same_prefix,
                    "{before:?} then {after:?}: {changed}"
                );
            }
        }
    }
}
