//! Capturing groups: subroutine calls expanded into the group they call,
//! and groups no one reads made to capture nothing.

use super::syntax::{class_end, extended_mask};
use super::translate::NEVER;

// ========================================================================
// Constants
// ========================================================================

/// How deep a subroutine call (`\g<name>`) is expanded: the nesting of a
/// recursive group the pattern still matches.
const SUBROUTINE_DEPTH: usize = 4;

/// The longest a pattern may grow by expanding subroutine calls; past it,
/// a call matches nothing.
const SUBROUTINE_MAX_LEN: usize = 32 << 10;

// ========================================================================
// Data Structures
// ========================================================================

/// A capturing group of a pattern.
struct CapturingGroup {
    /// Its number, counted by opening parenthesis.
    number: usize,
    /// Its name, for a named group.
    name: Option<String>,
    /// Where its opening parenthesis is, in characters.
    open: usize,
    /// Where its body is, between its header and its closing parenthesis.
    body: std::ops::Range<usize>,
}

// ========================================================================
// Functions
// ========================================================================

/// `source` with its subroutine calls (`\g<name>`, `\g<1>`, `\g'name'`)
/// expanded into the group they call, which neither Rust engine supports:
/// a call inside the group it calls (a recursive group) is expanded
/// [`SUBROUTINE_DEPTH`] levels deep, the innermost matching nothing. The
/// copies capture nothing, so group numbers stay those written. `None` when
/// `source` makes no call.
pub(super) fn expand_subroutines(source: &str) -> Option<String> {
    if !source.contains(r"\g<") && !source.contains(r"\g'") {
        return None;
    }
    let chars: Vec<char> = source.chars().collect();
    let groups = capturing_groups(&chars);
    let mut out = String::with_capacity(source.len() * 2);
    expand(
        &chars,
        0..chars.len(),
        SUBROUTINE_DEPTH,
        &groups,
        false,
        &mut out,
    );
    Some(out)
}

/// `source`, written in Oniguruma's dialect, with its capturing groups
/// numbered above `keep` made to capture nothing (`(` becomes `(?:`), so
/// the engines track fewer groups; the groups up to `keep`, and those its
/// own back-references name, keep their numbers. `None` when it has no
/// group to prune, or names or calls a group, whose numbering would change.
pub(crate) fn prune_captures(source: &str, keep: usize) -> Option<String> {
    if source.contains(r"\g") || source.contains(r"\k") {
        return None;
    }
    let chars: Vec<char> = source.chars().collect();
    let extended = extended_mask(&chars);
    let keep = keep.max(highest_back_reference(&chars));
    let mut out = String::with_capacity(source.len() + source.len() / 8);
    let (mut count, mut pruned) = (0, false);
    let mut i = 0;
    while i < chars.len() {
        let end = match chars[i] {
            '\\' => i + 2,
            '[' => class_end(&chars, i),
            '#' if extended[i] => {
                i + chars[i..]
                    .iter()
                    .position(|&c| c == '\n')
                    .unwrap_or(chars.len() - i)
            }
            '(' if chars.get(i + 1) == Some(&'?') && chars.get(i + 2) == Some(&'#') => {
                i + chars[i..]
                    .iter()
                    .position(|&c| c == ')')
                    .unwrap_or(chars.len() - i)
                    + 1
            }
            '(' => match group_header(&chars, i) {
                Some((Some(_), _)) => return None,
                Some((None, _)) => {
                    count += 1;
                    if count > keep {
                        out.push_str("(?:");
                        pruned = true;
                        i += 1;
                        continue;
                    }
                    i + 1
                }
                None => i + 1,
            },
            _ => i + 1,
        };
        let end = end.min(chars.len());
        out.extend(&chars[i..end]);
        i = end;
    }
    pruned.then_some(out)
}

/// The highest group the back-references of `chars`, a pattern, name
/// (`\2`), outside character classes; `0` for none.
fn highest_back_reference(chars: &[char]) -> usize {
    let mut highest = 0;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                let digits = chars[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .count();
                let number: String = chars[i + 1..i + 1 + digits].iter().collect();
                highest = highest.max(number.parse().unwrap_or(0));
                i += 1 + digits.max(1);
            }
            '[' => i = class_end(chars, i),
            _ => i += 1,
        }
    }
    highest
}

