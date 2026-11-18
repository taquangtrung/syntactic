//! What a pattern's matches start with and hold, found from its parse tree
//! without compiling it, so a search skips texts it cannot match.

use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, Hir, HirKind};

use super::captures::expand_subroutines;
use super::syntax::anchors;
use super::translate::{Options, translate};

// ========================================================================
// Constants
// ========================================================================

/// The most texts a pattern's needed texts number: past it, checking a
/// text for them costs about what the search would.
const NEEDED_TEXTS: usize = 8;

/// How many times a repeated character a needed text holds at most, as
/// `` `{3,} `` needs three backticks in a row.
const NEEDED_REPEATS: usize = 4;

/// The most characters a case-insensitive class may span for its start
/// bytes to come from it folded exactly; a larger one, which folding would
/// cost time in, takes every byte a fold may lead to instead.
const FOLD_EXACT_LIMIT: u32 = 0x1000;

/// The first bytes of every character past ASCII in UTF-8.
const NON_ASCII_LEADS: std::ops::RangeInclusive<u8> = 0xC2..=0xF4;

// ========================================================================
// Data Structures
// ========================================================================

/// Which bytes the matches of part of a pattern may start with, combined
/// part by part as `fancy-regex` combines them.
enum Start {
    /// A match may start with any byte.
    Any,
    /// Every match starts with one of these bytes, as 256 bits.
    Definite([u64; 4]),
    /// Every match is empty or starts with one of these bytes.
    MaybeEmpty([u64; 4]),
}

// ========================================================================
// Start Implementations
// ========================================================================

impl Start {
    /// The start of `parts` matched one after another: the first that must
    /// match decides, with the bytes of those before it that may not.
    fn concat(parts: impl Iterator<Item = Self>) -> Self {
        let mut bytes = [0; 4];
        for part in parts {
            match part {
                Self::Definite(more) => return Self::Definite(union(bytes, more)),
                Self::MaybeEmpty(more) => bytes = union(bytes, more),
                Self::Any => return Self::Any,
            }
        }
        Self::MaybeEmpty(bytes)
    }

    /// The start of any of `alternatives`: every one's bytes, definite if
    /// every one must match.
    fn alt(alternatives: impl Iterator<Item = Self>) -> Self {
        let mut bytes = [0; 4];
        let mut definite = None;
        for alternative in alternatives {
            match alternative {
                Self::Definite(more) => {
                    bytes = union(bytes, more);
                    definite.get_or_insert(true);
                }
                Self::MaybeEmpty(more) => {
                    bytes = union(bytes, more);
                    definite = Some(false);
                }
                Self::Any => return Self::Any,
            }
        }
        match definite {
            Some(true) => Self::Definite(bytes),
            Some(false) | None => Self::MaybeEmpty(bytes),
        }
    }

