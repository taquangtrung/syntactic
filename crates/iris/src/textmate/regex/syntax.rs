//! Reading patterns' text: where classes and groups end, which flags are
//! on where, and which anchors a pattern holds.

// ========================================================================
// Functions
// ========================================================================

/// Whether `source` holds `\A` and whether it holds `\G`, the anchors whose
/// meaning depends on where a search starts.
pub(crate) fn anchors(source: &str) -> (bool, bool) {
    if !source.contains(r"\A") && !source.contains(r"\G") {
        return (false, false);
    }
    let (mut has_a, mut has_g) = (false, false);
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('A') => has_a = true,
                Some('G') => has_g = true,
                _ => {}
            }
        }
    }
    (has_a, has_g)
}

/// Whether `source`, written in Oniguruma's dialect, reads a text all ASCII
/// differently compiled for one: whether it names a Unicode class or a word
/// boundary.
pub(crate) fn is_unicode_sensitive(source: &str) -> bool {
    let bytes = source.as_bytes();
    bytes.windows(2).any(|pair| {
        matches!(
            pair,
            [b'\\', b'p' | b'P' | b'w' | b'W' | b'd' | b'D' | b's' | b'S']
        ) || pair == b"[:"
    })
}

/// `text` with every character a pattern reads as special escaped, so a
/// pattern matches it literally: how a back-reference's captured text goes
/// into an `end` pattern.
pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if "-\\{}*+?|^$.,[]()#".contains(c) || c.is_whitespace() {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Where the character class opening at `chars[at]` ends: just past its
/// closing bracket.
pub(super) fn class_end(chars: &[char], at: usize) -> usize {
    let mut i = at + 1;
    if chars.get(i) == Some(&'^') {
        i += 1;
    }
    // A `]` first is a literal.
    if chars.get(i) == Some(&']') {
        i += 1;
    }
    let mut depth = 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' if chars.get(i + 1) == Some(&':') => {
                if let Some(end) = chars[i..].windows(2).position(|pair| pair == [':', ']']) {
                    i += end + 1;
                }
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    chars.len()
}

/// For each of `chars`, a translated pattern, whether it is read in
/// extended mode, as `(?x)` sets, where whitespace and `#` comments match
/// nothing.
pub(super) fn extended_mask(chars: &[char]) -> Vec<bool> {
    flag_mask(chars, 'x')
}

/// For each of `chars`, a translated pattern, whether the inline flag
/// `flag` is on there. `#` opens a comment only in extended mode, so only
/// a mask for `x` skips comments; translating drops them anyway.
pub(super) fn flag_mask(chars: &[char], flag: char) -> Vec<bool> {
    let mut mask = vec![false; chars.len()];
    // The mode of each open group, the pattern's own first.
    let mut modes = vec![false];
    let mut i = 0;
    while i < chars.len() {
        let on = modes.last().copied().unwrap_or(false);
        let end = match chars[i] {
            '\\' => i + 2,
            '[' => class_end(chars, i),
            '#' if on && flag == 'x' => {
                i + chars[i..]
                    .iter()
                    .position(|&c| c == '\n')
                    .unwrap_or(chars.len() - i)
            }
            '(' => match inline_flags(chars, i, flag) {
                Some((end, set, scoped)) => {
                    let mode = set.unwrap_or(on);
                    match scoped {
                        true => modes.push(mode),
                        false => *modes.last_mut().expect("the pattern's mode") = mode,
                    }
                    end
                }
                None => {
                    modes.push(on);
                    i + 1
                }
            },
            ')' => {
                if modes.len() > 1 {
                    modes.pop();
                }
                i + 1
            }
            _ => i + 1,
        };
        let end = end.min(chars.len());
        mask[i..end].fill(on);
        i = end;
    }
    mask
}

/// The inline flags opening at `chars[at]`, `(?ix)` or `(?x-i:`: where
/// they end, whether they turn `flag` on or off, and whether they open a
/// group of their own. `None` for any other group.
pub(super) fn inline_flags(
    chars: &[char],
    at: usize,
    flag: char,
) -> Option<(usize, Option<bool>, bool)> {
    if chars.get(at + 1) != Some(&'?') {
        return None;
    }
    let (mut set, mut on) = (None, true);
    for (offset, &c) in chars.get(at + 2..)?.iter().enumerate() {
        match c {
            ')' | ':' if offset > 0 => return Some((at + 3 + offset, set, c == ':')),
            '-' => on = false,
            c if c == flag => set = Some(on),
            c if c.is_ascii_alphabetic() => {}
            _ => return None,
        }
    }
    None
}

/// Where the scan goes on past a quantifier at `chars[at]`, if one is there.
pub(super) fn after_quantifier(chars: &[char], at: usize) -> usize {
    let mut at = at;
    match chars.get(at) {
        Some('*' | '+' | '?') => at += 1,
        Some('{') => match chars[at..].iter().position(|&c| c == '}') {
            Some(close) => at += close + 1,
            None => return at,
        },
        _ => return at,
    }
    if matches!(chars.get(at), Some('?' | '+')) {
        at += 1;
    }
    at
}

/// Where the group around `chars[at]` closes: its `)`, or the pattern's end
/// for a position at the top level.
pub(super) fn enclosing_close(chars: &[char], at: usize) -> usize {
    let mut depth = 0;
    let mut i = at;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' => {
                i = class_end(chars, i);
                continue;
            }
            '(' => depth += 1,
            ')' if depth == 0 => return i,
            ')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    chars.len()
}

/// Whether a lookaround (`(?=`, `(?!`, `(?<=`, `(?<!`) opens at `chars[at]`.
pub(super) fn is_lookaround(chars: &[char], at: usize) -> bool {
    chars.get(at) == Some(&'(')
        && chars.get(at + 1) == Some(&'?')
        && matches!(
            (chars.get(at + 2), chars.get(at + 3)),
            (Some('=' | '!'), _) | (Some('<'), Some('=' | '!'))
        )
}

/// Where the group opening at `chars[at]` ends: just past its closing
/// parenthesis.
pub(super) fn group_end(chars: &[char], at: usize) -> usize {
    let mut depth = 0;
    let mut i = at;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' => {
                i = class_end(chars, i);
                continue;
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    chars.len()
}
