//! Looser patterns for prefilters: patterns the `regex` crate runs that
//! match wherever a pattern does, to find where it may match fast.

use super::syntax::{
    after_quantifier, class_end, enclosing_close, extended_mask, group_end, is_lookaround,
};

// ========================================================================
// Functions
// ========================================================================

/// `pattern`, translated, loosened so the `regex` crate runs it and it
/// matches wherever `pattern` does: lookarounds dropped (a pattern that is
/// one lookahead becomes what it looks for), atomic groups and possessive
/// quantifiers made ordinary, back-references matching anything. `None`
/// for a pattern that holds `\G` or a conditional, which cannot loosen so.
pub(super) fn loosen(pattern: &str) -> Option<String> {
    let chars: Vec<char> = pattern.chars().collect();
    loosen_chars(&chars, &extended_mask(&chars), false)
}

/// Like [`loosen`], but drops `\G` as empty instead of rejecting it, so
/// prefilter AST analysis can still inspect the rest of the pattern.
pub(super) fn loosen_for_prefilter(pattern: &str) -> Option<String> {
    let chars: Vec<char> = pattern.chars().collect();
    loosen_chars(&chars, &extended_mask(&chars), true)
}

/// [`loosen`] over a pattern's characters, or a group's.
fn loosen_chars(chars: &[char], extended: &[bool], drop_g: bool) -> Option<String> {
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                let next = *chars.get(i + 1)?;
                match next {
                    'G' if drop_g => {}
                    'G' => return None,
                    'K' => {}
                    'Z' => out.push('$'),
                    'k' => {
                        let close = i + chars[i..].iter().position(|&c| c == '>')?;
                        out.push_str("(?s:.*?)");
                        i = close + 1;
                        continue;
                    }
                    c if c.is_ascii_digit() && c != '0' => {
                        out.push_str("(?s:.*?)");
                        i += 2;
                        while chars.get(i).is_some_and(char::is_ascii_digit) {
                            i += 1;
                        }
                        continue;
                    }
                    c if chars.get(i + 2) == Some(&'{') && matches!(c, 'x' | 'p' | 'P') => {
                        let close = i + chars[i..].iter().position(|&c| c == '}')?;
                        out.extend(&chars[i..=close]);
                        i = close + 1;
                        continue;
                    }
                    c => {
                        out.push('\\');
                        out.push(c);
                    }
                }
                i += 2;
            }
            '[' => {
                let end = class_end(chars, i);
                out.extend(&chars[i..end]);
                i = end;
            }
            '(' if is_lookaround(chars, i) => {
                let end = group_end(chars, i);
                if chars.get(i + 2) == Some(&'=') && is_trailing(chars, extended, end) {
                    // Nothing after it is matched, so it can consume what
                    // it looks for without hindering what comes next.
                    out.push_str("(?:");
                    let body = i + 3..end - 1;
                    out.push_str(&loosen_chars(
                        &chars[body.clone()],
                        &extended[body],
                        drop_g,
                    )?);
                    out.push(')');
                }
                i = end;
            }
            '(' if chars.get(i + 1) == Some(&'?') => match chars.get(i + 2) {
                Some('>') => {
                    out.push_str("(?:");
                    i += 3;
                }
                Some('(') => return None,
                _ => {
                    out.push('(');
                    i += 1;
                }
            },

            '{' => {
                let close = i + chars[i..].iter().position(|&c| c == '}')?;
                out.extend(&chars[i..=close]);
                i = close + 1;
                if chars.get(i) == Some(&'+') {
                    i += 1;
                }
            }
            c @ ('*' | '+' | '?') => {
                out.push(c);
                i += 1;
                if chars.get(i) == Some(&'+') {
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Some(out)
}

/// `pattern`, a plain pattern, coarsened into one with far smaller
/// automata that matches wherever it does: a Unicode class becomes its
/// ASCII part plus every non-ASCII character (inside a negated class, its
/// ASCII part alone, so the complement only grows), and word boundaries,
/// which keep the `regex` crate off its fastest engine, are dropped. For
/// filters only, never for matching.
pub(super) fn coarsen(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len());
    // For each open class, whether it is negated, and whether it holds an
    // operation (`&&`, a nested class) that coarsening would not respect.
    let mut classes: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let in_class = !classes.is_empty();
        match c {
            '\\' => {
                let next = chars.get(i + 1).copied().unwrap_or('\\');
                let negated_class = classes.last().copied().unwrap_or(false);
                let braced = chars.get(i + 2) == Some(&'{');
                let (class, len) = match next {
                    'p' | 'P' if braced => match chars[i..].iter().position(|&c| c == '}') {
                        // One it knows no ASCII part of is kept as written.
                        Some(close) => {
                            let name: String = chars[i + 3..i + close].iter().collect();
                            (ascii_part(&name, next == 'P').map(Some), close + 1)
                        }
                        None => (None, 2),
                    },
                    'w' => (Some(Some("0-9A-Za-z_")), 2),
                    'd' => (Some(Some("0-9")), 2),
                    _ => (None, 2),
                };
                match class {
                    Some(ascii) => {
                        let ascii = ascii.unwrap_or("");
                        let wide = format!(r"{ascii}\x{{80}}-\x{{10FFFF}}");
                        let members = match (in_class, negated_class) {
                            (true, true) => ascii.to_owned(),
                            (true, false) => wide,
                            (false, _) => format!("[{wide}]"),
                        };
                        // An empty member of a class is no member.
                        if !members.is_empty() {
                            out.push_str(&members);
                        } else if !in_class {
                            out.push_str("[^\\x{0}-\\x{10FFFF}]");
                        }
                        i += len;
                    }
                    None if !in_class && matches!(next, 'b' | 'B') => i += 2,
                    None => {
                        let end = (i + len).min(chars.len());
                        out.extend(&chars[i..end]);
                        i = end;
                    }
                }
            }
            '[' if !in_class || chars.get(i + 1) != Some(&':') => {
                if in_class {
                    // A nested class: leave the whole outer class alone.
                    return pattern.to_owned();
                }
                let negated = chars.get(i + 1) == Some(&'^');
                classes.push(negated);
                out.push('[');
                i += 1;
                if negated {
                    out.push('^');
                    i += 1;
                }
                if chars.get(i) == Some(&']') {
                    out.push(']');
                    i += 1;
                }
            }
            ']' if in_class => {
                classes.pop();
                out.push(']');
                i += 1;
            }
            '&' if in_class && chars.get(i + 1) == Some(&'&') => return pattern.to_owned(),
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// The ASCII part of the property `name` (negated for `\P`), as class
/// members, possibly more than the part, for filters; `None` when it is
/// unknown.
fn ascii_part(name: &str, negated: bool) -> Option<&'static str> {
    if negated {
        return None;
    }
    Some(match name {
        "Alphabetic" | "L" | "Letter" => "A-Za-z",
        "Nd" | "Decimal_Number" | "N" => "0-9",
        "Uppercase" | "Lu" => "A-Z",
        "Lowercase" | "Ll" => "a-z",
        "ASCII_Hex_Digit" => "0-9A-Fa-f",
        "Cc" => r"\x{0}-\x{1F}\x{7F}",
        "Zs" => " ",
        "P" | "Punctuation" => r"!-/:-@\[-`{-~",
        _ => return None,
    })
}

/// Whether nothing is matched after `chars[from]`: only lookarounds,
/// closing groups with their quantifiers, the rest of an alternative, and
/// where `extended` says, whitespace and comments, up to the pattern's end.
/// A lookahead there may consume what it looks for.
fn is_trailing(chars: &[char], extended: &[bool], from: usize) -> bool {
    let mut at = from;
    loop {
        while at < chars.len() && is_lookaround(chars, at) {
            at = group_end(chars, at);
        }
        let Some(&c) = chars.get(at) else {
            return true;
        };
        match c {
            ')' => at = after_quantifier(chars, at + 1),
            '|' => at = enclosing_close(chars, at),
            '#' if extended[at] => {
                at += chars[at..]
                    .iter()
                    .position(|&c| c == '\n')
                    .unwrap_or(chars.len() - at);
            }
            c if c.is_whitespace() && extended[at] => at += 1,
            _ => return false,
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use regex_automata::meta;

    use super::*;

    #[test]
    fn test_loosened_patterns_match_wherever_the_pattern_does() {
        assert_eq!(
            loosen(r"(?m)(?<![a-z])fn\b(?=\s)").as_deref(),
            Some(r"(?m)fn\b(?:\s)")
        );
        assert_eq!(
            loosen(r"(?m)a(?=b)c").as_deref(),
            Some(r"(?m)ac"),
            "not at the end"
        );
        assert_eq!(
            loosen(r"(?m)a(?=b)(?!c)|d").as_deref(),
            Some(r"(?m)a(?:b)|d")
        );
        assert_eq!(
            loosen(r"(?m)(a(?=b))").as_deref(),
            Some(r"(?m)(a(?:b))"),
            "ending a group that ends it"
        );
        assert_eq!(
            loosen(r"(?m)(a(?=b)|c)d").as_deref(),
            Some(r"(?m)(a|c)d"),
            "something follows"
        );
        assert_eq!(
            loosen(r"(?m)(a(?=b)|c)?").as_deref(),
            Some(r"(?m)(a(?:b)|c)?")
        );
        assert_eq!(
            loosen(r"(?m)(?=(struct|enum)\b)").as_deref(),
            Some(r"(?m)(?:(struct|enum)\b)")
        );
        assert_eq!(
            loosen(r"(?m)(?>a*+)\1x{2}+").as_deref(),
            Some(r"(?m)(?:a*)(?s:.*?)x{2}")
        );
        assert_eq!(loosen(r"(?m)\Ga"), None);
        assert_eq!(
            loosen("(?m)(?x)(a (?=b) # why\n)").as_deref(),
            Some("(?m)(?x)(a (?:b) # why\n)"),
            "extended mode's whitespace and comments match nothing"
        );
        assert_eq!(
            loosen("(?m)(a (?=b) )").as_deref(),
            Some("(?m)(a  )"),
            "outside it a space is matched"
        );
        assert_eq!(
            loosen("(?m)(?x:a (?=b))(?-x: )").as_deref(),
            Some("(?m)(?x:a )(?-x: )"),
            "extended mode ends with its group"
        );
    }

    #[test]
    fn test_coarsened_patterns_match_wherever_the_pattern_does() {
        let coarse = |pattern: &str, text: &str| {
            meta::Regex::new(&coarsen(pattern))
                .expect("compiles")
                .is_match(text)
        };
        assert_eq!(
            coarsen(r"\b[_\p{Alphabetic}]\w*"),
            r"[_A-Za-z\x{80}-\x{10FFFF}][0-9A-Za-z_\x{80}-\x{10FFFF}]*"
        );
        assert!(coarse(r"\b\p{Alphabetic}+\b", "élan"));
        assert!(
            coarse(r"[^\p{Alphabetic}]", "é1"),
            "a negated class only grows"
        );
        assert!(!coarse(r"[^\p{Alphabetic}]", "ab"));
        assert_eq!(coarsen(r"[a-z&&[^b]]"), r"[a-z&&[^b]]", "left alone");
    }
}
