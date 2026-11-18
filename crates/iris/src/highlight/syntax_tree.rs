//! Tree-sitter syntax trees, behind the `tree-sitter` feature: a grammar's
//! parse of a text, kept current by reparsing incrementally after each
//! edit, queried for the highlighted spans of a range. A highlights
//! query's capture names (`function.method`) resolve to a host's highlight
//! names as a TextMate token's do, through the same [`Highlighter`], so a
//! host styles both kinds of grammar by one set of names.
//!
//! A grammar with an injections query embeds others: a Markdown fence's
//! code in the language its info string names, an HTML `<script>` in
//! JavaScript. A tree given a way to find grammars by name
//! ([`SyntaxTree::set_injections`]) parses each embedded run in its own
//! grammar after the text's own parse, and highlights it over the outer
//! grammar's highlights.

use std::cmp::Reverse;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use streaming_iterator::StreamingIterator;
use tree_sitter::{
    InputEdit, Language, Node, Parser, Point, Query, QueryCursor, QueryMatch, TextProvider, Tree,
};

use super::highlighter::{Highlighter, resolve_name};
use crate::error::Error;

// ========================================================================
// Constants
// ========================================================================

/// How deep injections nest: a fence in Markdown is one level, a script in
/// the HTML of that fence two.
const MAX_INJECTION_DEPTH: usize = 4;

/// The capture naming an injection's language by its text.
const LANGUAGE_CAPTURE: &str = "injection.language";

/// The capture holding an injection's text.
const CONTENT_CAPTURE: &str = "injection.content";

/// The property naming an injection's language.
const LANGUAGE_PROPERTY: &str = "injection.language";

/// The property joining every match of a pattern into one parse.
const COMBINED_PROPERTY: &str = "injection.combined";

/// The property keeping a content node's children in its text.
const INCLUDE_CHILDREN_PROPERTY: &str = "injection.include-children";

// ========================================================================
// Data Structures
// ========================================================================

/// A tree-sitter grammar with its highlights query, compiled once and
/// shared by every [`SyntaxTree`] in it.
pub struct TreeSitterGrammar {
    /// The highlights query.
    highlights: Query,
    /// The injections query, if the grammar embeds others.
    injections: Option<Query>,
    /// The grammar.
    language: Language,
}

/// One text's parse in a [`TreeSitterGrammar`], highlighted for one
/// [`Highlighter`]'s names. One tree serves one document.
pub struct SyntaxTree {
    /// The host's highlight name each capture of the query resolves to, by
    /// capture index; `None` for one it styles no name for.
    captures: Vec<Option<usize>>,
    /// The grammar parsed with.
    grammar: Arc<TreeSitterGrammar>,
    /// Finds the grammar of an injected language by its name.
    injections: Option<Box<GrammarLookup>>,
    /// The embedded runs of the last parse, outer ones first.
    layers: Vec<Layer>,
    /// The host's highlight names, for the captures of injected grammars.
    names: Vec<String>,
    /// The parser, kept for incremental reparses.
    parser: Parser,
    /// The parse of the text; `None` before the first, or if the parser
    /// gave up.
    tree: Option<Tree>,
}

/// Finds a grammar by the name an injections query gives a language.
type GrammarLookup = dyn Fn(&str) -> Option<Arc<TreeSitterGrammar>> + Send + Sync;

/// An embedded run's parse in its own grammar.
struct Layer {
    /// The host's highlight name each capture resolves to.
    captures: Vec<Option<usize>>,
    /// How many injections deep it is, `1` for one in the text's grammar.
    depth: usize,
    /// Its grammar.
    grammar: Arc<TreeSitterGrammar>,
    /// Its parse.
    tree: Tree,
}

/// A match of an injections query, its language's name not yet read.
struct InjectionMatch {
    /// Its pattern, when the pattern joins its matches into one parse.
    combined: Option<usize>,
    /// Its language.
    language: LanguageName,
    /// The runs of its content, in order.
    ranges: Vec<tree_sitter::Range>,
}

/// Where an injection's language is named.
enum LanguageName {
    /// By the pattern's `injection.language` property.
    Named(String),
    /// By the text of a captured node.
    Text(tree_sitter::Range),
}

/// An injection an injections query found: a language and its text.
struct Injection {
    /// The language's name.
    language: String,
    /// The runs of the text in the language, in order.
    ranges: Vec<tree_sitter::Range>,
}

/// A highlighted run of a text, from a [`SyntaxTree`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreeHighlight {
    /// The index of its name in the host's highlight names.
    pub highlight: usize,
    /// The bytes highlighted.
    pub range: Range<usize>,
}

