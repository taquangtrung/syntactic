//! Grammar patterns, written in Oniguruma's dialect, translated to Rust's
//! and compiled. A pattern the `regex` crate can run is compiled with it,
//! on linear-time automata, and searched without allocating; the rest
//! (lookaround, back-references, possessive quantifiers, `\G`) go to
//! `fancy-regex`, whose backtracking is bounded so a runaway pattern costs
//! a missed match, never a stalled host.
//!
//! The translation keeps Oniguruma's meaning where the two dialects read
//! the same text differently: `$` and `^` are line anchors, `(?m)` makes
//! `.` match newlines, POSIX classes are Unicode, `\<` is a literal `<`,
//! and a quantifier followed by `+` is possessive. `\A` and `\G` are kept
//! or made unmatchable as the search allows, as VS Code does.

mod captures;
mod engine;
mod filter;
#[cfg(feature = "ferrex")]
mod native;
mod prefilter;
mod syntax;
mod translate;

use std::sync::{Arc, OnceLock};

use regex_automata::util::captures::Captures;

use self::captures::expand_subroutines;
use self::engine::{Engine, compile_translated, fancy, fancy_search};
#[cfg(feature = "ferrex")]
use self::native::{Native, NativeScratch};
use self::translate::{Options, translate};

pub(crate) use self::captures::prune_captures;
pub(crate) use self::prefilter::{analyze, needed_texts, start_bytes};
pub(crate) use self::syntax::{anchors, escape, is_unicode_sensitive};

// ========================================================================
// Data Structures
// ========================================================================

/// A compiled pattern.
#[derive(Debug)]
pub(crate) enum Regex {
    /// Run on ferrex, as written, with the `ferrex` feature.
    #[cfg(feature = "ferrex")]
    Native(Native),
    /// Translated to Rust's dialect and run on the automata or fancy-regex.
    Translated(Translated),
}

/// A pattern translated to Rust's dialect, run on the automata or
/// fancy-regex.
#[derive(Debug)]
pub(crate) struct Translated {
    /// The engine that runs it: for a pattern whose `\G` may match, the
    /// pattern with `\G` never matching, for matches after the start, shared
    /// with the variant searched where `\G` never matches.
    engine: Arc<Engine>,
    /// For a pattern whose `\G` may match, the pattern anchored where the
    /// search starts, the only place `\G` holds: tried first, it finds any
    /// match starting there, and a match starting later cannot use `\G`.
    at_start: Option<fancy_regex::Regex>,
    /// Whether `\A` may match.
    allow_a: bool,
    /// Whether it searches only texts all ASCII.
    ascii: bool,
    /// For a pattern holding `^`, how to compile it with `^` never matching
    /// at the end of a text: in Rust's dialect `^` also matches after a
    /// text's final newline, where Oniguruma's does not.
    caret: Option<Caret>,
}

/// What a pattern holding `^` needs to search as Oniguruma does at the end
/// of a text.
#[derive(Debug)]
struct Caret {
    /// The pattern as written, with its subroutine calls expanded.
    source: Box<str>,
    /// Whether `\A` may match.
    allow_a: bool,
    /// Whether `\G` may match.
    allow_g: bool,
    /// Whether it searches only texts all ASCII.
    ascii: bool,
    /// The pattern with `^` unable to match at the end, compiled the first
    /// time a match lands there.
    strict: OnceLock<Option<Engine>>,
}

/// Reusable search state for one [`Regex`], so a search allocates nothing.
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    /// The automata's capture slots, made on the first search.
    captures: Option<Captures>,
    /// ferrex's search state, made on the first search.
    #[cfg(feature = "ferrex")]
    native: Option<NativeScratch>,
}

/// Where a match's groups are, by group number: `None` for a group that
/// took part in no match.
pub(crate) type Groups = Vec<Option<(usize, usize)>>;

// ========================================================================
// Regex Implementations
// ========================================================================

impl Regex {
    /// `source` compiled as [`Translated::new`] compiles it.
    #[cfg(test)]
    pub(crate) fn new(source: &str, allow_a: bool, allow_g: bool) -> Result<Self, String> {
        Translated::new(source, allow_a, allow_g).map(Self::Translated)
    }

