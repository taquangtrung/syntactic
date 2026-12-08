//! Tokenizing a line, as `docs/tokenizer-spec.md` describes: from the state
//! the line before it ended in, the innermost open region's candidates are
//! searched for the earliest match at each position, and each match either
//! closes the region or applies a rule, until the line runs out.
//!
//! The parts: [`Stack`] holds the open regions, [`Scanner`] finds the
//! earliest match and keeps searches between positions, [`Emitter`] feeds
//! the tokens to a [`TokenSink`], and a [`Pass`] runs the line through them.
//! A line tokenized for its state alone feeds no sink and scopes no groups.

use std::ops::ControlFlow;
use std::sync::Arc;

use super::grammar::{Captures, Grammar, Kind, Name, RuleId, Target};
use super::names;
use super::regex::Groups;
use super::scan::{Anchors, Query, Scanner, Text};
use super::scope::Scopes;
use super::sink::{Emitter, TokenSink};
use super::state::{Frame, LineState, Open, Stack, View};

// ========================================================================
// Constants
// ========================================================================

/// The longest line, in bytes, tokenized; a longer line keeps the scopes it
/// starts in, as VS Code treats lines past its limit.
pub const DEFAULT_MAX_LINE_LENGTH: usize = 20_000;

/// The most regions open at once: a grammar that would open more, as one
/// nesting a region per line without end, has its line finished in the
/// scopes it is in instead, so a state never grows without bound.
pub const MAX_DEPTH: usize = 1_024;

/// How many matches tokenizing a text may take per byte, beyond a fixed
/// allowance: a grammar that would loop past it has its line finished in
/// the scopes it is in.
const STEPS_PER_BYTE: usize = 8;

/// The matches every text may take, however short.
const STEP_ALLOWANCE: usize = 1_000;

/// How deep groups tokenized again may nest inside one another: a group
/// past it is scoped by its name alone, so a capture whose patterns match
/// the capture's own text again cannot recurse without end.
const MAX_CAPTURE_NESTING: usize = 32;

// ========================================================================
// Data Structures
// ========================================================================

/// Tokenizes the lines of a text with one [`Grammar`]. Keeps the searches
/// of the line being tokenized; use one per thread, and give each line the
/// state the line before it ended in.
///
/// ```
/// # use syntactic::{Registry, Tokenizer};
/// # let mut registry = Registry::new();
/// # registry.add_json(r#"{"scopeName": "source.a", "patterns": []}"#).unwrap();
/// # let grammar = registry.grammar("source.a").unwrap();
/// let mut tokenizer = Tokenizer::new(grammar);
/// let mut state = None;
/// for line in "one\ntwo".lines() {
///     let tokenized = tokenizer.tokenize_line(line, state.as_ref());
///     state = Some(tokenized.state);
/// }
/// ```
#[derive(Debug)]
pub struct Tokenizer {
    /// The grammar tokenized with.
    grammar: Arc<Grammar>,
    /// The searches kept, and what is worked out about scope stacks.
    scanner: Scanner,
    /// Group buffers to reuse, so a match allocates none.
    buffers: Vec<Groups>,
    /// The line with its line feed, reused between lines.
    text: String,
    /// The longest line tokenized.
    max_line_length: usize,
}

/// One line tokenized.
#[derive(Clone, Debug)]
pub struct Line {
    /// The tokens, in order, covering the line.
    pub tokens: Vec<Token>,
    /// The state the line ends in, for the next line.
    pub state: LineState,
}

/// A run of a line in one stack of scopes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// Where it starts, in bytes from the line's start.
    pub start: usize,
    /// Where it ends, in bytes from the line's start.
    pub end: usize,
    /// The scopes it sits in.
    pub scopes: Scopes,
}

/// One text being tokenized: the grammar, the searches, and where tokens
/// go, borrowed for the line.
struct Pass<'p, 's> {
    /// The grammar.
    grammar: &'p Grammar,
    /// The searches kept.
    scanner: &'p mut Scanner,
    /// Group buffers to reuse.
    buffers: &'p mut Vec<Groups>,
    /// Where tokens go.
    out: Emitter<'s>,
    /// How deep inside groups tokenized again the pass is.
    nesting: usize,
}