// ========================================================================
// TreeSitterGrammar Implementations
// ========================================================================

impl TreeSitterGrammar {
    /// The grammar `language` with its highlights query `highlights`, as a
    /// grammar crate ships it (`HIGHLIGHTS_QUERY`). Fails when the query
    /// does not compile for the grammar.
    pub fn new(language: Language, highlights: &str) -> Result<Self, Error> {
        let highlights =
            Query::new(&language, highlights).map_err(|error| Error::Query(error.to_string()))?;
        Ok(Self {
            highlights,
            injections: None,
            language,
        })
    }

    /// The grammar with its injections query `injections`, as a grammar
    /// crate ships it (`INJECTIONS_QUERY`): the languages it embeds. Fails
    /// when the query does not compile for the grammar.
    pub fn with_injections(mut self, injections: &str) -> Result<Self, Error> {
        let query = Query::new(&self.language, injections)
            .map_err(|error| Error::Query(error.to_string()))?;
        self.injections = Some(query);
        Ok(self)
    }

    /// The grammar.
    pub fn language(&self) -> &Language {
        &self.language
    }
}

impl fmt::Debug for TreeSitterGrammar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreeSitterGrammar")
            .field("captures", &self.highlights.capture_names())
            .finish_non_exhaustive()
    }
}

// ========================================================================
// SyntaxTree Implementations
// ========================================================================

impl SyntaxTree {
    /// A tree in `grammar`, highlighting for `highlighter`'s names, with
    /// nothing parsed yet. Fails when the grammar does not load into this
    /// version of tree-sitter.
    pub fn new(grammar: Arc<TreeSitterGrammar>, highlighter: &Highlighter) -> Result<Self, Error> {
        let mut parser = Parser::new();
        parser
            .set_language(&grammar.language)
            .map_err(|error| Error::Language(error.to_string()))?;
        let names = highlighter.names().to_vec();
        Ok(Self {
            captures: resolve_captures(&grammar, &names),
            grammar,
            injections: None,
            layers: Vec::new(),
            names,
            parser,
            tree: None,
        })
    }

    /// Has the tree parse what its grammar's injections query embeds, each
    /// run in the grammar `lookup` finds by the language's name (`"rust"`,
    /// `"javascript"`); a language it finds none for stays plain. Takes
    /// effect from the next parse.
    pub fn set_injections(
        &mut self,
        lookup: impl Fn(&str) -> Option<Arc<TreeSitterGrammar>> + Send + Sync + 'static,
    ) {
        self.injections = Some(Box::new(lookup));
    }

    /// Tells the tree of an edit to its text, before the next parse, so
    /// that parse reuses what the edit left alone. Edits made one after
    /// another are told in that order.
    pub fn edit(&mut self, edit: &InputEdit) {
        if let Some(tree) = &mut self.tree {
            tree.edit(edit);
        }
    }

    /// Parses `text`, reusing the last parse where the edits told since
    /// left it standing.
    pub fn parse(&mut self, text: &str) {
        self.parse_with(&mut |byte, _| text.as_bytes().get(byte..).unwrap_or_default());
    }

    /// Parses the text `read` gives, from a byte and its point a chunk
    /// starting there, as [`parse`](Self::parse) does: for a text kept in
    /// pieces, a rope. Embedded runs are parsed again whole each time.
    pub fn parse_with<T: AsRef<[u8]>>(&mut self, read: &mut impl FnMut(usize, Point) -> T) {
        self.tree = self
            .parser
            .parse_with_options(read, self.tree.as_ref(), None);
        self.layers.clear();
        let (Some(lookup), Some(tree)) = (&self.injections, &self.tree) else {
            return;
        };
        let mut pending = vec![(self.grammar.clone(), tree.clone(), 0)];
        let mut parser = Parser::new();
        while let Some((grammar, tree, depth)) = pending.pop() {
            if depth == MAX_INJECTION_DEPTH {
                continue;
            }
            for injection in find_injections(&grammar, &tree, read) {
                let Some(embedded) = lookup(&injection.language) else {
                    continue;
                };
                let parsed = parser.set_language(&embedded.language).is_ok()
                    && parser.set_included_ranges(&injection.ranges).is_ok();
                let Some(tree) = parsed
                    .then(|| parser.parse_with_options(read, None, None))
                    .flatten()
                else {
                    continue;
                };
                pending.push((embedded.clone(), tree.clone(), depth + 1));
                self.layers.push(Layer {
                    captures: resolve_captures(&embedded, &self.names),
                    depth: depth + 1,
                    grammar: embedded,
                    tree,
                });
            }
        }
    }