    /// `source` compiled with `\G` never matching, for texts all ASCII
    /// when `ascii` says: on ferrex when the `ferrex` feature is on and it
    /// reads the pattern, translated otherwise.
    pub(crate) fn without_g(source: &str, allow_a: bool, ascii: bool) -> Result<Self, String> {
        #[cfg(feature = "ferrex")]
        if let Some(native) = Native::new(source, allow_a) {
            return Ok(Self::Native(native));
        }
        Translated::without_g(source, allow_a, ascii).map(Self::Translated)
    }

    /// The pattern `source`, already compiled as `self` with `\G` never
    /// matching, compiled with `\G` matching where a search starts.
    pub(crate) fn with_g(&self, source: &str) -> Result<Self, String> {
        match self {
            #[cfg(feature = "ferrex")]
            Self::Native(native) => Ok(Self::Native(native.with_g())),
            Self::Translated(translated) => translated.with_g(source).map(Self::Translated),
        }
    }

    /// For a pattern whose `\G` may match, whether it matches at `at`, where
    /// its search starts, writing the match's groups to `groups`.
    pub(crate) fn match_at_start(&self, haystack: &str, at: usize, groups: &mut Groups) -> bool {
        match self {
            #[cfg(feature = "ferrex")]
            Self::Native(native) => native.match_at_start(haystack, at, groups),
            Self::Translated(translated) => translated.match_at_start(haystack, at, groups),
        }
    }

    /// Searches `haystack` for the leftmost match at or after `at`, writing
    /// its groups to `groups`; whether it found one.
    #[cfg(test)]
    pub(crate) fn search(
        &self,
        haystack: &str,
        at: usize,
        scratch: &mut Scratch,
        groups: &mut Groups,
    ) -> bool {
        self.find(haystack, at, scratch, groups, true).is_some()
    }

    /// Searches as [`Translated::find`] does: `None` when nothing matches,
    /// else whether every group was written.
    pub(crate) fn find(
        &self,
        haystack: &str,
        at: usize,
        scratch: &mut Scratch,
        groups: &mut Groups,
        all_groups: bool,
    ) -> Option<bool> {
        match self {
            #[cfg(feature = "ferrex")]
            Self::Native(native) => native.find(haystack, at, &mut scratch.native, groups),
            Self::Translated(translated) => {
                translated.find(haystack, at, scratch, groups, all_groups)
            }
        }
    }
}

// ========================================================================
// Translated Implementations
// ========================================================================

impl Translated {
    /// `source` compiled, its `\A` matching only where `allow_a` says and
    /// its `\G` only where `allow_g` does; the reason when no engine reads
    /// it.
    #[cfg(test)]
    pub(crate) fn new(source: &str, allow_a: bool, allow_g: bool) -> Result<Self, String> {
        let base = Self::without_g(source, allow_a, false)?;
        match allow_g && anchors(source).1 {
            true => base.with_g(source),
            false => Ok(base),
        }
    }

    /// `source` compiled with `\G` never matching, for texts all ASCII
    /// when `ascii` says.
    pub(crate) fn without_g(source: &str, allow_a: bool, ascii: bool) -> Result<Self, String> {
        let expanded = expand_subroutines(source);
        let source = expanded.as_deref().unwrap_or(source);
        let (engine, translated) = compile_translated(source, allow_a, false, ascii, false)?;
        let caret = translated.caret.then(|| Caret {
            source: source.into(),
            allow_a,
            allow_g: false,
            ascii,
            strict: OnceLock::new(),
        });
        Ok(Self {
            engine: Arc::new(engine),
            at_start: None,
            allow_a,
            ascii,
            caret,
        })
    }