/// Where tokenizing a text has reached.
#[derive(Clone, Copy, Debug)]
struct Cursor {
    /// The current position.
    at: usize,
    /// Where `\G` matches, if anywhere.
    anchor: Option<usize>,
    /// Whether `\A` may still match.
    first_line: bool,
}

/// A match found, as its region or rule acts on it.
#[derive(Clone, Copy, Debug)]
struct Found {
    /// Where it starts.
    start: usize,
    /// Where it ends.
    end: usize,
    /// Whether it ends past the current position.
    advanced: bool,
}

// ========================================================================
// Tokenizer Implementations
// ========================================================================

impl Tokenizer {
    /// A tokenizer for `grammar`.
    pub fn new(grammar: Arc<Grammar>) -> Self {
        Self {
            scanner: Scanner::new(&grammar),
            grammar,
            buffers: Vec::new(),
            text: String::new(),
            max_line_length: DEFAULT_MAX_LINE_LENGTH,
        }
    }

    /// The tokenizer with lines longer than `bytes` left untokenized.
    pub fn with_max_line_length(mut self, bytes: usize) -> Self {
        self.max_line_length = bytes;
        self
    }

    /// The grammar tokenized with.
    pub fn grammar(&self) -> &Arc<Grammar> {
        &self.grammar
    }

    /// Tokenizes `line` (without its line break), starting in `state`, the
    /// state the line before it ended in, or `None` for a text's first line.
    pub fn tokenize_line(&mut self, line: &str, state: Option<&LineState>) -> Line {
        let mut tokens = Vec::new();
        let state = self.tokenize_line_with(line, state, &mut tokens);
        Line { tokens, state }
    }

    /// Tokenizes `line` as [`tokenize_line`](Self::tokenize_line) does,
    /// into `tokens`, which it clears first, returning the line's end state.
    /// Reusing `tokens` between lines saves an allocation per line.
    pub fn tokenize_line_into(
        &mut self,
        line: &str,
        state: Option<&LineState>,
        tokens: &mut Vec<Token>,
    ) -> LineState {
        tokens.clear();
        self.tokenize_line_with(line, state, tokens)
    }

    /// Tokenizes `line` as [`tokenize_line`](Self::tokenize_line) does,
    /// handing each token to `sink` as it is made, and returns the line's
    /// end state.
    pub fn tokenize_line_with(
        &mut self,
        line: &str,
        state: Option<&LineState>,
        sink: &mut dyn TokenSink,
    ) -> LineState {
        self.run(line, state, Some(sink))
    }

    /// The state `line` ends in, starting in `state`, without its tokens:
    /// the same state [`tokenize_line`](Self::tokenize_line) gives, for
    /// less, as a match's groups are not scoped. For the lines between a
    /// text's start and the part of it shown.
    pub fn advance_line(&mut self, line: &str, state: Option<&LineState>) -> LineState {
        self.run(line, state, None)
    }

    /// Tokenizes `line` from `state` into `sink`, if any.
    fn run(
        &mut self,
        line: &str,
        state: Option<&LineState>,
        sink: Option<&mut dyn TokenSink>,
    ) -> LineState {
        let mut stack = Stack::resume(&self.grammar, state);
        if line.len() > self.max_line_length {
            if let Some(sink) = sink {
                sink.token(Token {
                    start: 0,
                    end: line.len(),
                    scopes: stack.top().content_scopes.clone(),
                });
            }
            return stack.finish(state);
        }
        let mut text = std::mem::take(&mut self.text);
        text.clear();
        text.push_str(line);
        text.push('\n');
        let mut pass = Pass {
            grammar: &self.grammar,
            scanner: &mut self.scanner,
            buffers: &mut self.buffers,
            out: Emitter::new(sink, line.len()),
            nesting: 0,
        };
        let searched = pass.scanner.text(&text);
        let cursor = Cursor {
            at: 0,
            anchor: None,
            first_line: state.is_none(),
        };
        pass.tokenize(searched, cursor, &mut stack, true);
        pass.out.finish(&stack.top().content_scopes);
        self.text = text;
        stack.finish(state)
    }
}

