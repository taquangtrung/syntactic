//! Oniguruma patterns translated to Rust's dialect, keeping Oniguruma's
//! meaning where the two read the same text differently.

use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, HirKind};

use super::syntax::{class_end, flag_mask, is_lookaround};

// ========================================================================
// Constants
// ========================================================================

/// What an anchor the search does not allow becomes: a character text
/// does not hold, as VS Code uses.
pub(super) const NEVER: &str = r"\x{FFFF}";

/// How low a case-insensitive class spanning every character up to
/// U+10FFFF must start to be rewritten as what it leaves out: folding the
/// characters under its start, as the rewrite does, then costs little.
const FOLD_LOW_LIMIT: u32 = 0x800;

/// The letters that mean something escaped, in Oniguruma and in Rust; any
/// other escaped letter is itself.
const ESCAPE_LETTERS: &str = "AbBdDfgGhHkKnNopPrRsStvwWxXzZ";

/// Oniguruma's POSIX bracket classes, which are Unicode, as Rust classes.
const POSIX_CLASSES: &[(&str, &str)] = &[
    ("alnum", r"\p{Alphabetic}\p{Nd}"),
    ("alpha", r"\p{Alphabetic}"),
    ("ascii", r"\x{0}-\x{7F}"),
    ("blank", r"\p{Zs}\t"),
    ("cntrl", r"\p{Cc}"),
    ("digit", r"\p{Nd}"),
    ("lower", r"\p{Lowercase}"),
    ("space", r"\s"),
    ("upper", r"\p{Uppercase}"),
    ("word", r"\w"),
    ("xdigit", r"0-9A-Fa-f"),
];

// ========================================================================
// Data Structures
// ========================================================================

/// How a pattern is translated.
#[derive(Clone, Copy)]
pub(super) struct Options {
    /// Whether `\A` may match.
    pub(super) allow_a: bool,
    /// Whether the texts searched are all ASCII, so a Unicode class may
    /// keep only its ASCII members: [`ascii_only`].
    pub(super) ascii: bool,
    /// Whether `\G` may match.
    pub(super) allow_g: bool,
    /// Whether every `[` inside a class that is not a POSIX class is a
    /// literal.
    pub(super) escape_brackets: bool,
    /// Whether `^` never matches at the end of a text.
    pub(super) strict_caret: bool,
}

/// A pattern translated to Rust's dialect.
pub(super) struct Translated {
    /// The translated pattern.
    pub(super) pattern: String,
    /// Whether only a backtracking engine reads it as Oniguruma does.
    pub(super) backtracking: bool,
    /// Whether it holds `^` as a line anchor.
    pub(super) caret: bool,
}

// ========================================================================
// Functions
// ========================================================================

