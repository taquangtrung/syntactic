//! Compiled grammars: a grammar and every grammar it includes, flattened
//! into one arena of rules with every `include` resolved, as VS Code
//! resolves them. Compiling resolves the rule tree only; each pattern is
//! compiled to a regex the first time a search needs it, once even when
//! several threads ask at once, so a grammar costs little until it is used
//! and parts of it a file never reaches cost nothing.

use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use memchr::memmem::Finder;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use super::analysis::Analysis;
use super::raw::{RawCaptures, RawGrammar, RawRule, Repository};
use super::regex::{self, Regex};
use super::registry::Registry;
use super::scope::Scopes;
use super::selector::{self, Matcher};

// ========================================================================
// Constants
// ========================================================================

/// The `end` VS Code gives a region that has none: a pattern that never
/// matches.
const NEVER_END: &str = "\u{FFFF}";

// ========================================================================
// Data Structures
// ========================================================================

/// A grammar compiled for tokenizing, with every grammar it includes.
/// Shared between threads behind an `Arc`; make one per language and keep
/// it.
#[derive(Debug)]
pub struct Grammar {
    /// What an earlier run worked out about its patterns, restored.
    analysis: Option<Arc<Analysis>>,
    /// The rules injected into the grammar's scopes, by priority.
    pub(crate) injections: Vec<Injection>,
    /// The rules, patterns, and state of the grammars it includes from
    /// other grammars, resolved as tokenizing first reaches each.
    lazy: Lazy,
    /// The patterns compiled with the grammar, by [`PatternId`]; those
    /// resolved later follow, in `lazy`.
    patterns: Vec<Pattern>,
    /// The rule holding the grammar's top-level patterns.
    pub(crate) root: RuleId,
    /// The rules compiled with the grammar, by [`RuleId`]; those resolved
    /// later follow, in `lazy`.
    rules: Vec<Rule>,
    /// What each of those rules' states tries, made on first use.
    scanners: Vec<OnceLock<Scanner>>,
    /// The grammar's scope (`source.rust`).
    scope_name: Arc<str>,
}

/// What a grammar adds as tokenizing reaches the grammars it includes:
/// appended to, never changed, so what was added stays where it is while
/// other threads read it.
struct Lazy {
    /// The patterns added, after the grammar's own.
    patterns: boxcar::Vec<Pattern>,
    /// The rules added, after the grammar's own.
    rules: boxcar::Vec<Rule>,
    /// Their scanners.
    scanners: boxcar::Vec<OnceLock<Scanner>>,
    /// What compiling more needs, held by one compile at a time.
    state: Mutex<LazyState>,
}

/// What compiling the grammars a grammar includes needs.
struct LazyState {
    /// The compiler's state when the grammar was compiled, and since.
    compile: CompileState,
    /// The raw grammars, as the registry had them.
    registry: Registry,
}

/// How many variants a pattern compiles to at most: by whether `\A` may
/// match, whether `\G` may, and whether the text is all ASCII.
pub(crate) const VARIANTS: usize = 8;

/// A rule's place in its grammar's arena.
pub(crate) type RuleId = u32;

/// A pattern's place in its grammar's table.
pub(crate) type PatternId = u32;

/// A compiled rule.
#[derive(Debug)]
pub(crate) struct Rule {
    /// What kind of rule it is, with its patterns.
    pub kind: Kind,
    /// The scopes the rule's match takes.
    pub name: Name,
    /// The scopes the text inside a region takes.
    pub content_name: Name,
}

/// The kinds of rule.
#[derive(Debug)]
pub(crate) enum Kind {
    /// A list of rules, standing in for them.
    IncludeOnly(Patterns),
    /// One match, scoped by its captures.
    Match {
        /// The pattern.
        pattern: PatternId,
        /// The scopes of its groups.
        captures: Captures,
    },
    /// A region from a `begin` match to an `end` match.
    BeginEnd {
        /// Whether the region's patterns are tried before `end`.
        apply_end_last: bool,
        /// The `begin` pattern.
        begin: PatternId,
        /// The scopes of `begin`'s groups.
        begin_captures: Captures,
        /// The `end` pattern.
        end: End,
        /// The scopes of `end`'s groups.
        end_captures: Captures,
        /// The rules tried inside the region.
        patterns: Patterns,
    },
    /// A region from a `begin` match through each following line whose
    /// start matches `while`.
    BeginWhile {
        /// The `begin` pattern.
        begin: PatternId,
        /// The scopes of `begin`'s groups.
        begin_captures: Captures,
        /// The rules tried inside the region.
        patterns: Patterns,
        /// The `while` pattern.
        while_: End,
        /// The scopes of `while`'s groups.
        while_captures: Captures,
    },
    /// Another grammar's rule, included, compiled the first time a scanner
    /// reaches it, so the grammars a grammar may embed (Markdown's fenced
    /// languages) cost nothing until used.
    Deferred(Deferred),
    /// Being compiled: the arena slot of a rule whose patterns are being
    /// resolved, so a rule may include itself.
    Pending,
}

/// An include of another grammar, compiled on first use.
#[derive(Debug)]
pub(crate) struct Deferred {
    /// The grammar instance it is included from, whose `$base` it sees.
    from: usize,
    /// The include as written (`source.js`, `source.js#expression`).
    include: Box<str>,
    /// The rule it compiled to, once it has; `None` for one naming nothing.
    target: OnceLock<Option<RuleId>>,
}

/// The rules a rule tries, and whether some it names could not be found.
#[derive(Debug, Default)]
pub(crate) struct Patterns {
    /// The rules, in order.
    pub rules: Vec<RuleId>,
    /// Whether some included rule could not be found.
    pub missing: bool,
}

/// An `end` or `while` pattern.
#[derive(Debug)]
pub(crate) struct End {
    /// The pattern as written.
    pub pattern: PatternId,
    /// Whether it refers to the `begin` match's groups (`\1`), so each
    /// region resolves it from the text its `begin` matched.
    pub back_references: bool,
}

/// The scopes of a match's groups, by group number.
pub(crate) type Captures = Vec<Option<Capture>>;