// ========================================================================
// Pass Implementations
// ========================================================================

impl Pass<'_, '_> {
    /// Tokenizes `text` from `cursor` with `stack` open, first checking
    /// the open `while` regions when `check_while` says, until the text
    /// runs out, a rule stops it, or its steps do.
    fn tokenize(
        &mut self,
        text: Text<'_>,
        mut cursor: Cursor,
        stack: &mut Stack,
        check_while: bool,
    ) {
        if check_while {
            self.check_while(text, &mut cursor, stack);
        }
        let mut steps = STEP_ALLOWANCE + STEPS_PER_BYTE * text.len();
        let mut groups = self.buffers.pop().unwrap_or_default();
        while let Some(left) = steps.checked_sub(1) {
            steps = left;
            let Some(target) = self.earliest(text, cursor, stack, &mut groups) else {
                break;
            };
            let (start, end) = groups[0].unwrap_or((cursor.at, cursor.at));
            let found = Found {
                start,
                end,
                advanced: end > cursor.at,
            };
            let flow = match target {
                Target::End => self.close(text, &mut cursor, stack, &groups, found),
                Target::Rule(rule) => self.apply(rule, text, &mut cursor, stack, &groups, found),
            };
            if flow.is_break() {
                self.buffers.push(groups);
                return;
            }
            if found.advanced {
                cursor.at = end;
                cursor.first_line = false;
            }
        }
        self.buffers.push(groups);
        self.out.produce(&stack.top().content_scopes, text.len());
    }

    /// Checks each open `while` region against the text's start, outermost
    /// first, closing the first that fails and every region inside it.
    fn check_while(&mut self, text: Text<'_>, cursor: &mut Cursor, stack: &mut Stack) {
        let grammar = self.grammar;
        cursor.anchor = stack.top().begin_captured_eol.then_some(0);
        let regions = stack
            .positions(|frame| matches!(grammar.rule(frame.rule).kind, Kind::BeginWhile { .. }));
        let mut groups = self.buffers.pop().unwrap_or_default();
        for at in regions {
            let frame = stack.get(at);
            let Kind::BeginWhile {
                while_,
                while_captures,
                ..
            } = &grammar.rule(frame.rule).kind
            else {
                continue;
            };
            let end = frame.end.clone();
            let query = cursor.query(text);
            let found = self.scanner.matches_while(
                grammar,
                while_.pattern,
                end.as_ref(),
                query,
                &mut groups,
            );
            if !found {
                stack.truncate(at);
                break;
            }
            if let Some((start, end)) = groups[0] {
                let content = stack.get(at).content_scopes.clone();
                self.out.produce(&content, start);
                self.captures(
                    text,
                    cursor.first_line,
                    stack.view_to(at),
                    while_captures,
                    &groups,
                );
                self.out.produce(&content, end);
                cursor.anchor = Some(end);
                if end > cursor.at {
                    cursor.at = end;
                    cursor.first_line = false;
                }
            }
        }
        self.buffers.push(groups);
    }

