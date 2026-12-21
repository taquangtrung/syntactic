//! Syntactic: syntax highlighting with TextMate grammars, tokenizing as VS Code
//! does, built for editors.
//!
//! - [`Registry`] holds the grammars a host knows, added as JSON
//!   (`.tmLanguage.json`) or property lists (`.tmLanguage`), and which
//!   grammars inject themselves into which; with the `grammars` feature,
//!   `Registry::bundled` has VS Code's, bundled with Syntactic.
//! - [`Grammar`] is one grammar compiled with every grammar it includes,
//!   shared between threads; its patterns compile as tokenizing first needs
//!   them.
//! - [`Tokenizer`] tokenizes lines with a grammar, each line from the
//!   [`LineState`] the line before it ended in, into [`Token`]s with their
//!   [`Scopes`].
//! - [`Highlighter`] resolves a token's scopes to one of the host's
//!   highlight names, a subset of [`HIGHLIGHT_NAMES`], so a host styles
//!   `keyword` or `string` instead of TextMate scopes.
//! - [`ScopeRules`] is a theme's own scope rules, as VS Code's themes write
//!   them (`comment`, `source.rust entity.name.function`, `string -
//!   comment`): a token takes the rule that fits its scopes most closely,
//!   for a host styling text by its theme's rules rather than by names.
//! - [`Languages`] knows languages: about ninety built in, and any a host
//!   adds. It tells a file's [`Language`] from its name, extension, `#!`
//!   line, or modeline, and a token's from its scopes, so code embedded in
//!   another language is its own.
//! - [`LanguageConfig`] is what an editor knows about a language besides
//!   its grammar, read from a `language-configuration.json`: comment
//!   tokens, brackets, and the pairs typing closes or a selection is
//!   wrapped in.
//! - [`Context`] tells code from comments and strings, [`comment_ranges`]
//!   finds a text's comments, and [`Brackets`]
//!   finds a language's brackets in code, which [`matching_bracket`] and
//!   [`enclosing_brackets`] match across lines and [`BracketState`] nests
//!   line by line, for coloring brackets by depth.
//! - [`fold_by_brackets`] and [`fold_by_indentation`] find the line ranges
//!   an editor folds, as a language's [`Folding`] says, and
//!   [`LanguageConfig::enter_action`] how Enter indents a new line, going
//!   on with a comment, and [`LanguageConfig::outdents`] which typed lines
//!   close a block.
//!
//! - With the `tree-sitter` feature, a [`SyntaxTree`] parses a text with a
//!   tree-sitter grammar, reparses it incrementally after edits, and
//!   highlights it by the same names, its query's captures resolved
//!   through the [`Highlighter`].
//!
//! Line by line is what makes editing cheap: after an edit, a host
//! re-tokenizes from the edited line until a line ends in the state it
//! ended in before, and keeps every line after it.
//!
//! Patterns are written in Oniguruma's dialect and run on `rexty`, with
//! bounded backtracking so a runaway pattern costs a missed match, never a
//! stalled host. A pattern that fails to compile never matches;
//! [`Grammar::pattern_errors`] lists them.

mod error;
#[cfg(test)]
mod fuzz;
mod highlight;
mod language;
mod textmate;

pub use error::Error;
pub use highlight::{HIGHLIGHT_NAMES, Highlighter, ScopeRules};
#[cfg(feature = "tree-sitter")]
pub use highlight::{SyntaxTree, TreeHighlight, TreeSitterGrammar};
pub use language::{
    AutoClosingPair, Bracket, BracketPair, BracketState, Brackets, Context, DEFAULT_SCAN_LINES,
    EnterAction, FoldRange, Folding, Indent, Language, LanguageConfig, Languages,
    MAX_OPEN_BRACKETS, Nesting, Pair, Position, comment_ranges, enclosing_brackets,
    fold_by_brackets, fold_by_indentation, matching_bracket,
};
pub use textmate::{
    Analysis, DEFAULT_MAX_LINE_LENGTH, Grammar, Line, LineState, MAX_DEPTH, Registry, Scopes,
    Token, TokenSink, TokenizedText, Tokenizer,
};
#[cfg(feature = "tree-sitter")]
pub use tree_sitter;
