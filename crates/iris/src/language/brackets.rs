//! Brackets: where a language's bracket pairs sit in tokenized lines, code
//! only, and which bracket matches which across lines; the structure
//! bracket navigation, wrapping, and pair editing work on.

use std::cmp::Reverse;

use super::config::Pair;
use super::context::Context;
use crate::textmate::Token;

// ========================================================================
// Constants
// ========================================================================

/// The most pairs a state keeps open; past it the outermost is forgotten,
/// so text full of unclosed brackets costs no more per line.
pub const MAX_OPEN_BRACKETS: usize = 256;

/// How many lines either side of where it starts a bracket scan crosses
/// at most, when a host has no bound of its own: far past any block worth
/// matching, near enough that a file of unclosed brackets stays cheap.
pub const DEFAULT_SCAN_LINES: usize = 10_000;

// ========================================================================
// Data Structures
// ========================================================================

/// The bracket pairs of a language, ready to find in lines.
#[derive(Clone, Debug)]
pub struct Brackets {
    /// Every opener and closer, the longest first so it wins over its
    /// prefixes.
    delimiters: Vec<Delimiter>,
    /// Whether some delimiter starts with each byte.
    starts: [bool; 256],
}

/// One half of a bracket pair.
#[derive(Clone, Debug)]
struct Delimiter {
    /// Whether it opens its pair.
    is_open: bool,
    /// Its pair's id.
    pair: usize,
    /// Its text.
    text: Box<str>,
}

/// A bracket found in a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    /// Where it ends, in bytes from the line's start.
    pub end: usize,
    /// Whether it opens its pair.
    pub is_open: bool,
    /// Its pair's id: the pair's index among those given, or with several
    /// languages, an id no other language's pair has.
    pub pair: usize,
    /// Where it starts, in bytes from the line's start.
    pub start: usize,
}

/// The pairs open at a line's end, innermost last: what the next line's
/// brackets nest in. Cheap to compare, so a host re-nests after an edit
/// only until a line ends in the state it ended in before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BracketState {
    /// The open pairs' ids, outermost first.
    open: Vec<usize>,
}

/// A line's brackets nested.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nesting {
    /// Each bracket's depth, outermost zero, a pair's two brackets the
    /// same; `None` for a closer of no open pair.
    pub depths: Vec<Option<usize>>,
    /// The pairs open at the line's end.
    pub state: BracketState,
}

/// Two brackets that match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BracketPair {
    /// The closing bracket's start.
    pub close: Position,
    /// The opening bracket's start.
    pub open: Position,
}

/// A place in a document: a line, and a byte offset in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    /// The line's index.
    pub line: usize,
    /// Bytes from the line's start.
    pub offset: usize,
}

/// The lines a bracket scan may cross, by number, inclusive.
#[derive(Clone, Copy)]
struct Window {
    /// The first line.
    first: usize,
    /// The last line.
    last: usize,
}

// ========================================================================
// BracketState Implementations
// ========================================================================

impl BracketState {
    /// The depths of a line's `brackets`, nested in this state, as matching
    /// nests them: a closer of an open pair ends it with any left unclosed
    /// inside it.
    pub fn nest(&self, brackets: &[Bracket]) -> Nesting {
        let mut open = self.open.clone();
        let depths = brackets
            .iter()
            .map(|bracket| {
                if bracket.is_open {
                    if open.len() == MAX_OPEN_BRACKETS {
                        open.remove(0);
                    }
                    open.push(bracket.pair);
                    return Some(open.len() - 1);
                }
                let depth = open.iter().rposition(|&pair| pair == bracket.pair)?;
                open.truncate(depth);
                Some(depth)
            })
            .collect();
        Nesting {
            depths,
            state: Self { open },
        }
    }

    /// How many pairs are open.
    pub fn depth(&self) -> usize {
        self.open.len()
    }
}

// ========================================================================
// Brackets Implementations
// ========================================================================

impl Brackets {
    /// The brackets of `pairs`, a pair's index naming it. A pair whose
    /// halves are equal is left out, since its halves could not be told
    /// apart.
    pub fn new(pairs: &[Pair]) -> Self {
        Self::with_first_id(pairs, 0)
    }

