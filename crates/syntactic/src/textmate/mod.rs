//! TextMate grammars: loading them, compiling their patterns, and
//! tokenizing lines with them as VS Code does.

mod analysis;
mod grammar;
mod names;
mod plist;
mod raw;
mod regex;
mod registry;
mod scan;
mod scope;
mod selector;
mod sink;
mod state;
mod text;
mod tokenizer;

pub use analysis::Analysis;
pub use grammar::Grammar;
pub(crate) use regex::{Groups, Regex, Scratch};
pub use registry::Registry;
pub use scope::Scopes;
pub use sink::TokenSink;
pub use state::LineState;
pub use text::TokenizedText;
pub use tokenizer::{DEFAULT_MAX_LINE_LENGTH, Line, MAX_DEPTH, Token, Tokenizer};
