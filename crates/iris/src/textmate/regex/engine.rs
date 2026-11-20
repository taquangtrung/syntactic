//! The engines a compiled pattern runs on: the `regex` crate's automata,
//! `fancy-regex` backtracking, and backtracking behind a prefilter.

use std::cmp::Ordering;
use std::sync::OnceLock;
use std::sync::atomic::{self, AtomicUsize};

use regex_automata::meta;
use regex_automata::{Anchored, Input};
use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look};

use super::filter::{coarsen, loosen};
use super::syntax::{class_end, extended_mask, group_end, inline_flags, is_lookaround};
use super::translate::{Options, Translated, translate, unfolded_class};
use super::{Groups, Scratch};

// ========================================================================
// Constants
// ========================================================================

/// The most backtracking steps one search of a backtracking pattern takes
/// before it gives up and counts as not matching.
pub(super) const BACKTRACK_LIMIT: usize = 100_000;

/// The most bytes a compiled pattern's program may take.
const SIZE_LIMIT: usize = 64 << 20;

/// How many places a filtered pattern is tried at by backtracking before
/// it is built on the automata, where only one-character lookarounds make
/// it backtrack: past it, the automata's faster searches repay building
/// them.
const GUARD_AFTER: usize = 256;

// ========================================================================
// Data Structures
// ========================================================================

/// The engine running a pattern.
#[derive(Debug)]
pub(super) enum Engine {
    /// The automata the `regex` crate runs on.
    Automata(Box<Automata>),
    /// `fancy-regex`, backtracking from every position.
    Backtracking(Box<Backtracking>),
    /// `fancy-regex`, tried only where a looser pattern the `regex` crate
    /// runs says it may match.
    Filtered(Box<Filtered>),
}

/// A pattern on the `regex` crate's automata.
#[derive(Debug)]
pub(super) struct Automata {
    /// The compiled automata.
    regex: meta::Regex,
    /// Whether every match starts where a line does (`^...`), so a search
    /// tries there alone, anchored, rather than scanning the text.
    line_start: bool,
}

/// A pattern only a backtracking engine reads as Oniguruma does.
#[derive(Debug)]
pub(super) struct Backtracking {
    /// The compiled pattern.
    regex: fancy_regex::Regex,
}

/// A backtracking pattern with a prefilter: the same pattern loosened
/// (lookarounds dropped, atomic groups and possessive quantifiers made
/// ordinary, back-references matching anything) matches wherever the
/// pattern does, and the `regex` crate finds where that is fast. The
/// pattern itself then runs anchored at each such place in turn, so the
/// first it matches at is its leftmost match; or, for a pattern that
/// backtracks only for one-character lookarounds, the automata run it
/// once the first place is found.
#[derive(Debug)]
pub(super) struct Filtered {
    /// The loosened pattern.
    candidates: meta::Regex,
    /// The pattern, translated.
    pattern: Box<str>,
    /// The pattern, anchored where its search starts, compiled once the
    /// prefilter first finds a place it may match: a pattern whose loose
    /// form finds none in a text never compiles it.
    anchored: OnceLock<Option<fancy_regex::Regex>>,
    /// The pattern on the automata, if only one-character lookarounds make
    /// it backtrack, compiled once it has been tried [`GUARD_AFTER`] times:
    /// building the automata costs a few times what `anchored` does.
    guarded: OnceLock<Option<Guarded>>,
    /// How many places the prefilter has found for `anchored` to try.
    tries: AtomicUsize,
}

/// A pattern that backtracks only for a one-character lookbehind leading
/// it or a one-character lookahead ending it, at its top level, the rest
/// on the automata. The lookahead is folded in as the character it looks
/// for matched past the end (or, negated, any other or the text's end), so
/// the automata pick among alternatives as backtracking would, and is cut
/// off each match; the character before a match is checked against the
/// lookbehind.
#[derive(Debug)]
struct Guarded {
    /// The lookahead ending the pattern.
    ahead: Option<Lookaround>,
    /// The pattern between its lookarounds, the lookahead folded in.
    automata: Automata,
    /// The pattern between its lookarounds, anchored at the text's end:
    /// whether a match ending there may end without the folded lookahead
    /// matching a character. Compiled the first time it is asked.
    at_end: OnceLock<Option<meta::Regex>>,
    /// The lookbehind leading the pattern.
    behind: Option<Lookaround>,
    /// The pattern between its lookarounds, with its inline flags.
    core: Box<str>,
}