    /// The highlighted runs of the bytes `range` of the text parsed, which
    /// `text` gives (the whole text as bytes, or a function from a node to
    /// its text's chunks): outer runs first and inner ones after, so where
    /// they overlap a later one wins; on one range the earliest pattern of
    /// the query wins, as tree-sitter's highlighting has it.
    pub fn highlights<I: AsRef<[u8]>>(
        &self,
        text: impl TextProvider<I> + Clone,
        range: Range<usize>,
    ) -> Vec<TreeHighlight> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let outer = (&self.grammar, tree, &self.captures[..], 0);
        let layers = self.layers.iter().map(|layer| {
            let Layer {
                captures,
                depth,
                grammar,
                tree,
            } = layer;
            (grammar, tree, &captures[..], *depth)
        });
        for (grammar, tree, names, depth) in std::iter::once(outer).chain(layers) {
            let mut cursor = QueryCursor::new();
            cursor.set_byte_range(range.clone());
            let mut captures = cursor.captures(&grammar.highlights, tree.root_node(), text.clone());
            while let Some((matched, index)) = captures.next() {
                let capture = matched.captures[*index];
                let Some(Some(highlight)) = names.get(capture.index as usize) else {
                    continue;
                };
                let node = capture.node;
                found.push((
                    node.start_byte(),
                    Reverse(node.end_byte()),
                    depth,
                    matched.pattern_index,
                    *highlight,
                ));
            }
        }
        // Outer runs first; on one range, a deeper layer's comes after the
        // outer's, and in one layer only the earliest pattern's is kept.
        found.sort_unstable();
        found.dedup_by(|later, earlier| {
            (later.0, later.1, later.2) == (earlier.0, earlier.1, earlier.2)
        });
        found
            .into_iter()
            .map(|(start, Reverse(end), _, _, highlight)| TreeHighlight {
                highlight,
                range: start..end,
            })
            .collect()
    }

    /// The parse, for what tree-sitter answers beyond highlights (the
    /// node around a position, for structural text objects); `None` before
    /// the first parse.
    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }
}

impl fmt::Debug for SyntaxTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyntaxTree")
            .field("grammar", &self.grammar)
            .field("layers", &self.layers.len())
            .field("parsed", &self.tree.is_some())
            .finish_non_exhaustive()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The host's highlight name each capture of `grammar`'s highlights query
/// resolves to among `names`, by capture index.
fn resolve_captures(grammar: &TreeSitterGrammar, names: &[String]) -> Vec<Option<usize>> {
    grammar
        .highlights
        .capture_names()
        .iter()
        .map(|capture| resolve_name(capture, names))
        .collect()
}

/// The injections `grammar`'s injections query finds in `tree` of the text
/// `read` gives: a match's own, or a pattern's matches joined where it
/// says `injection.combined`.
fn find_injections<T: AsRef<[u8]>>(
    grammar: &TreeSitterGrammar,
    tree: &Tree,
    read: &mut impl FnMut(usize, Point) -> T,
) -> Vec<Injection> {
    let Some(query) = &grammar.injections else {
        return Vec::new();
    };
    let language_capture = query.capture_index_for_name(LANGUAGE_CAPTURE);
    let content_capture = query.capture_index_for_name(CONTENT_CAPTURE);
    let mut matched_runs: Vec<InjectionMatch> = Vec::new();
    {
        let mut cursor = QueryCursor::new();
        let text = |node: Node<'_>| std::iter::once(read_bytes(read, node.range()));
        let mut matches = cursor.matches(query, tree.root_node(), text);
        while let Some(matched) = matches.next() {
            let has = |key: &str| property(query, matched, key).is_some();
            let named = property(query, matched, LANGUAGE_PROPERTY)
                .and_then(|value| value.map(str::to_owned));
            let language = match named {
                Some(name) => LanguageName::Named(name),
                None => match matched
                    .captures
                    .iter()
                    .find(|capture| Some(capture.index) == language_capture)
                {
                    Some(capture) => LanguageName::Text(capture.node.range()),
                    None => continue,
                },
            };
            let ranges: Vec<tree_sitter::Range> = matched
                .captures
                .iter()
                .filter(|capture| Some(capture.index) == content_capture)
                .flat_map(|capture| content_ranges(capture.node, has(INCLUDE_CHILDREN_PROPERTY)))
                .collect();
            if !ranges.is_empty() {
                let combined = has(COMBINED_PROPERTY).then_some(matched.pattern_index);
                matched_runs.push(InjectionMatch {
                    combined,
                    language,
                    ranges,
                });
            }
        }
    }
    let mut found: Vec<Injection> = Vec::new();
    let mut combined: Vec<(usize, Injection)> = Vec::new();
    for matched in matched_runs {
        let InjectionMatch {
            combined: pattern,
            language,
            ranges,
        } = matched;
        let language = match language {
            LanguageName::Named(name) => name,
            LanguageName::Text(node) => String::from_utf8_lossy(&read_bytes(read, node))
                .trim()
                .to_lowercase(),
        };
        let Some(pattern) = pattern else {
            found.push(Injection { language, ranges });
            continue;
        };
        match combined.iter_mut().find(|(joined_pattern, joined)| {
            *joined_pattern == pattern && joined.language == language
        }) {
            Some((_, joined)) => joined.ranges.extend(ranges),
            None => combined.push((pattern, Injection { language, ranges })),
        }
    }
    found.extend(combined.into_iter().map(|(_, mut injection)| {
        injection.ranges.sort_by_key(|range| range.start_byte);
        injection.ranges.dedup_by_key(|range| range.start_byte);
        injection
    }));
    found
}

