//! The grammars a host knows, by scope: added as text, compiled on request,
//! each compiled grammar holding every grammar it includes.

use std::collections::HashMap;
#[cfg(feature = "grammars")]
use std::fmt;
use std::sync::Arc;
#[cfg(feature = "grammars")]
use std::sync::OnceLock;

#[cfg(feature = "grammars")]
use syntactic_grammars::{BUNDLED, Bundled, Format};

use super::analysis::Analysis;
use super::grammar::{self, Grammar};
use super::plist;
use super::raw::RawGrammar;
use crate::error::Error;

// ========================================================================
// Data Structures
// ========================================================================

/// The grammars a host knows, by scope name, and which grammars inject
/// themselves into which.
///
/// ```
/// use syntactic::{Registry, Tokenizer};
///
/// let mut registry = Registry::new();
/// registry
///     .add_json(r#"{"scopeName": "source.a", "patterns": [{"match": "a+", "name": "letters.a"}]}"#)
///     .expect("a grammar");
/// let grammar = registry.grammar("source.a").expect("added");
/// let mut tokenizer = Tokenizer::new(grammar);
/// let line = tokenizer.tokenize_line("baa", None);
/// assert_eq!(line.tokens[1].scopes.to_vec(), ["source.a", "letters.a"]);
/// ```
#[derive(Clone, Debug, Default)]
pub struct Registry {
    /// What an earlier run worked out about patterns, handed to each
    /// grammar compiled.
    analysis: Option<Arc<Analysis>>,
    /// Each grammar as written, by scope.
    grammars: HashMap<Arc<str>, Written>,
    /// The grammars injected into each scope, in the order added.
    injectors: HashMap<String, Vec<String>>,
}

/// A grammar as written: read when added, or bundled and read on first use.
#[derive(Clone, Debug)]
enum Written {
    /// A bundled grammar, read the first time it is asked for.
    #[cfg(feature = "grammars")]
    Bundled(Arc<Unread>),
    /// A grammar read when it was added.
    Read(Arc<RawGrammar>),
}

/// A bundled grammar's text, and the grammar once read from it.
#[cfg(feature = "grammars")]
struct Unread {
    /// The grammar's text and format.
    bundled: &'static Bundled,
    /// The grammar read, once asked for.
    read: OnceLock<Arc<RawGrammar>>,
}

// ========================================================================
// Registry Implementations
// ========================================================================

impl Registry {
    /// A registry with no grammars.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with every grammar bundled with Syntactic, VS Code's and those
    /// of languages it has none for, each injected where its extension
    /// injects it.
    /// Each grammar is read the first time it is asked for, so making
    /// one costs little; keep it, so each is read once.
    #[cfg(feature = "grammars")]
    pub fn bundled() -> Self {
        let mut registry = Self::new();
        for bundled in BUNDLED {
            let unread = Unread {
                bundled,
                read: OnceLock::new(),
            };
            let written = Written::Bundled(Arc::new(unread));
            registry.grammars.insert(Arc::from(bundled.scope), written);
            for target in bundled.inject_to {
                registry.inject(bundled.scope, target);
            }
        }
        registry
    }

    /// Adds the grammar written as JSON (a `.tmLanguage.json`), replacing
    /// one of the same scope; returns its scope.
    pub fn add_json(&mut self, json: &str) -> Result<String, Error> {
        self.add(&serde_json::from_str(json)?)
    }

    /// Adds the grammar written as an XML property list (a `.tmLanguage`),
    /// replacing one of the same scope; returns its scope.
    pub fn add_plist(&mut self, xml: &str) -> Result<String, Error> {
        self.add(&plist::parse(xml)?)
    }

    /// Injects the grammar of scope `injector` into grammars of scope
    /// `target`, where its `injectionSelector` matches: VS Code's
    /// `injectTo`. Takes effect for grammars compiled after.
    pub fn inject(&mut self, injector: &str, target: &str) {
        let injectors = self.injectors.entry(target.to_owned()).or_default();
        if !injectors.iter().any(|known| known == injector) {
            injectors.push(injector.to_owned());
        }
    }