/// How one group of a match is scoped.
#[derive(Debug)]
pub(crate) struct Capture {
    /// The scopes the group's text takes.
    pub name: Name,
    /// The scopes inside it, under `name`, for a group retokenized.
    pub content_name: Name,
    /// The rule the group's text is tokenized with again, for a capture
    /// with patterns of its own.
    pub retokenize: Option<RuleId>,
}

/// A scope name as written: space-separated scopes, maybe filled from a
/// match's groups (`entity.name.$1`).
#[derive(Debug, Default)]
pub(crate) enum Name {
    /// No scope.
    #[default]
    None,
    /// Scopes known when compiling, shared by the rules naming them.
    Fixed(Arc<[Arc<str>]>),
    /// Scopes with `$n` or `${n:/downcase}` filled from a match.
    WithCaptures(String),
}

/// A pattern of the grammar, compiled on demand.
#[derive(Debug)]
pub(crate) struct Pattern {
    /// The pattern as written.
    pub source: Arc<str>,
    /// The highest of its groups a match is read for, the groups after it
    /// pruned when it compiles; `None` to keep them all.
    used: Option<usize>,
    /// The pattern with its unread groups pruned, made when it first
    /// compiles; `None` when it has none to prune.
    pruned: OnceLock<Option<Box<str>>>,
    /// Whether it holds `\A`.
    pub has_a: bool,
    /// Whether it holds `\G`.
    pub has_g: bool,
    /// Whether it is an `end` or `while` written with references to its
    /// `begin`'s groups, only ever compiled once they are filled in.
    pub template: bool,
    /// The compiled variants, by [`variant`], or why it did not compile.
    compiled: [OnceLock<Result<Regex, String>>; VARIANTS],
    /// The bytes each variant's match may start with, found without
    /// compiling, by the variant's anchors: those for texts all ASCII are
    /// the same.
    start_bytes: [OnceLock<Option<[u64; 4]>>; 4],
    /// Whether it reads a text all ASCII differently compiled for one, so
    /// such texts have variants of their own.
    unicode: bool,
    /// Texts at least one of which every match holds, found the first
    /// time a search asks.
    needed_texts: OnceLock<Option<Box<[Finder<'static>]>>>,
}

/// What a rule's state tries, in order: its patterns' regexes, and for a
/// region its `end`.
#[derive(Debug, Default)]
pub(crate) struct Scanner {
    /// Each pattern and what matching it means.
    pub entries: Vec<(PatternId, Target)>,
    /// Which entries may start a match at each byte, by the numbering of
    /// `\A` and `\G` a search allows, made on first use.
    walks: [OnceLock<Walk>; 4],
}

/// Which of a scanner's entries may start a match with each byte: a search
/// walks the text from where it starts and tries, at each byte, only the
/// entries that byte may start, anchored there, so the first to match is
/// the earliest match, the earliest entry winning ties. An entry that may
/// match empty or start with any byte is searched the usual way instead.
#[derive(Debug, Default)]
pub(crate) struct Walk {
    /// The entries each byte may start, as bits of `stride` words per byte.
    table: Vec<u64>,
    /// How many words each byte's entries take.
    stride: usize,
    /// The bytes some entry may start.
    any: [u64; 4],
    /// Whether each entry is tried by walking rather than searched.
    pub walked: Vec<bool>,
}

/// What matching a scanner's pattern means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The rule matched.
    Rule(RuleId),
    /// The region's `end` (or `while`) matched.
    End,
}

/// A rule injected into the scopes a selector matches.
#[derive(Debug)]
pub(crate) struct Injection {
    /// Which scope stacks it applies in.
    pub matcher: Matcher,
    /// `-1` to win ties against the grammar's own rules.
    pub priority: i8,
    /// The rule injected.
    pub rule: RuleId,
}

/// Builds a [`Grammar`] from a registry's raw grammars, or adds to one the
/// rules of a grammar it includes.
struct Compiler<'r> {
    /// The grammar added to, whose rules and patterns are fixed; `None`
    /// when compiling one.
    grammar: Option<&'r Grammar>,
    /// The id of the first rule added.
    first_rule: RuleId,
    /// The id of the first pattern added.
    first_pattern: PatternId,
    /// The patterns added, deduplicated by source.
    patterns: Vec<Pattern>,
    /// The raw grammars by scope.
    registry: &'r Registry,
    /// The rules added.
    rules: Vec<Rule>,
    /// What compiling the grammar has resolved so far.
    state: &'r mut CompileState,
}

/// What compiling a grammar has resolved, kept to compile the grammars it
/// includes when first used.
#[derive(Default)]
struct CompileState {
    /// Each included grammar's instance, by scope.
    by_scope: HashMap<Arc<str>, usize>,
    /// The id each raw rule of each instance compiled to, by the instance
    /// and the rule's address, which its instance's grammar keeps alive.
    compiled: HashMap<(usize, usize), RuleId>,
    /// The grammar instances compiled: the root first, then each included
    /// grammar by scope, each with the `$base` it sees.
    instances: Vec<Instance>,
    /// Each pattern source's id, keyed by the source its pattern holds.
    pattern_ids: HashMap<Arc<str>, PatternId>,
    /// The scope names seen, so the rules naming one share it.
    scope_names: ScopeNames,
}

/// The scope names a grammar's rules give, each split once and shared.
#[derive(Default)]
struct ScopeNames {
    /// Each fixed name's scopes, by the name as written.
    names: HashMap<Box<str>, Arc<[Arc<str>]>>,
    /// Every scope of those names, so names sharing one share it.
    scopes: HashSet<Arc<str>>,
}

/// One grammar's rules as included from a given grammar.
struct Instance {
    /// The grammar.
    raw: Arc<RawGrammar>,
    /// What `$base` names: the root of the grammar being tokenized.
    base: (usize, Arc<RawRule>),
}

