//! Scope selectors, as an injection names the scope stacks it applies in:
//! `source.js -comment`, `L:text.html (meta.tag | string)`. A selector is
//! alternatives separated by `,` or `|`, each a sequence of terms that must
//! all hold, maybe opened by an `L:` or `R:` priority; a term is a path of
//! scope names, a parenthesized selector, or `-` and a term that must not
//! hold. `docs/tokenizer-spec.md` ("Scope selectors") is the contract.

use std::iter::Peekable;
use std::str::CharIndices;

// ========================================================================
// Data Structures
// ========================================================================

/// One alternative of a selector, with the priority it was given.
#[derive(Debug)]
pub(crate) struct Selector {
    /// What the scopes must satisfy.
    pub matcher: Matcher,
    /// `-1` for `L:` (wins ties against the grammar's own rules), `1` for
    /// `R:`, `0` otherwise.
    pub priority: i8,
}

/// A condition on a scope stack.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Matcher {
    /// These scopes appear in this order, each as a prefix of a scope.
    Path(Box<[Box<str>]>),
    /// The inner condition does not hold.
    Not(Box<Matcher>),
    /// Every condition holds.
    All(Vec<Matcher>),
    /// Some condition holds.
    Any(Vec<Matcher>),
}

/// A lexical unit of a selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    /// `L:` (`-1`) or `R:` (`1`).
    Priority(i8),
    /// A scope name, or a prefix of one.
    Name(&'a str),
    /// `-`, negating the term after it.
    Minus,
    /// `(`.
    Open,
    /// `)`.
    Close,
    /// `,` or `|`, between alternatives.
    Separator,
}

/// The tokens of a selector, characters that start none skipped.
struct Lexer<'a> {
    /// The selector.
    text: &'a str,
    /// Its characters not read yet.
    chars: Peekable<CharIndices<'a>>,
}

/// Reads a selector's tokens into conditions.
struct Parser<'a> {
    /// The tokens not read yet.
    tokens: Peekable<Lexer<'a>>,
}

// ========================================================================
// Matcher Implementations
// ========================================================================

impl Matcher {
    /// Whether `scopes`, outermost first, satisfy the condition.
    pub(crate) fn matches(&self, scopes: &[&str]) -> bool {
        match self {
            Self::Path(path) => path_matches(path, scopes),
            Self::Not(inner) => !inner.matches(scopes),
            Self::All(all) => all.iter().all(|matcher| matcher.matches(scopes)),
            Self::Any(any) => any.iter().any(|matcher| matcher.matches(scopes)),
        }
    }

    /// The condition all of `matchers` make, unwrapped when there is one.
    fn all(mut matchers: Vec<Self>) -> Self {
        match matchers.len() {
            1 => matchers.remove(0),
            _ => Self::All(matchers),
        }
    }

    /// The condition any of `matchers` makes, unwrapped when there is one.
    fn any(mut matchers: Vec<Self>) -> Self {
        match matchers.len() {
            1 => matchers.remove(0),
            _ => Self::Any(matchers),
        }
    }
}

// ========================================================================
// Lexer Implementations
// ========================================================================

impl<'a> Lexer<'a> {
    /// The tokens of `text`.
    fn new(text: &'a str) -> Self {
        Self {
            text,
            chars: text.char_indices().peekable(),
        }
    }

    /// The name starting at byte `start`, its first character read.
    fn name(&mut self, start: usize) -> &'a str {
        let mut end = self.text.len();
        while let Some(&(at, c)) = self.chars.peek() {
            if !(is_name_char(c) || c == '-') {
                end = at;
                break;
            }
            self.chars.next();
        }
        &self.text[start..end]
    }
}

impl<'a> Iterator for Lexer<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let (start, c) = self.chars.next()?;
            let priority = match c {
                'L' => Some(-1),
                'R' => Some(1),
                _ => None,
            };
            if let Some(priority) = priority
                && self.chars.next_if(|&(_, next)| next == ':').is_some()
            {
                return Some(Token::Priority(priority));
            }
            return Some(match c {
                '-' => Token::Minus,
                '(' => Token::Open,
                ')' => Token::Close,
                ',' | '|' => Token::Separator,
                c if is_name_char(c) => Token::Name(self.name(start)),
                _ => continue,
            });
        }
    }
}

// ========================================================================
// Parser Implementations
// ========================================================================

