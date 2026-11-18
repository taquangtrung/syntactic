//! Finding the earliest match among a region's candidates at a position,
//! fast. A line holds many tokens and a region many candidates, so most
//! searches would find a match already found, or none again. Each
//! candidate's last search on a text is kept and answers again until the
//! position passes the match it found, or for good when it found none. A
//! candidate is not searched on a text holding none of the texts every one
//! of its matches needs, and one whose matches start only with certain
//! bytes is tried only where the text holds them (a [`Walk`]). Only the
//! winning match's groups are resolved.

use std::sync::Arc;

use memchr::{memchr, memchr2, memchr3};
use rustc_hash::FxHashMap as HashMap;

use super::grammar::{Grammar, Pattern, PatternId, RuleId, Target, VARIANTS, Walk};
use super::regex::{Groups, Scratch};
use super::scope::Scopes;

// ========================================================================
// Constants
// ========================================================================

/// The most resolved `end` patterns kept compiled at once.
const MAX_RESOLVED_PATTERNS: usize = 512;

/// The most scope stacks whose injections are remembered at once.
const MAX_INJECTION_STACKS: usize = 4096;

/// The variant bit of a pattern compiled with `\G` matching.
const G_VARIANT: usize = 1;

/// The variant bit of a pattern compiled with `\A` matching.
const A_VARIANT: usize = 2;

/// The variant bit of a pattern compiled for texts all ASCII.
const ASCII_VARIANT: usize = 4;

// ========================================================================
// Data Structures
// ========================================================================

/// Where the anchors whose meaning depends on the search may match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Anchors {
    /// Whether `\A` may: on a text's first line, before tokenizing has
    /// moved past its start.
    pub a: bool,
    /// Whether `\G` may: the search starts at the anchor position.
    pub g: bool,
}

/// A set of bytes, as 256 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ByteSet([u64; 4]);

/// How a walk finds the next byte where an entry may start.
#[derive(Clone, Copy, Debug)]
enum ByteFinder {
    /// One byte, found with `memchr`.
    One(u8),
    /// Two bytes, found with `memchr2`.
    Two(u8, u8),
    /// Three bytes, found with `memchr3`.
    Three(u8, u8, u8),
    /// More, looked up byte by byte.
    Table(ByteSet),
}

/// A text searched: a line with its line feed, or the part of one a
/// capture tokenizes again. Each is numbered, so a search kept is reused
/// only on the text it was made on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Text<'t> {
    /// The text itself.
    pub content: &'t str,
    /// Its number.
    generation: u64,
    /// The bytes it holds.
    bytes: ByteSet,
}

/// One search: a text, where in it, and where its anchors may match.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Query<'t> {
    /// The text searched.
    pub text: Text<'t>,
    /// Where the search starts.
    pub at: usize,
    /// Where `\A` and `\G` may match.
    pub anchors: Anchors,
}

/// The searches kept between the positions of a line, and what is worked
/// out about the grammar's scope stacks.
#[derive(Debug)]
pub(crate) struct Scanner {
    /// The last search of each pattern variant, by pattern and variant.
    searches: Vec<Search>,
    /// `end` patterns resolved from `begin` matches, compiled, by source.
    resolved: HashMap<Arc<str>, Resolved>,
    /// For each pattern, whether the text last checked holds one of the
    /// texts its matches need.
    needs: Vec<Checked>,
    /// Which injections apply in each scope stack seen, by the stack's
    /// identity; the stack is kept so its identity is not reused.
    injecting: HashMap<usize, (Scopes, Arc<[usize]>)>,
    /// The number of the last text made.
    generation: u64,
}

/// The last search of one pattern variant.
#[derive(Debug, Default)]
struct Search {
    /// Which text it searched.
    generation: u64,
    /// Where it searched from.
    from: usize,
    /// Whether it found a match.
    found: bool,
    /// The match's groups: maybe only its span, as the first.
    groups: Groups,
    /// Whether `groups` holds every group, not only the span.
    complete: bool,
    /// The regex engine's reusable state.
    scratch: Scratch,
}