/// The repositories visible to a rule: its own and its enclosing rules',
/// innermost first, over its grammar's.
#[derive(Clone, Copy)]
struct Scope<'a> {
    /// The grammar instance the rule belongs to.
    instance: usize,
    /// The innermost repository.
    repository: &'a Repository,
    /// The enclosing repositories.
    parent: Option<&'a Scope<'a>>,
}

// ========================================================================
// Grammar Implementations
// ========================================================================

impl Grammar {
    /// The grammar's scope (`source.rust`).
    pub fn scope_name(&self) -> &str {
        &self.scope_name
    }

    /// The patterns that compiled to no regex either engine runs, with the
    /// reason, among those compiled so far. Such a pattern never matches.
    pub fn pattern_errors(&self) -> Vec<(&str, &str)> {
        self.all_patterns()
            .flat_map(|pattern| {
                pattern
                    .compiled
                    .iter()
                    .filter_map(|variant| match variant.get() {
                        Some(Err(error)) => Some((&*pattern.source, error.as_str())),
                        _ => None,
                    })
            })
            .collect()
    }

    /// Compiles every pattern now, in every variant a search may use,
    /// rather than as tokenizing first needs each: to warm a grammar on a
    /// background thread, or to list every pattern that fails to compile.
    /// The grammars it includes from other grammars are compiled first.
    pub fn precompile(&self) {
        // A scanner resolves the includes it reaches, so building them all
        // resolves every one, those resolving adds included.
        let mut rule = 0;
        while (rule as usize) < self.rule_count() {
            self.scanner(rule);
            rule += 1;
        }
        for pattern in self.all_patterns().filter(|pattern| !pattern.template) {
            for variant in 0..VARIANTS {
                let ascii = variant & 4 != 0;
                pattern.regex(variant & 2 != 0, variant & 1 != 0, ascii);
            }
        }
    }

    /// The rule `id`.
    #[inline]
    pub(crate) fn rule(&self, id: RuleId) -> &Rule {
        let id = id as usize;
        match self.rules.get(id) {
            Some(rule) => rule,
            None => &self.lazy.rules[id - self.rules.len()],
        }
    }

    /// The pattern `id`.
    #[inline]
    pub(crate) fn pattern(&self, id: PatternId) -> &Pattern {
        let id = id as usize;
        match self.patterns.get(id) {
            Some(pattern) => pattern,
            None => &self.lazy.patterns[id - self.patterns.len()],
        }
    }

    /// How many patterns it has, those resolved since it compiled included.
    #[inline]
    pub(crate) fn pattern_count(&self) -> usize {
        self.patterns.len() + self.lazy.patterns.count()
    }

    /// How many rules it has, those resolved since it compiled included.
    fn rule_count(&self) -> usize {
        self.rules.len() + self.lazy.rules.count()
    }

    /// Every pattern, those resolved since it compiled included.
    fn all_patterns(&self) -> impl Iterator<Item = &Pattern> {
        self.patterns
            .iter()
            .chain(self.lazy.patterns.iter().map(|(_, pattern)| pattern))
    }

    /// What it worked out about its patterns without compiling them, with
    /// what was restored: to save, and restore in a later run with
    /// [`Registry::restore`](crate::Registry::restore).
    pub fn analysis(&self) -> Analysis {
        let mut analysis = self.analysis.as_deref().cloned().unwrap_or_default();
        for pattern in self.all_patterns() {
            let known = analysis
                .patterns
                .entry(pattern.source.to_string())
                .or_default();
            for (variant, bytes) in pattern.start_bytes.iter().enumerate() {
                if let Some(bytes) = bytes.get()
                    && !known
                        .start_bytes
                        .iter()
                        .any(|(had, _)| usize::from(*had) == variant)
                {
                    known.start_bytes.push((variant as u8, *bytes));
                }
            }
            if let Some(needed) = pattern.needed_texts.get() {
                let texts = needed.iter().flatten().filter_map(|finder| {
                    std::str::from_utf8(finder.needle()).ok().map(str::to_owned)
                });
                known.needed = Some(texts.collect());
            }
        }
        analysis
    }

    /// What an earlier run worked out, restored.
    pub(crate) fn restored(&self) -> Option<&Analysis> {
        self.analysis.as_deref()
    }

    /// The scanner of `rule`'s state.
    pub(crate) fn scanner(&self, rule: RuleId) -> &Scanner {
        let id = rule as usize;
        let slot = match self.scanners.get(id) {
            Some(slot) => slot,
            None => &self.lazy.scanners[id - self.scanners.len()],
        };
        slot.get_or_init(|| self.build_scanner(rule))
    }

    /// The rule the include `deferred` names, compiled into the grammar's
    /// arena the first time it is asked for.
    fn resolve(&self, deferred: &Deferred) -> Option<RuleId> {
        *deferred.target.get_or_init(|| {
            let mut lazy = self
                .lazy
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let LazyState { compile, registry } = &mut *lazy;
            let mut compiler = Compiler {
                grammar: Some(self),
                first_rule: self.rule_count() as RuleId,
                first_pattern: self.pattern_count() as PatternId,
                patterns: Vec::new(),
                registry,
                rules: Vec::new(),
                state: compile,
            };
            let base = compiler.state.instances[deferred.from].base.clone();
            let target = compiler.include_other(&deferred.include, base);
            let Compiler {
                patterns, rules, ..
            } = compiler;
            // Added in order, so each lands where its id says.
            for pattern in patterns {
                self.lazy.patterns.push(pattern);
            }
            for rule in rules {
                self.lazy.scanners.push(OnceLock::new());
                self.lazy.rules.push(rule);
            }
            target
        })
    }

    /// The scope stack of the grammar's first line.
    pub(crate) fn root_scopes(&self) -> Scopes {
        match &self.rule(self.root).name {
            Name::Fixed(scopes) => scopes
                .iter()
                .fold(Scopes::default(), |stack, scope| stack.push(scope.clone())),
            _ => Scopes::default().push(self.scope_name.clone()),
        }
    }

    /// The walk of `rule`'s scanner for searches allowing `\A` and `\G`
    /// as given.
    pub(crate) fn walk(&self, rule: RuleId, allow_a: bool, allow_g: bool) -> &Walk {
        let scanner = self.scanner(rule);
        let variant = usize::from(allow_a) << 1 | usize::from(allow_g);
        scanner.walks[variant].get_or_init(|| self.build_walk(scanner, allow_a, allow_g))
    }