/// A lookaround on one character.
#[derive(Debug)]
struct Lookaround {
    /// The characters it looks for.
    class: ClassUnicode,
    /// Whether it asserts they are absent (`(?!x)`, `(?<!x)`).
    negated: bool,
}

// ========================================================================
// Automata Implementations
// ========================================================================

impl Automata {
    /// Searches `input` as [`Regex::find`] does.
    fn search(
        &self,
        input: &Input<'_>,
        scratch: &mut Scratch,
        groups: &mut Groups,
        all_groups: bool,
    ) -> Option<bool> {
        if !all_groups {
            let found = self.regex.search(input)?;
            groups.push(Some((found.start(), found.end())));
            return Some(false);
        }
        let captures = scratch
            .captures
            .get_or_insert_with(|| self.regex.create_captures());
        self.regex.search_captures(input, captures);
        if !captures.is_match() {
            return None;
        }
        groups.extend(
            (0..captures.group_len())
                .map(|group| captures.get_group(group).map(|span| (span.start, span.end))),
        );
        Some(true)
    }
}

// ========================================================================
// Engine Implementations
// ========================================================================

impl Engine {
    /// Searches as [`Regex::find`] does.
    pub(super) fn search(
        &self,
        haystack: &str,
        at: usize,
        scratch: &mut Scratch,
        groups: &mut Groups,
        all_groups: bool,
    ) -> Option<bool> {
        groups.clear();
        let found = match self {
            Self::Automata(automata) if automata.line_start => {
                return line_starts(haystack, at).find_map(|start| {
                    let input = Input::new(haystack).range(start..).anchored(Anchored::Yes);
                    automata.search(&input, scratch, groups, all_groups)
                });
            }
            Self::Automata(automata) => {
                let input = Input::new(haystack).range(at..);
                return automata.search(&input, scratch, groups, all_groups);
            }
            Self::Backtracking(backtracking) => {
                fancy_search(&backtracking.regex, haystack, at, groups)
            }
            Self::Filtered(filtered) => {
                if let Some(Some(guarded)) = filtered.guarded.get() {
                    return guarded.search(filtered, haystack, at, scratch, groups, all_groups);
                }
                let mut from = at;
                loop {
                    let input = Input::new(haystack).range(from..);
                    let start = filtered.candidates.search(&input)?.start();
                    // A pattern tried often enough runs on the automata from
                    // here: no match starts before the first place found.
                    let tries = filtered.tries.fetch_add(1, atomic::Ordering::Relaxed);
                    if tries >= GUARD_AFTER
                        && let Some(guarded) =
                            filtered.guarded.get_or_init(|| guarded(&filtered.pattern))
                    {
                        return guarded
                            .search(filtered, haystack, start, scratch, groups, all_groups);
                    }
                    if fancy_search(filtered.anchored()?, haystack, start, groups) {
                        break true;
                    }
                    from = start + haystack[start..].chars().next()?.len_utf8();
                }
            }
        };
        found.then_some(true)
    }
}

// ========================================================================
// Filtered Implementations
// ========================================================================

impl Filtered {
    /// The pattern anchored where its search starts, compiled the first
    /// time; `None` when it does not compile.
    fn anchored(&self) -> Option<&fancy_regex::Regex> {
        self.anchored
            .get_or_init(|| fancy(&format!(r"\G(?:{})", self.pattern)).ok())
            .as_ref()
    }
}

// ========================================================================
// Guarded Implementations
// ========================================================================

