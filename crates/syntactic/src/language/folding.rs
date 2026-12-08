//! Folding: the line ranges an editor can fold, from where brackets span
//! lines or from how lines are indented.

use super::brackets::Bracket;

// ========================================================================
// Data Structures
// ========================================================================

/// How a language's code is folded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Folding {
    /// By brackets spanning lines, for languages whose blocks are
    /// bracketed.
    #[default]
    Brackets,
    /// By indentation, for languages whose blocks are indented (Python,
    /// YAML).
    Indentation,
}

/// Lines a fold hides: from the line after `start`, which stays shown with
/// the fold's opening, to `end`, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FoldRange {
    /// The last line hidden.
    pub end: usize,
    /// The line the fold opens on, which stays shown.
    pub start: usize,
}

// ========================================================================
// Functions
// ========================================================================

/// The folds of the pairs whose brackets, given by line, span lines, by
/// their opening line: a pair's fold hides the lines up to its closer's,
/// which stays shown; a line opening several keeps the widest.
pub fn fold_by_brackets(lines: &[impl AsRef<[Bracket]>]) -> Vec<FoldRange> {
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut folds: Vec<FoldRange> = Vec::new();
    for (number, brackets) in lines.iter().enumerate() {
        for bracket in brackets.as_ref() {
            if bracket.is_open {
                open.push((bracket.pair, number));
                continue;
            }
            let Some(depth) = open.iter().rposition(|&(pair, _)| pair == bracket.pair) else {
                continue;
            };
            let start = open[depth].1;
            open.truncate(depth);
            if number > start + 1 {
                folds.push(FoldRange {
                    end: number - 1,
                    start,
                });
            }
        }
    }
    keep_widest_by_start(folds)
}

/// The folds of indented blocks: a line's fold hides the lines after it
/// indented deeper, blank lines among them, up to the last that is not
/// blank. A tab counts as `tab_size` columns.
pub fn fold_by_indentation(lines: &[impl AsRef<str>], tab_size: usize) -> Vec<FoldRange> {
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut folds = Vec::new();
    let mut last_written = 0;
    let mut close_deeper = |open: &mut Vec<(usize, usize)>, indent: usize, last: usize| {
        while let Some(&(depth, start)) = open.last() {
            if depth < indent {
                break;
            }
            open.pop();
            if last > start {
                folds.push(FoldRange { end: last, start });
            }
        }
    };
    for (number, line) in lines.iter().enumerate() {
        let Some(indent) = indentation_of(line.as_ref(), tab_size) else {
            continue;
        };
        close_deeper(&mut open, indent, last_written);
        open.push((indent, number));
        last_written = number;
    }
    close_deeper(&mut open, 0, last_written);
    folds.sort_by_key(|fold| (fold.start, fold.end));
    folds
}

/// The columns `line` is indented by, `None` when it is blank.
fn indentation_of(line: &str, tab_size: usize) -> Option<usize> {
    let tab_size = tab_size.max(1);
    let mut columns = 0;
    for c in line.chars() {
        match c {
            ' ' => columns += 1,
            '\t' => columns += tab_size - columns % tab_size,
            c if c.is_whitespace() => columns += 1,
            _ => return Some(columns),
        }
    }
    None
}

/// `folds` sorted by start, of those starting on one line only the widest.
fn keep_widest_by_start(mut folds: Vec<FoldRange>) -> Vec<FoldRange> {
    folds.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    folds.dedup_by_key(|fold| fold.start);
    folds
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::brackets::Brackets;
    use crate::language::config::Pair;
    use crate::textmate::{Scopes, Token};

    fn brackets_of(text: &[&str]) -> Vec<Vec<Bracket>> {
        let pairs = [Pair::new("(", ")"), Pair::new("{", "}")];
        let brackets = Brackets::new(&pairs);
        text.iter()
            .map(|line| {
                let token = Token {
                    start: 0,
                    end: line.len(),
                    scopes: Scopes::default(),
                };
                brackets.find(line, &[token])
            })
            .collect()
    }

    fn fold(start: usize, end: usize) -> FoldRange {
        FoldRange { end, start }
    }

    #[test]
    fn test_pairs_spanning_lines_fold_up_to_their_closer() {
        let text = ["fn f() {", "    if x {", "        y", "    }", "}"];
        assert_eq!(
            fold_by_brackets(&brackets_of(&text)),
            [fold(0, 3), fold(1, 2)]
        );
    }

    #[test]
    fn test_pairs_on_one_line_or_two_do_not_fold() {
        let text = ["f(a) {", "}", "g({", "  x", "})"];
        assert_eq!(
            fold_by_brackets(&brackets_of(&text)),
            [fold(2, 3)],
            "the widest"
        );
    }

    #[test]
    fn test_indented_blocks_fold_to_their_last_written_line() {
        let text = [
            "def f():",
            "    if x:",
            "        y()",
            "",
            "    z()",
            "",
            "def g():",
            "\tpass",
        ];
        let folds = fold_by_indentation(&text, 4);
        assert_eq!(folds, [fold(0, 4), fold(1, 2), fold(6, 7)]);
    }

    #[test]
    fn test_lines_indented_alike_do_not_fold() {
        let text = ["a", "  b", "  c", "d"];
        assert_eq!(fold_by_indentation(&text, 4), [fold(0, 2)]);
        assert_eq!(fold_by_indentation(&["", "  "], 4), []);
    }
}