/// The value of the property `key` the pattern of `matched` sets, if it
/// sets it: `Some(None)` for one set without a value.
fn property<'a>(
    query: &'a Query,
    matched: &QueryMatch<'_, '_>,
    key: &str,
) -> Option<Option<&'a str>> {
    query
        .property_settings(matched.pattern_index)
        .iter()
        .find(|property| &*property.key == key)
        .map(|property| property.value.as_deref())
}

/// The runs of `node`'s text an injection takes: all of it with
/// `include_children`, else the gaps between its named children.
fn content_ranges(node: Node<'_>, include_children: bool) -> Vec<tree_sitter::Range> {
    let whole = node.range();
    if include_children {
        return vec![whole];
    }
    let mut ranges = Vec::new();
    let (mut start_byte, mut start_point) = (whole.start_byte, whole.start_point);
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.start_byte() > start_byte {
            ranges.push(tree_sitter::Range {
                start_byte,
                end_byte: child.start_byte(),
                start_point,
                end_point: child.start_position(),
            });
        }
        (start_byte, start_point) = (child.end_byte(), child.end_position());
    }
    if whole.end_byte > start_byte {
        ranges.push(tree_sitter::Range {
            start_byte,
            end_byte: whole.end_byte,
            start_point,
            end_point: whole.end_point,
        });
    }
    ranges
}