    /// The brackets of `pairs`, the first pair's id `first` and each next
    /// pair's one more, so several languages' ids differ.
    pub(crate) fn with_first_id(pairs: &[Pair], first: usize) -> Self {
        let mut delimiters: Vec<Delimiter> = pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.open != pair.close)
            .flat_map(|(index, pair)| {
                [(true, &pair.open), (false, &pair.close)].map(|(is_open, text)| Delimiter {
                    is_open,
                    pair: first + index,
                    text: text.as_str().into(),
                })
            })
            .collect();
        delimiters.sort_by_key(|delimiter| Reverse(delimiter.text.len()));
        let mut starts = [false; 256];
        for delimiter in &delimiters {
            starts[usize::from(delimiter.text.as_bytes()[0])] = true;
        }
        Self { delimiters, starts }
    }

    /// The brackets in `line`, tokenized as `tokens`, in order. Brackets
    /// count only in code, never across tokens, and one written as a word
    /// (`end`) only as a whole word.
    pub fn find(&self, line: &str, tokens: &[Token]) -> Vec<Bracket> {
        let mut brackets = Vec::new();
        self.find_into(line, tokens, &mut brackets);
        brackets
    }

    /// The brackets in `line` as [`Brackets::find`] finds them, into
    /// `brackets`, cleared first, so a host reuses one buffer.
    pub fn find_into(&self, line: &str, tokens: &[Token], brackets: &mut Vec<Bracket>) {
        brackets.clear();
        for token in tokens {
            if Context::of(&token.scopes) == Context::Code {
                self.find_in_token(line, token, brackets);
            }
        }
    }

    /// Appends the brackets in `token` of `line` to `brackets`, whatever
    /// the token's context.
    pub(crate) fn find_in_token(&self, line: &str, token: &Token, brackets: &mut Vec<Bracket>) {
        if self.delimiters.is_empty() {
            return;
        }
        let bytes = line.as_bytes();
        let end = token.end.min(bytes.len());
        let mut at = token.start;
        while at < end {
            if !self.starts[usize::from(bytes[at])] {
                at += 1;
                continue;
            }
            match self.delimiter_at(line, at, end) {
                Some(delimiter) => {
                    let bracket_end = at + delimiter.text.len();
                    brackets.push(Bracket {
                        end: bracket_end,
                        is_open: delimiter.is_open,
                        pair: delimiter.pair,
                        start: at,
                    });
                    at = bracket_end;
                }
                None => at += 1,
            }
        }
    }

    /// The longest delimiter written at byte `at` of `line`, ending by
    /// `end`, whole where it starts or ends with a word character.
    fn delimiter_at(&self, line: &str, at: usize, end: usize) -> Option<&Delimiter> {
        let rest = &line.as_bytes()[at..end];
        self.delimiters.iter().find(|delimiter| {
            let text = delimiter.text.as_bytes();
            rest.starts_with(text)
                && !(is_word_byte(text[0]) && at > 0 && is_word_byte(line.as_bytes()[at - 1]))
                && !(is_word_byte(text[text.len() - 1])
                    && line
                        .as_bytes()
                        .get(at + text.len())
                        .is_some_and(|&b| is_word_byte(b)))
        })
    }
}

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    /// The lines within `max_lines` of line `line`.
    fn around(line: usize, max_lines: usize) -> Self {
        Self {
            first: line.saturating_sub(max_lines),
            last: line.saturating_add(max_lines),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The bracket matching the one starting at `at`, given each line's
/// brackets: an opener's closer forward, a closer's opener backward,
/// looked for within `max_lines` lines of `at`. `None` when no bracket
/// starts at `at` or it is unmatched there.
pub fn matching_bracket(
    lines: &[impl AsRef<[Bracket]>],
    at: Position,
    max_lines: usize,
) -> Option<Position> {
    let window = Window::around(at.line, max_lines);
    let line = lines.get(at.line)?.as_ref();
    let index = line
        .binary_search_by_key(&at.offset, |bracket| bracket.start)
        .ok()?;
    let bracket = line[index];
    match bracket.is_open {
        true => find_partner(
            after(lines, at.line, index + 1, window),
            Some(bracket.pair),
            true,
        ),
        false => find_partner(
            before(lines, at.line, index, window),
            Some(bracket.pair),
            false,
        ),
    }
    .map(|(position, _)| position)
}

/// The innermost matched pair around `at`: its opener ends at or before
/// `at` and its closer starts at or after it, both within `max_lines`
/// lines of `at`, so however many unclosed openers lie before `at` the
/// scans stay within those lines.
pub fn enclosing_brackets(
    lines: &[impl AsRef<[Bracket]>],
    at: Position,
    max_lines: usize,
) -> Option<BracketPair> {
    let window = Window::around(at.line, max_lines);
    let line = lines.get(at.line)?.as_ref();
    let mut line_index = at.line;
    let mut index = line.partition_point(|bracket| bracket.end <= at.offset);
    loop {
        let (open, bracket) = find_partner(before(lines, line_index, index, window), None, false)?;
        let opener_index = lines[open.line]
            .as_ref()
            .partition_point(|candidate| candidate.start < open.offset);
        let close = find_partner(
            after(lines, open.line, opener_index + 1, window),
            Some(bracket.pair),
            true,
        );
        if let Some((close, _)) = close
            && close >= at
        {
            return Some(BracketPair { close, open });
        }
        // Unmatched, or matched before `at`: look further out.
        (line_index, index) = (open.line, opener_index);
    }
}

/// The first bracket that closes what the scan started inside: brackets
/// opening in the scan's direction nest, and a closer of a nested pair
/// ends it with any pairs left unclosed inside it. A closer of no nested
/// pair ends the scan when `target`, if set, is its pair, and is skipped
/// otherwise, as a stray (`>` in `a > b`), so matching is the same either
/// way.
fn find_partner<'a>(
    brackets: impl Iterator<Item = (Position, &'a Bracket)>,
    target: Option<usize>,
    nests_open: bool,
) -> Option<(Position, &'a Bracket)> {
    let mut open: Vec<usize> = Vec::new();
    for (position, bracket) in brackets {
        if bracket.is_open == nests_open {
            open.push(bracket.pair);
        } else if let Some(depth) = open.iter().rposition(|&pair| pair == bracket.pair) {
            open.truncate(depth);
        } else if target.is_none_or(|pair| pair == bracket.pair) {
            return Some((position, bracket));
        }
    }
    None
}

/// The brackets from the one at `index` of line `line` forward.
fn after(
    lines: &[impl AsRef<[Bracket]>],
    line: usize,
    index: usize,
    window: Window,
) -> impl Iterator<Item = (Position, &Bracket)> {
    let last = window.last.min(lines.len().saturating_sub(1));
    lines[line..=last.max(line)]
        .iter()
        .enumerate()
        .flat_map(move |(distance, brackets)| {
            let brackets = brackets.as_ref();
            let skip = if distance == 0 {
                index.min(brackets.len())
            } else {
                0
            };
            positioned(line + distance, &brackets[skip..])
        })
}

/// The brackets before the one at `index` of line `line`, backward.
fn before(
    lines: &[impl AsRef<[Bracket]>],
    line: usize,
    index: usize,
    window: Window,
) -> impl Iterator<Item = (Position, &Bracket)> {
    let first = window.first.min(line);
    lines[first..=line]
        .iter()
        .enumerate()
        .rev()
        .map(move |(distance, brackets)| (first + distance, brackets))
        .flat_map(move |(number, brackets)| {
            let brackets = brackets.as_ref();
            let take = if number == line {
                index.min(brackets.len())
            } else {
                brackets.len()
            };
            positioned(number, &brackets[..take]).rev()
        })
}

/// `brackets` of line `line`, each with its position.
fn positioned(
    line: usize,
    brackets: &[Bracket],
) -> impl DoubleEndedIterator<Item = (Position, &Bracket)> {
    brackets.iter().map(move |bracket| {
        let position = Position {
            line,
            offset: bracket.start,
        };
        (position, bracket)
    })
}

/// Whether `byte` is part of a word.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::textmate::Scopes;

    fn pair(open: &str, close: &str) -> Pair {
        Pair::new(open, close)
    }

    fn token(start: usize, end: usize, scopes: &[&str]) -> Token {
        let scopes = scopes.iter().fold(Scopes::default(), |stack, scope| {
            stack.push(Arc::from(*scope))
        });
        Token { start, end, scopes }
    }

    /// The brackets of each line, each line one code token.
    fn lines(brackets: &Brackets, text: &[&str]) -> Vec<Vec<Bracket>> {
        text.iter()
            .map(|line| brackets.find(line, &[token(0, line.len(), &["source.x"])]))
            .collect()
    }

    fn at(line: usize, offset: usize) -> Position {
        Position { line, offset }
    }

    fn c_like() -> Brackets {
        Brackets::new(&[pair("(", ")"), pair("[", "]"), pair("{", "}")])
    }

    #[test]
    fn test_brackets_in_strings_and_comments_do_not_count() {
        let line = r#"f("(", x) // )"#;
        let tokens = [
            token(0, 2, &["source.x"]),
            token(2, 5, &["source.x", "string.quoted.x"]),
            token(5, 10, &["source.x"]),
            token(10, 14, &["source.x", "comment.line.x"]),
        ];
        let found: Vec<usize> = c_like()
            .find(line, &tokens)
            .iter()
            .map(|b| b.start)
            .collect();
        assert_eq!(found, [1, 8]);
    }

    #[test]
    fn test_the_longest_delimiter_wins_and_words_must_be_whole() {
        let brackets = Brackets::new(&[pair("{", "}"), pair("{{", "}}"), pair("do", "end")]);
        let found = lines(&brackets, &["{{ x }} do undo end ending"]);
        let found: Vec<(usize, usize)> = found[0].iter().map(|b| (b.start, b.pair)).collect();
        assert_eq!(found, [(0, 1), (5, 1), (8, 2), (16, 2)]);
    }

    #[test]
    fn test_matching_crosses_lines_and_skips_nested_pairs() {
        let text = ["fn f() {", "    if x { [1] }", "}"];
        let found = lines(&c_like(), &text);
        assert_eq!(
            matching_bracket(&found, at(0, 7), DEFAULT_SCAN_LINES),
            Some(at(2, 0))
        );
        assert_eq!(
            matching_bracket(&found, at(2, 0), DEFAULT_SCAN_LINES),
            Some(at(0, 7))
        );
        assert_eq!(
            matching_bracket(&found, at(1, 11), DEFAULT_SCAN_LINES),
            Some(at(1, 13))
        );
        assert_eq!(
            matching_bracket(&found, at(1, 0), DEFAULT_SCAN_LINES),
            None,
            "no bracket there"
        );
    }

    #[test]
    fn test_unclosed_and_stray_brackets_do_not_block_a_match() {
        let found = lines(&c_like(), &["( [ )", "]"]);
        assert_eq!(
            matching_bracket(&found, at(0, 0), DEFAULT_SCAN_LINES),
            Some(at(0, 4))
        );
        assert_eq!(
            matching_bracket(&found, at(0, 4), DEFAULT_SCAN_LINES),
            Some(at(0, 0))
        );
        assert_eq!(
            matching_bracket(&found, at(0, 2), DEFAULT_SCAN_LINES),
            Some(at(1, 0))
        );
        assert_eq!(
            matching_bracket(&found, at(1, 0), DEFAULT_SCAN_LINES),
            Some(at(0, 2))
        );
        let angles = Brackets::new(&[pair("{{", "}}"), pair("<", ">")]);
        let partial = lines(&angles, &["{{> partial }}"]);
        assert_eq!(
            matching_bracket(&partial, at(0, 0), DEFAULT_SCAN_LINES),
            Some(at(0, 12))
        );
        assert_eq!(
            matching_bracket(&partial, at(0, 12), DEFAULT_SCAN_LINES),
            Some(at(0, 0))
        );
        let unmatched = lines(&c_like(), &["( ["]);
        assert_eq!(
            matching_bracket(&unmatched, at(0, 0), DEFAULT_SCAN_LINES),
            None
        );
    }

    #[test]
    fn test_nesting_carries_open_pairs_from_line_to_line() {
        let found = lines(&c_like(), &["f() {", "  [x) ]", "}"]);
        let first = BracketState::default().nest(&found[0]);
        assert_eq!(first.depths, [Some(0), Some(0), Some(0)]);
        assert_eq!(first.state.depth(), 1);
        let second = first.state.nest(&found[1]);
        assert_eq!(
            second.depths,
            [Some(1), None, Some(1)],
            "a stray closer has none"
        );
        let third = second.state.nest(&found[2]);
        assert_eq!(third.depths, [Some(0)]);
        assert_eq!(third.state, BracketState::default());
    }

    #[test]
    fn test_a_closer_ends_pairs_left_unclosed_inside_it() {
        let found = lines(&c_like(), &["{ ( [ }"]);
        let nesting = BracketState::default().nest(&found[0]);
        assert_eq!(nesting.depths, [Some(0), Some(1), Some(2), Some(0)]);
        assert_eq!(nesting.state.depth(), 0);
    }

    #[test]
    fn test_the_open_pairs_kept_are_bounded() {
        let line = "(".repeat(MAX_OPEN_BRACKETS + 10);
        let found = lines(&c_like(), &[line.as_str()]);
        let nesting = BracketState::default().nest(&found[0]);
        assert_eq!(nesting.state.depth(), MAX_OPEN_BRACKETS);
    }

    #[test]
    fn test_the_innermost_pair_around_a_position_encloses_it() {
        let text = ["a(b[c", "d] e)f"];
        let found = lines(&c_like(), &text);
        let square = BracketPair {
            close: at(1, 1),
            open: at(0, 3),
        };
        let round = BracketPair {
            close: at(1, 4),
            open: at(0, 1),
        };
        assert_eq!(
            enclosing_brackets(&found, at(0, 4), DEFAULT_SCAN_LINES),
            Some(square)
        );
        assert_eq!(
            enclosing_brackets(&found, at(1, 3), DEFAULT_SCAN_LINES),
            Some(round)
        );
        assert_eq!(
            enclosing_brackets(&found, at(0, 3), DEFAULT_SCAN_LINES),
            Some(round),
            "before `[`"
        );
        assert_eq!(
            enclosing_brackets(&found, at(1, 5), DEFAULT_SCAN_LINES),
            None,
            "after `)`"
        );
    }

    #[test]
    fn test_scans_stay_within_their_lines() {
        let text = ["(", "x", "x", ")"];
        let found = lines(&c_like(), &text);
        assert_eq!(matching_bracket(&found, at(0, 0), 3), Some(at(3, 0)));
        assert_eq!(matching_bracket(&found, at(0, 0), 2), None, "too far down");
        assert_eq!(matching_bracket(&found, at(3, 0), 2), None, "too far up");
        let pair = BracketPair {
            close: at(3, 0),
            open: at(0, 0),
        };
        assert_eq!(enclosing_brackets(&found, at(1, 0), 2), Some(pair));
        assert_eq!(enclosing_brackets(&found, at(1, 0), 1), None);
        // A file of unclosed openers: each scan crosses a few lines only.
        let unclosed: Vec<&str> = std::iter::repeat_n("(", 100_000).chain([")"]).collect();
        let found = lines(&c_like(), &unclosed);
        let last = unclosed.len() - 1;
        assert_eq!(
            enclosing_brackets(&found, at(last - 1, 1), 4),
            Some(BracketPair {
                close: at(last, 0),
                open: at(last - 1, 0),
            })
        );
        assert_eq!(enclosing_brackets(&found, at(10, 1), 4), None);
    }

    #[test]
    fn test_an_unclosed_opener_is_skipped_for_the_pair_around_it() {
        let found = lines(&c_like(), &["{ ( x }"]);
        let braces = BracketPair {
            close: at(0, 6),
            open: at(0, 0),
        };
        assert_eq!(
            enclosing_brackets(&found, at(0, 5), DEFAULT_SCAN_LINES),
            Some(braces)
        );
    }
}