    /// Builds the walk of `scanner`: each entry with start bytes is walked,
    /// and one whose pattern does not compile never matches, so it is
    /// walked with none.
    fn build_walk(&self, scanner: &Scanner, allow_a: bool, allow_g: bool) -> Walk {
        let stride = scanner.entries.len().div_ceil(64).max(1);
        let mut walk = Walk {
            table: vec![0; 256 * stride],
            stride,
            any: [0; 4],
            walked: Vec::with_capacity(scanner.entries.len()),
        };
        for (index, &(pattern, _)) in scanner.entries.iter().enumerate() {
            let pattern = self.pattern(pattern);
            if pattern.template {
                walk.walked.push(false);
                continue;
            }
            // A search whose `\G` holds depends on where it starts. The bytes
            // come from the pattern's translation: it compiles only once the
            // walk meets a byte it may start with.
            let bytes = match pattern.start_bytes(allow_a, allow_g, self.restored()) {
                Some(bytes) if !pattern.depends_on_start(allow_g) => bytes,
                _ => {
                    walk.walked.push(false);
                    continue;
                }
            };
            walk.walked.push(true);
            for byte in 0..256 {
                if bytes[byte / 64] >> (byte % 64) & 1 == 1 {
                    walk.table[byte * stride + index / 64] |= 1 << (index % 64);
                    walk.any[byte / 64] |= 1 << (byte % 64);
                }
            }
        }
        walk
    }

    /// What `rule`'s state tries: its patterns flattened (a list standing
    /// in for its rules), and a region's `end` first or last.
    fn build_scanner(&self, rule: RuleId) -> Scanner {
        let mut scanner = Scanner::default();
        let (patterns, end) = match &self.rule(rule).kind {
            Kind::IncludeOnly(patterns) => (patterns, None),
            Kind::BeginEnd {
                patterns,
                end,
                apply_end_last,
                ..
            } => (patterns, Some((end.pattern, *apply_end_last))),
            Kind::BeginWhile { patterns, .. } => (patterns, None),
            Kind::Match { .. } | Kind::Deferred(_) | Kind::Pending => return scanner,
        };
        if let Some((end, false)) = end {
            scanner.entries.push((end, Target::End));
        }
        let mut visiting = Vec::new();
        for &pattern in &patterns.rules {
            self.collect(pattern, &mut scanner, &mut visiting);
        }
        if let Some((end, true)) = end {
            scanner.entries.push((end, Target::End));
        }
        scanner
    }

    /// Adds what trying `rule` means to `scanner`: its `match` or `begin`,
    /// or for a list each of its rules. `visiting` guards against a list
    /// that includes itself.
    fn collect(&self, rule: RuleId, scanner: &mut Scanner, visiting: &mut Vec<RuleId>) {
        match &self.rule(rule).kind {
            Kind::Match { pattern, .. } => scanner.entries.push((*pattern, Target::Rule(rule))),
            Kind::BeginEnd { begin, .. } | Kind::BeginWhile { begin, .. } => {
                scanner.entries.push((*begin, Target::Rule(rule)));
            }
            Kind::IncludeOnly(patterns) => {
                if visiting.contains(&rule) {
                    return;
                }
                visiting.push(rule);
                for &inner in &patterns.rules {
                    self.collect(inner, scanner, visiting);
                }
                visiting.pop();
            }
            Kind::Deferred(deferred) => {
                if let Some(target) = self.resolve(deferred) {
                    self.collect(target, scanner, visiting);
                }
            }
            Kind::Pending => {}
        }
    }
}

impl fmt::Debug for Lazy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lazy")
            .field("patterns", &self.patterns.count())
            .field("rules", &self.rules.count())
            .finish_non_exhaustive()
    }
}

/// Compiles the grammar of `scope` from `registry`.
pub(crate) fn compile(registry: &Registry, scope: &str) -> Option<Grammar> {
    let raw = registry.raw(scope)?;
    let mut state = CompileState {
        instances: vec![Instance {
            raw: raw.clone(),
            base: (0, raw.root.clone()),
        }],
        ..CompileState::default()
    };
    let mut compiler = Compiler {
        grammar: None,
        first_rule: 0,
        first_pattern: 0,
        patterns: Vec::new(),
        registry,
        rules: Vec::new(),
        state: &mut state,
    };
    let top = Scope {
        instance: 0,
        repository: &raw.repository,
        parent: None,
    };
    let root = compiler.rule(&raw.root, top);
    let mut injections = Vec::new();
    for (selector, rule) in &raw.injections {
        let rule = compiler.rule(rule, top);
        compiler.inject(&mut injections, selector, rule);
    }
    for injector in registry.injectors_of(scope) {
        let Some(instance) = compiler.instance_of(injector, None) else {
            continue;
        };
        let injected = compiler.state.instances[instance].raw.clone();
        let Some(selector) = injected.injection_selector.clone() else {
            continue;
        };
        let scope = Scope {
            instance,
            repository: &injected.repository,
            parent: None,
        };
        let rule = compiler.rule(&injected.root, scope);
        compiler.inject(&mut injections, &selector, rule);
    }
    // Stable, so equal priorities keep the order written.
    injections.sort_by_key(|injection| injection.priority);
    let Compiler {
        patterns, rules, ..
    } = compiler;
    let scanners = (0..rules.len()).map(|_| OnceLock::new()).collect();
    Some(Grammar {
        analysis: registry.analysis(),
        injections,
        lazy: Lazy {
            patterns: boxcar::Vec::new(),
            rules: boxcar::Vec::new(),
            scanners: boxcar::Vec::new(),
            state: Mutex::new(LazyState {
                compile: state,
                registry: registry.clone(),
            }),
        },
        patterns,
        root,
        rules,
        scanners,
        scope_name: raw.scope_name.clone(),
    })
}

// ========================================================================
// Compiler Implementations
// ========================================================================