/// The bytes of `range` of the text `read` gives in chunks.
fn read_bytes<T: AsRef<[u8]>>(
    read: &mut impl FnMut(usize, Point) -> T,
    range: tree_sitter::Range,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(range.end_byte - range.start_byte);
    let (mut byte, mut point) = (range.start_byte, range.start_point);
    while byte < range.end_byte {
        let chunk = read(byte, point);
        let chunk = chunk.as_ref();
        if chunk.is_empty() {
            break;
        }
        let taken = &chunk[..chunk.len().min(range.end_byte - byte)];
        for &b in taken {
            point = match b {
                b'\n' => Point::new(point.row + 1, 0),
                _ => Point::new(point.row, point.column + 1),
            };
        }
        bytes.extend_from_slice(taken);
        byte += taken.len();
    }
    bytes
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn rust() -> Arc<TreeSitterGrammar> {
        let language = tree_sitter_rust::LANGUAGE.into();
        Arc::new(
            TreeSitterGrammar::new(language, tree_sitter_rust::HIGHLIGHTS_QUERY).expect("compiles"),
        )
    }

    fn rust_injecting() -> Arc<TreeSitterGrammar> {
        let language = tree_sitter_rust::LANGUAGE.into();
        let grammar = TreeSitterGrammar::new(language, tree_sitter_rust::HIGHLIGHTS_QUERY)
            .and_then(|grammar| grammar.with_injections(tree_sitter_rust::INJECTIONS_QUERY));
        Arc::new(grammar.expect("compiles"))
    }

    fn markdown() -> Arc<TreeSitterGrammar> {
        let language = tree_sitter_md::LANGUAGE.into();
        let grammar = TreeSitterGrammar::new(language, tree_sitter_md::HIGHLIGHT_QUERY_BLOCK)
            .and_then(|grammar| grammar.with_injections(tree_sitter_md::INJECTION_QUERY_BLOCK));
        Arc::new(grammar.expect("compiles"))
    }

    /// The highlighted texts of `text` with their host names.
    fn named<'a>(tree: &SyntaxTree, text: &'a str, names: &[&'a str]) -> Vec<(&'a str, &'a str)> {
        tree.highlights(text.as_bytes(), 0..text.len())
            .into_iter()
            .map(|span| (&text[span.range], names[span.highlight]))
            .collect()
    }

    #[test]
    fn test_captures_resolve_to_the_host_names() {
        let names = ["keyword", "function", "string"];
        let mut tree = SyntaxTree::new(rust(), &Highlighter::new(&names)).expect("loads");
        let text = r#"fn main() { let s = "hi"; }"#;
        tree.parse(text);
        let spans = named(&tree, text, &names);
        assert!(spans.contains(&("fn", "keyword")), "{spans:?}");
        assert!(spans.contains(&("main", "function")), "{spans:?}");
        assert!(spans.contains(&("\"hi\"", "string")), "{spans:?}");
    }

    #[test]
    fn test_an_edit_reparses_incrementally() {
        let names = ["keyword", "function"];
        let mut tree = SyntaxTree::new(rust(), &Highlighter::new(&names)).expect("loads");
        let before = "fn a() {}";
        tree.parse(before);
        // `a` renamed `main`: bytes 3..4 become 3..7.
        let after = "fn main() {}";
        tree.edit(&InputEdit {
            start_byte: 3,
            old_end_byte: 4,
            new_end_byte: 7,
            start_position: Point::new(0, 3),
            old_end_position: Point::new(0, 4),
            new_end_position: Point::new(0, 7),
        });
        tree.parse(after);
        assert!(named(&tree, after, &names).contains(&("main", "function")));
        let changed = tree.tree().expect("parsed").root_node().to_sexp();
        assert!(changed.contains("function_item"), "{changed}");
    }

    #[test]
    fn test_an_injected_run_highlights_in_its_own_grammar() {
        let names = ["function", "keyword"];
        let highlighter = Highlighter::new(&names);
        let text = "m! { fn f() {} }";
        let mut plain = SyntaxTree::new(rust_injecting(), &highlighter).expect("loads");
        plain.parse(text);
        assert!(!named(&plain, text, &names).contains(&("f", "function")));
        let mut injected = SyntaxTree::new(rust_injecting(), &highlighter).expect("loads");
        let grammar = rust_injecting();
        injected.set_injections(move |name| (name == "rust").then(|| grammar.clone()));
        injected.parse(text);
        let spans = named(&injected, text, &names);
        assert!(spans.contains(&("f", "function")), "{spans:?}");
    }

    #[test]
    fn test_a_captured_node_names_the_injected_language() {
        let names = ["keyword", "function"];
        let mut tree = SyntaxTree::new(markdown(), &Highlighter::new(&names)).expect("loads");
        tree.set_injections(|name| (name == "rust").then(rust));
        let text = "# Title\n\n```Rust\nfn main() {}\n```\n";
        tree.parse(text);
        let spans = named(&tree, text, &names);
        assert!(spans.contains(&("fn", "keyword")), "{spans:?}");
        assert!(spans.contains(&("main", "function")), "{spans:?}");
    }

    #[test]
    fn test_content_without_its_children_is_the_gaps_between_them() {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("loads");
        let text = "fn g() { f(a, b); }";
        let tree = parser.parse(text, None).expect("parses");
        let start = text.find('(').expect("call") + 6;
        let arguments = tree
            .root_node()
            .descendant_for_byte_range(start, start + 1)
            .expect("a node")
            .parent()
            .expect("the arguments");
        let texts = |ranges: Vec<tree_sitter::Range>| -> Vec<&str> {
            ranges
                .into_iter()
                .map(|range| &text[range.start_byte..range.end_byte])
                .collect()
        };
        assert_eq!(texts(content_ranges(arguments, false)), ["(", ", ", ")"]);
        assert_eq!(texts(content_ranges(arguments, true)), ["(a, b)"]);
    }

    #[test]
    fn test_a_text_in_pieces_parses_as_a_whole() {
        let names = ["keyword"];
        let mut tree = SyntaxTree::new(rust(), &Highlighter::new(&names)).expect("loads");
        let pieces = ["fn ", "main", "() {}"];
        let text = pieces.concat();
        let mut read = |byte: usize, _: Point| {
            let mut start = 0;
            for piece in pieces {
                if byte < start + piece.len() {
                    return &piece.as_bytes()[byte - start..];
                }
                start += piece.len();
            }
            &[][..]
        };
        tree.parse_with(&mut read);
        assert_eq!(named(&tree, &text, &names), [("fn", "keyword")]);
    }
}