    /// The start of what matches this or nothing.
    fn optional(self) -> Self {
        match self {
            Self::Definite(bytes) | Self::MaybeEmpty(bytes) => Self::MaybeEmpty(bytes),
            Self::Any => Self::Any,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A few texts at least one of which every match of `source`, written in
/// Oniguruma's dialect, holds at or after where it starts: a text holding
/// none of them has no match. `None` when no set of at most
/// [`NEEDED_TEXTS`] is known. Found from the pattern's parse tree, without
/// compiling it.
pub(crate) fn needed_texts(source: &str) -> Option<Vec<String>> {
    let expanded = expand_subroutines(source);
    let source = expanded.as_deref().unwrap_or(source);
    let options = Options {
        allow_a: true,
        ascii: false,
        allow_g: true,
        escape_brackets: false,
        strict_caret: false,
    };
    let tree = fancy_regex::Expr::parse_tree(&translate(source, options).pattern).ok()?;
    needed(&tree.expr)
}

/// The texts at least one of which every match of `expr` holds, if a few
/// are known: a run of literals, any of an alternation's alternatives',
/// a repeated character a few times over, the most telling of a
/// concatenation's parts.
fn needed(expr: &fancy_regex::Expr) -> Option<Vec<String>> {
    use fancy_regex::{Expr, LookAround};
    let texts = match expr {
        Expr::Literal { val, casei } => literal_texts(val, *casei)?,
        Expr::Concat(parts) => {
            let mut best: Option<Vec<String>> = None;
            let mut run = String::new();
            for part in parts.iter().chain([&Expr::Empty]) {
                if let Expr::Literal { val, casei: false } = part {
                    run.push_str(val);
                    continue;
                }
                let found = (!run.is_empty()).then(|| vec![std::mem::take(&mut run)]);
                for texts in found.into_iter().chain(needed(part)) {
                    if best
                        .as_ref()
                        .is_none_or(|best| is_more_telling(&texts, best))
                    {
                        best = Some(texts);
                    }
                }
            }
            best?
        }
        Expr::Alt(alternatives) => {
            let mut texts = Vec::new();
            for alternative in alternatives {
                texts.extend(needed(alternative)?);
            }
            texts.sort_unstable();
            texts.dedup();
            texts
        }
        Expr::Group(inner) => needed(inner)?,
        Expr::AtomicGroup(inner) | Expr::LookAround(inner, LookAround::LookAhead) => needed(inner)?,
        Expr::Repeat { child, lo, .. } if *lo >= 1 => {
            let texts = needed(child)?;
            match texts.iter().all(|text| text.chars().count() == 1) {
                true => texts
                    .iter()
                    .map(|text| text.repeat((*lo).min(NEEDED_REPEATS)))
                    .collect(),
                false => texts,
            }
        }
        Expr::Delegate { inner, casei } => class_texts(inner, *casei)?,
        _ => return None,
    };
    (texts.len() <= NEEDED_TEXTS).then_some(texts)
}

/// The texts a literal needs: itself, or, matched ignoring case, its
/// first character either way when only ASCII letters change.
fn literal_texts(literal: &str, casei: bool) -> Option<Vec<String>> {
    if !casei || !literal.chars().any(char::is_alphabetic) {
        return Some(vec![literal.to_owned()]);
    }
    let first = literal.chars().next()?;
    if !first.is_ascii() {
        return None;
    }
    let mut texts = vec![first.to_ascii_lowercase().to_string()];
    if first.is_ascii_alphabetic() {
        texts.push(first.to_ascii_uppercase().to_string());
    }
    Some(texts)
}

/// Whether `texts` rule out more texts than `than`: its shortest text is
/// longer, or as long with fewer texts.
fn is_more_telling(texts: &[String], than: &[String]) -> bool {
    let shortest = |texts: &[String]| texts.iter().map(String::len).min().unwrap_or(0);
    (shortest(texts), std::cmp::Reverse(texts.len()))
        > (shortest(than), std::cmp::Reverse(than.len()))
}

/// The characters the one-character pattern `class` matches, each a text,
/// if they are a few ASCII characters.
fn class_texts(class: &str, casei: bool) -> Option<Vec<String>> {
    let hir = regex_syntax::ParserBuilder::new()
        .case_insensitive(casei)
        .build()
        .parse(class)
        .ok()?;
    let ranges: Vec<(u32, u32)> = match hir.kind() {
        HirKind::Class(Class::Unicode(class)) => class
            .ranges()
            .iter()
            .map(|range| (u32::from(range.start()), u32::from(range.end())))
            .collect(),
        HirKind::Class(Class::Bytes(class)) => class
            .ranges()
            .iter()
            .map(|range| (u32::from(range.start()), u32::from(range.end())))
            .collect(),
        HirKind::Literal(literal) => {
            return std::str::from_utf8(&literal.0)
                .ok()
                .map(|text| vec![text.to_owned()]);
        }
        _ => return None,
    };
    let count: u32 = ranges.iter().map(|(start, end)| end - start + 1).sum();
    if count as usize > NEEDED_TEXTS || ranges.iter().any(|&(_, end)| end > 0x7F) {
        return None;
    }
    Some(
        ranges
            .iter()
            .flat_map(|&(start, end)| start..=end)
            .filter_map(char::from_u32)
            .map(String::from)
            .collect(),
    )
}

/// What `source`, written in Oniguruma's dialect and holding neither `\A`
/// nor `\G`, tells from one parse of its translation: the bytes a match
/// starts with, as [`start_bytes`] finds them, and the texts a match needs,
/// as [`needed_texts`] does. Without those anchors every variant of it
/// translates alike.
pub(crate) fn analyze(source: &str) -> (Option<[u64; 4]>, Option<Vec<String>>) {
    let expanded = expand_subroutines(source);
    let source = expanded.as_deref().unwrap_or(source);
    let options = Options {
        allow_a: true,
        ascii: false,
        allow_g: true,
        escape_brackets: false,
        strict_caret: false,
    };
    match fancy_regex::Expr::parse_tree(&translate(source, options).pattern) {
        Ok(tree) => (tree_start_bytes(&tree.expr), needed(&tree.expr)),
        Err(_) => (None, None),
    }
}

/// The bytes a match of `source`, written in Oniguruma's dialect, can
/// start with, as 256 bits, searched allowing `\A` and `\G` as given; found
/// from its translation, without compiling it. `None` when it may start
/// with any byte, or match nothing at all.
pub(crate) fn start_bytes(source: &str, allow_a: bool, allow_g: bool) -> Option<[u64; 4]> {
    let expanded = expand_subroutines(source);
    let source = expanded.as_deref().unwrap_or(source);
    let options = Options {
        allow_a,
        ascii: false,
        allow_g: false,
        escape_brackets: false,
        strict_caret: false,
    };
    let without_g = start_bytes_of(&translate(source, options).pattern)?;
    if !(allow_g && anchors(source).1) {
        return Some(without_g);
    }
    let with_g = start_bytes_of(
        &translate(
            source,
            Options {
                allow_g: true,
                ..options
            },
        )
        .pattern,
    )?;
    Some(union(without_g, with_g))
}

/// The bytes in either of two sets of 256 bits.
fn union(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    [a[0] | b[0], a[1] | b[1], a[2] | b[2], a[3] | b[3]]
}

/// The bytes a match of `pattern`, translated, can start with, as 256 bits.
fn start_bytes_of(pattern: &str) -> Option<[u64; 4]> {
    tree_start_bytes(&fancy_regex::Expr::parse_tree(pattern).ok()?.expr)
}

/// The bytes a match of the pattern parsed as `expr` can start with, as
/// 256 bits; `None` when it may start with any, or match nothing at all.
fn tree_start_bytes(expr: &fancy_regex::Expr) -> Option<[u64; 4]> {
    match expr_start(expr) {
        Start::Definite(bytes) if bytes != [0; 4] => Some(bytes),
        Start::Any | Start::Definite(_) | Start::MaybeEmpty(_) => None,
    }
}

/// Which bytes the matches of `expr`, part of a parse tree, may start with.
/// A regular part is read again by `regex-syntax`, case-sensitively, so
/// only the characters it may start with are folded.
fn expr_start(expr: &fancy_regex::Expr) -> Start {
    use fancy_regex::{Expr, LookAround};
    match expr {
        Expr::Empty | Expr::Assertion(_) | Expr::ContinueFromPreviousMatchEnd => {
            Start::MaybeEmpty([0; 4])
        }
        Expr::Literal { val, casei } => match val.chars().next() {
            Some(first) => Start::Definite(class_lead_bytes(
                &ClassUnicode::new([ClassUnicodeRange::new(first, first)]),
                *casei,
            )),
            None => Start::MaybeEmpty([0; 4]),
        },
        Expr::Concat(parts) => Start::concat(parts.iter().map(expr_start)),
        Expr::Alt(alternatives) => Start::alt(alternatives.iter().map(expr_start)),
        Expr::Group(inner) => expr_start(inner),
        Expr::AtomicGroup(inner) => expr_start(inner),
        Expr::Repeat { child, lo: 0, .. } => expr_start(child).optional(),
        Expr::Repeat { child, .. } => expr_start(child),
        Expr::LookAround(inner, LookAround::LookAhead) => match expr_start(inner) {
            Start::Definite(bytes) => Start::Definite(bytes),
            Start::Any | Start::MaybeEmpty(_) => Start::MaybeEmpty([0; 4]),
        },
        Expr::LookAround(..) => Start::MaybeEmpty([0; 4]),
        Expr::Delegate { inner, casei } => match regex_syntax::parse(inner) {
            Ok(hir) => hir_start(&hir, *casei),
            Err(_) => Start::Any,
        },
        // `\K` moves where a match starts, and the rest may start anywhere.
        _ => Start::Any,
    }
}

/// Which bytes the matches of `hir` may start with, its characters matched
/// ignoring case when `casei` says.
fn hir_start(hir: &Hir, casei: bool) -> Start {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Start::MaybeEmpty([0; 4]),
        HirKind::Literal(literal) => match std::str::from_utf8(&literal.0)
            .ok()
            .and_then(|text| text.chars().next())
        {
            Some(first) => Start::Definite(class_lead_bytes(
                &ClassUnicode::new([ClassUnicodeRange::new(first, first)]),
                casei,
            )),
            None => Start::Any,
        },
        HirKind::Class(Class::Unicode(class)) => Start::Definite(class_lead_bytes(class, casei)),
        HirKind::Class(Class::Bytes(_)) => Start::Any,
        HirKind::Repetition(repetition) if repetition.min == 0 => {
            hir_start(&repetition.sub, casei).optional()
        }
        HirKind::Repetition(repetition) => hir_start(&repetition.sub, casei),
        HirKind::Capture(capture) => hir_start(&capture.sub, casei),
        HirKind::Concat(parts) => Start::concat(parts.iter().map(|part| hir_start(part, casei))),
        HirKind::Alternation(alternatives) => Start::alt(
            alternatives
                .iter()
                .map(|alternative| hir_start(alternative, casei)),
        ),
    }
}

/// The first bytes in UTF-8 of the characters in `class`, folded when
/// `casei` says: exactly for a class spanning few characters, and for a
/// larger one by adding every ASCII letter and every byte that starts a
/// character past ASCII, which all its folds are among.
fn class_lead_bytes(class: &ClassUnicode, casei: bool) -> [u64; 4] {
    let mut bytes = [0; 4];
    let mut insert = |byte: u8| bytes[usize::from(byte / 64)] |= 1 << (byte % 64);
    let span: u32 = class
        .ranges()
        .iter()
        .map(|range| u32::from(range.end()) - u32::from(range.start()) + 1)
        .sum();
    let mut folded = class.clone();
    if casei && (span > FOLD_EXACT_LIMIT || folded.try_case_fold_simple().is_err()) {
        (b'A'..=b'Z')
            .chain(b'a'..=b'z')
            .chain(NON_ASCII_LEADS)
            .for_each(&mut insert);
    }
    for range in folded.ranges() {
        let (start, end) = (u32::from(range.start()), u32::from(range.end()));
        // Leads rise with the code point within each length of encoding.
        for (low, high) in [
            (0, 0x7F),
            (0x80, 0x7FF),
            (0x800, 0xFFFF),
            (0x1_0000, 0x10_FFFF),
        ] {
            if start <= high && end >= low {
                (lead_byte(start.max(low))..=lead_byte(end.min(high))).for_each(&mut insert);
            }
        }
    }
    bytes
}

/// The first byte of the code point `code` in UTF-8.
fn lead_byte(code: u32) -> u8 {
    let lead = match code {
        0..0x80 => code,
        0x80..0x800 => 0xC0 | code >> 6,
        0x800..0x1_0000 => 0xE0 | code >> 12,
        _ => 0xF0 | code >> 18,
    };
    lead as u8
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_every_match_holds_one_of_the_needed_texts() {
        let texts = |source: &str| needed_texts(source).map(|texts| texts.join(" "));
        assert_eq!(
            texts(r"(^|\G)(\s*)(`{3,}|~{3,})\s*(?i:(css))").as_deref(),
            Some("``` ~~~"),
            "a repeated character a few times over"
        );
        assert_eq!(texts(r"\s*(?i:x)").as_deref(), Some("x X"));
        assert_eq!(texts(r"[ab]|d").as_deref(), Some("a b d"));
        assert_eq!(
            texts(r"[ab]c|d").as_deref(),
            Some("c d"),
            "a concatenation's most telling part"
        );
        assert_eq!(texts(r"\bfunction\s*\(").as_deref(), Some("function"));
        assert_eq!(texts(r"(?=;)").as_deref(), Some(";"), "a lookahead's");
        assert_eq!(
            texts(r"(?<=;)x").as_deref(),
            Some("x"),
            "not a lookbehind's"
        );
        assert_eq!(texts(r"a?\w"), None, "nothing few is needed");
        assert_eq!(texts(r"a|b?"), None, "an alternative needs nothing");
    }
}