impl Guarded {
    /// Searches as [`Regex::find`] does, for the pattern `filtered` runs,
    /// whose anchored form decides a match whose end is unsure.
    fn search(
        &self,
        filtered: &Filtered,
        haystack: &str,
        at: usize,
        scratch: &mut Scratch,
        groups: &mut Groups,
        all_groups: bool,
    ) -> Option<bool> {
        let mut from = at;
        loop {
            groups.clear();
            let input = Input::new(haystack).range(from..);
            let complete = self.automata.search(&input, scratch, groups, all_groups)?;
            let (start, end) = groups[0]?;
            let before = haystack[..start].chars().next_back();
            if self
                .behind
                .as_ref()
                .is_some_and(|behind| !behind.holds(before))
            {
                from = start + haystack[start..].chars().next()?.len_utf8();
                continue;
            }
            let Some(ahead) = &self.ahead else {
                return Some(complete);
            };
            let last = haystack[start..end].chars().next_back();
            let ends_without = match (ahead.negated, last) {
                // A lookahead for a character always matched one.
                (false, _) => false,
                (true, _) if end < haystack.len() => false,
                (true, None) => true,
                (true, Some(last)) if ahead.contains(last) => true,
                // At the text's end, either the pattern ends there or the
                // folded lookahead took its last character.
                (true, Some(_)) => match self.ends_at_end(haystack, start) {
                    Some(false) => false,
                    _ => {
                        groups.clear();
                        let exact = filtered.anchored()?;
                        return fancy_search(exact, haystack, start, groups).then_some(true);
                    }
                },
            };
            let core_end = match ends_without {
                true => end,
                false => end - last?.len_utf8(),
            };
            groups[0] = Some((start, core_end));
            return Some(complete);
        }
    }

    /// Whether the pattern between its lookarounds matches from `start` to
    /// the end of `haystack`; `None` when that cannot be compiled.
    fn ends_at_end(&self, haystack: &str, start: usize) -> Option<bool> {
        let at_end = self.at_end.get_or_init(|| {
            meta::Regex::builder()
                .configure(meta::Config::new().nfa_size_limit(Some(SIZE_LIMIT)))
                .build(&format!(r"{}\z", self.core))
                .ok()
        });
        let input = Input::new(haystack).range(start..).anchored(Anchored::Yes);
        Some(at_end.as_ref()?.is_match(input))
    }
}

// ========================================================================
// Lookaround Implementations
// ========================================================================

impl Lookaround {
    /// Whether it holds where the character looked at is `seen`: `None` at
    /// the text's edge, where no character is.
    fn holds(&self, seen: Option<char>) -> bool {
        seen.is_some_and(|seen| self.contains(seen)) != self.negated
    }