/// An `end` pattern resolved from a `begin` match, with its searches.
#[derive(Debug)]
struct Resolved {
    /// The resolved pattern.
    pattern: Pattern,
    /// The last search of each of its variants.
    searches: [Search; VARIANTS],
}

/// Whether a text holds what a pattern's matches need.
#[derive(Clone, Copy, Debug)]
struct Checked {
    /// The text checked.
    generation: u64,
    /// Whether it holds one of the needed texts.
    holds: bool,
}

/// Which search a candidate is.
#[derive(Clone, Copy)]
enum Key<'a> {
    /// A pattern of the grammar.
    Pattern(PatternId),
    /// An `end` resolved from a `begin` match.
    Resolved(&'a Arc<str>),
}

/// The earliest match found among the candidates searched the usual way.
struct Best<'a> {
    /// Where it starts.
    start: usize,
    /// Which candidate it is.
    index: usize,
    /// Its search.
    key: Key<'a>,
    /// The variant searched.
    variant: usize,
    /// What it means.
    target: Target,
}

// ========================================================================
// ByteSet Implementations
// ========================================================================

impl ByteSet {
    /// The bytes `text` holds.
    fn of(text: &str) -> Self {
        let mut set = [0; 4];
        for &byte in text.as_bytes() {
            set[usize::from(byte / 64)] |= 1 << (byte % 64);
        }
        Self(set)
    }

    /// Whether the set holds `byte`.
    fn contains(self, byte: u8) -> bool {
        self.0[usize::from(byte / 64)] >> (byte % 64) & 1 == 1
    }

    /// Whether every byte of the set is ASCII.
    fn is_ascii(self) -> bool {
        self.0[2] | self.0[3] == 0
    }

    /// Whether the set holds no byte.
    fn is_empty(self) -> bool {
        self.0 == [0; 4]
    }

    /// The bytes both sets hold.
    fn intersection(self, other: Self) -> Self {
        Self(std::array::from_fn(|word| self.0[word] & other.0[word]))
    }

    /// The set's bytes, in order.
    fn bytes(self) -> impl Iterator<Item = u8> {
        self.0.into_iter().enumerate().flat_map(|(word, mut bits)| {
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let bit = bits.trailing_zeros();
                    bits &= bits - 1;
                    // At most 255: a word's index times 64 plus a bit.
                    (word * 64) as u8 + bit as u8
                })
            })
        })
    }

    /// How to find the set's bytes in a text: with `memchr` when it holds
    /// three or fewer, else byte by byte.
    fn finder(self) -> ByteFinder {
        let mut few = [0; 3];
        let mut count = 0;
        for byte in self.bytes() {
            if count == few.len() {
                return ByteFinder::Table(self);
            }
            few[count] = byte;
            count += 1;
        }
        match count {
            1 => ByteFinder::One(few[0]),
            2 => ByteFinder::Two(few[0], few[1]),
            _ => ByteFinder::Three(few[0], few[1], few[2]),
        }
    }
}

// ========================================================================
// ByteFinder Implementations
// ========================================================================

impl ByteFinder {
    /// The first place in `bytes[from..end]` holding one of the bytes.
    fn next_in(self, bytes: &[u8], from: usize, end: usize) -> Option<usize> {
        let haystack = bytes.get(from..end)?;
        let found = match self {
            Self::One(a) => memchr(a, haystack),
            Self::Two(a, b) => memchr2(a, b, haystack),
            Self::Three(a, b, c) => memchr3(a, b, c, haystack),
            Self::Table(set) => haystack.iter().position(|&byte| set.contains(byte)),
        };
        found.map(|offset| from + offset)
    }
}

// ========================================================================
// Text Implementations
// ========================================================================

impl Text<'_> {
    /// The text's length in bytes.
    pub(crate) fn len(&self) -> usize {
        self.content.len()
    }
}