    /// The pattern `source`, already compiled as `self` with `\G` never
    /// matching, compiled with `\G` matching where a search starts: `self`'s
    /// engine serves for matches after the start, and only the anchored try
    /// at the start is compiled anew.
    pub(crate) fn with_g(&self, source: &str) -> Result<Self, String> {
        let expanded = expand_subroutines(source);
        let source = expanded.as_deref().unwrap_or(source);
        let options = Options {
            allow_a: self.allow_a,
            ascii: self.ascii,
            allow_g: true,
            escape_brackets: false,
            strict_caret: false,
        };
        let translated = translate(source, options);
        let caret = self.caret.as_ref().map(|caret| Caret {
            source: caret.source.clone(),
            allow_a: caret.allow_a,
            allow_g: true,
            ascii: caret.ascii,
            strict: OnceLock::new(),
        });
        Ok(Self {
            engine: self.engine.clone(),
            at_start: Some(fancy(&format!(r"\G(?:{})", translated.pattern))?),
            allow_a: self.allow_a,
            ascii: self.ascii,
            caret,
        })
    }

    /// For a pattern whose `\G` may match, whether it matches at `at`, where
    /// its search starts, writing the match's groups to `groups`: the only
    /// part of its search that depends on where the search starts.
    pub(crate) fn match_at_start(&self, haystack: &str, at: usize, groups: &mut Groups) -> bool {
        groups.clear();
        self.at_start
            .as_ref()
            .is_some_and(|at_start| fancy_search(at_start, haystack, at, groups))
    }

    /// Searches `haystack` for the leftmost match at or after `at`, writing
    /// its groups to `groups`; whether it found one. A search that gives up
    /// counts as not finding one.
    #[cfg(test)]
    pub(crate) fn search(
        &self,
        haystack: &str,
        at: usize,
        scratch: &mut Scratch,
        groups: &mut Groups,
    ) -> bool {
        self.find(haystack, at, scratch, groups, true).is_some()
    }