/// `source`, an Oniguruma pattern, in Rust's dialect, as `options` say.
pub(super) fn translate(source: &str, options: Options) -> Translated {
    let Options {
        allow_a,
        ascii,
        allow_g,
        escape_brackets,
        strict_caret,
    } = options;
    let mut out = String::with_capacity(source.len() + 8);
    out.push_str("(?m)");
    let mut backtracking = false;
    let mut caret = false;
    let chars: Vec<char> = source.chars().collect();
    // Whether extended mode is on, for each open group, the innermost last.
    let mut extended = vec![false];
    // How deep in character classes the scan is.
    let mut class_depth = 0usize;
    // Where the innermost open class's first character is.
    let mut class_start = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            i = escape_at(
                &chars,
                i,
                class_depth > 0,
                allow_a,
                allow_g,
                &mut out,
                &mut backtracking,
            );
            continue;
        }
        if class_depth > 0 {
            match c {
                '[' if chars.get(i + 1) == Some(&':') => {
                    i = posix_class(&chars, i, &mut out);
                    continue;
                }
                '[' if escape_brackets => out.push_str(r"\["),
                '[' => {
                    class_depth += 1;
                    out.push('[');
                    i += 1;
                    if chars.get(i) == Some(&'^') {
                        out.push('^');
                        i += 1;
                    }
                    class_start = i;
                    continue;
                }
                ']' if i == class_start => out.push_str(r"\]"),
                ']' => {
                    class_depth -= 1;
                    out.push(']');
                }
                // Rust reads `--` and `~~` in a class as set operations.
                '-' | '~' if out.ends_with(c) => {
                    out.push_str(&format!(r"\x{{{:X}}}", c as u32));
                }
                // In extended mode the `regex` crate skips whitespace even
                // in a class, where Oniguruma keeps it.
                c if c.is_whitespace() && *extended.last().unwrap_or(&false) => {
                    out.push_str(&format!(r"\x{{{:X}}}", c as u32));
                }
                _ => out.push(c),
            }
            i += 1;
            continue;
        }
        match c {
            '[' => {
                class_depth = 1;
                out.push('[');
                i += 1;
                if chars.get(i) == Some(&'^') {
                    out.push('^');
                    i += 1;
                }
                class_start = i;
                continue;
            }
            '#' if *extended.last().unwrap_or(&false) => {
                // A comment, dropped: kept, one ending the pattern would
                // swallow whatever is written after it, such as the close
                // of a group the pattern is wrapped in.
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '(' => {
                // Lookarounds and atomic groups only a backtracking engine
                // runs: no point trying the automata first.
                if is_lookaround(&chars, i) || chars[i..].starts_with(&['(', '?', '>']) {
                    backtracking = true;
                }
                i = group_open(&chars, i, &mut extended, &mut out);
                continue;
            }
            ')' => {
                if extended.len() > 1 {
                    extended.pop();
                }
                out.push(')');
            }
            '*' | '+' | '?' => {
                out.push(c);
                if chars.get(i + 1) == Some(&'+') {
                    backtracking = true;
                    out.push('+');
                    i += 1;
                }
            }
            '{' => {
                i = brace(&chars, i, &mut out, &mut backtracking);
                continue;
            }
            '^' => {
                caret = true;
                if strict_caret {
                    backtracking = true;
                    out.push_str(r"(?:^(?!\z))");
                } else {
                    out.push('^');
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    let out = fold_wide_classes(out);
    Translated {
        pattern: match ascii {
            true => ascii_only(&out),
            false => out,
        },
        backtracking,
        caret,
    }
}

/// Translates the escape at `chars[at]` (a backslash) into `out`, returning
/// where the scan goes on.
fn escape_at(
    chars: &[char],
    at: usize,
    in_class: bool,
    allow_a: bool,
    allow_g: bool,
    out: &mut String,
    backtracking: &mut bool,
) -> usize {
    let Some(&next) = chars.get(at + 1) else {
        out.push_str(r"\\");
        return at + 1;
    };
    match next {
        'A' if !in_class => out.push_str(if allow_a { r"\A" } else { NEVER }),
        'G' if !in_class => {
            if allow_g {
                *backtracking = true;
                out.push_str(r"\G");
            } else {
                out.push_str(NEVER);
            }
        }
        'h' => out.push_str(r"\p{ASCII_Hex_Digit}"),
        'H' => out.push_str(r"\P{ASCII_Hex_Digit}"),
        'a' => out.push_str(r"\x{7}"),
        'e' => out.push_str(r"\x{1B}"),
        'u' if chars[at + 2..].iter().take(4).all(char::is_ascii_hexdigit)
            && chars.len() >= at + 6 =>
        {
            let hex: String = chars[at + 2..at + 6].iter().collect();
            out.push_str(&format!(r"\x{{{hex}}}"));
            return at + 6;
        }
        c if c.is_ascii_digit() => {
            if !in_class && c != '0' {
                *backtracking = true;
            }
            out.push('\\');
            out.push(c);
        }
        // A letter escape with no meaning (`\V`), or `\p` with no property,
        // is the letter itself in Oniguruma.
        c if c.is_ascii_alphabetic()
            && (!ESCAPE_LETTERS.contains(c)
                || (matches!(c, 'p' | 'P') && chars.get(at + 2) != Some(&'{'))) =>
        {
            out.push(c);
        }
        c if c.is_ascii_alphabetic() => {
            if matches!(c, 'Z' | 'K' | 'R' | 'X' | 'k' | 'g') {
                *backtracking = true;
            }
            out.push('\\');
            out.push(c);
            // A braced argument (`\x{FFFF}`, `\p{Alpha}`) is copied whole,
            // so its brace is not read as a repetition.
            if matches!(c, 'x' | 'p' | 'P' | 'o' | 'N')
                && chars.get(at + 2) == Some(&'{')
                && let Some(len) = chars[at + 2..].iter().position(|&c| c == '}')
            {
                let inside: String = chars[at + 3..at + 2 + len].iter().collect();
                // Oniguruma's code point list, `\x{FEFF FFFE}`: one escape
                // per code point, a sequence outside a class and members
                // inside one.
                if c == 'x' && inside.trim().contains(' ') {
                    out.truncate(out.len() - 2);
                    for code in inside.split_whitespace() {
                        out.push_str(&format!(r"\x{{{code}}}"));
                    }
                } else if matches!(c, 'p' | 'P')
                    && let Some(property) = onig_property(&inside, c == 'P', in_class)
                {
                    out.truncate(out.len() - 2);
                    out.push_str(&property);
                } else {
                    out.extend(&chars[at + 2..=at + 2 + len]);
                }
                return at + 3 + len;
            }
        }
        // Any other escaped character is itself (`\<` is not a boundary).
        c => out.push_str(&format!(r"\x{{{:X}}}", c as u32)),
    }
    at + 2
}

/// Oniguruma's name for a property Rust names otherwise (`\p{Cntrl}`), in
/// Rust's dialect, negated for `\P`; `None` for a name Rust reads alike.
/// Surrogates never occur in UTF-8 text, so `\p{Surrogate}` is nothing.
fn onig_property(name: &str, negated: bool, in_class: bool) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    let class = match name.as_str() {
        "surrogate" | "cs" => {
            return Some(match (negated, in_class) {
                (false, true) => String::new(),
                (false, false) => NEVER.to_owned(),
                (true, true) => r"\x{0}-\x{10FFFF}".to_owned(),
                (true, false) => r"[\x{0}-\x{10FFFF}]".to_owned(),
            });
        }
        "cntrl" => r"\p{Cc}",
        "alnum" => r"\p{Alphabetic}\p{Nd}",
        "alpha" => r"\p{Alphabetic}",
        "blank" => r"\p{Zs}\t",
        "digit" => r"\p{Nd}",
        "graph" => r"^\s\p{Cc}\p{Cn}\p{Cs}",
        "lower" => r"\p{Lowercase}",
        "print" => r"^\p{Cc}\p{Cn}\p{Cs}",
        "punct" => r"\p{P}",
        "space" => r"\s",
        "upper" => r"\p{Uppercase}",
        "word" => r"\w",
        "xdigit" => r"0-9A-Fa-f",
        _ => return None,
    };
    let negate = if class.starts_with('^') {
        !negated
    } else {
        negated
    };
    let class = class.trim_start_matches('^');
    Some(match (negate, in_class) {
        // Inside a class, a negated property needs a class of its own.
        (false, true) => class.to_owned(),
        (true, true) => format!("[^{class}]"),
        (false, false) => format!("[{class}]"),
        (true, false) => format!("[^{class}]"),
    })
}

/// Translates the POSIX class at `chars[at]` (`[:alpha:]`, `[:^digit:]`),
/// returning where the scan goes on; copies it through when it is not one.
fn posix_class(chars: &[char], at: usize, out: &mut String) -> usize {
    let rest: String = chars[at..].iter().take(16).collect();
    let negated = rest.starts_with("[:^");
    let name_start = if negated { 3 } else { 2 };
    if let Some(end) = rest.find(":]") {
        let name = &rest[name_start..end];
        if let Some((_, class)) = POSIX_CLASSES.iter().find(|(posix, _)| *posix == name) {
            match negated {
                // A negated class inside a class: the complement of each part.
                true => out.push_str(&negate(class)),
                false => out.push_str(class),
            }
            return at + rest[..end + 2].chars().count();
        }
        out.push_str(&rest[..end + 2]);
        return at + rest[..end + 2].chars().count();
    }
    out.push_str(r"\[");
    at + 1
}

/// The class contents `class` negated, for a negated POSIX class.
fn negate(class: &str) -> String {
    match class {
        r"\s" => r"\S".to_owned(),
        r"\w" => r"\W".to_owned(),
        _ if class.starts_with(r"\p{") && class.matches(r"\p{").count() == 1 => {
            class.replacen(r"\p{", r"\P{", 1)
        }
        _ => format!("[^{class}]"),
    }
}

/// Translates the group opening at `chars[at]`, tracking extended mode,
/// returning where the scan goes on. Oniguruma's `(?m)` is Rust's `(?s)`,
/// and its comments `(?#...)` are dropped.
fn group_open(chars: &[char], at: usize, extended: &mut Vec<bool>, out: &mut String) -> usize {
    let inherited = *extended.last().unwrap_or(&false);
    if chars.get(at + 1) != Some(&'?') {
        extended.push(inherited);
        out.push('(');
        return at + 1;
    }
    if chars.get(at + 2) == Some(&'#') {
        let mut i = at + 3;
        while i < chars.len() && chars[i] != ')' {
            i += 1;
        }
        return i + 1;
    }
    // Flags: `(?imx-imx)` sets them for the rest of the group, `(?imx:`
    // opens a group with them.
    let mut i = at + 2;
    let mut flags = String::new();
    let mut on = true;
    let mut mode = inherited;
    while let Some(&c) = chars.get(i) {
        match c {
            'i' | 'x' | 'm' => {
                if c == 'x' {
                    mode = on;
                }
                flags.push(if c == 'm' { 's' } else { c });
            }
            '-' => {
                on = false;
                flags.push('-');
            }
            ':' | ')' => break,
            _ => {
                // Not flags: a lookaround, a named group, an atomic group.
                extended.push(inherited);
                out.push_str("(?");
                return at + 2;
            }
        }
        i += 1;
    }
    match chars.get(i) {
        Some(':') => {
            extended.push(mode);
            out.push_str(&format!("(?{flags}:"));
            i + 1
        }
        Some(')') => {
            if let Some(current) = extended.last_mut() {
                *current = mode;
            }
            if !flags.is_empty() && flags != "-" {
                out.push_str(&format!("(?{flags})"));
            }
            i + 1
        }
        _ => {
            out.push_str("(?");
            at + 2
        }
    }
}

/// Translates the `{` at `chars[at]`: a repetition when it is one (`{,n}`
/// meaning `{0,n}`), else a literal brace; returns where the scan goes on.
fn brace(chars: &[char], at: usize, out: &mut String, backtracking: &mut bool) -> usize {
    let mut i = at + 1;
    let mut body = String::new();
    while let Some(&c) = chars.get(i) {
        if c == '}' {
            break;
        }
        if !c.is_ascii_digit() && c != ',' {
            break;
        }
        body.push(c);
        i += 1;
    }
    let is_repetition = chars.get(i) == Some(&'}')
        && !body.is_empty()
        && body.matches(',').count() <= 1
        && body != ",";
    if !is_repetition {
        out.push_str(r"\{");
        return at + 1;
    }
    out.push('{');
    if body.starts_with(',') {
        out.push('0');
    }
    out.push_str(&body);
    out.push('}');
    i += 1;
    if chars.get(i) == Some(&'+') {
        *backtracking = true;
        out.push('+');
        i += 1;
    }
    i
}

/// `pattern`, translated, with each case-insensitive class that reaches
/// U+10FFFF from below [`FOLD_LOW_LIMIT`] (`[a-z_\x{7f}-\x{10ffff}]`)
/// written as the complement of what it leaves out: folding a class's
/// case costs time in the characters it spans, and every parse of the
/// pattern folds it again, while a negated class folds only what it
/// negates. It matches exactly what it did.
fn fold_wide_classes(pattern: String) -> String {
    if !pattern.to_ascii_uppercase().contains("10FFFF") {
        return pattern;
    }
    let chars: Vec<char> = pattern.chars().collect();
    let casei = flag_mask(&chars, 'i');
    let mut out = String::with_capacity(pattern.len());
    let mut i = 0;
    while i < chars.len() {
        let end = match chars[i] {
            '\\' => (i + 2).min(chars.len()),
            '[' => class_end(&chars, i),
            _ => i + 1,
        };
        let text: String = chars[i..end].iter().collect();
        match chars[i] == '[' && casei[i] {
            true => out.push_str(&fold_wide_class(&text).unwrap_or(text)),
            false => out.push_str(&text),
        }
        i = end;
    }
    out
}

/// The class `class`, read case-insensitively, as a class matching the same
/// whose case folds cheaply, if it spans every character from some point
/// below [`FOLD_LOW_LIMIT`] on. Folding is an equivalence, so what such a
/// class matches once folded is everything but a set below that point:
/// the characters there that neither fold to its members below the point
/// nor to any character from the point on. That set folds to itself, so
/// negating it reads as the class, with case-insensitivity turned off so
/// nothing reading it folds it again.
fn fold_wide_class(class: &str) -> Option<String> {
    let (negated, positive) = match class.strip_prefix("[^") {
        Some(rest) => (true, format!("[{rest}")),
        None => (false, class.to_owned()),
    };
    let hir = regex_syntax::parse(&positive).ok()?;
    let HirKind::Class(Class::Unicode(members)) = hir.kind() else {
        return None;
    };
    let (&wide, below_wide) = members.ranges().split_last()?;
    if wide.end() != char::MAX || u32::from(wide.start()) >= FOLD_LOW_LIMIT {
        return None;
    }
    let low = char::from_u32(u32::from(wide.start()).checked_sub(1)?)?;
    let below = ClassUnicode::new([ClassUnicodeRange::new('\0', low)]);
    let above = ClassUnicode::new([wide]);
    // The characters below that fold to one from the point on: those the
    // characters below fold to there, folded back.
    let mut bridged = below.clone();
    bridged.try_case_fold_simple().ok()?;
    bridged.intersect(&above);
    bridged.try_case_fold_simple().ok()?;
    let mut folded = ClassUnicode::new(below_wide.iter().copied());
    folded.try_case_fold_simple().ok()?;
    folded.union(&bridged);
    let mut left_out = below;
    left_out.difference(&folded);
    if left_out.ranges().is_empty() {
        return None;
    }
    Some(unfolded_class(&left_out, !negated))
}

/// `pattern`, translated, rewritten for a text all ASCII, on which it
/// matches exactly as `pattern` does but with far smaller automata: a
/// Unicode class keeps only its ASCII members. A pattern with a class
/// nested in a class, or an intersection, is left as it is.
fn ascii_only(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len());
    // For each open class, whether it is negated.
    let mut classes: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let in_class = !classes.is_empty();
        let negated_class = classes.last().copied().unwrap_or(false);
        match c {
            '\\' => {
                let next = chars.get(i + 1).copied().unwrap_or('\\');
                let braced = chars.get(i + 2) == Some(&'{');
                // The exact ASCII members of the class the escape names, and
                // whether the escape is that class's complement.
                let (members, complement, len) = match next {
                    'p' | 'P' if braced => match chars[i..].iter().position(|&c| c == '}') {
                        Some(close) => {
                            let name: String = chars[i + 3..i + close].iter().collect();
                            (ascii_members(&name), next == 'P', close + 1)
                        }
                        None => (None, false, 2),
                    },
                    'w' | 'W' => (Some("0-9A-Za-z_"), next == 'W', 2),
                    'd' | 'D' => (Some("0-9"), next == 'D', 2),
                    's' | 'S' => (Some(r"\x{9}-\x{D}\x{20}"), next == 'S', 2),
                    _ => (None, false, 2),
                };
                match (members, complement) {
                    // In a negated class, members' complement is ASCII's too.
                    (Some(""), false) if negated_class => {}
                    (Some(members), false) if !members.is_empty() => match in_class {
                        true => out.push_str(members),
                        false => out.push_str(&format!("[{members}]")),
                    },
                    (Some(members), true) if !in_class && !members.is_empty() => {
                        out.push_str(&format!("[^{members}]"));
                    }
                    _ => out.extend(&chars[i..(i + len).min(chars.len())]),
                }
                i += len;
            }
            '[' if !in_class || chars.get(i + 1) != Some(&':') => {
                if in_class {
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

/// The ASCII members of the property `name`, exactly, as class members;
/// empty for one with none; `None` when it is unknown.
fn ascii_members(name: &str) -> Option<&'static str> {
    Some(match name {
        "Alphabetic" | "Alpha" | "L" | "Letter" => "A-Za-z",
        "Nd" | "Decimal_Number" | "N" | "Number" => "0-9",
        "Uppercase" | "Lu" | "Uppercase_Letter" => "A-Z",
        "Lowercase" | "Ll" | "Lowercase_Letter" => "a-z",
        "ASCII_Hex_Digit" | "Hex_Digit" => "0-9A-Fa-f",
        "Cc" | "Control" => r"\x{0}-\x{1F}\x{7F}",
        "Zs" | "Space_Separator" => r"\x{20}",
        "White_Space" => r"\x{9}-\x{D}\x{20}",
        "P" | "Punctuation" => {
            r"\x{21}-\x{23}\x{25}-\x{2A}\x{2C}-\x{2F}\x{3A}\x{3B}\x{3F}\x{40}\x{5B}-\x{5D}\x{5F}\x{7B}\x{7D}"
        }
        "Cn" | "Unassigned" | "Cs" | "Surrogate" => "",
        _ => return None,
    })
}

/// `class`, already case-folded, written so nothing reading it folds it
/// again: its ranges in a class, negated when `negated` says, with
/// case-insensitivity off.
pub(super) fn unfolded_class(class: &ClassUnicode, negated: bool) -> String {
    let mut out = String::from(if negated { "(?-i:[^" } else { "(?-i:[" });
    for range in class.ranges() {
        out.push_str(&format!(r"\x{{{:X}}}", u32::from(range.start())));
        if range.end() != range.start() {
            out.push_str(&format!(r"-\x{{{:X}}}", u32::from(range.end())));
        }
    }
    out.push_str("])");
    out
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use regex_automata::meta;

    use super::*;

    #[test]
    fn test_an_ascii_text_matches_its_ascii_pattern_as_the_pattern() {
        let patterns = [
            r"[_$\p{Alphabetic}][_$\p{Alphabetic}\p{Nd}]*",
            r"\b\w+\b",
            r"[^\p{P}\s]+",
            r"\P{Alphabetic}\S",
            r"[^\s\p{Cc}\p{Cn}]+",
            r"\p{Greek}|x",
            r"[\p{Lu}&&[A-F]]",
        ];
        let texts = ["foo_bar1 $x", "a-b, c!", "  _9; {}", "ab\tc\x7f", "é"];
        let ascii: Vec<String> = (0..=127u8)
            .map(|byte| char::from(byte).to_string())
            .collect();
        for pattern in patterns {
            let exact = meta::Regex::new(pattern).expect("compiles");
            let rewritten = meta::Regex::new(&ascii_only(pattern)).expect("compiles");
            for text in texts
                .iter()
                .copied()
                .filter(|text| text.is_ascii())
                .chain(ascii.iter().map(String::as_str))
            {
                let spans = |regex: &meta::Regex| {
                    regex
                        .find_iter(text)
                        .map(|found| found.range())
                        .collect::<Vec<_>>()
                };
                assert_eq!(spans(&rewritten), spans(&exact), "{pattern} on {text:?}");
            }
        }
        assert_eq!(ascii_only(r"\p{Alphabetic}+"), "[A-Za-z]+");
        let extended = ascii_only(r"(?x) a \s b");
        let extended = meta::Regex::new(&extended).expect("compiles");
        assert!(extended.is_match("a b"), "a space, in extended mode too");
        assert_eq!(
            ascii_only(r"[\p{Lu}&&[A-F]]"),
            r"[\p{Lu}&&[A-F]]",
            "left as is"
        );
    }

    #[test]
    fn test_wide_case_insensitive_classes_read_as_written() {
        let read = |pattern: &str| regex_syntax::parse(pattern).expect("parses");
        for class in [
            r"[a-z0-9_\x{7f}-\x{10ffff}\x{5C}]",
            r"[^A-Za-z0-9_\x{7f}-\x{10ffff}\x{5C}]",
            r"[^\x{5C}$a-z0-9_\x{7f}-\x{10ffff}]",
            // Below the start, `k` and `s` fold to characters above it.
            r"[\x{100}-\x{10FFFF}]",
            r"[^\x{100}-\x{10FFFF}]",
        ] {
            let pattern = format!("(?i){class}");
            let folded = fold_wide_classes(pattern.clone());
            assert_ne!(folded, pattern, "{class} rewritten");
            assert_eq!(read(&folded), read(&pattern), "{class}");
        }
        for pattern in [
            r"[a-z\x{7f}-\x{10ffff}]",
            r"(?i:a)[a-z\x{7f}-\x{10ffff}]",
            r"(?i)(?-i)[a-z\x{7f}-\x{10ffff}]",
            r"(?i)[a-z\x{1000}-\x{10ffff}]",
        ] {
            assert_eq!(fold_wide_classes(pattern.to_owned()), pattern, "left alone");
        }
    }
}
