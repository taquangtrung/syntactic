//! The grammars a host knows, by scope: added as text, compiled on request,
//! each compiled grammar holding every grammar it includes.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "grammars")]
use syntactic_grammars::{BUNDLED, Format};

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
    grammars: HashMap<Arc<str>, Arc<RawGrammar>>,
    /// The grammars injected into each scope, in the order added.
    injectors: HashMap<String, Vec<String>>,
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
    /// Reads them all: keep it rather than make one per use.
    #[cfg(feature = "grammars")]
    pub fn bundled() -> Self {
        let mut registry = Self::new();
        for grammar in BUNDLED {
            let added = match grammar.format {
                Format::Json => registry.add_json(grammar.source),
                Format::Plist => registry.add_plist(grammar.source),
            };
            added.expect("a bundled grammar reads");
            for target in grammar.inject_to {
                registry.inject(grammar.scope, target);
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
        self.grammars.get(scope).cloned()
    }

    /// The grammars injected into `scope`.
    pub(crate) fn injectors_of(&self, scope: &str) -> &[String] {
        self.injectors.get(scope).map_or(&[], Vec::as_slice)
    }

    /// Adds the grammar `value`, returning its scope.
    fn add(&mut self, value: &serde_json::Value) -> Result<String, Error> {
        let grammar = RawGrammar::from_value(value)?;
        let scope = grammar.scope_name.to_string();
        self.grammars
            .insert(grammar.scope_name.clone(), Arc::new(grammar));
        Ok(scope)
    }
}