    /// Searches as [`search`](Self::search) does, but with `all_groups`
    /// false may write only the match's own span, as its first group, when
    /// that is cheaper: the automata find where a match is far faster than
    /// they resolve its groups. `None` when nothing matches, else whether
    /// every group was written.
    pub(crate) fn find(
        &self,
        haystack: &str,
        at: usize,
        scratch: &mut Scratch,
        groups: &mut Groups,
        all_groups: bool,
    ) -> Option<bool> {
        groups.clear();
        let complete = match &self.at_start {
            // The anchored try decides every match at the start, those
            // `\G` forbids there included (`(?!\G)`); the rest start after.
            Some(at_start) if fancy_search(at_start, haystack, at, groups) => true,
            Some(_) => {
                let next = at + haystack[at..].chars().next()?.len_utf8();
                self.engine
                    .search(haystack, next, scratch, groups, all_groups)?
            }
            None => self
                .engine
                .search(haystack, at, scratch, groups, all_groups)?,
        };
        let Some(caret) = &self.caret else {
            return Some(complete);
        };
        let at_end = groups[0].is_some_and(|(start, _)| start == haystack.len());
        if !at_end || !haystack.ends_with('\n') {
            return Some(complete);
        }
        // A match at the very end may lean on `^` there: search again with
        // `^` held to Oniguruma's meaning.
        let strict = caret.strict.get_or_init(|| {
            compile_translated(
                &caret.source,
                caret.allow_a,
                caret.allow_g,
                caret.ascii,
                true,
            )
            .ok()
            .map(|(engine, _)| engine)
        });
        strict
            .as_ref()?
            .search(haystack, at, &mut Scratch::default(), groups, true)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn find(source: &str, haystack: &str, at: usize) -> Option<(usize, usize)> {
        let regex = Regex::new(source, true, true).expect("compiles");
        let mut groups = Groups::new();
        regex
            .search(haystack, at, &mut Scratch::default(), &mut groups)
            .then(|| groups[0].expect("a match"))
    }

    #[test]
    fn test_anchors_and_lines_read_as_in_oniguruma() {
        assert_eq!(find(r"a$", "ba\nc", 0), Some((1, 2)), "$ ends a line");
        assert_eq!(find(r"^c", "ba\nc", 0), Some((3, 4)), "^ starts one");
        assert_eq!(
            find(r"\Ga", "xa", 1),
            Some((1, 2)),
            r"\G is where the search starts"
        );
        assert_eq!(find(r"\Ga", "xa", 0), None);
        assert_eq!(
            find(r"(?m)a.b", "a\nb", 0),
            Some((0, 3)),
            "(?m) lets . match a newline"
        );
    }

    #[test]
    fn test_onig_only_syntax_reads_as_onig_does() {
        assert_eq!(find(r"\<", "a<b", 0), Some((1, 2)), r"\< is a literal");
        assert_eq!(find(r"a*+a", "aaa", 0), None, "possessive");
        assert_eq!(
            find(r"[[:alpha:]]+", "éa1", 0),
            Some((0, 3)),
            "POSIX classes are Unicode"
        );
        assert_eq!(find(r"\h+", "zfF9g", 0), Some((1, 4)));
        assert_eq!(find(r"a{,2}b", "aab", 0), Some((0, 3)));
        assert_eq!(
            find(r"a{b", "a{b", 0),
            Some((0, 3)),
            "a brace that is no repetition"
        );
        assert_eq!(find(r"[[]", "x[", 0), Some((1, 2)), "a bracket in a class");
        assert_eq!(find(r"(?x) a # a comment [", "a", 0), Some((0, 1)));
        assert_eq!(
            find(r"(?x) a [ ] b", "a b", 0),
            Some((0, 3)),
            "a space in a class"
        );
        assert_eq!(find(r"a(?#note)b", "ab", 0), Some((0, 2)));
        assert_eq!(
            find(r"[\x{41 42}]+", "xBA", 0),
            Some((1, 3)),
            "a code point list"
        );
        assert_eq!(
            find(r"[^\p{Cntrl}\p{Surrogate}]+", "\u{7}ab", 0),
            Some((1, 3))
        );
        assert_eq!(find(r"\P{Alpha}", "ab1", 0), Some((2, 3)));
        assert_eq!(
            find(r"\Verb", "aVerb", 0),
            Some((1, 5)),
            "a meaningless escape"
        );
        assert_eq!(find(r"[\d\p]+", "xp1", 0), Some((1, 3)), "a bare \\p");
    }

    #[test]
    fn test_a_caret_never_matches_past_the_final_newline() {
        assert_eq!(find(r"^$", "last\n", 0), None);
        assert_eq!(find(r"^$", "\n", 0), Some((0, 0)), "an empty line");
        assert_eq!(find(r"^a", "b\na\n", 0), Some((2, 3)));
        assert_eq!(
            find(r"(^|\G)x?", "ab\n", 3),
            Some((3, 3)),
            r"\G may match there"
        );
    }

    #[test]
    fn test_a_pattern_forbidding_g_matches_only_past_the_start() {
        assert_eq!(find(r"(?!\G)", "ab", 0), Some((1, 1)));
        assert_eq!(find(r"\Ga|b", "ab", 0), Some((0, 1)));
        assert_eq!(
            find(r"\Ga|b", "xab", 0),
            Some((2, 3)),
            r"\G holds only at the start"
        );
    }

    #[test]
    fn test_unallowed_anchors_never_match() {
        let regex = Regex::new(r"\Ga|\Ab", false, false).expect("compiles");
        let mut groups = Groups::new();
        assert!(!regex.search("ab", 0, &mut Scratch::default(), &mut groups));
    }

    #[test]
    fn test_recursive_groups_match_nesting_a_few_levels_deep() {
        let types = r"(?<t>map<\g<t>,\g<t>>|list<\g<t>>|int)";
        assert_eq!(find(types, "map<int,list<int>>", 0), Some((0, 18)));
        assert_eq!(find(types, "list<list<list<int>>>", 0), Some((0, 21)));
        let regex = Regex::new(types, true, true).expect("compiles");
        let mut groups = Groups::new();
        regex.search("list<int>", 0, &mut Scratch::default(), &mut groups);
        assert_eq!(groups.len(), 2, "copies of the group capture nothing");
    }

    #[test]
    fn test_a_call_to_no_group_matches_nothing() {
        assert_eq!(find(r"a\g<none>|b", "ab", 0), Some((1, 2)));
    }

    #[test]
    fn test_escaped_text_matches_itself() {
        let text = "a.b*(c) [d]";
        assert_eq!(find(&escape(text), text, 0), Some((0, text.len())));
    }
}