    /// The grammar of `scope`, compiled with every grammar it includes that
    /// was added. Compiling resolves the rule tree; patterns compile as
    /// tokenizing first needs them. Keep the result: each call compiles
    /// anew.
    pub fn grammar(&self, scope: &str) -> Result<Arc<Grammar>, Error> {
        grammar::compile(self, scope)
            .map(Arc::new)
            .ok_or_else(|| Error::UnknownScope(scope.to_owned()))
    }

    /// Hands `analysis`, what an earlier run's grammars worked out about
    /// their patterns ([`Grammar::analysis`]), to the grammars compiled
    /// from now on, so they skip working it out again.
    pub fn restore(&mut self, analysis: Analysis) {
        self.analysis = Some(Arc::new(analysis));
    }

    /// What an earlier run worked out, restored.
    pub(crate) fn analysis(&self) -> Option<Arc<Analysis>> {
        self.analysis.clone()
    }

    /// Whether a grammar of `scope` was added.
    pub fn contains(&self, scope: &str) -> bool {
        self.grammars.contains_key(scope)
    }

    /// The scopes of the grammars added, in no particular order.
    pub fn scopes(&self) -> impl Iterator<Item = &str> {
        self.grammars.keys().map(|scope| &**scope)
    }

    /// The grammar of `scope` as written.
    pub(crate) fn raw(&self, scope: &str) -> Option<Arc<RawGrammar>> {
        self.grammars.get(scope).map(Written::raw)
    }

    /// The grammars injected into `scope`.
    pub(crate) fn injectors_of(&self, scope: &str) -> &[String] {
        self.injectors.get(scope).map_or(&[], Vec::as_slice)
    }

    /// Adds the grammar `value`, returning its scope.
    fn add(&mut self, value: &serde_json::Value) -> Result<String, Error> {
        let grammar = RawGrammar::from_value(value)?;
        let scope = grammar.scope_name.to_string();
        let written = Written::Read(Arc::new(grammar));
        self.grammars.insert(Arc::from(scope.as_str()), written);
        Ok(scope)
    }
}

// ========================================================================
// Unread Implementations
// ========================================================================

#[cfg(feature = "grammars")]
impl Unread {
    /// The grammar, read from its text the first time.
    fn raw(&self) -> Arc<RawGrammar> {
        let read = self.read.get_or_init(|| {
            let value = match self.bundled.format {
                Format::Json => serde_json::from_str(self.bundled.source).map_err(Error::from),
                Format::Plist => plist::parse(self.bundled.source),
            };
            let grammar = value.and_then(|value| RawGrammar::from_value(&value));
            Arc::new(grammar.expect("a bundled grammar reads"))
        });
        Arc::clone(read)
    }
}

#[cfg(feature = "grammars")]
impl fmt::Debug for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scope = self.bundled.scope;
        f.debug_struct("Unread")
            .field("scope", &scope)
            .finish_non_exhaustive()
    }
}

// ========================================================================
// Written Implementations
// ========================================================================

impl Written {
    /// The grammar as written, read now if it was not yet.
    fn raw(&self) -> Arc<RawGrammar> {
        match self {
            #[cfg(feature = "grammars")]
            Self::Bundled(unread) => unread.raw(),
            Self::Read(grammar) => Arc::clone(grammar),
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(all(test, feature = "grammars"))]
mod tests {
    use super::*;
    use crate::Tokenizer;

    #[test]
    fn test_every_bundled_grammar_reads_under_its_bundled_scope() {
        let registry = Registry::bundled();
        for bundled in BUNDLED {
            let raw = registry.raw(bundled.scope).expect("bundled");
            assert_eq!(&*raw.scope_name, bundled.scope);
        }
    }

    #[test]
    fn test_an_added_grammar_replaces_a_bundled_one_of_its_scope() {
        let mut registry = Registry::bundled();
        let json = r#"{"scopeName": "source.rust", "patterns": [{"match": "z", "name": "zed"}]}"#;
        registry.add_json(json).expect("a grammar");
        let mut tokenizer = Tokenizer::new(registry.grammar("source.rust").expect("added"));
        let line = tokenizer.tokenize_line("z", None);
        assert_eq!(line.tokens[0].scopes.innermost(), Some("zed"));
    }
}