/// The capturing groups of `chars`, a pattern.
fn capturing_groups(chars: &[char]) -> Vec<CapturingGroup> {
    let mut groups = Vec::new();
    let mut open: Vec<Option<CapturingGroup>> = Vec::new();
    let mut count = 0;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '[' => i = class_end(chars, i),
            '(' => {
                let header = group_header(chars, i);
                match header {
                    Some((name, body_start)) => {
                        count += 1;
                        open.push(Some(CapturingGroup {
                            number: count,
                            name,
                            open: i,
                            body: body_start..body_start,
                        }));
                        i = body_start;
                    }
                    None => {
                        open.push(None);
                        i += 1;
                    }
                }
            }
            ')' => {
                if let Some(Some(mut group)) = open.pop() {
                    group.body.end = i;
                    groups.push(group);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    groups
}

/// For a capturing group opening at `chars[at]`, its name (for a named
/// group) and where its body starts; `None` for a group that captures
/// nothing.
fn group_header(chars: &[char], at: usize) -> Option<(Option<String>, usize)> {
    if chars.get(at + 1) != Some(&'?') {
        return Some((None, at + 1));
    }
    let close = match (chars.get(at + 2), chars.get(at + 3)) {
        (Some('<'), Some('=' | '!')) => return None,
        (Some('<'), _) => '>',
        (Some('\''), _) => '\'',
        _ => return None,
    };
    let start = at + 3;
    let end = start + chars[start..].iter().position(|&c| c == close)?;
    Some((Some(chars[start..end].iter().collect()), end + 1))
}

/// Writes `chars[range]` to `out` with each subroutine call expanded
/// `depth` more levels; `inlined` for a group's copy, whose groups then
/// capture nothing.
fn expand(
    chars: &[char],
    range: std::ops::Range<usize>,
    depth: usize,
    groups: &[CapturingGroup],
    inlined: bool,
    out: &mut String,
) {
    let mut i = range.start;
    while i < range.end {
        match chars[i] {
            '\\' => {
                if let Some((group, next)) = subroutine_call(chars, i, groups) {
                    match group {
                        Some(group) if depth > 0 && out.len() <= SUBROUTINE_MAX_LEN => {
                            out.push_str("(?:");
                            expand(chars, group.body.clone(), depth - 1, groups, true, out);
                            out.push(')');
                        }
                        // Too deep, too long, or a call to no group.
                        _ => out.push_str(NEVER),
                    }
                    i = next;
                    continue;
                }
                out.extend(&chars[i..(i + 2).min(range.end)]);
                i += 2;
            }
            '[' => {
                let end = class_end(chars, i).min(range.end);
                out.extend(&chars[i..end]);
                i = end;
            }
            '(' if inlined => match groups.iter().find(|group| group.open == i) {
                Some(group) => {
                    out.push_str("(?:");
                    i = group.body.start;
                }
                None => {
                    out.push('(');
                    i += 1;
                }
            },
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
}

/// For a subroutine call at `chars[at]` (a backslash), the group it calls
/// (`None` when it calls none) and where the call ends; `None` when no call
/// is there.
fn subroutine_call<'g>(
    chars: &[char],
    at: usize,
    groups: &'g [CapturingGroup],
) -> Option<(Option<&'g CapturingGroup>, usize)> {
    if chars.get(at + 1) != Some(&'g') {
        return None;
    }
    let close = match chars.get(at + 2) {
        Some('<') => '>',
        Some('\'') => '\'',
        _ => return None,
    };
    let start = at + 3;
    let end = start + chars[start..].iter().position(|&c| c == close)?;
    let reference: String = chars[start..end].iter().collect();
    let group = match reference.parse::<usize>() {
        Ok(number) => groups.iter().find(|group| group.number == number),
        Err(_) => groups
            .iter()
            .find(|group| group.name.as_deref() == Some(reference.as_str())),
    };
    Some((group, end + 1))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_groups_past_the_highest_used_capture_nothing() {
        assert_eq!(
            prune_captures(r"(a)(b(c))(?:d)(?=(e))", 1).as_deref(),
            Some(r"(a)(?:b(?:c))(?:d)(?=(?:e))")
        );
        assert_eq!(prune_captures(r"(a)(b)", 2), None, "nothing to prune");
        assert_eq!(
            prune_captures(r"(a)(b)(c)\2", 0).as_deref(),
            Some(r"(a)(b)(?:c)\2"),
            "its own back-references keep their groups"
        );
        assert_eq!(
            prune_captures(r"[(](a)\((b)", 1).as_deref(),
            Some(r"[(](a)\((?:b)"),
            "parentheses in classes and escaped are not groups"
        );
        assert_eq!(
            prune_captures("(?x)(a) # (not a group)\n(b)", 1).as_deref(),
            Some("(?x)(a) # (not a group)\n(?:b)"),
            "nor in extended mode's comments"
        );
        assert_eq!(prune_captures(r"(?<n>a)(b)", 0), None, "a named group");
        assert_eq!(prune_captures(r"(a)\g<1>(b)", 0), None, "a call");
    }
}
