//! Patterns run on Unire: it reads Oniguruma's syntax as written, and `\A`
//! and `\G` match where VS Code lets them, chosen per search.

use std::cell::RefCell;
use std::sync::Arc;

use unire::{Cache, Locations, RegexBuilder, SearchOptions};

use super::Groups;
use super::engine::BACKTRACK_LIMIT;

// ========================================================================
// Data Structures
// ========================================================================

/// A pattern compiled by Unire.
#[derive(Clone, Debug)]
pub(crate) struct Native {
    /// Whether `\A` may match.
    allow_a: bool,
    /// Whether `\G` may match, where the search starts.
    allow_g: bool,
    /// The compiled pattern, shared by its variants.
    regex: Arc<unire::Regex>,
}

/// Unire's search state for one pattern.
#[derive(Debug)]
pub(crate) struct NativeScratch {
    /// The backtracking stack and memo.
    cache: Cache,
    /// Where the groups matched.
    locations: Locations,
}

// ========================================================================
// Native Implementations
// ========================================================================

impl Native {
    /// `source` compiled by Unire with `\G` never matching; `None` when
    /// Unire does not read it.
    pub(super) fn new(source: &str, allow_a: bool) -> Option<Self> {
        let regex = compile(source).ok()?;
        Some(Self {
            allow_a,
            allow_g: false,
            regex: Arc::new(regex),
        })
    }

    /// The same pattern with `\G` matching where a search starts.
    pub(super) fn with_g(&self) -> Self {
        Self {
            allow_g: true,
            ..self.clone()
        }
    }

    /// For a pattern whose `\G` may match, whether it matches at `at`,
    /// writing its groups to `groups`.
    pub(super) fn match_at_start(&self, haystack: &str, at: usize, groups: &mut Groups) -> bool {
        groups.clear();
        if !self.allow_g {
            return false;
        }
        search_with_shared(
            &self.regex,
            haystack,
            at,
            self.options().anchored(true),
            groups,
        )
    }

    /// The leftmost match at or after `at`, its groups written to `groups`:
    /// `Some(true)`, every group written, or `None` when nothing matches or
    /// the search gives up.
    pub(super) fn find(
        &self,
        haystack: &str,
        at: usize,
        scratch: &mut Option<NativeScratch>,
        groups: &mut Groups,
    ) -> Option<bool> {
        groups.clear();
        self.search(haystack, at, self.options(), scratch, groups)
    }

    /// Searches with `options`, the state in `scratch` made if missing.
    fn search(
        &self,
        haystack: &str,
        at: usize,
        options: SearchOptions,
        scratch: &mut Option<NativeScratch>,
        groups: &mut Groups,
    ) -> Option<bool> {
        let scratch = scratch.get_or_insert_with(|| NativeScratch {
            cache: self.regex.create_cache(),
            locations: self.regex.capture_locations(),
        });
        let found = self
            .regex
            .search_with(
                &mut scratch.cache,
                haystack,
                at,
                options,
                &mut scratch.locations,
            )
            .ok()?;
        if !found {
            return None;
        }
        groups.extend((0..scratch.locations.len()).map(|group| scratch.locations.get(group)));
        Some(true)
    }

    /// Which anchors match in its searches.
    fn options(&self) -> SearchOptions {
        SearchOptions::new()
            .text_start_matches(self.allow_a)
            .search_start_matches(self.allow_g)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `pattern` compiled by Unire, its backtracking bounded.
pub(super) fn compile(pattern: &str) -> Result<unire::Regex, String> {
    RegexBuilder::new(pattern)
        .backtrack_limit(BACKTRACK_LIMIT)
        .build()
        .map_err(|error| error.to_string())
}

/// Searches `haystack` with `regex` from `at` using `options` into
/// `groups`, reusing thread-local scratch state.
pub(super) fn search_with_shared(
    regex: &unire::Regex,
    haystack: &str,
    at: usize,
    options: SearchOptions,
    groups: &mut Groups,
) -> bool {
    thread_local! {
        static SHARED: RefCell<Option<NativeScratch>> = const { RefCell::new(None) };
    }
    SHARED.with_borrow_mut(|scratch| {
        let scratch = scratch.get_or_insert_with(|| NativeScratch {
            cache: regex.create_cache(),
            locations: regex.capture_locations(),
        });
        let found = regex
            .search_with(
                &mut scratch.cache,
                haystack,
                at,
                options,
                &mut scratch.locations,
            )
            .unwrap_or(false);
        if !found {
            return false;
        }
        groups.extend((0..scratch.locations.len()).map(|group| scratch.locations.get(group)));
        true
    })
}