    /// The earliest match at the cursor among the innermost region's
    /// candidates and those of the injections applying in its scopes, its
    /// groups written to `groups`.
    fn earliest(
        &mut self,
        text: Text<'_>,
        cursor: Cursor,
        stack: &Stack,
        groups: &mut Groups,
    ) -> Option<Target> {
        let grammar = self.grammar;
        let frame = stack.top();
        let query = cursor.query(text);
        let own = self
            .scanner
            .earliest(grammar, frame.rule, frame.end.as_ref(), query, groups);
        if grammar.injections.is_empty() {
            return own;
        }
        let applying = self.scanner.injections_in(grammar, &frame.content_scopes);
        let mut injected: Option<(usize, Target, i8)> = None;
        let mut injected_groups = self.buffers.pop().unwrap_or_default();
        let mut candidate = self.buffers.pop().unwrap_or_default();
        for &index in applying.iter() {
            let injection = &grammar.injections[index];
            let found = self
                .scanner
                .earliest(grammar, injection.rule, None, query, &mut candidate);
            let Some(target) = found.filter(|&target| target != Target::End) else {
                continue;
            };
            let Some(start) = match_start(&candidate) else {
                continue;
            };
            if injected.is_some_and(|(best, ..)| start >= best) {
                continue;
            }
            injected = Some((start, target, injection.priority));
            std::mem::swap(&mut injected_groups, &mut candidate);
            if start == cursor.at {
                break;
            }
        }
        let chosen = match (own, injected) {
            (own, None) => own,
            (None, Some((_, target, _))) => {
                std::mem::swap(groups, &mut injected_groups);
                Some(target)
            }
            (Some(own), Some((start, target, priority))) => {
                let earlier = match_start(groups).is_none_or(|own_start| {
                    start < own_start || (priority == -1 && start == own_start)
                });
                if earlier {
                    std::mem::swap(groups, &mut injected_groups);
                    Some(target)
                } else {
                    Some(own)
                }
            }
        };
        self.buffers.push(candidate);
        self.buffers.push(injected_groups);
        chosen
    }

    /// Closes the innermost region at its `end`, `found` with `groups`.
    fn close(
        &mut self,
        text: Text<'_>,
        cursor: &mut Cursor,
        stack: &mut Stack,
        groups: &Groups,
        found: Found,
    ) -> ControlFlow<()> {
        let grammar = self.grammar;
        let rule = stack.top().rule;
        self.out.produce(&stack.top().content_scopes, found.start);
        let top = stack.top_mut();
        top.content_scopes = top.name_scopes.clone();
        if let Kind::BeginEnd { end_captures, .. } = &grammar.rule(rule).kind {
            self.captures(text, cursor.first_line, stack.view(), end_captures, groups);
        }
        self.out.produce(&stack.top().content_scopes, found.end);
        let Some(closed) = stack.pop() else {
            // The root has no end to match; a grammar giving it one has
            // its line finished.
            return self.finish_line(text, stack);
        };
        cursor.anchor = closed.anchor;
        if !found.advanced && closed.entered == Some(cursor.at) {
            // Closed where it opened without advancing: the region stays
            // open, and the line ends there.
            stack.push(closed);
            return self.finish_line(text, stack);
        }
        ControlFlow::Continue(())
    }

    /// Applies `rule`, whose `match` or `begin` is `found` with `groups`.
    fn apply(
        &mut self,
        rule: RuleId,
        text: Text<'_>,
        cursor: &mut Cursor,
        stack: &mut Stack,
        groups: &Groups,
        found: Found,
    ) -> ControlFlow<()> {
        let grammar = self.grammar;
        let compiled = grammar.rule(rule);
        let opens_region = !matches!(compiled.kind, Kind::Match { .. });
        if opens_region && stack.depth() >= MAX_DEPTH {
            return self.finish_line(text, stack);
        }
        self.out.produce(&stack.top().content_scopes, found.start);
        let name_scopes = names::push_name(
            &stack.top().content_scopes,
            &compiled.name,
            text.content,
            groups,
        );
        stack.push(Open {
            frame: Frame {
                rule,
                end: None,
                begin_captured_eol: found.end == text.len(),
                name_scopes: name_scopes.clone(),
                content_scopes: name_scopes,
            },
            entered: Some(cursor.at),
            anchor: cursor.anchor,
        });
        match &compiled.kind {
            Kind::BeginEnd {
                begin_captures,
                end,
                ..
            }
            | Kind::BeginWhile {
                begin_captures,
                while_: end,
                ..
            } => {
                self.captures(
                    text,
                    cursor.first_line,
                    stack.view(),
                    begin_captures,
                    groups,
                );
                self.out.produce(&stack.top().content_scopes, found.end);
                cursor.anchor = Some(found.end);
                let top = stack.top_mut();
                top.content_scopes = names::push_name(
                    &top.name_scopes,
                    &compiled.content_name,
                    text.content,
                    groups,
                );
                if end.back_references {
                    let source = &grammar.pattern(end.pattern).source;
                    top.end = Some(names::fill_pattern(source, text.content, groups).into());
                }
                if !found.advanced && stack.reopened_in_place() {
                    // Opened again where it opened, without advancing: it
                    // would open itself forever.
                    stack.pop();
                    return self.finish_line(text, stack);
                }
                ControlFlow::Continue(())
            }
            Kind::Match { captures, .. } => {
                self.captures(text, cursor.first_line, stack.view(), captures, groups);
                self.out.produce(&stack.top().content_scopes, found.end);
                stack.pop();
                if !found.advanced {
                    // Neither advancing nor opening a region: the
                    // innermost region closes, and the line ends there.
                    stack.pop();
                    return self.finish_line(text, stack);
                }
                ControlFlow::Continue(())
            }
            Kind::IncludeOnly(_) | Kind::Deferred(_) | Kind::Pending => {
                stack.pop();
                ControlFlow::Continue(())
            }
        }
    }

