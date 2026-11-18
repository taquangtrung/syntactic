//! What a line leaves open for the next: the stack of open regions, as a
//! [`LineState`] between lines and as a [`Stack`] while a line is
//! tokenized, which also knows where on the line each region opened.

use std::sync::Arc;

use super::grammar::{Grammar, RuleId};
use super::scope::Scopes;

// ========================================================================
// Data Structures
// ========================================================================

/// The regions open at a line's end: what the next line starts from. Cheap
/// to clone and compare; a line that changes nothing hands back the state
/// it was given.
#[derive(Clone, Debug)]
pub struct LineState(Arc<[Frame]>);

/// One open region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The region's rule.
    pub rule: RuleId,
    /// Its `end` or `while` pattern resolved from its `begin` match, when
    /// that pattern refers to `begin`'s groups.
    pub end: Option<Arc<str>>,
    /// Whether its `begin` match reached the end of its line.
    pub begin_captured_eol: bool,
    /// The scopes of the region's `begin` and `end`.
    pub name_scopes: Scopes,
    /// The scopes of the text inside the region.
    pub content_scopes: Scopes,
}

/// An open region while a line is tokenized, with what about it holds on
/// this line only.
#[derive(Clone, Debug)]
pub(crate) struct Open {
    /// The region.
    pub frame: Frame,
    /// Where on this line it opened; `None` for one open when the line
    /// began.
    pub entered: Option<usize>,
    /// The anchor position when it opened, given back when it closes.
    pub anchor: Option<usize>,
}

/// The regions open while a line is tokenized, the root always among them.
#[derive(Clone, Debug)]
pub(crate) struct Stack {
    /// The grammar's root region, never closed.
    root: Open,
    /// The regions opened inside it, innermost last.
    inner: Vec<Open>,
}

/// The regions from the root to one of them, as a capture retokenized
/// inside that one sees them.
#[derive(Clone, Copy)]
pub(crate) struct View<'s> {
    /// The root region.
    root: &'s Open,
    /// The regions from the root's child to the one seen from.
    inner: &'s [Open],
}

// ========================================================================
// LineState Implementations
// ========================================================================

impl PartialEq for LineState {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Eq for LineState {}

impl LineState {
    /// How many regions are open, the grammar's root included.
    pub fn depth(&self) -> usize {
        self.0.len()
    }

    /// The scopes text at the start of the next line sits in.
    pub fn scopes(&self) -> &Scopes {
        // A state is made from a stack, which always holds its root.
        &self.0[self.0.len() - 1].content_scopes
    }
}

// ========================================================================
// Open Implementations
// ========================================================================

impl Open {
    /// `frame`, open since before the line began.
    fn resumed(frame: &Frame) -> Self {
        Self {
            frame: frame.clone(),
            entered: None,
            anchor: None,
        }
    }
}

// ========================================================================
// Stack Implementations
// ========================================================================

impl Stack {
    /// The regions `state` left open, or for a text's first line the root
    /// region of `grammar` alone.
    pub(crate) fn resume(grammar: &Grammar, state: Option<&LineState>) -> Self {
        let mut frames = state.into_iter().flat_map(|state| state.0.iter());
        let Some(root) = frames.next() else {
            let scopes = grammar.root_scopes();
            let root = Frame {
                rule: grammar.root,
                end: None,
                begin_captured_eol: false,
                name_scopes: scopes.clone(),
                content_scopes: scopes,
            };
            return Self {
                root: Open::resumed(&root),
                inner: Vec::new(),
            };
        };
        Self {
            root: Open::resumed(root),
            inner: frames.map(Open::resumed).collect(),
        }
    }

    /// The state the line ends in: `previous` itself when the line left it
    /// unchanged.
    pub(crate) fn finish(self, previous: Option<&LineState>) -> LineState {
        let frames: Vec<Frame> = std::iter::once(self.root)
            .chain(self.inner)
            .map(|open| open.frame)
            .collect();
        match previous {
            Some(previous) if *previous.0 == *frames => previous.clone(),
            _ => LineState(frames.into()),
        }
    }

    /// How many regions are open, the root included.
    pub(crate) fn depth(&self) -> usize {
        self.inner.len() + 1
    }

    /// The innermost region.
    pub(crate) fn top(&self) -> &Frame {
        &self.inner.last().unwrap_or(&self.root).frame
    }

    /// The innermost region, to change.
    pub(crate) fn top_mut(&mut self) -> &mut Frame {
        &mut self.inner.last_mut().unwrap_or(&mut self.root).frame
    }

    /// The region `at` regions in from the root, which is `0`.
    pub(crate) fn get(&self, at: usize) -> &Frame {
        match at {
            0 => &self.root.frame,
            _ => &self.inner[at - 1].frame,
        }
    }

    /// Opens `open` inside the innermost region.
    pub(crate) fn push(&mut self, open: Open) {
        self.inner.push(open);
    }

    /// Closes the innermost region, unless it is the root.
    pub(crate) fn pop(&mut self) -> Option<Open> {
        self.inner.pop()
    }

    /// Closes every region `at` or more regions in from the root, the root
    /// itself staying open.
    pub(crate) fn truncate(&mut self, at: usize) {
        self.inner.truncate(at.saturating_sub(1));
    }

    /// The regions from the root to the innermost.
    pub(crate) fn view(&self) -> View<'_> {
        self.view_to(self.inner.len())
    }

    /// The regions from the root to the one `at` regions in.
    pub(crate) fn view_to(&self, at: usize) -> View<'_> {
        View {
            root: &self.root,
            inner: &self.inner[..at],
        }
    }

    /// Whether the region just opened repeats the rule of a region opened
    /// at the same place, with only regions opened there in between: one
    /// that would open itself again without end.
    pub(crate) fn reopened_in_place(&self) -> bool {
        let Some((opened, below)) = self.inner.split_last() else {
            return false;
        };
        std::iter::once(&self.root)
            .chain(below)
            .rev()
            .take_while(|open| open.entered == opened.entered)
            .any(|open| open.frame.rule == opened.frame.rule)
    }

    /// The indices, from the root's `0`, of the regions `keep` holds for.
    pub(crate) fn positions(&self, mut keep: impl FnMut(&Frame) -> bool) -> Vec<usize> {
        std::iter::once(&self.root)
            .chain(&self.inner)
            .enumerate()
            .filter(|(_, open)| keep(&open.frame))
            .map(|(at, _)| at)
            .collect()
    }
}

// ========================================================================
// View Implementations
// ========================================================================

impl View<'_> {
    /// The region seen from.
    pub(crate) fn top(&self) -> &Frame {
        &self.inner.last().unwrap_or(self.root).frame
    }

    /// The regions seen, as a stack of their own.
    pub(crate) fn to_stack(self) -> Stack {
        Stack {
            root: self.root.clone(),
            inner: self.inner.to_vec(),
        }
    }
}
