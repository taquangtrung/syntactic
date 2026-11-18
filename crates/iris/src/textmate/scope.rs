//! Scope stacks: the scopes a token sits in, outermost first, as a list
//! shared between tokens and between lines, so pushing a scope makes one
//! node and copying a stack copies one pointer.

use std::fmt;
use std::sync::Arc;

// ========================================================================
// Data Structures
// ========================================================================

/// The scopes a token sits in, from the grammar's root scope inward
/// (`source.rust`, `meta.function.rust`, `entity.name.function.rust`).
/// Cheap to clone: stacks share their outer scopes.
#[derive(Clone, Default)]
pub struct Scopes(Option<Arc<Node>>);

/// One scope of a stack and the stack around it.
struct Node {
    /// How many scopes the stack holds, this one included.
    depth: u32,
    /// The stack around this scope, `None` at the root.
    parent: Option<Arc<Node>>,
    /// The scope's name.
    scope: Arc<str>,
}

// ========================================================================
// Scopes Implementations
// ========================================================================

impl Scopes {
    /// The stack with `scope` pushed inside it.
    pub(crate) fn push(&self, scope: Arc<str>) -> Self {
        let depth = self.0.as_ref().map_or(0, |node| node.depth) + 1;
        Self(Some(Arc::new(Node {
            depth,
            parent: self.0.clone(),
            scope,
        })))
    }

    /// How many scopes the stack holds.
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |node| node.depth as usize)
    }

    /// Whether the stack holds no scope.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The innermost scope, or `None` for an empty stack.
    pub fn innermost(&self) -> Option<&str> {
        self.0.as_deref().map(|node| &*node.scope)
    }

    /// The scopes from the innermost outward.
    pub fn iter_inner_first(&self) -> impl Iterator<Item = &str> {
        let mut node = self.0.as_deref();
        std::iter::from_fn(move || {
            let current = node?;
            node = current.parent.as_deref();
            Some(&*current.scope)
        })
    }

    /// The scopes from the root inward, as owned names.
    pub fn to_vec(&self) -> Vec<&str> {
        let mut scopes: Vec<&str> = self.iter_inner_first().collect();
        scopes.reverse();
        scopes
    }

    /// The identity of the stack's list: equal for clones of one stack,
    /// and unique while the stack is alive.
    pub(crate) fn identity(&self) -> usize {
        self.0.as_ref().map_or(0, |node| Arc::as_ptr(node) as usize)
    }

    /// Whether two stacks are one shared list, which makes them equal.
    fn same_list(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl PartialEq for Scopes {
    fn eq(&self, other: &Self) -> bool {
        if self.same_list(other) {
            return true;
        }
        if self.len() != other.len() {
            return false;
        }
        let (mut a, mut b) = (self.0.as_deref(), other.0.as_deref());
        while let (Some(x), Some(y)) = (a, b) {
            if std::ptr::eq(x, y) {
                return true;
            }
            if x.scope != y.scope {
                return false;
            }
            (a, b) = (x.parent.as_deref(), y.parent.as_deref());
        }
        true
    }
}

impl Eq for Scopes {}

impl fmt::Debug for Scopes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.to_vec()).finish()
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(scopes: &[&str]) -> Scopes {
        scopes.iter().fold(Scopes::default(), |stack, scope| {
            stack.push(Arc::from(*scope))
        })
    }

    #[test]
    fn test_stacks_built_apart_are_equal_by_their_scopes() {
        assert_eq!(
            stack(&["source.a", "string.a"]),
            stack(&["source.a", "string.a"])
        );
        assert_ne!(
            stack(&["source.a", "string.a"]),
            stack(&["source.a", "comment.a"])
        );
        assert_ne!(stack(&["source.a"]), stack(&["source.a", "string.a"]));
    }

    #[test]
    fn test_a_stack_lists_its_scopes_from_the_root_inward() {
        let scopes = stack(&["source.a", "meta.a", "string.a"]);
        assert_eq!(scopes.to_vec(), ["source.a", "meta.a", "string.a"]);
        assert_eq!(scopes.innermost(), Some("string.a"));
        assert_eq!(scopes.len(), 3);
    }
}