impl Compiler<'_> {
    /// The id `raw`, seen from `scope`, compiles to, compiling it the first
    /// time it is seen in that grammar instance.
    fn rule(&mut self, raw: &Arc<RawRule>, scope: Scope<'_>) -> RuleId {
        let key = (scope.instance, Arc::as_ptr(raw) as usize);
        if let Some(&id) = self.state.compiled.get(&key) {
            return id;
        }
        let id = self.first_rule + self.rules.len() as RuleId;
        self.state.compiled.insert(key, id);
        self.rules.push(Rule {
            kind: Kind::Pending,
            name: self.state.scope_names.name(raw.name.as_deref()),
            content_name: self.state.scope_names.name(raw.content_name.as_deref()),
        });
        let kind = self.kind(raw, scope);
        self.rules[(id - self.first_rule) as usize].kind = kind;
        id
    }

    /// The kind `raw` compiles to: which fields are set say which.
    fn kind(&mut self, raw: &RawRule, scope: Scope<'_>) -> Kind {
        if let Some(source) = &raw.match_ {
            let used = highest_used(raw.captures.as_ref(), &[raw.name.as_deref()]);
            return Kind::Match {
                pattern: self.pattern(source, used, false),
                captures: self.captures(raw.captures.as_ref(), scope),
            };
        }
        let Some(begin) = &raw.begin else {
            let local = raw.repository.as_deref().map(|repository| Scope {
                instance: scope.instance,
                repository,
                parent: Some(&scope),
            });
            let scope = local.as_ref().copied().unwrap_or(scope);
            let patterns = match (&raw.patterns, &raw.include) {
                (Some(patterns), _) => self.patterns(patterns, scope),
                (None, Some(include)) => {
                    let include = Arc::new(RawRule {
                        include: Some(include.clone()),
                        ..RawRule::default()
                    });
                    self.patterns(&[include], scope)
                }
                (None, None) => Patterns::default(),
            };
            return Kind::IncludeOnly(patterns);
        };
        let begin_raw_captures = raw.begin_captures.as_ref().or(raw.captures.as_ref());
        // An `end` or `while` may refer to `begin`'s groups, as may the
        // rule's names.
        let referred = [raw.end.as_deref(), raw.while_.as_deref()]
            .into_iter()
            .flatten()
            .map(highest_back_reference)
            .max()
            .unwrap_or(0);
        let names = [raw.name.as_deref(), raw.content_name.as_deref()];
        let used = highest_used(begin_raw_captures, &names).max(referred);
        let begin_pattern = self.pattern(begin, used, false);
        let begin_captures = self.captures(begin_raw_captures, scope);
        let patterns = raw
            .patterns
            .as_deref()
            .map(|patterns| self.patterns(patterns, scope))
            .unwrap_or_default();
        if let Some(source) = &raw.while_ {
            let while_raw_captures = raw.while_captures.as_ref().or(raw.captures.as_ref());
            return Kind::BeginWhile {
                begin: begin_pattern,
                begin_captures,
                patterns,
                while_: self.end(source, highest_used(while_raw_captures, &[])),
                while_captures: self.captures(while_raw_captures, scope),
            };
        }
        let end_raw_captures = raw.end_captures.as_ref().or(raw.captures.as_ref());
        Kind::BeginEnd {
            apply_end_last: raw.apply_end_pattern_last,
            begin: begin_pattern,
            begin_captures,
            end: self.end(
                raw.end.as_deref().unwrap_or(NEVER_END),
                highest_used(end_raw_captures, &[]),
            ),
            end_captures: self.captures(end_raw_captures, scope),
            patterns,
        }
    }

    /// The rules of a `patterns` list, each include resolved; one that
    /// resolves to nothing, or to a list or region whose own includes all
    /// failed, is left out.
    fn patterns(&mut self, raw: &[Arc<RawRule>], scope: Scope<'_>) -> Patterns {
        let mut rules = Vec::new();
        for pattern in raw {
            let id = match &pattern.include {
                Some(include) => self.include(include, scope),
                None => Some(self.rule(pattern, scope)),
            };
            let Some(id) = id else { continue };
            let skip = match &self.rule_by_id(id).kind {
                Kind::IncludeOnly(patterns)
                | Kind::BeginEnd { patterns, .. }
                | Kind::BeginWhile { patterns, .. } => {
                    patterns.missing && patterns.rules.is_empty()
                }
                Kind::Match { .. } | Kind::Deferred(_) | Kind::Pending => false,
            };
            if !skip {
                rules.push(id);
            }
        }
        Patterns {
            missing: rules.len() != raw.len(),
            rules,
        }
    }

    /// The rule `include` names, seen from `scope`.
    fn include(&mut self, include: &str, scope: Scope<'_>) -> Option<RuleId> {
        let instance = &self.state.instances[scope.instance];
        match include {
            "$self" => {
                let root = instance.raw.root.clone();
                Some(self.rule_at_top(&root, scope.instance))
            }
            "$base" => {
                let (base_instance, root) = instance.base.clone();
                Some(self.rule_at_top(&root, base_instance))
            }
            _ => match include.split_once('#') {
                Some(("", name)) => {
                    let raw = lookup(scope, name)?.clone();
                    Some(self.rule(&raw, scope))
                }
                _ => match self.defer(include, scope.instance) {
                    Some(id) => Some(id),
                    None => {
                        let base = self.state.instances[scope.instance].base.clone();
                        self.include_other(include, base)
                    }
                },
            },
        }
    }

    /// The rule `include`, naming another grammar (`source.js`) or a rule
    /// of its repository (`source.js#expression`), names from a grammar
    /// whose `$base` is `base`.
    fn include_other(&mut self, include: &str, base: (usize, Arc<RawRule>)) -> Option<RuleId> {
        let (other, name) = match include.split_once('#') {
            Some((other, name)) => (other, Some(name)),
            None => (include, None),
        };
        let instance = self.instance_of(other, Some(base))?;
        let raw = self.state.instances[instance].raw.clone();
        let rule = match name {
            Some(name) => raw.repository.get(name)?.clone(),
            None => raw.root.clone(),
        };
        Some(self.rule_at_top(&rule, instance))
    }

    /// A rule standing in for `include`, of another grammar, from instance
    /// `from`, compiled when first used: when the grammar is not compiled
    /// yet, and what it names exists, so leaving it for later changes
    /// nothing. `None` to resolve it now.
    fn defer(&mut self, include: &str, from: usize) -> Option<RuleId> {
        let (other, name) = match include.split_once('#') {
            Some((other, name)) => (other, Some(name)),
            None => (include, None),
        };
        if self.state.by_scope.contains_key(other) {
            return None;
        }
        let raw = self.registry.raw(other)?;
        if name.is_some_and(|name| !raw.repository.contains_key(name)) {
            return None;
        }
        let id = self.first_rule + self.rules.len() as RuleId;
        self.rules.push(Rule {
            kind: Kind::Deferred(Deferred {
                from,
                include: include.into(),
                target: OnceLock::new(),
            }),
            name: Name::None,
            content_name: Name::None,
        });
        Some(id)
    }

    /// The rule `id`, added by this compile or fixed in the grammar.
    fn rule_by_id(&self, id: RuleId) -> &Rule {
        match id.checked_sub(self.first_rule) {
            Some(added) => &self.rules[added as usize],
            None => self.grammar.expect("a fixed rule").rule(id),
        }
    }

    /// The id `raw` compiles to from the top of `instance`'s grammar,
    /// where `$self` and other grammars' rules are resolved from.
    fn rule_at_top(&mut self, raw: &Arc<RawRule>, instance: usize) -> RuleId {
        let grammar = self.state.instances[instance].raw.clone();
        let scope = Scope {
            instance,
            repository: &grammar.repository,
            parent: None,
        };
        self.rule(raw, scope)
    }

    /// The instance of the grammar of `scope_name` included from a grammar
    /// whose `$base` is `base`, made the first time it is included; `None`
    /// when no grammar has that scope.
    fn instance_of(
        &mut self,
        scope_name: &str,
        base: Option<(usize, Arc<RawRule>)>,
    ) -> Option<usize> {
        if let Some(&instance) = self.state.by_scope.get(scope_name) {
            return Some(instance);
        }
        let raw = self.registry.raw(scope_name)?;
        let instance = self.state.instances.len();
        let base = base.unwrap_or_else(|| (instance, raw.root.clone()));
        self.state.by_scope.insert(raw.scope_name.clone(), instance);
        self.state.instances.push(Instance { raw, base });
        Some(instance)
    }

    /// The scopes of a pattern's groups.
    fn captures(&mut self, raw: Option<&RawCaptures>, scope: Scope<'_>) -> Captures {
        let Some(raw) = raw else {
            return Vec::new();
        };
        let len = raw.iter().map(|(group, _)| group + 1).max().unwrap_or(0);
        let mut captures: Captures = (0..len).map(|_| None).collect();
        for (group, rule) in raw {
            let retokenize = rule.patterns.is_some().then(|| self.rule(rule, scope));
            captures[*group] = Some(Capture {
                name: self.state.scope_names.name(rule.name.as_deref()),
                content_name: self.state.scope_names.name(rule.content_name.as_deref()),
                retokenize,
            });
        }
        captures
    }

    /// An `end` or `while` pattern, whose groups up to `used` are read.
    fn end(&mut self, source: &str, used: usize) -> End {
        let back_references = has_back_references(source);
        let pattern = self.pattern(source, used, back_references);
        End {
            pattern,
            back_references,
        }
    }

    /// The id of the pattern `source`, whose groups up to `used` are read,
    /// added to the table the first time; the groups after those its uses
    /// read capture nothing once it compiles, which spares the engines
    /// tracking them.
    fn pattern(&mut self, source: &str, used: usize, template: bool) -> PatternId {
        if let Some(&id) = self.state.pattern_ids.get(source) {
            match id.checked_sub(self.first_pattern) {
                // Uses of one source share it, reading the groups any of
                // them reads.
                Some(added) => {
                    let pattern = &mut self.patterns[added as usize];
                    pattern.used = pattern.used.max(Some(used));
                    pattern.template |= template;
                    return id;
                }
                // One fixed in the grammar is shared when it serves as is.
                None => {
                    let fixed = self.grammar.expect("a fixed pattern").pattern(id);
                    if fixed.used >= Some(used) && (fixed.template || !template) {
                        return id;
                    }
                }
            }
        }
        let id = self.first_pattern + self.patterns.len() as PatternId;
        let mut pattern = Pattern::new(source);
        pattern.used = Some(used);
        pattern.template = template;
        self.state.pattern_ids.insert(pattern.source.clone(), id);
        self.patterns.push(pattern);
        id
    }

    /// Adds `rule`, injected where `selector` matches, to `injections`.
    fn inject(&mut self, injections: &mut Vec<Injection>, selector: &str, rule: RuleId) {
        for alternative in selector::parse(selector) {
            injections.push(Injection {
                matcher: alternative.matcher,
                priority: alternative.priority,
                rule,
            });
        }
    }
}

