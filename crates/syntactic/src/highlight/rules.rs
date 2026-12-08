//! A theme's scope rules, as VS Code's themes write them: each a path of
//! scopes, outermost first, and an optional path after ` - ` the text must
//! not sit in. Each scope of a path matches a scope it names or one inside
//! it (`comment` matches `comment.line.rust`), in order through the stack.
//!
//! How closely a rule matches decides between the rules that do, as in a
//! VS Code theme: a match on a deeper scope beats one on a shallower scope,
//! and on the same scope a longer name beats a shorter one; between rules
//! that match as closely, the later one wins.

// ========================================================================
// Constants
// ========================================================================

/// What a scope one deeper in the stack multiplies a match's weight by:
/// more than the most parts a scope's name has, so depth always decides
/// first.
const DEPTH_WEIGHT: f64 = 16.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A theme's scope rules, in its order, matched against the scopes a token
/// sits in: a host styles a token by the rule that fits it most closely.
#[derive(Clone, Debug)]
pub struct ScopeRules {
    /// Each rule, parsed; `None` for one naming no scope, which matches
    /// nothing.
    rules: Vec<Option<Rule>>,
}

/// One rule, parsed.
#[derive(Clone, Debug)]
struct Rule {
    /// The scopes the text must sit in, outermost first.
    path: Vec<Box<str>>,
    /// The scopes it must not sit in, outermost first, if any.
    excluded: Option<Vec<Box<str>>>,
}

// ========================================================================
// ScopeRules Implementations
// ========================================================================

impl ScopeRules {
    /// The rules `selectors` write, in their order (`"comment"`,
    /// `"source.rust entity.name.function"`, `"string - comment"`).
    pub fn new<'a>(selectors: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            rules: selectors.into_iter().map(Rule::parse).collect(),
        }
    }

    /// How many rules there are.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The index of the rule that fits a token sitting in `stack`, its
    /// scopes outermost first, most closely; `None` where none matches.
    pub fn best(&self, stack: &[&str]) -> Option<usize> {
        self.best_among(stack, |_| true)
    }

    /// The same among the rules whose index `keep` accepts: for a host that
    /// takes a token's color and its weight from different rules.
    pub fn best_among(&self, stack: &[&str], keep: impl Fn(usize) -> bool) -> Option<usize> {
        let mut best: Option<(usize, f64)> = None;
        for (index, rule) in self.rules.iter().enumerate() {
            if !keep(index) {
                continue;
            }
            let Some(power) = rule.as_ref().and_then(|rule| rule.power(stack)) else {
                continue;
            };
            if best.is_none_or(|(_, best_power)| power >= best_power) {
                best = Some((index, power));
            }
        }
        best.map(|(index, _)| index)
    }
}

// ========================================================================
// Rule Implementations
// ========================================================================

impl Rule {
    /// The rule `text` writes, or `None` for one with no scope.
    fn parse(text: &str) -> Option<Self> {
        let (path, excluded) = match text.split_once(" - ") {
            Some((path, excluded)) => (path, Some(excluded)),
            None => (text, None),
        };
        let path: Vec<Box<str>> = path.split_whitespace().map(Box::from).collect();
        let excluded = excluded
            .map(|excluded| {
                excluded
                    .split_whitespace()
                    .map(Box::from)
                    .collect::<Vec<_>>()
            })
            .filter(|excluded| !excluded.is_empty());
        (!path.is_empty()).then_some(Self { path, excluded })
    }

    /// How closely the rule matches text sitting in `stack`, outermost
    /// first, or `None` where it does not match.
    fn power(&self, stack: &[&str]) -> Option<f64> {
        let power = path_power(&self.path, stack)?;
        match &self.excluded {
            Some(excluded) if path_power(excluded, stack).is_some() => None,
            _ => Some(power),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// How closely `path` matches `stack`: its last scope against the deepest
/// scope it can match, each one before it against a scope further out, or
/// `None` where some scope of the path finds none.
fn path_power(path: &[Box<str>], stack: &[&str]) -> Option<f64> {
    let mut power = 0.0;
    let mut below = stack.len();
    for wanted in path.iter().rev() {
        let depth = stack[..below]
            .iter()
            .rposition(|scope| names(wanted, scope))?;
        let parts = wanted.split('.').count() as f64;
        power += parts * DEPTH_WEIGHT.powi(depth as i32);
        below = depth;
    }
    Some(power)
}

/// Whether `wanted` names `scope` or a scope it holds: the whole name, or a
/// prefix of it ending at a dot.
fn names(wanted: &str, scope: &str) -> bool {
    scope
        .strip_prefix(wanted)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// How closely the one rule `selector` matches `stack`.
    fn power(selector: &str, stack: &[&str]) -> Option<f64> {
        Rule::parse(selector).expect("a rule").power(stack)
    }

    #[test]
    fn test_a_scope_matches_itself_and_the_scopes_inside_it_only_at_a_dot() {
        assert!(names("comment", "comment.line.rust"));
        assert!(names("comment.line", "comment.line"));
        assert!(!names("comment", "comments.line"));
        assert!(!names("comment.line.rust", "comment.line"));
    }

    #[test]
    fn test_a_deeper_or_longer_match_is_closer_and_an_exclusion_rules_a_stack_out() {
        let stack = [
            "source.rust",
            "comment.line.rust",
            "punctuation.definition.comment",
        ];
        let comment = power("comment", &stack).expect("matches a scope further out");
        let punctuation = power("punctuation", &stack).expect("matches the innermost");
        assert!(punctuation > comment, "deeper wins");
        let longer = power("comment.line", &stack).expect("matches");
        assert!(longer > comment, "longer wins on the same scope");
        let path = power("source comment", &stack).expect("a path in order");
        assert!(path > comment, "a parent matched too counts");
        assert_eq!(power("comment source", &stack), None, "out of order");
        assert_eq!(power("comment - punctuation", &stack), None);
        assert!(power("comment - string", &stack).is_some());
    }

    #[test]
    fn test_the_closest_rule_wins_a_later_one_a_tie_and_a_host_may_keep_only_some() {
        let rules = ScopeRules::new(["comment", "", "comment.line", "string", "comment.line"]);
        let stack = ["source.rust", "comment.line.rust"];
        assert_eq!(rules.best(&stack), Some(4), "the closest, the later of two");
        assert_eq!(rules.best_among(&stack, |index| index < 3), Some(2));
        assert_eq!(rules.best_among(&stack, |index| index == 0), Some(0));
        assert_eq!(rules.best(&["source.rust"]), None, "no rule matches");
        assert_eq!(
            rules.len(),
            5,
            "a rule naming no scope still holds its place"
        );
    }
}
