//! What a grammar works out about its patterns without compiling them, the
//! bytes each may start with and the texts each needs, kept between runs:
//! a host saves it after tokenizing and restores it before the next run,
//! which then skips working it out again.

use rustc_hash::FxHashMap as HashMap;
use serde::{Deserialize, Serialize};

// ========================================================================
// Constants
// ========================================================================

/// The version of the saved form: one saved in another is ignored.
const FORMAT: u32 = 1;

// ========================================================================
// Data Structures
// ========================================================================

/// What grammars worked out about their patterns, by pattern source, to
/// save with [`to_bytes`](Self::to_bytes) and hand to a later run's
/// registry with [`Registry::restore`](crate::Registry::restore).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Analysis {
    /// What is known of each pattern, by its source.
    pub(crate) patterns: HashMap<String, PatternAnalysis>,
}

/// What is known of one pattern: only what was worked out is held.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct PatternAnalysis {
    /// The texts every match needs one of, empty when no few are known;
    /// absent when not worked out.
    pub needed: Option<Vec<String>>,
    /// The bytes each worked-out variant may start with, by variant; `None`
    /// for one that may start with any byte.
    pub start_bytes: Vec<(u8, Option<[u64; 4]>)>,
}

/// The saved form: the analysis with what it was saved by.
#[derive(Deserialize, Serialize)]
struct Saved {
    /// What it is saved for.
    analysis: Analysis,
    /// The version of the saved form.
    format: u32,
    /// The version of Syntactic that saved it.
    syntactic: String,
}

// ========================================================================
// Analysis Implementations
// ========================================================================

impl Analysis {
    /// The analysis as bytes, to save.
    pub fn to_bytes(&self) -> Vec<u8> {
        let saved = Saved {
            analysis: self.clone(),
            format: FORMAT,
            syntactic: env!("CARGO_PKG_VERSION").to_owned(),
        };
        serde_json::to_vec(&saved).unwrap_or_default()
    }

    /// The analysis `bytes` hold, saved by [`to_bytes`](Self::to_bytes);
    /// `None` when they do not hold one this version of Syntactic saved.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let saved: Saved = serde_json::from_slice(bytes).ok()?;
        (saved.format == FORMAT && saved.syntactic == env!("CARGO_PKG_VERSION"))
            .then_some(saved.analysis)
    }

    /// The bytes variant `variant` of the pattern `source` may start with,
    /// if worked out.
    pub(crate) fn start_bytes(&self, source: &str, variant: usize) -> Option<Option<[u64; 4]>> {
        let pattern = self.patterns.get(source)?;
        pattern
            .start_bytes
            .iter()
            .find(|(known, _)| usize::from(*known) == variant)
            .map(|(_, bytes)| *bytes)
    }

    /// The texts the pattern `source` needs one of, if worked out: `None`
    /// inside when no few are known.
    pub(crate) fn needed(&self, source: &str) -> Option<Option<&[String]>> {
        let needed = self.patterns.get(source)?.needed.as_ref()?;
        Some((!needed.is_empty()).then_some(needed.as_slice()))
    }
}