    /// Whether `c` is among the characters it looks for.
    fn contains(&self, c: char) -> bool {
        self.class
            .ranges()
            .binary_search_by(|range| match (range.end() < c, range.start() > c) {
                (true, _) => Ordering::Less,
                (_, true) => Ordering::Greater,
                _ => Ordering::Equal,
            })
            .is_ok()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `source` translated and compiled, with its translation; with
/// `strict_caret` its `^` never matches at the end of a text.
pub(super) fn compile_translated(
    source: &str,
    allow_a: bool,
    allow_g: bool,
    ascii: bool,
    strict_caret: bool,
) -> Result<(Engine, Translated), String> {
    let options = Options {
        allow_a,
        ascii,
        allow_g,
        escape_brackets: false,
        strict_caret,
    };
    let first = translate(source, options);
    match compile(&first) {
        Ok(engine) => Ok((engine, first)),
        Err(error) => {
            // Oniguruma reads a `[` inside a class that opens no class as
            // itself; Rust needs it escaped.
            let escaped = translate(
                source,
                Options {
                    escape_brackets: true,
                    ..options
                },
            );
            compile(&escaped)
                .map(|engine| (engine, escaped))
                .map_err(|_| error)
        }
    }
}

/// `translated` compiled by the engine that reads it as Oniguruma does.
fn compile(translated: &Translated) -> Result<Engine, String> {
    let hir = (!translated.backtracking)
        .then(|| regex_syntax::parse(&translated.pattern).ok())
        .flatten();
    if let Some(hir) = hir
        && let Some(regex) = automata(&hir)
    {
        let line_start = starts_at_line_start(&hir);
        return Ok(Engine::Automata(Box::new(Automata { regex, line_start })));
    }
    let filtered = loosen(&translated.pattern).and_then(|loose| {
        let hir = regex_syntax::parse(&coarsen(&loose)).ok()?;
        let candidates = meta::Builder::new()
            .configure(
                meta::Config::new()
                    .nfa_size_limit(Some(SIZE_LIMIT))
                    .dfa(false)
                    .auto_prefilter(false),
            )
            .build_from_hir(&start_only(&hir))
            .ok()
            // One that matches anywhere would only add work.
            .filter(|candidates| !candidates.is_match(""))?;
        Some(Filtered {
            candidates,
            pattern: translated.pattern.as_str().into(),
            anchored: OnceLock::new(),
            guarded: OnceLock::new(),
            tries: AtomicUsize::new(0),
        })
    });
    Ok(match filtered {
        Some(filtered) => Engine::Filtered(Box::new(filtered)),
        None => Engine::Backtracking(Box::new(Backtracking {
            regex: fancy(&translated.pattern)?,
        })),
    })
}

/// `hir` on the automata, as plain patterns run.
fn automata(hir: &Hir) -> Option<meta::Regex> {
    meta::Builder::new()
        .configure(
            meta::Config::new()
                .nfa_size_limit(Some(SIZE_LIMIT))
                .onepass(false)
                .dfa(false)
                .auto_prefilter(false),
        )
        .build_from_hir(hir)
        .ok()
}

/// `pattern`, translated, as a [`Guarded`] pattern, if it backtracks only
/// for a one-character lookbehind leading it or a one-character lookahead
/// ending it, at its top level, after its inline flags.
fn guarded(pattern: &str) -> Option<Guarded> {
    let chars: Vec<char> = pattern.chars().collect();
    let extended = extended_mask(&chars);
    let skip_space = |mut at: usize| {
        while at < chars.len() && extended[at] && chars[at].is_whitespace() {
            at += 1;
        }
        at
    };
    let mut at = 0;
    while let Some((end, _, false)) = inline_flags(&chars, at, 'x') {
        at = skip_space(end);
    }
    let flags: String = chars[..at].iter().collect();
    let lookaround_at = |at: usize, behind: bool| {
        (is_lookaround(&chars, at) && (chars[at + 2] == '<') == behind).then(|| {
            let end = group_end(&chars, at);
            let open = if behind { at + 4 } else { at + 3 };
            let inner: String = chars[open..end - 1].iter().collect();
            (end, lookaround(&flags, &inner, chars[open - 1] == '!'))
        })
    };
    let (behind, core_start) = match lookaround_at(at, true) {
        Some((end, behind)) => (Some(behind?), skip_space(end)),
        None => (None, at),
    };
    // The start of the last item at the top level; one that alternates
    // there puts the lookarounds on its first and last alternatives alone.
    let mut last = None;
    let mut i = core_start;
    while i < chars.len() {
        let end = match chars[i] {
            '|' | ')' => return None,
            '\\' => i + 2,
            '[' => class_end(&chars, i),
            '(' => group_end(&chars, i),
            _ => i + 1,
        };
        last = Some(i);
        i = skip_space(end);
    }
    let (ahead, core_end) = match last.and_then(|last| Some((last, lookaround_at(last, false)?))) {
        Some((last, (_, ahead))) => (Some(ahead?), last),
        None => (None, chars.len()),
    };
    if behind.is_none() && ahead.is_none() {
        return None;
    }
    let core = format!(
        "{flags}(?:{})",
        chars[core_start..core_end].iter().collect::<String>()
    );
    let folded = match &ahead {
        None => core.clone(),
        Some(Lookaround {
            class,
            negated: false,
        }) => format!("{core}{}", unfolded_class(class, false)),
        Some(Lookaround {
            class,
            negated: true,
        }) => {
            format!(r"{core}(?:{}|\z)", unfolded_class(class, true))
        }
    };
    let regex = automata(&regex_syntax::parse(&folded).ok()?)?;
    Some(Guarded {
        ahead,
        automata: Automata {
            regex,
            line_start: false,
        },
        at_end: OnceLock::new(),
        behind,
        core: core.into(),
    })
}

/// The lookaround on `inner` read with the inline flags `flags`, if it
/// looks at one character.
fn lookaround(flags: &str, inner: &str, negated: bool) -> Option<Lookaround> {
    let hir = regex_syntax::parse(&format!("{flags}(?:{inner})")).ok()?;
    let class = match hir.kind() {
        HirKind::Class(Class::Unicode(class)) => class.clone(),
        HirKind::Literal(literal) => {
            let mut chars = std::str::from_utf8(&literal.0).ok()?.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            ClassUnicode::new([ClassUnicodeRange::new(c, c)])
        }
        _ => return None,
    };
    Some(Lookaround { class, negated })
}

/// `hir` cut to what decides where its matches start, for a filter that
/// finds only that: a concatenation's trailing parts that may match nothing
/// and assert nothing match wherever they follow, so they are dropped, and
/// a search ends as soon as the start is known instead of running on.
fn start_only(hir: &Hir) -> Hir {
    let matches_anywhere = |part: &Hir| {
        part.properties().minimum_len() == Some(0) && part.properties().look_set().is_empty()
    };
    match hir.kind() {
        HirKind::Capture(capture) => start_only(&capture.sub),
        HirKind::Concat(parts) => {
            let kept = parts.len()
                - parts
                    .iter()
                    .rev()
                    .take_while(|part| matches_anywhere(part))
                    .count();
            let mut parts = parts[..kept].to_vec();
            if let Some(last) = parts.pop() {
                parts.push(start_only(&last));
            }
            Hir::concat(parts)
        }
        _ => hir.clone(),
    }
}

/// Whether every match of `hir` starts where a line does: after `^` or
/// `\A`, past only what matches nothing, every alternative so. An
/// alternative starting with [`NEVER`](super::translate::NEVER), which no text holds, matches
/// nowhere, so it counts.
fn starts_at_line_start(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Look(look) => matches!(look, Look::Start | Look::StartLF | Look::StartCRLF),
        HirKind::Literal(literal) => literal.0.starts_with("\u{FFFF}".as_bytes()),
        HirKind::Capture(capture) => starts_at_line_start(&capture.sub),
        HirKind::Repetition(repetition) => {
            repetition.min >= 1 && starts_at_line_start(&repetition.sub)
        }
        HirKind::Concat(parts) => {
            for part in parts {
                if starts_at_line_start(part) {
                    return true;
                }
                if part.properties().maximum_len() != Some(0) {
                    return false;
                }
            }
            false
        }
        HirKind::Alternation(alternatives) => alternatives.iter().all(starts_at_line_start),
        HirKind::Empty | HirKind::Class(_) => false,
    }
}

/// The places in `haystack`, from `at` on, where a line starts: its start,
/// and just past each newline.
fn line_starts(haystack: &str, at: usize) -> impl Iterator<Item = usize> + '_ {
    let bytes = haystack.as_bytes();
    (at..=bytes.len()).filter(move |&place| place == 0 || bytes[place - 1] == b'\n')
}

