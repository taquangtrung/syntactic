//! Languages and what an editor knows about them besides their grammars:
//! detection, brackets, folding, and indentation.

mod brackets;
mod builtin;
mod config;
mod context;
mod folding;
mod indent;
mod languages;

pub use brackets::{
    Bracket, BracketPair, BracketState, Brackets, DEFAULT_SCAN_LINES, MAX_OPEN_BRACKETS, Nesting,
    Position, enclosing_brackets, matching_bracket,
};
pub use config::{AutoClosingPair, LanguageConfig, Pair};
pub use context::{Context, comment_ranges};
pub use folding::{FoldRange, Folding, fold_by_brackets, fold_by_indentation};
pub use indent::{EnterAction, Indent};
pub use languages::{Language, Languages};