// ========================================================================
// ScopeNames Implementations
// ========================================================================

impl ScopeNames {
    /// The scope name `written`, its scopes split on spaces.
    fn name(&mut self, written: Option<&str>) -> Name {
        let text = match written {
            None | Some("") => return Name::None,
            Some(text) if has_captures(text) => return Name::WithCaptures(text.to_owned()),
            Some(text) => text,
        };
        if let Some(scopes) = self.names.get(text) {
            return Name::Fixed(scopes.clone());
        }
        let scopes: Arc<[Arc<str>]> = text
            .split(' ')
            .map(|scope| match self.scopes.get(scope) {
                Some(shared) => shared.clone(),
                None => {
                    let shared = Arc::<str>::from(scope);
                    self.scopes.insert(shared.clone());
                    shared
                }
            })
            .collect();
        self.names.insert(text.into(), scopes.clone());
        Name::Fixed(scopes)
    }
}

// ========================================================================
// Walk Implementations
// ========================================================================

impl Walk {
    /// The bytes some entry may start, as 256 bits.
    pub(crate) fn start_bytes(&self) -> [u64; 4] {
        self.any
    }

    /// The entries that may start a match with `byte`, in order.
    pub(crate) fn starting(&self, byte: u8) -> impl Iterator<Item = usize> + '_ {
        let row = &self.table[usize::from(byte) * self.stride..][..self.stride];
        row.iter().enumerate().flat_map(|(word, &bits)| {
            let mut bits = bits;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let bit = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    word * 64 + bit
                })
            })
        })
    }
}