    /// Gives the rest of `text` the innermost region's content scopes, and
    /// stops.
    fn finish_line(&mut self, text: Text<'_>, stack: &Stack) -> ControlFlow<()> {
        self.out.produce(&stack.top().content_scopes, text.len());
        ControlFlow::Break(())
    }

    /// Scopes the groups of a match by `captures`, `view` the regions open
    /// around it: groups nest, and a group with patterns of its own is
    /// tokenized again with them. Skipped when no tokens are wanted, as
    /// none of this changes the state.
    fn captures(
        &mut self,
        text: Text<'_>,
        first_line: bool,
        view: View<'_>,
        captures: &Captures,
        groups: &Groups,
    ) {
        if captures.is_empty() || !self.out.wants_tokens() {
            return;
        }
        let around = &view.top().content_scopes;
        let len = captures.len().min(groups.len());
        let match_end = groups[0].map_or(0, |(_, end)| end);
        let mut open: Vec<(Scopes, usize)> = Vec::new();
        for (capture, group) in captures[..len].iter().zip(&groups[..len]) {
            let (Some(capture), Some((start, end))) = (capture, *group) else {
                continue;
            };
            if start == end {
                continue;
            }
            if start > match_end {
                break;
            }
            while let Some((scopes, open_end)) = open.last() {
                if *open_end > start {
                    break;
                }
                self.out.produce(scopes, *open_end);
                open.pop();
            }
            let enclosing = open.last().map_or(around, |(scopes, _)| scopes);
            self.out.produce(enclosing, start);
            if let Some(rule) = capture.retokenize
                && self.nesting < MAX_CAPTURE_NESTING
            {
                let name_scopes = names::push_name(around, &capture.name, text.content, groups);
                let content_scopes =
                    names::push_name(&name_scopes, &capture.content_name, text.content, groups);
                let mut inner = view.to_stack();
                inner.push(Open {
                    frame: Frame {
                        rule,
                        end: None,
                        begin_captured_eol: false,
                        name_scopes,
                        content_scopes,
                    },
                    entered: Some(start),
                    anchor: None,
                });
                let part = self.scanner.text(&text.content[..end]);
                let cursor = Cursor {
                    at: start,
                    anchor: None,
                    first_line: first_line && start == 0,
                };
                self.nesting += 1;
                self.tokenize(part, cursor, &mut inner, false);
                self.nesting -= 1;
                continue;
            }
            if !matches!(capture.name, Name::None) {
                let base = open.last().map_or(around, |(scopes, _)| scopes);
                let scopes = names::push_name(base, &capture.name, text.content, groups);
                open.push((scopes, end));
            }
        }
        while let Some((scopes, end)) = open.pop() {
            self.out.produce(&scopes, end);
        }
    }
}

// ========================================================================
// Cursor Implementations
// ========================================================================

