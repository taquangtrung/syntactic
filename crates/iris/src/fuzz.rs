//! Random grammars and texts for tests, from a seed: rules of every kind
//! nested and including one another, with patterns that match empty, look
//! around, anchor with `^`, `$`, and `\G`, refer to `begin`'s groups, and
//! give captures patterns of their own, on texts made of the characters
//! those patterns name. Each seed always gives the same grammar and text.

use serde_json::{Value, json};

// ========================================================================
// Constants
// ========================================================================

/// Patterns a rule may match with.
const PATTERNS: &[&str] = &[
    "a", "b", "ab", "<", ">", "x+", "[ab]", r"\s+", "(a)(b)?", "(?=a)", "(?!b)", "^a", "a$",
    r"\Ga", r"\G", "", "(?<=a)b", r"\b\w+", ".", "(x)|(y)", r"\A", "$",
];

/// `end` and `while` patterns, some referring to `begin`'s groups.
const ENDS: &[&str] = &[">", "b", "$", "(?=x)", r"\1", "^", r"\G", "(?!a)", "a|>"];

/// The characters texts are made of.
const ALPHABET: &[char] = &['a', 'b', 'x', 'y', '<', '>', ' ', '\t', 'é'];

/// How deep rules nest.
const MAX_NESTING: u32 = 3;

// ========================================================================
// Data Structures
// ========================================================================

/// A small deterministic random number generator (xorshift).
pub(crate) struct Rng(u64);

// ========================================================================
// Rng Implementations
// ========================================================================

impl Rng {
    /// The generator for `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// A number below `bound`.
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    /// Whether a one-in-`odds` chance came up.
    fn chance(&mut self, odds: usize) -> bool {
        self.below(odds) == 0
    }

    /// One of `items`.
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The grammar of `seed`, as JSON, scoped `source.f`.
pub(crate) fn grammar(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let repository: serde_json::Map<String, Value> = (0..3)
        .map(|index| (format!("r{index}"), rule(&mut rng, 1)))
        .collect();
    json!({
        "scopeName": "source.f",
        "patterns": rules(&mut rng, 0),
        "repository": repository,
    })
    .to_string()
}

/// The text of `seed`: a few lines of the alphabet's characters.
pub(crate) fn text(seed: u64) -> String {
    let mut rng = Rng::new(seed ^ 0xA5A5);
    let lines = 1 + rng.below(6);
    let mut text = String::new();
    for _ in 0..lines {
        for _ in 0..rng.below(24) {
            text.push(ALPHABET[rng.below(ALPHABET.len())]);
        }
        text.push('\n');
    }
    text
}

/// Rules for a list at `depth`.
fn rules(rng: &mut Rng, depth: u32) -> Vec<Value> {
    (0..1 + rng.below(4)).map(|_| rule(rng, depth)).collect()
}

/// One rule at `depth`: an include, a match, a begin/end, or a begin/while.
fn rule(rng: &mut Rng, depth: u32) -> Value {
    let name = format!("s{}.f", rng.below(5));
    if depth >= MAX_NESTING || rng.chance(4) {
        return match rng.below(3) {
            0 => json!({"include": "$self"}),
            1 => json!({"include": format!("#r{}", rng.below(4))}),
            _ => {
                json!({"match": rng.pick(PATTERNS), "name": name, "captures": captures(rng, depth)})
            }
        };
    }
    let begin = rng.pick(PATTERNS);
    let patterns = rules(rng, depth + 1);
    let mut region = json!({
        "begin": begin,
        "name": name,
        "contentName": format!("c{}.f", rng.below(3)),
        "beginCaptures": captures(rng, depth),
        "patterns": patterns,
    });
    if rng.chance(3) {
        region["while"] = json!(rng.pick(ENDS));
    } else {
        region["end"] = json!(rng.pick(ENDS));
        region["endCaptures"] = captures(rng, depth);
        if rng.chance(4) {
            region["applyEndPatternLast"] = json!(1);
        }
    }
    region
}

/// Captures for groups 0 to 2, some with patterns of their own.
fn captures(rng: &mut Rng, depth: u32) -> Value {
    let mut captures = serde_json::Map::new();
    for group in 0..3 {
        if !rng.chance(2) {
            continue;
        }
        let mut capture = json!({"name": format!("g{group}.$1.f")});
        if depth < MAX_NESTING && rng.chance(4) {
            capture["patterns"] = json!(rules(rng, MAX_NESTING));
        }
        captures.insert(group.to_string(), capture);
    }
    Value::Object(captures)
}