// ========================================================================
// Pattern Implementations
// ========================================================================

impl Pattern {
    /// The pattern `source`, not compiled yet.
    pub(crate) fn new(source: &str) -> Self {
        let (has_a, has_g) = regex::anchors(source);
        Self {
            unicode: regex::is_unicode_sensitive(source),
            source: Arc::from(source),
            used: None,
            pruned: OnceLock::new(),
            has_a,
            has_g,
            template: false,
            compiled: Default::default(),
            start_bytes: Default::default(),
            needed_texts: OnceLock::new(),
        }
    }

    /// The pattern compiled for a search at a line's start (`allow_a`), at
    /// the end of the last match (`allow_g`), and in a text all ASCII
    /// (`ascii`); `None` when it does not compile.
    pub(crate) fn regex(&self, allow_a: bool, allow_g: bool, ascii: bool) -> Option<&Regex> {
        let variant = self.variant(allow_a, allow_g, ascii);
        let ascii = self.unicode && ascii;
        self.compiled[variant]
            .get_or_init(|| match self.has_g && allow_g {
                // The variant where `\G` never matches serves past the start.
                true => match self.regex(allow_a, false, ascii) {
                    Some(base) => base.with_g(self.compiled_source()),
                    None => Err("its variant without `\\G` did not compile".to_owned()),
                },
                false => Regex::without_g(self.compiled_source(), allow_a, ascii),
            })
            .as_ref()
            .ok()
    }

    /// The pattern as compiled: its source with the groups no match is read
    /// for pruned.
    fn compiled_source(&self) -> &str {
        let pruned = self.pruned.get_or_init(|| {
            let used = self.used?;
            regex::prune_captures(&self.source, used).map(Box::from)
        });
        pruned.as_deref().unwrap_or(&self.source)
    }

    /// The bytes a match of the variant for `allow_a` and `allow_g` may
    /// start with, as 256 bits, found without compiling it; `None` when it
    /// may start with any byte, or match nothing at all.
    pub(crate) fn start_bytes(
        &self,
        allow_a: bool,
        allow_g: bool,
        restored: Option<&Analysis>,
    ) -> Option<[u64; 4]> {
        let variant = self.variant(allow_a, allow_g, false);
        if let Some(&bytes) = self.start_bytes[variant].get() {
            return bytes;
        }
        let bytes = match restored.and_then(|analysis| analysis.start_bytes(&self.source, variant))
        {
            Some(bytes) => bytes,
            None if self.has_a || self.has_g => regex::start_bytes(&self.source, allow_a, allow_g),
            None => {
                let (bytes, texts) = regex::analyze(&self.source);
                let _ = self.needed_texts.set(finders(texts));
                bytes
            }
        };
        *self.start_bytes[variant].get_or_init(|| bytes)
    }

    /// Texts at least one of which every match holds: a text holding none
    /// has no match. `None` when no few are known.
    pub(crate) fn needed_texts(&self, restored: Option<&Analysis>) -> Option<&[Finder<'static>]> {
        if self.needed_texts.get().is_none() {
            let texts = match restored.and_then(|analysis| analysis.needed(&self.source)) {
                Some(texts) => texts.map(<[String]>::to_vec),
                None if self.has_a || self.has_g => regex::needed_texts(&self.source),
                None => {
                    let (bytes, texts) = regex::analyze(&self.source);
                    let _ = self.start_bytes[self.variant(false, false, false)].set(bytes);
                    texts
                }
            };
            let _ = self.needed_texts.set(finders(texts));
        }
        self.needed_texts.get().and_then(Option::as_deref)
    }

    /// Which compiled variant a search uses: patterns without an anchor
    /// or a Unicode class have one.
    pub(crate) fn variant(&self, allow_a: bool, allow_g: bool, ascii: bool) -> usize {
        usize::from(self.unicode && ascii) << 2
            | usize::from(self.has_a && allow_a) << 1
            | usize::from(self.has_g && allow_g)
    }

    /// Whether a search's result depends on where it starts, so it cannot
    /// be reused for a later start.
    pub(crate) fn depends_on_start(&self, allow_g: bool) -> bool {
        self.has_g && allow_g
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Searchers for `texts`, a pattern's needed texts.
fn finders(texts: Option<Vec<String>>) -> Option<Box<[Finder<'static>]>> {
    Some(
        texts?
            .iter()
            .map(|text| Finder::new(text).into_owned())
            .collect(),
    )
}

/// The rule named `name` in the repositories of `scope`, innermost first.
fn lookup<'a>(scope: Scope<'a>, name: &str) -> Option<&'a Arc<RawRule>> {
    let mut current = Some(&scope);
    while let Some(level) = current {
        if let Some(rule) = level.repository.get(name) {
            return Some(rule);
        }
        current = level.parent;
    }
    None
}

/// Whether a scope name is filled from a match's groups.
fn has_captures(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().any(|(i, &b)| {
        b == b'$'
            && match bytes.get(i + 1) {
                Some(next) if next.is_ascii_digit() => true,
                Some(b'{') => capture_command(&text[i + 2..]).is_some(),
                _ => false,
            }
    })
}

/// The group and case command of a `{n:/downcase}` written after `$`, and
/// how many bytes it takes, read from just after the `{`.
pub(crate) fn capture_command(text: &str) -> Option<(usize, &'static str, usize)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let group = text[..digits].parse().ok()?;
    let rest = text[digits..].strip_prefix(":/")?;
    let command = ["downcase", "upcase"]
        .into_iter()
        .find(|command| rest.starts_with(command))?;
    rest[command.len()..].starts_with('}').then_some((
        group,
        command,
        digits + ":/".len() + command.len() + "}".len(),
    ))
}

