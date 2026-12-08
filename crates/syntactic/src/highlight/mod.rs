//! Highlight names, which TextMate scopes and tree-sitter captures both
//! resolve to, and a theme's scope rules, matched as VS Code's themes are.

mod highlighter;
mod rules;
#[cfg(feature = "tree-sitter")]
mod syntax_tree;

pub use highlighter::{HIGHLIGHT_NAMES, Highlighter};
pub use rules::ScopeRules;
#[cfg(feature = "tree-sitter")]
pub use syntax_tree::{SyntaxTree, TreeHighlight, TreeSitterGrammar};