impl Parser<'_> {
    /// The alternatives at the top of a selector, each with its priority.
    fn selectors(&mut self) -> Vec<Selector> {
        let mut selectors = Vec::new();
        loop {
            // Separators, and a `)` closing nothing, begin no alternative.
            while self
                .tokens
                .next_if(|token| matches!(token, Token::Separator | Token::Close))
                .is_some()
            {}
            let priority = match self.tokens.peek() {
                None => return selectors,
                Some(&Token::Priority(priority)) => {
                    self.tokens.next();
                    priority
                }
                Some(_) => 0,
            };
            let matcher = self.terms();
            selectors.push(Selector { matcher, priority });
        }
    }

    /// Alternatives inside parentheses, one of which must hold.
    fn alternatives(&mut self) -> Matcher {
        let mut any = Vec::new();
        loop {
            while self.tokens.next_if_eq(&Token::Separator).is_some() {}
            if matches!(self.tokens.peek(), None | Some(Token::Close)) {
                return Matcher::any(any);
            }
            any.push(self.terms());
        }
    }

    /// Terms that must all hold, up to a separator, a `)`, or the end.
    fn terms(&mut self) -> Matcher {
        let mut all = Vec::new();
        while let Some(term) = self.term() {
            all.push(term);
        }
        Matcher::all(all)
    }

    /// One term: a path, a parenthesized selector, or a negated term;
    /// `None` at a separator, a `)`, or the end. A priority anywhere but
    /// before an alternative means nothing and is skipped.
    fn term(&mut self) -> Option<Matcher> {
        while self
            .tokens
            .next_if(|token| matches!(token, Token::Priority(_)))
            .is_some()
        {}
        match *self.tokens.peek()? {
            Token::Name(_) => {
                let mut path = Vec::new();
                while let Some(Token::Name(name)) =
                    self.tokens.next_if(|token| matches!(token, Token::Name(_)))
                {
                    path.push(Box::from(name));
                }
                Some(Matcher::Path(path.into()))
            }
            Token::Open => {
                self.tokens.next();
                let inner = self.alternatives();
                self.tokens.next_if_eq(&Token::Close);
                Some(inner)
            }
            Token::Minus => {
                self.tokens.next();
                // `-` with no term after it negates what always holds, so
                // its alternative never matches.
                let negated = self.term().unwrap_or(Matcher::All(Vec::new()));
                Some(Matcher::Not(Box::new(negated)))
            }
            Token::Separator | Token::Close | Token::Priority(_) => None,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The alternatives of the selector `text`.
pub(crate) fn parse(text: &str) -> Vec<Selector> {
    Parser {
        tokens: Lexer::new(text).peekable(),
    }
    .selectors()
}

/// Whether `c` may start a scope name, as it may continue one, as `-` also
/// may.
fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':')
}

/// Whether the names of `path` match scopes of `scopes` in order, not
/// necessarily adjacent.
fn path_matches(path: &[Box<str>], scopes: &[&str]) -> bool {
    let mut scopes = scopes.iter();
    path.iter()
        .all(|wanted| scopes.any(|scope| scope_matches(scope, wanted)))
}

/// Whether `scope` is `wanted` or inside it: `wanted` and a dot after it
/// (`string.quoted` is inside `string`; `stringy` is not).
pub(crate) fn scope_matches(scope: &str, wanted: &str) -> bool {
    scope
        .strip_prefix(wanted)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(selector: &str, scopes: &[&str]) -> bool {
        parse(selector)
            .iter()
            .any(|alternative| alternative.matcher.matches(scopes))
    }

    fn priorities(selector: &str) -> Vec<i8> {
        parse(selector).iter().map(|s| s.priority).collect()
    }

    #[test]
    fn test_selectors_match_scope_paths_by_prefix() {
        let scopes = ["source.js", "meta.function.js", "string.quoted.js"];
        assert!(matches("source.js string", &scopes));
        assert!(matches("meta string.quoted", &scopes));
        assert!(!matches("string source.js", &scopes), "out of order");
        assert!(!matches("source.js -string", &scopes));
        assert!(matches("comment, string", &scopes));
        assert!(matches("source.js (comment | string)", &scopes));
        assert!(
            !matches("source.jsx", &scopes),
            "a prefix must end at a dot"
        );
    }

    #[test]
    fn test_priorities_are_read_from_each_alternative() {
        assert_eq!(
            priorities("L:source.js, R:text.html, source.css"),
            [-1, 1, 0]
        );
    }

    #[test]
    fn test_a_bar_at_the_top_separates_alternatives_as_a_comma_does() {
        assert_eq!(priorities("source.css | L:source.sass"), [0, -1]);
        assert!(matches("comment | string", &["source.js", "string.quoted"]));
    }

    #[test]
    fn test_a_bare_minus_never_matches_and_negations_nest() {
        assert!(!matches("source.js -", &["source.js"]));
        let php = "text.html.php - (meta.embedded | meta.tag)";
        assert!(matches(php, &["text.html.php", "string.quoted"]));
        assert!(!matches(php, &["text.html.php", "meta.tag.block"]));
        assert!(matches("-comment", &["source.js"]), "a negation alone");
    }

    #[test]
    fn test_stray_characters_priorities_and_parentheses_are_skipped() {
        let scopes = ["text.html.vue", "source.js"];
        assert!(matches("text.html.vue * source.js", &scopes));
        assert!(matches("text.html.vue L:source.js", &scopes));
        assert!(matches(") source.js", &scopes));
        assert!(matches("(source.js", &scopes), "an unclosed group");
        assert!(parse("").is_empty());
        assert_eq!(parse("a,, ,b").len(), 2);
    }

    #[test]
    fn test_random_selectors_parse_without_panicking() {
        const PIECES: &[&str] = &[
            "L:", "R:", ",", "|", "-", "(", ")", " ", "a", "a.b", "é", "*",
        ];
        let scopes = ["a.b", "c", "a"];
        for seed in 0..2_000 {
            let mut rng = crate::fuzz::Rng::new(seed);
            let selector: String = (0..rng.below(12))
                .map(|_| PIECES[rng.below(PIECES.len())])
                .collect();
            let first: Vec<bool> = parse(&selector)
                .iter()
                .map(|s| s.matcher.matches(&scopes))
                .collect();
            let again: Vec<bool> = parse(&selector)
                .iter()
                .map(|s| s.matcher.matches(&scopes))
                .collect();
            assert_eq!(first, again, "{selector:?}");
        }
    }
}