/// The highest group a match's scopes read: those `captures` scope, and
/// those `names`, or the names in `captures`, fill in (`$2`).
fn highest_used(captures: Option<&RawCaptures>, names: &[Option<&str>]) -> usize {
    let mut highest = names
        .iter()
        .flatten()
        .map(|name| highest_filled(name))
        .max()
        .unwrap_or(0);
    for (group, rule) in captures.into_iter().flatten() {
        highest = highest.max(*group);
        for name in [&rule.name, &rule.content_name].into_iter().flatten() {
            highest = highest.max(highest_filled(name));
        }
    }
    highest
}

/// The highest group a scope name is filled from (`$2`, `${2:/downcase}`).
fn highest_filled(text: &str) -> usize {
    let mut highest = 0;
    let mut rest = text;
    while let Some(dollar) = rest.find('$') {
        rest = &rest[dollar + 1..];
        let group = match rest.strip_prefix('{') {
            Some(command) => capture_command(command).map(|(group, ..)| group),
            None => {
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                rest[..digits].parse().ok()
            }
        };
        highest = highest.max(group.unwrap_or(0));
    }
    highest
}

/// The highest of `begin`'s groups a pattern refers to (`\1`); `0` for
/// none.
fn highest_back_reference(source: &str) -> usize {
    let bytes = source.as_bytes();
    (0..bytes.len())
        .filter(|&i| bytes[i] == b'\\')
        .filter_map(|i| {
            let digits = source[i + 1..]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            source[i + 1..i + 1 + digits].parse().ok()
        })
        .max()
        .unwrap_or(0)
}

/// Whether a pattern refers to `begin`'s groups (`\1`).
fn has_back_references(source: &str) -> bool {
    let bytes = source.as_bytes();
    bytes
        .windows(2)
        .any(|pair| pair[0] == b'\\' && pair[1].is_ascii_digit())
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::textmate::tokenizer::Tokenizer;

    #[test]
    fn test_names_with_captures_are_told_from_fixed_names() {
        let name = |written| ScopeNames::default().name(Some(written));
        assert!(matches!(name("a.b c.d"), Name::Fixed(ref s) if s.len() == 2));
        assert!(matches!(name("entity.$1"), Name::WithCaptures(_)));
        assert!(matches!(name("x.${2:/upcase}"), Name::WithCaptures(_)));
        assert!(matches!(name("cost.$"), Name::Fixed(_)));
        assert!(matches!(name(""), Name::None));
    }

    #[test]
    fn test_a_capture_command_reads_its_group_and_case() {
        assert_eq!(capture_command("12:/upcase}rest"), Some((12, "upcase", 11)));
        assert_eq!(capture_command("1:/sideways}"), None);
    }

    #[test]
    fn test_a_grammar_is_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Grammar>();
    }

    #[test]
    fn test_an_included_grammar_compiles_when_first_reached() {
        let mut registry = Registry::new();
        registry
            .add_json(
                r#"{"scopeName": "source.a", "patterns": [
                    {"begin": "<", "end": ">", "patterns": [{"include": "source.b"}]},
                    {"match": "a+", "name": "a"}]}"#,
            )
            .expect("a grammar");
        registry
            .add_json(r#"{"scopeName": "source.b", "patterns": [{"match": "b+", "name": "b"}]}"#)
            .expect("a grammar");
        let grammar = Arc::new(compile(&registry, "source.a").expect("added"));
        let before = grammar.pattern_count();
        let scopes_of_b = |grammar: Arc<Grammar>| {
            let mut tokenizer = Tokenizer::new(grammar);
            let line = tokenizer.tokenize_line("a<bb>", None);
            line.tokens
                .iter()
                .find(|token| token.start == 2)
                .map(|token| token.scopes.to_vec().join(" "))
        };
        // Threads reaching the include together compile it once.
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let grammar = grammar.clone();
                std::thread::spawn(move || scopes_of_b(grammar))
            })
            .collect();
        for thread in threads {
            assert_eq!(
                thread.join().expect("tokenized").as_deref(),
                Some("source.a b")
            );
        }
        assert_eq!(grammar.pattern_count(), before + 1, "`b+`, added once");
    }

    #[test]
    fn test_a_restored_analysis_is_used_instead_of_worked_out() {
        let mut registry = Registry::new();
        registry
            .add_json(r#"{"scopeName": "source.a", "patterns": [{"match": "a+", "name": "a"}]}"#)
            .expect("a grammar");
        let scopes_of = |registry: &Registry| {
            let mut tokenizer = Tokenizer::new(registry.grammar("source.a").expect("added"));
            let line = tokenizer.tokenize_line("xaa", None);
            let analysis = tokenizer.grammar().analysis();
            let scopes = line
                .tokens
                .iter()
                .map(|token| token.scopes.to_vec().join(" "));
            (scopes.collect::<Vec<_>>(), analysis)
        };
        let (scopes, analysis) = scopes_of(&registry);
        assert_eq!(scopes, ["source.a", "source.a a"]);
        let bytes = analysis.to_bytes();
        let mut restored = Analysis::from_bytes(&bytes).expect("saved by this version");
        assert!(
            restored.start_bytes("a+", 0).is_some(),
            "worked out and kept"
        );
        // Told `a+` starts only with `z`, the grammar walks for `z` alone.
        let known = restored.patterns.get_mut("a+").expect("the pattern");
        known.start_bytes = vec![(0, Some([0, 1 << (b'z' - 64), 0, 0]))];
        registry.restore(restored);
        let (scopes, _) = scopes_of(&registry);
        assert_eq!(scopes, ["source.a"], "the restored bytes were used");
        let other = String::from_utf8(bytes)
            .expect("text")
            .replace("\"format\":1", "\"format\":0");
        assert!(
            Analysis::from_bytes(other.as_bytes()).is_none(),
            "another format"
        );
    }
}