/// Searches `haystack` with `regex` from `at` into `groups`; a search that
/// gives up counts as not finding a match.
pub(super) fn fancy_search(
    regex: &fancy_regex::Regex,
    haystack: &str,
    at: usize,
    groups: &mut Groups,
) -> bool {
    match regex.captures_from_pos(haystack, at) {
        Ok(Some(captures)) => {
            groups.extend(
                captures
                    .iter()
                    .map(|group| group.map(|m| (m.start(), m.end()))),
            );
            true
        }
        Ok(None) | Err(_) => false,
    }
}

/// `pattern` compiled by `fancy-regex`, its backtracking bounded.
pub(super) fn fancy(pattern: &str) -> Result<fancy_regex::Regex, String> {
    fancy_regex::RegexBuilder::new(pattern)
        .backtrack_limit(BACKTRACK_LIMIT)
        .delegate_size_limit(SIZE_LIMIT)
        .build()
        .map_err(|error| error.to_string())
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::Translated;
    use super::*;

    #[test]
    fn test_plain_patterns_run_on_automata() {
        let engine = |source| {
            Translated::new(source, true, true)
                .expect("compiles")
                .engine
        };
        assert!(matches!(*engine(r"\b(fn|let)\b"), Engine::Automata(_)));
        assert!(matches!(*engine(r"(?<=x)a"), Engine::Filtered(_)));
        // `\G` is tried at the start alone; past it, the rest is automata.
        assert!(matches!(*engine(r"(^|\G)x"), Engine::Automata(_)));
    }

    #[test]
    fn test_a_filter_for_starts_drops_what_matches_anywhere_after() {
        let cut =
            |pattern: &str| start_only(&regex_syntax::parse(pattern).expect("parses")).to_string();
        let same = |pattern: &str| regex_syntax::parse(pattern).expect("parses").to_string();
        assert_eq!(cut(r"(`+)((?:[^`]|`)*)(?s:.*?)"), same(r"`+"));
        assert_eq!(cut(r"a(b\s*)"), same(r"ab"), "into the last part");
        assert_eq!(cut(r"a\s*$"), same(r"a\s*$"), "an assertion still decides");
        assert_eq!(cut(r"a|b*"), same(r"a|b*"), "not an alternation");
    }

    #[test]
    fn test_guarded_patterns_match_as_backtracking_does() {
        let options = Options {
            allow_a: true,
            ascii: false,
            allow_g: false,
            escape_brackets: false,
            strict_caret: false,
        };
        let patterns = [
            r"(?<![\w-])(?:ab|a)(?![\w-])",
            // The automata must keep backtracking's order of alternatives.
            r"(?:ab|a)(?!b)",
            r"(?:ab|a)(?=b)",
            r"(?:a|ab)(?=c)",
            r"(?<=\.)\w+",
            r"(?<!\.)\b(\w)\w*",
            r"(?i)(?<![\w-])(?:color|colour)(?![\w-])",
            // At the text's end, the pattern may take the last character
            // the folded lookahead could.
            r"(a)(\s*)(?!x)",
            r"(?:a\n|a)(?!x)",
            r"x(?=\n)",
            r"(?x) (?<!\w) foo \s* (?!\w)",
        ];
        let texts = [
            "ab",
            "abb",
            "abc",
            "a",
            "-ab-",
            "x.ab cd",
            "Color: colour-x",
            "a\n",
            "aa\n",
            "foo  \n",
            "afoo foo\n",
            "é.ab",
            "ab\n",
            "x\n",
        ];
        for source in patterns {
            let regex = Translated::new(source, true, false).expect("compiles");
            let Engine::Filtered(filtered) = &*regex.engine else {
                panic!("{source} filtered");
            };
            let exact = fancy(&translate(source, options).pattern).expect("compiles");
            // Backtracking at first, then on the automata.
            for on_automata in [false, true] {
                if on_automata {
                    let built = filtered.guarded.get_or_init(|| guarded(&filtered.pattern));
                    assert!(built.is_some(), "{source} on the automata");
                }
                for text in texts {
                    for at in (0..=text.len()).filter(|&at| text.is_char_boundary(at)) {
                        let mut groups = Groups::new();
                        regex.search(text, at, &mut Scratch::default(), &mut groups);
                        let mut expected = Groups::new();
                        fancy_search(&exact, text, at, &mut expected);
                        assert_eq!(groups, expected, "{source} on {text:?} from {at}");
                    }
                }
            }
        }
        for source in [r"(?<=xy)a", r"(?<=x)a|b"] {
            assert!(
                guarded(&translate(source, options).pattern).is_none(),
                "{source}"
            );
        }
    }

    #[test]
    fn test_a_filtered_pattern_finds_the_leftmost_match() {
        // Candidates `fn` at 0 and 5; only the one after `x ` matches.
        let regex = Translated::new(r"(?<=x )fn\b", true, false).expect("compiles");
        assert!(matches!(*regex.engine, Engine::Filtered(_)));
        let mut groups = Groups::new();
        assert!(regex.search("fn x fn", 0, &mut Scratch::default(), &mut groups));
        assert_eq!(groups[0], Some((5, 7)));
    }
}
