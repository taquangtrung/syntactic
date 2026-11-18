//! What can go wrong reading a grammar or a language configuration, or
//! asking for a grammar.

use thiserror::Error;

/// A grammar or language configuration that could not be read, or a
/// grammar that is not known.
#[derive(Debug, Error)]
pub enum Error {
    /// The grammar or configuration is not valid JSON.
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The grammar is not a valid property list.
    #[error("grammar is not a valid property list: {0}")]
    Plist(String),
    /// The grammar has no `scopeName`, so nothing could include it.
    #[error("grammar has no scopeName")]
    MissingScopeName,
    /// No grammar was added with this scope name.
    #[error("no grammar for scope {0}")]
    UnknownScope(String),
    /// A tree-sitter grammar does not load into this version of
    /// tree-sitter: a grammar crate built for another.
    #[cfg(feature = "tree-sitter")]
    #[error("tree-sitter grammar does not load: {0}")]
    Language(String),
    /// A tree-sitter query does not compile for its grammar.
    #[cfg(feature = "tree-sitter")]
    #[error("tree-sitter query does not compile: {0}")]
    Query(String),
}