// ========================================================================
// Scanner Implementations
// ========================================================================

impl Scanner {
    /// A scanner for `grammar`, nothing searched yet.
    pub(crate) fn new(grammar: &Grammar) -> Self {
        let mut scanner = Self {
            searches: Vec::new(),
            resolved: HashMap::default(),
            needs: Vec::new(),
            injecting: HashMap::default(),
            generation: 0,
        };
        scanner.fit(grammar);
        scanner
    }

    /// `text`, numbered as a text not searched before.
    pub(crate) fn text<'t>(&mut self, content: &'t str) -> Text<'t> {
        self.generation += 1;
        Text {
            content,
            generation: self.generation,
            bytes: ByteSet::of(content),
        }
    }

    /// The earliest match of `query` among the candidates of `rule`'s
    /// region, `end` standing for the region's `end` when it was resolved
    /// from its `begin`; its groups written to `groups`.
    pub(crate) fn earliest(
        &mut self,
        grammar: &Grammar,
        rule: RuleId,
        end: Option<&Arc<str>>,
        query: Query<'_>,
        groups: &mut Groups,
    ) -> Option<Target> {
        let walk = grammar.walk(rule, query.anchors.a, query.anchors.g);
        let entries = &grammar.scanner(rule).entries;
        self.scan(grammar, entries, Some(walk), end, query, groups)
    }

    /// Whether a region's `while`, `end` standing for it when resolved from
    /// its `begin`, matches for `query`; its groups written to `groups`.
    pub(crate) fn matches_while(
        &mut self,
        grammar: &Grammar,
        pattern: PatternId,
        end: Option<&Arc<str>>,
        query: Query<'_>,
        groups: &mut Groups,
    ) -> bool {
        let entries = [(pattern, Target::End)];
        self.scan(grammar, &entries, None, end, query, groups)
            .is_some()
    }

    /// The injections of `grammar` applying in `scopes`, by index, worked
    /// out once per scope stack.
    pub(crate) fn injections_in(&mut self, grammar: &Grammar, scopes: &Scopes) -> Arc<[usize]> {
        let identity = scopes.identity();
        if let Some((_, applying)) = self.injecting.get(&identity) {
            return applying.clone();
        }
        if self.injecting.len() >= MAX_INJECTION_STACKS {
            self.injecting.clear();
        }
        let names = scopes.to_vec();
        let applying: Arc<[usize]> = (0..grammar.injections.len())
            .filter(|&index| grammar.injections[index].matcher.matches(&names))
            .collect();
        self.injecting
            .insert(identity, (scopes.clone(), applying.clone()));
        applying
    }

    /// The earliest match of `entries`, the earliest entry winning ties:
    /// first the entries `walk` does not walk, searched the usual way,
    /// then the walk, bounded by where the best of those matched.
    fn scan(
        &mut self,
        grammar: &Grammar,
        entries: &[(PatternId, Target)],
        walk: Option<&Walk>,
        end: Option<&Arc<str>>,
        query: Query<'_>,
        groups: &mut Groups,
    ) -> Option<Target> {
        let Query { text, at, anchors } = query;
        // Finding the entries may have compiled an included grammar.
        self.fit(grammar);
        let mut best: Option<Best<'_>> = None;
        for (index, &(pattern, target)) in entries.iter().enumerate() {
            let key = match (target, end) {
                (Target::End, Some(source)) => Key::Resolved(source),
                _ => Key::Pattern(pattern),
            };
            if matches!(key, Key::Pattern(_)) && walk.is_some_and(|walk| walk.walked[index]) {
                continue;
            }
            let Some((start, variant)) = self.search(grammar, key, text, at, anchors) else {
                continue;
            };
            if best.as_ref().is_none_or(|best| start < best.start) {
                best = Some(Best {
                    start,
                    index,
                    key,
                    variant,
                    target,
                });
                // Nothing starts earlier, and ties go to the first.
                if start == at {
                    break;
                }
            }
        }
        if let Some(walk) = walk {
            let bound = best.as_ref().map(|best| (best.start, best.index));
            if let Some(target) = self.walk(grammar, walk, entries, query, bound, groups) {
                return Some(target);
            }
        }
        let best = best?;
        self.resolve_groups(grammar, best.key, best.variant, text, groups);
        Some(best.target)
    }

    /// The earliest match of the entries `walk` tries, walking `text` from
    /// `at` up to `bound`: where the best entry searched matched, and which
    /// entry it is, as there only entries before it can win. An entry is
    /// tried only at a byte it may start with, found among the text's own
    /// bytes, and costs one search a text at most, as its search is kept.
    fn walk(
        &mut self,
        grammar: &Grammar,
        walk: &Walk,
        entries: &[(PatternId, Target)],
        query: Query<'_>,
        bound: Option<(usize, usize)>,
        groups: &mut Groups,
    ) -> Option<Target> {
        let Query { text, at, anchors } = query;
        let starts = ByteSet(walk.start_bytes()).intersection(text.bytes);
        if starts.is_empty() {
            return None;
        }
        let finder = starts.finder();
        let bytes = text.content.as_bytes();
        let end = bytes
            .len()
            .min(bound.map_or(bytes.len(), |(start, _)| start + 1));
        let mut from = at;
        while let Some(position) = finder.next_in(bytes, from, end) {
            from = position + 1;
            if !text.content.is_char_boundary(position) {
                continue;
            }
            for index in walk.starting(bytes[position]) {
                if bound.is_some_and(|(start, best)| position == start && index > best) {
                    break;
                }
                let (pattern, target) = entries[index];
                let key = Key::Pattern(pattern);
                let found = self.search(grammar, key, text, position, anchors);
                if let Some((_, variant)) = found.filter(|&(start, _)| start == position) {
                    self.resolve_groups(grammar, key, variant, text, groups);
                    return Some(target);
                }
            }
        }
        None
    }

    /// Searches with `key` from `at`, reusing its last search on `text`
    /// where that still answers; where the match starts and the variant
    /// searched.
    fn search(
        &mut self,
        grammar: &Grammar,
        key: Key<'_>,
        text: Text<'_>,
        at: usize,
        anchors: Anchors,
    ) -> Option<(usize, usize)> {
        let ascii = text.bytes.is_ascii();
        if let Key::Pattern(id) = key {
            // A text holding none of what every match needs has none.
            if !self.holds_needs(grammar, id, text) {
                return None;
            }
            // Where `\G` may match, only the try at the start depends on
            // where the search starts; past it the variant where `\G`
            // never matches answers, and its searches are kept as any are.
            let pattern = grammar.pattern(id);
            if pattern.depends_on_start(anchors.g) {
                let variant = pattern.variant(anchors.a, true, ascii);
                let search = &mut self.searches[id as usize * VARIANTS + variant];
                let regex = pattern.regex(anchors.a, true, ascii)?;
                if regex.match_at_start(text.content, at, &mut search.groups) {
                    search.found = true;
                    search.complete = true;
                    search.generation = text.generation;
                    search.from = at;
                    return Some((at, variant));
                }
                let next = at + text.content[at..].chars().next()?.len_utf8();
                let past = Anchors {
                    g: false,
                    ..anchors
                };
                return self.search(grammar, key, text, next, past);
            }
        }
        let (pattern, search) = self.slot(grammar, key, anchors, ascii);
        let variant = pattern.variant(anchors.a, anchors.g, ascii);
        let reusable = search.generation == text.generation
            && search.from <= at
            && !pattern.depends_on_start(anchors.g)
            && (!search.found || search.groups[0].is_some_and(|(start, _)| start >= at));
        if !reusable {
            let regex = pattern.regex(anchors.a, anchors.g, ascii)?;
            let found = regex.find(
                text.content,
                at,
                &mut search.scratch,
                &mut search.groups,
                false,
            );
            search.found = found.is_some();
            search.complete = found.unwrap_or(false);
            search.generation = text.generation;
            search.from = at;
        }
        if !search.found {
            return None;
        }
        search.groups[0].map(|(start, _)| (start, variant))
    }

    /// The pattern `key` names and its search slot for the variant of
    /// `anchors` in a text `ascii` or not, a resolved `end` compiled the
    /// first time.
    fn slot<'s>(
        &'s mut self,
        grammar: &'s Grammar,
        key: Key<'_>,
        anchors: Anchors,
        ascii: bool,
    ) -> (&'s Pattern, &'s mut Search) {
        match key {
            Key::Pattern(id) => {
                let pattern = grammar.pattern(id);
                let variant = pattern.variant(anchors.a, anchors.g, ascii);
                (
                    pattern,
                    &mut self.searches[id as usize * VARIANTS + variant],
                )
            }
            Key::Resolved(source) => {
                if !self.resolved.contains_key(source)
                    && self.resolved.len() >= MAX_RESOLVED_PATTERNS
                {
                    self.resolved.clear();
                }
                let resolved = self
                    .resolved
                    .entry(source.clone())
                    .or_insert_with(|| Resolved {
                        pattern: Pattern::new(source),
                        searches: Default::default(),
                    });
                let variant = resolved.pattern.variant(anchors.a, anchors.g, ascii);
                (&resolved.pattern, &mut resolved.searches[variant])
            }
        }
    }

    /// Writes to `groups` the groups of the last search of `key`'s
    /// `variant`, resolving them first when the search found only the span,
    /// with the variant itself: a match found past where `\G` held was found
    /// by the variant where it never matches.
    fn resolve_groups(
        &mut self,
        grammar: &Grammar,
        key: Key<'_>,
        variant: usize,
        text: Text<'_>,
        groups: &mut Groups,
    ) {
        let (pattern, search) = match key {
            Key::Pattern(id) => (
                grammar.pattern(id),
                &mut self.searches[id as usize * VARIANTS + variant],
            ),
            Key::Resolved(source) => match self.resolved.get_mut(source) {
                Some(resolved) => (&resolved.pattern, &mut resolved.searches[variant]),
                None => return,
            },
        };
        let allow_a = variant & A_VARIANT != 0;
        let allow_g = variant & G_VARIANT != 0;
        let ascii = variant & ASCII_VARIANT != 0;
        if !search.complete
            && let Some(regex) = pattern.regex(allow_a, allow_g, ascii)
        {
            regex.find(
                text.content,
                search.from,
                &mut search.scratch,
                &mut search.groups,
                true,
            );
            search.complete = true;
        }
        groups.clone_from(&search.groups);
    }

    /// Whether `text` holds one of the texts every match of pattern `id`
    /// needs, or no such texts are known; checked once a text.
    fn holds_needs(&mut self, grammar: &Grammar, id: PatternId, text: Text<'_>) -> bool {
        let checked = self.needs[id as usize];
        if checked.generation == text.generation {
            return checked.holds;
        }
        let holds = grammar
            .pattern(id)
            .needed_texts(grammar.restored())
            .is_none_or(|needed| {
                needed.iter().any(|needed| {
                    text.bytes.contains(needed.needle()[0])
                        && (needed.needle().len() == 1
                            || needed.find(text.content.as_bytes()).is_some())
                })
            });
        self.needs[id as usize] = Checked {
            generation: text.generation,
            holds,
        };
        holds
    }

    /// Grows the searches kept for the patterns the grammar added since,
    /// as it compiled the grammars it includes.
    fn fit(&mut self, grammar: &Grammar) {
        let count = grammar.pattern_count();
        if self.needs.len() < count {
            self.searches.resize_with(count * VARIANTS, Search::default);
            self.needs.resize(
                count,
                Checked {
                    generation: 0,
                    holds: true,
                },
            );
        }
    }
}