impl Cursor {
    /// The search of `text` from here.
    fn query<'t>(&self, text: Text<'t>) -> Query<'t> {
        Query {
            text,
            at: self.at,
            anchors: Anchors {
                a: self.first_line,
                g: self.anchor == Some(self.at),
            },
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Where the match `groups` holds starts.
fn match_start(groups: &Groups) -> Option<usize> {
    groups.first().copied().flatten().map(|(start, _)| start)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;

    /// A tokenizer for the grammar `json`, scoped `source.t`.
    fn tokenizer(json: &str) -> Tokenizer {
        let mut registry = Registry::new();
        registry.add_json(json).expect("a grammar");
        Tokenizer::new(registry.grammar("source.t").expect("added"))
    }

    /// The text and innermost scope of each token of `line`.
    fn tokens<'l>(tokenizer: &mut Tokenizer, line: &'l str) -> Vec<(&'l str, String)> {
        tokenizer
            .tokenize_line(line, None)
            .tokens
            .iter()
            .map(|token| {
                let scope = token.scopes.innermost().unwrap_or("").to_owned();
                (&line[token.start..token.end], scope)
            })
            .collect()
    }

    #[test]
    fn test_a_g_anchor_holds_only_where_the_region_opened() {
        // `\G` holds at 1, where `<` ended, so `x` at 2 is not `\Gx`: the
        // pattern's match is the `y` after it.
        let mut tokenizer = tokenizer(
            r#"{"scopeName": "source.t", "patterns": [{"begin": "<", "end": ">",
                "name": "r", "patterns": [{"match": "\\Gx|y", "name": "p"}]}]}"#,
        );
        let tokens = tokens(&mut tokenizer, "<zxy>");
        assert!(tokens.contains(&("y", "p".to_owned())), "{tokens:?}");
        assert!(!tokens.contains(&("x", "p".to_owned())), "{tokens:?}");
    }

    #[test]
    fn test_nesting_stops_at_the_depth_limit() {
        let mut tokenizer = tokenizer(
            r##"{"scopeName": "source.t", "patterns": [{"include": "#p"}],
                "repository": {"p": {"begin": "\\(", "end": "\\)", "name": "p",
                "patterns": [{"include": "#p"}]}}}"##,
        );
        let line = "(".repeat(MAX_DEPTH * 2);
        let tokenized = tokenizer.tokenize_line(&line, None);
        assert_eq!(tokenized.state.depth(), MAX_DEPTH);
        assert_eq!(tokenized.tokens.last().map(|t| t.end), Some(line.len()));
        let next = tokenizer.tokenize_line(&line, Some(&tokenized.state));
        assert_eq!(next.state.depth(), MAX_DEPTH, "nor across lines");
    }

    #[test]
    fn test_a_region_reopening_where_it_opened_ends_the_line() {
        // `(?=a)` opens `r` at 0 without advancing; inside, `$self` would
        // open it again at 0, and again, without end.
        let mut tokenizer = tokenizer(
            r#"{"scopeName": "source.t", "patterns": [{"begin": "(?=a)", "end": "b",
                "name": "r", "patterns": [{"include": "$self"}]}]}"#,
        );
        let tokenized = tokenizer.tokenize_line("ab", None);
        assert_eq!(tokenized.state.depth(), 2, "the first `r` stays open");
        assert_eq!(tokens(&mut tokenizer, "ab"), [("ab", "r".to_owned())]);
    }

    #[test]
    fn test_a_region_closing_where_it_opened_stays_open() {
        let mut tokenizer = tokenizer(
            r#"{"scopeName": "source.t", "patterns": [{"begin": "(?=a)",
                "end": "(?=a)", "name": "r"}]}"#,
        );
        let tokenized = tokenizer.tokenize_line("ab", None);
        assert_eq!(tokenized.state.depth(), 2);
        assert_eq!(tokens(&mut tokenizer, "ab"), [("ab", "r".to_owned())]);
    }

    #[test]
    fn test_a_match_that_does_not_advance_ends_the_line() {
        let mut tokenizer = tokenizer(
            r#"{"scopeName": "source.t", "patterns": [{"match": "(?=b)", "name": "m"},
                {"match": "b", "name": "b"}]}"#,
        );
        // The empty match at 1 ends the first token; the line ends there,
        // and `b` never takes its rule's scope.
        let root = "source.t".to_owned();
        assert_eq!(
            tokens(&mut tokenizer, "ab"),
            [("a", root.clone()), ("b", root)]
        );
    }

    #[test]
    fn test_a_line_past_the_limit_keeps_its_state() {
        let grammar = r#"{"scopeName": "source.t", "patterns": [{"begin": "<", "end": ">",
            "name": "r"}]}"#;
        let mut tokenizer = tokenizer(grammar).with_max_line_length(3);
        let open = tokenizer.tokenize_line("<", None).state;
        let long = tokenizer.tokenize_line("a>bc", Some(&open));
        assert_eq!(long.tokens.len(), 1);
        assert_eq!(long.tokens[0].scopes.innermost(), Some("r"));
        assert_eq!(long.state, open, "unchanged");
    }

    #[test]
    fn test_a_while_region_lasts_while_its_lines_match() {
        let mut tokenizer = tokenizer(
            r#"{"scopeName": "source.t", "patterns": [{"begin": ">", "while": "^>",
                "name": "q"}]}"#,
        );
        let first = tokenizer.tokenize_line(">a", None);
        let second = tokenizer.tokenize_line(">b", Some(&first.state));
        let third = tokenizer.tokenize_line("c", Some(&second.state));
        assert_eq!(first.state.depth(), 2);
        assert_eq!(second.state, first.state, "unchanged, so handed back");
        assert_eq!(third.state.depth(), 1, "closed by a line not matching");
        assert_eq!(third.tokens[0].scopes.innermost(), Some("source.t"));
    }

    #[test]
    fn test_a_sink_receives_the_tokens_a_line_has() {
        /// Counts tokens and checks they arrive in order.
        struct Counting(usize, usize);
        impl TokenSink for Counting {
            fn token(&mut self, token: Token) {
                assert_eq!(token.start, self.1, "contiguous");
                self.1 = token.end;
                self.0 += 1;
            }
        }
        let grammar = r#"{"scopeName": "source.t", "patterns": [{"match": "a", "name": "a"}]}"#;
        let mut tokenizer = tokenizer(grammar);
        let mut counting = Counting(0, 0);
        tokenizer.tokenize_line_with("xax", None, &mut counting);
        assert_eq!(
            counting.0,
            tokenizer.tokenize_line("xax", None).tokens.len()
        );
        assert_eq!(counting.1, 3, "to the line's end");
    }

    #[test]
    fn test_random_grammars_keep_every_invariant() {
        let mut checked = 0;
        for seed in 0..400 {
            let mut registry = Registry::new();
            registry
                .add_json(&crate::fuzz::grammar(seed))
                .expect("valid JSON");
            let Ok(grammar) = registry.grammar("source.f") else {
                continue;
            };
            let text = crate::fuzz::text(seed);
            let mut tokenizer = Tokenizer::new(grammar.clone());
            let mut again = Tokenizer::new(grammar);
            let mut state = None;
            for line in text.lines() {
                let tokenized = tokenizer.tokenize_line(line, state.as_ref());
                let mut end = 0;
                for token in &tokenized.tokens {
                    assert_eq!(token.start, end, "seed {seed}: contiguous on {line:?}");
                    assert!(
                        token.end > token.start || line.is_empty(),
                        "seed {seed}: empty token"
                    );
                    end = token.end;
                }
                assert_eq!(end, line.len(), "seed {seed}: covers {line:?}");
                assert!(tokenized.state.depth() <= MAX_DEPTH, "seed {seed}");
                let repeated = again.tokenize_line(line, state.as_ref());
                assert_eq!(
                    repeated.tokens, tokenized.tokens,
                    "seed {seed}: deterministic"
                );
                let advanced = again.advance_line(line, state.as_ref());
                assert_eq!(
                    advanced, tokenized.state,
                    "seed {seed}: advance_line agrees"
                );
                state = Some(tokenized.state);
            }
            checked += 1;
        }
        assert!(checked > 300, "too few grammars compiled: {checked}");
    }
}
