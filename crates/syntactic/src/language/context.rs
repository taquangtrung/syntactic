//! Whether text is code, a comment, or a string, as VS Code's standard
//! token types say: what decides where brackets count and pairs close, and
//! where a text's comments are.

use std::ops::Range;

use crate::textmate::{LineState, Scopes, Token, Tokenizer};

// ========================================================================
// Constants
// ========================================================================

/// The word a docstring's scope holds.
const DOCSTRING: &str = "docstring";

// ========================================================================
// Data Structures
// ========================================================================

/// What a token's text is, for bracket and pair decisions. An embedded
/// language (code in a template string, a script in HTML) is code again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    /// Code, including any scope no other context claims.
    Code,
    /// A comment, its delimiters included.
    Comment,
    /// A string or a regular expression, its delimiters included.
    String,
}

// ========================================================================
// Context Implementations
// ========================================================================

impl Context {
    /// The context of a token in `scopes`: its innermost scope naming a
    /// comment, a string, a regex, or an embedded language decides.
    pub fn of(scopes: &Scopes) -> Self {
        scopes
            .iter_inner_first()
            .find_map(context_of_scope)
            .unwrap_or(Self::Code)
    }

    /// The context of the text just before byte `offset` of a line, where
    /// a typed character lands; the line's start takes its first token's.
    pub fn before(tokens: &[Token], offset: usize) -> Self {
        let token = tokens
            .iter()
            .find(|token| token.start < offset && offset <= token.end)
            .or_else(|| tokens.first());
        token.map_or(Self::Code, |token| Self::of(&token.scopes))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The comments of `text`, tokenized with `tokenizer` from its first line:
/// each a byte range of `text`, its delimiters included, in order. A
/// comment over several lines is a range on each, never its line breaks.
/// A docstring, a string a language documents with, is a comment here.
pub fn comment_ranges(tokenizer: &mut Tokenizer, text: &str) -> Vec<Range<usize>> {
    let mut comments: Vec<Range<usize>> = Vec::new();
    let mut tokens = Vec::new();
    let mut state: Option<LineState> = None;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        state = Some(tokenizer.tokenize_line_into(body, state.as_ref(), &mut tokens));
        for token in &tokens {
            if Context::of(&token.scopes) != Context::Comment && !is_docstring(&token.scopes) {
                continue;
            }
            let range = start + token.start..start + token.end;
            match comments.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => comments.push(range),
            }
        }
        start += line.len();
    }
    comments
}

/// Whether a token in `scopes` is in a docstring: one of its scopes has
/// `docstring` as a word, as Python's grammar names one.
fn is_docstring(scopes: &Scopes) -> bool {
    scopes.iter_inner_first().any(|scope| {
        scope
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == DOCSTRING)
    })
}

/// The context `scope` names, if any: one of its words is `comment`,
/// `string`, or `regex`, or two are `meta.embedded`, as VS Code reads it.
fn context_of_scope(scope: &str) -> Option<Context> {
    let mut words = scope.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    let mut previous = "";
    words.find_map(|word| {
        let context = match word {
            "comment" => Some(Context::Comment),
            "string" | "regex" => Some(Context::String),
            "embedded" if previous == "meta" => Some(Context::Code),
            _ => None,
        };
        previous = word;
        context
    })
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

    #[test]
    fn test_the_innermost_context_scope_decides() {
        let delimiter = [
            "source.js",
            "comment.line.js",
            "punctuation.definition.comment.js",
        ];
        assert_eq!(Context::of(&stack(&delimiter)), Context::Comment);
        let template = [
            "source.js",
            "string.template.js",
            "meta.template.expression.js",
            "meta.embedded.line.js",
        ];
        assert_eq!(Context::of(&stack(&template)), Context::Code);
        let regexp = ["source.js", "string.regexp.js"];
        assert_eq!(Context::of(&stack(&regexp)), Context::String);
    }

    #[test]
    fn test_context_words_must_be_whole() {
        let scopes = [
            "source.x",
            "entity.name.stringify.x",
            "variable.my_string.x",
            "meta.embeddedness.x",
        ];
        assert_eq!(Context::of(&stack(&scopes)), Context::Code);
    }

    #[test]
    fn test_the_context_before_an_offset_is_the_token_ending_there() {
        let tokens = [
            Token {
                start: 0,
                end: 3,
                scopes: stack(&["source.x"]),
            },
            Token {
                start: 3,
                end: 6,
                scopes: stack(&["source.x", "string.quoted.x"]),
            },
        ];
        assert_eq!(Context::before(&tokens, 3), Context::Code);
        assert_eq!(Context::before(&tokens, 4), Context::String);
        assert_eq!(Context::before(&tokens, 6), Context::String);
        assert_eq!(Context::before(&tokens, 0), Context::Code);
    }
}
