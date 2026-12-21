//! Languages: which language a file is written in, told from its name, its
//! first lines, or a modeline, and which language a token is in, embedded
//! languages included.

use std::path::Path;

use rustc_hash::FxHashMap as HashMap;

use super::brackets::{Bracket, Brackets};
use super::builtin::{BUILTINS, Builtin};
use super::config::{LanguageConfig, Pair};
use super::context::Context;
use super::folding::Folding;
use crate::textmate::{Scopes, Token};

// ========================================================================
// Constants
// ========================================================================

/// The lines a modeline may be on: Emacs reads the first, or the second
/// after a `#!` line.
const MODELINE_LINES: usize = 2;

/// What opens and closes an Emacs modeline.
const EMACS_MARKER: &str = "-*-";

/// The Emacs modeline variable naming the mode.
const EMACS_MODE: &str = "mode:";

/// What starts a Vim modeline.
const VIM_MARKERS: &[&str] = &["vim:", "vi:", "ex:"];

/// The Vim modeline settings naming the file type.
const VIM_SETTINGS: &[&str] = &["filetype=", "ft=", "syntax="];

/// What starts an interpreter line.
const SHEBANG: &str = "#!";

/// The program that runs the interpreter it names.
const ENV: &str = "env";

/// A byte order mark a first line may start with.
const BYTE_ORDER_MARK: char = '\u{feff}';

// ========================================================================
// Data Structures
// ========================================================================

/// The languages a host knows, recognized by file and by scope. A language
/// added later wins any name, extension, or file name it shares.
#[derive(Clone, Debug, Default)]
pub struct Languages {
    /// Each language's brackets, by its index, their pair ids unique
    /// across languages.
    brackets: Vec<Brackets>,
    /// Each language's index, by lowercase extension.
    by_extension: HashMap<String, usize>,
    /// Each language's index, by lowercase file name.
    by_filename: HashMap<String, usize>,
    /// Each language's index, by lowercase interpreter.
    by_interpreter: HashMap<String, usize>,
    /// Each language's index, by lowercase id and alias.
    by_name: HashMap<String, usize>,
    /// Each language's index, by its grammar's scope.
    by_scope: HashMap<String, usize>,
    /// Each language's index, by what its tokens' scopes end with.
    by_suffix: HashMap<String, usize>,
    /// The languages, in the order added.
    languages: Vec<Language>,
    /// The id the next language's first bracket pair takes.
    next_pair_id: usize,
}

/// One language: how its files are recognized, its grammar, and its
/// configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// Other names it goes by, in modelines and lookups.
    pub aliases: Vec<String>,
    /// Its comments, brackets, and pairs.
    pub config: LanguageConfig,
    /// The extensions of its files, without the dot (`rs`, `d.ts`).
    pub extensions: Vec<String>,
    /// The names of its files that have no telling extension (`Makefile`).
    pub filenames: Vec<String>,
    /// The endings of its files' paths, `/`-separated, where neither name
    /// nor extension tells it (`.ssh/config`), matched whole components at
    /// a time, ignoring case.
    pub paths: Vec<String>,
    /// What its files' first line starts with, ignoring ASCII case.
    pub first_lines: Vec<String>,
    /// Its id.
    pub id: String,
    /// The interpreters a script's `#!` line runs it with, without version.
    pub interpreters: Vec<String>,
    /// Its TextMate grammar's scope (`source.rust`).
    pub scope: Option<String>,
    /// What its tokens' scopes end with, when not its scope's last part
    /// (`html` for `text.html.basic`).
    pub scope_suffix: Option<String>,
}

// ========================================================================
// Language Implementations
// ========================================================================

impl Language {
    /// A language named `id` that nothing recognizes yet.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            aliases: Vec::new(),
            config: LanguageConfig::default(),
            extensions: Vec::new(),
            filenames: Vec::new(),
            paths: Vec::new(),
            first_lines: Vec::new(),
            id: id.into(),
            interpreters: Vec::new(),
            scope: None,
            scope_suffix: None,
        }
    }

    /// What its tokens' scopes end with: its suffix, else its scope's last
    /// part.
    pub fn suffix(&self) -> Option<&str> {
        self.scope_suffix.as_deref().or_else(|| {
            let scope = self.scope.as_deref()?;
            scope.rsplit('.').next()
        })
    }
}

impl From<&Builtin> for Language {
    fn from(builtin: &Builtin) -> Self {
        let owned = |list: &[&str]| list.iter().map(|&item| item.to_owned()).collect();
        let brackets = builtin
            .brackets
            .iter()
            .map(|&[open, close]| Pair::new(open, close))
            .collect();
        let mut config = LanguageConfig::with_pairs(brackets, builtin.quotes);
        config.line_comment = builtin.line_comment.map(str::to_owned);
        config.indent_after = owned(builtin.indent_after);
        config.outdent_words = owned(builtin.outdent_words);
        config.continued_comments = owned(builtin.continued_comments);
        config.comment_leader = builtin.comment_leader.map(str::to_owned);
        if builtin.fold_by_indentation {
            config.folding = Folding::Indentation;
        }
        config.block_comment = builtin
            .block_comment
            .map(|[open, close]| Pair::new(open, close));
        Self {
            aliases: owned(builtin.aliases),
            config,
            extensions: owned(builtin.extensions),
            filenames: owned(builtin.filenames),
            paths: owned(builtin.paths),
            first_lines: owned(builtin.first_lines),
            id: builtin.id.to_owned(),
            interpreters: owned(builtin.interpreters),
            scope: Some(builtin.scope.to_owned()),
            scope_suffix: builtin.scope_suffix.map(str::to_owned),
        }
    }
}

// ========================================================================
// Languages Implementations
// ========================================================================

impl Languages {
    /// No languages.
    pub fn new() -> Self {
        Self::default()
    }

    /// The languages Syntactic knows without being told: about ninety common
    /// ones, with standard TextMate scope names.
    pub fn builtin() -> Self {
        let mut languages = Self::new();
        for builtin in BUILTINS {
            languages.add(Language::from(builtin));
        }
        languages
    }

    /// Adds `language`, replacing the one with its id.
    pub fn add(&mut self, language: Language) {
        match self
            .languages
            .iter()
            .position(|known| known.id == language.id)
        {
            Some(index) => {
                self.languages[index] = language;
                self.reindex();
            }
            None => {
                self.languages.push(language);
                self.index(self.languages.len() - 1);
            }
        }
    }

    /// The language with `name` as its id or an alias, ignoring case.
    pub fn get(&self, name: &str) -> Option<&Language> {
        let index = *self.by_name.get(&name.to_lowercase())?;
        Some(&self.languages[index])
    }

    /// The language a name such as a Markdown fence's gives: one with it
    /// as its id or an alias, else one with it as an extension (`rs`,
    /// `.rs`), ignoring case.
    pub fn find(&self, name: &str) -> Option<&Language> {
        let extension = name.strip_prefix('.').unwrap_or(name).to_lowercase();
        let index = self.by_extension.get(&extension).copied();
        self.get(name).or_else(|| Some(&self.languages[index?]))
    }

    /// Every language, in the order added.
    pub fn iter(&self) -> impl Iterator<Item = &Language> {
        self.languages.iter()
    }

    /// The language of the file at `path` starting with `head`, its first
    /// lines or more: a modeline decides, then the file's name, its
    /// extension (the longest known), its `#!` line, then its first line.
    pub fn detect(&self, path: impl AsRef<Path>, head: &str) -> Option<&Language> {
        let name = path
            .as_ref()
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_lowercase)
            .unwrap_or_default();
        let first_line = head
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches(BYTE_ORDER_MARK);
        let index = self
            .index_of_modeline(head)
            .or_else(|| self.by_filename.get(&name).copied())
            .or_else(|| self.index_of_path(path.as_ref()))
            .or_else(|| self.index_of_extension(&name))
            .or_else(|| self.index_of_interpreter(first_line))
            .or_else(|| self.index_of_first_line(first_line))?;
        Some(&self.languages[index])
    }

    /// The language a token in `scopes` is in: from the innermost scope
    /// outward, the first that starts with a language's grammar scope or
    /// ends with its suffix, so code embedded in another language is its
    /// own.
    pub fn language_at(&self, scopes: &Scopes) -> Option<&Language> {
        let index = scopes
            .iter_inner_first()
            .find_map(|scope| self.index_of_scope(scope))?;
        Some(&self.languages[index])
    }

    /// The brackets in `line`, tokenized as `tokens`, each code token's
    /// with the pairs of the language it is in, `root`'s where its scopes
    /// name none; so brackets in a Markdown code block are its language's.
    pub fn find_brackets(&self, root: &Language, line: &str, tokens: &[Token]) -> Vec<Bracket> {
        let mut brackets = Vec::new();
        self.find_brackets_into(root, line, tokens, &mut brackets);
        brackets
    }

    /// The brackets in `line` as [`Languages::find_brackets`] finds them,
    /// into `brackets`, cleared first, so a host reuses one buffer.
    pub fn find_brackets_into(
        &self,
        root: &Language,
        line: &str,
        tokens: &[Token],
        brackets: &mut Vec<Bracket>,
    ) {
        brackets.clear();
        let root = self.by_name.get(&root.id.to_lowercase()).copied();
        for token in tokens {
            if Context::of(&token.scopes) != Context::Code {
                continue;
            }
            let language = token
                .scopes
                .iter_inner_first()
                .find_map(|scope| self.index_of_scope(scope))
                .or(root);
            if let Some(language) = language {
                self.brackets[language].find_in_token(line, token, brackets);
            }
        }
    }

    // --------------------------------------------------------------------
    // Indexing
    // --------------------------------------------------------------------

    /// Rebuilds every index from the languages, in order.
    fn reindex(&mut self) {
        for map in [
            &mut self.by_extension,
            &mut self.by_filename,
            &mut self.by_interpreter,
            &mut self.by_name,
            &mut self.by_scope,
            &mut self.by_suffix,
        ] {
            map.clear();
        }
        self.brackets.clear();
        self.next_pair_id = 0;
        for index in 0..self.languages.len() {
            self.index(index);
        }
    }

    /// Indexes the language at `index`, over what an earlier one indexed.
    fn index(&mut self, index: usize) {
        let language = &self.languages[index];
        let lower = |items: &[String]| -> Vec<String> {
            items.iter().map(|item| item.to_lowercase()).collect()
        };
        let names = std::iter::once(language.id.to_lowercase()).chain(lower(&language.aliases));
        let extensions = lower(&language.extensions);
        let filenames = lower(&language.filenames);
        let interpreters = lower(&language.interpreters);
        let scope = language.scope.clone();
        let suffix = language.suffix().map(str::to_owned);
        let pairs = &language.config.brackets;
        let brackets = Brackets::with_first_id(pairs, self.next_pair_id);
        self.next_pair_id += pairs.len();
        match self.brackets.get_mut(index) {
            Some(slot) => *slot = brackets,
            None => self.brackets.push(brackets),
        }
        for name in names.collect::<Vec<_>>() {
            self.by_name.insert(name, index);
        }
        for extension in extensions {
            self.by_extension.insert(extension, index);
        }
        for filename in filenames {
            self.by_filename.insert(filename, index);
        }
        for interpreter in interpreters {
            self.by_interpreter.insert(interpreter, index);
        }
        if let Some(scope) = scope {
            self.by_scope.insert(scope, index);
        }
        if let Some(suffix) = suffix {
            self.by_suffix.insert(suffix, index);
        }
    }

    // --------------------------------------------------------------------
    // Detection
    // --------------------------------------------------------------------

    /// The language a modeline in the first lines of `head` names.
    fn index_of_modeline(&self, head: &str) -> Option<usize> {
        head.lines()
            .take(MODELINE_LINES)
            .filter_map(|line| emacs_mode(line).or_else(|| vim_filetype(line)))
            .find_map(|name| self.by_name.get(&name.to_lowercase()).copied())
    }

    /// The language one of whose path endings `path` ends with, whole
    /// components at a time, ignoring case.
    fn index_of_path(&self, path: &Path) -> Option<usize> {
        let path = path.to_string_lossy().replace('\\', "/").to_lowercase();
        self.languages.iter().position(|language| {
            language.paths.iter().any(|ending| {
                let ending = ending.to_lowercase();
                path == ending || path.ends_with(&format!("/{ending}"))
            })
        })
    }

    /// The language of the longest known extension of the lowercase file
    /// `name`.
    fn index_of_extension(&self, name: &str) -> Option<usize> {
        name.match_indices('.')
            .map(|(dot, _)| &name[dot + 1..])
            .filter(|extension| !extension.is_empty())
            .find_map(|extension| self.by_extension.get(extension).copied())
    }

    /// The language of the interpreter `first_line` names after `#!`,
    /// ignoring its version (`python3.12`).
    fn index_of_interpreter(&self, first_line: &str) -> Option<usize> {
        let program = interpreter_of(first_line)?.to_lowercase();
        let unversioned = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        self.by_interpreter
            .get(&program)
            .or_else(|| self.by_interpreter.get(unversioned))
            .copied()
    }

    /// The language, the latest added first, whose first lines `first_line`
    /// starts with.
    fn index_of_first_line(&self, first_line: &str) -> Option<usize> {
        let line = first_line.trim_start().as_bytes();
        self.languages.iter().rposition(|language| {
            language.first_lines.iter().any(|prefix| {
                line.len() >= prefix.len()
                    && line[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
            })
        })
    }

    /// The language `scope` is of: the longest of its prefixes that is a
    /// language's grammar scope, else the longest of its suffixes that a
    /// language's tokens end with.
    fn index_of_scope(&self, scope: &str) -> Option<usize> {
        let mut prefixes =
            std::iter::once(scope).chain(scope.rmatch_indices('.').map(|(dot, _)| &scope[..dot]));
        let mut suffixes = scope.match_indices('.').map(|(dot, _)| &scope[dot + 1..]);
        prefixes
            .find_map(|prefix| self.by_scope.get(prefix).copied())
            .or_else(|| suffixes.find_map(|suffix| self.by_suffix.get(suffix).copied()))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The mode an Emacs modeline on `line` names: `-*- mode: ruby -*-`, or
/// `-*- ruby -*-` alone.
fn emacs_mode(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once(EMACS_MARKER)?;
    let (inner, _) = rest.split_once(EMACS_MARKER)?;
    let inner = inner.trim();
    if !inner.contains(':') {
        return (!inner.is_empty()).then_some(inner);
    }
    inner.split(';').find_map(|variable| {
        let variable = variable.trim();
        let prefix = variable.get(..EMACS_MODE.len())?;
        prefix
            .eq_ignore_ascii_case(EMACS_MODE)
            .then(|| variable[EMACS_MODE.len()..].trim())
            .filter(|mode| !mode.is_empty())
    })
}

/// The file type a Vim modeline on `line` names: `vim: set ft=ruby:`.
fn vim_filetype(line: &str) -> Option<&str> {
    let settings = VIM_MARKERS.iter().find_map(|marker| {
        let at = line.find(marker)?;
        let starts_word = line[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        starts_word.then(|| &line[at + marker.len()..])
    })?;
    settings
        .split(|c: char| c.is_whitespace() || c == ':')
        .find_map(|setting| {
            VIM_SETTINGS
                .iter()
                .find_map(|key| setting.strip_prefix(key))
                .filter(|value| !value.is_empty())
        })
}

/// The program a `#!` line runs, without its directory; the program `env`
/// runs, past its options and variables, when that is `env`.
fn interpreter_of(line: &str) -> Option<&str> {
    let mut words = line.strip_prefix(SHEBANG)?.split_whitespace();
    let program = file_name(words.next()?);
    if program != ENV {
        return Some(program);
    }
    words
        .find(|word| !word.starts_with('-') && !word.contains('='))
        .map(file_name)
}

/// The last part of the path `path`.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use super::*;

    fn stack(scopes: &[&str]) -> Scopes {
        scopes.iter().fold(Scopes::default(), |stack, scope| {
            stack.push(Arc::from(*scope))
        })
    }

    fn detect(languages: &Languages, path: &str, head: &str) -> Option<String> {
        languages
            .detect(path, head)
            .map(|language| language.id.clone())
    }

    #[test]
    fn test_find_takes_an_id_an_alias_or_an_extension() {
        let languages = Languages::builtin();
        let rust = Some("rust");
        assert_eq!(languages.find("Rust").map(|found| found.id.as_str()), rust);
        assert_eq!(languages.find("rs").map(|found| found.id.as_str()), rust);
        assert_eq!(languages.find(".RS").map(|found| found.id.as_str()), rust);
        let python = languages.find("py").map(|found| found.id.as_str());
        assert_eq!(python, Some("python"));
        assert!(languages.find("no-such-language").is_none());
    }

    #[test]
    fn test_builtin_languages_claim_nothing_twice() {
        let (mut names, mut extensions, mut filenames, mut suffixes) = (
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
        );
        for language in Languages::builtin().iter() {
            for name in std::iter::once(&language.id).chain(&language.aliases) {
                assert!(names.insert(name.to_lowercase()), "name {name}");
            }
            for extension in &language.extensions {
                assert!(!extension.starts_with('.'), "{extension} has its dot");
                assert_eq!(*extension, extension.to_lowercase());
                assert!(
                    extensions.insert(extension.clone()),
                    "extension {extension}"
                );
            }
            for filename in &language.filenames {
                assert!(filenames.insert(filename.to_lowercase()), "file {filename}");
            }
            let suffix = language.suffix().expect("a scope");
            assert!(suffixes.insert(suffix.to_owned()), "suffix {suffix}");
        }
    }

    #[test]
    fn test_a_file_name_beats_its_extension() {
        let languages = Languages::builtin();
        assert_eq!(
            detect(&languages, "src/CMakeLists.txt", "").as_deref(),
            Some("cmake")
        );
        assert_eq!(
            detect(&languages, "Makefile", "").as_deref(),
            Some("makefile")
        );
        assert_eq!(detect(&languages, "notes.txt", ""), None);
    }

    #[test]
    fn test_a_path_s_ending_tells_a_file_its_name_does_not() {
        let languages = Languages::builtin();
        for path in [
            "/home/me/.ssh/config",
            ".ssh/config",
            "C:\\Users\\me\\.SSH\\Config",
        ] {
            assert_eq!(
                detect(&languages, path, "").as_deref(),
                Some("ssh-config"),
                "{path}"
            );
        }
        assert_eq!(detect(&languages, "/home/me/config", ""), None);
        assert_eq!(
            detect(&languages, "/home/me/not.ssh/config", ""),
            None,
            "whole components only"
        );
    }

    #[test]
    fn test_a_dialect_with_a_grammar_of_its_own_is_told_from_its_language() {
        let languages = Languages::builtin();
        let detected = |path: &str| detect(&languages, path, "");
        assert_eq!(detected("lib.mli").as_deref(), Some("ocaml.interface"));
        assert_eq!(detected("lib.ml").as_deref(), Some("ocaml"));
        assert_eq!(detected("a.jsonc").as_deref(), Some("jsonc"));
        assert_eq!(detected("tsconfig.json").as_deref(), Some("jsonc"));
        assert_eq!(detected("a.json").as_deref(), Some("json"));
        assert_eq!(detected("events.jsonl").as_deref(), Some("jsonl"));
        assert_eq!(detected(".gitignore").as_deref(), Some("ignore"));
        assert_eq!(detected("page.heex").as_deref(), Some("html-eex"));
    }

    #[test]
    fn test_the_longest_known_extension_decides_ignoring_case() {
        let mut languages = Languages::builtin();
        let mut declarations = Language::new("ts-declarations");
        declarations.extensions = vec!["d.ts".to_owned()];
        languages.add(declarations);
        assert_eq!(
            detect(&languages, "lib.d.ts", "").as_deref(),
            Some("ts-declarations")
        );
        assert_eq!(
            detect(&languages, "main.ts", "").as_deref(),
            Some("typescript")
        );
        assert_eq!(detect(&languages, "MAIN.RS", "").as_deref(), Some("rust"));
    }

    #[test]
    fn test_scripts_are_told_by_their_interpreter() {
        let languages = Languages::builtin();
        let script = |head| detect(&languages, "bin/run", head);
        assert_eq!(
            script("#!/usr/bin/env -S python3.12 -u\n").as_deref(),
            Some("python")
        );
        assert_eq!(script("#!/bin/bash\n").as_deref(), Some("shell"));
        assert_eq!(
            script("#!/usr/bin/env FOO=1 node\n").as_deref(),
            Some("javascript")
        );
        assert_eq!(script("#!/usr/bin/unknown\n"), None);
        assert_eq!(
            detect(&languages, "run.rb", "#!/bin/sh\n").as_deref(),
            Some("ruby"),
            "an extension beats the interpreter"
        );
    }

    #[test]
    fn test_a_modeline_beats_everything() {
        let languages = Languages::builtin();
        let emacs = "# -*- coding: utf-8; mode: ruby -*-\n";
        assert_eq!(detect(&languages, "x.py", emacs).as_deref(), Some("ruby"));
        let short = "#!/bin/sh\n# -*- python -*-\n";
        assert_eq!(detect(&languages, "x", short).as_deref(), Some("python"));
        let vim = "// vim: set ft=c++ sw=4:\n";
        assert_eq!(detect(&languages, "x.h", vim).as_deref(), Some("cpp"));
        let unknown = "# -*- mode: unknown -*-\n";
        assert_eq!(
            detect(&languages, "x.py", unknown).as_deref(),
            Some("python")
        );
        let not_a_modeline = "let envim: x = 1\n";
        assert_eq!(
            detect(&languages, "x.rs", not_a_modeline).as_deref(),
            Some("rust")
        );
    }

    #[test]
    fn test_a_first_line_tells_a_file_with_an_unknown_extension() {
        let languages = Languages::builtin();
        let xml = "\u{feff}<?XML version=\"1.0\"?>\n";
        assert_eq!(detect(&languages, "data.gpx", xml).as_deref(), Some("xml"));
        let html = "<!doctype html>\n";
        assert_eq!(
            detect(&languages, "page.tpl", html).as_deref(),
            Some("html")
        );
    }

    #[test]
    fn test_adding_a_language_again_replaces_it() {
        let mut languages = Languages::builtin();
        let mut rust = languages.get("rust").cloned().unwrap();
        rust.extensions = vec!["rust".to_owned()];
        languages.add(rust);
        assert_eq!(detect(&languages, "main.rust", "").as_deref(), Some("rust"));
        assert_eq!(
            detect(&languages, "main.rs", ""),
            None,
            "the old extension is gone"
        );
        assert_eq!(
            languages.get("RS").map(|language| language.id.as_str()),
            Some("rust")
        );
    }

    #[test]
    fn test_a_token_is_in_the_language_its_scopes_name() {
        let languages = Languages::builtin();
        let at = |scopes: &[&str]| languages.language_at(&stack(scopes)).map(|l| l.id.clone());
        let fenced = [
            "text.html.markdown",
            "markup.fenced_code.block.markdown",
            "meta.embedded.block.rust",
            "keyword.control.rust",
        ];
        assert_eq!(at(&fenced).as_deref(), Some("rust"));
        let heading = ["text.html.markdown", "markup.heading.markdown"];
        assert_eq!(at(&heading).as_deref(), Some("markdown"));
        let jsx = ["source.js.jsx", "keyword.control.js.jsx"];
        assert_eq!(at(&jsx).as_deref(), Some("javascriptreact"));
        let script = ["text.html.basic", "source.js.embedded.html"];
        assert_eq!(at(&script).as_deref(), Some("javascript"));
        assert_eq!(at(&["unknown.scope"]), None);
    }

    #[test]
    fn test_brackets_in_embedded_code_are_its_language_s() {
        let mut languages = Languages::builtin();
        let mut lisp = languages.get("emacs-lisp").cloned().unwrap();
        lisp.config.brackets = vec![Pair::new("(", ")")];
        languages.add(lisp);
        let markdown = languages.get("markdown").unwrap();
        let line = "{(a)}";
        let embedded = ["text.html.markdown", "meta.embedded.block.emacs.lisp"];
        let tokens = [
            Token {
                start: 0,
                end: 1,
                scopes: stack(&["text.html.markdown"]),
            },
            Token {
                start: 1,
                end: 4,
                scopes: stack(&embedded),
            },
            Token {
                start: 4,
                end: 5,
                scopes: stack(&["text.html.markdown"]),
            },
        ];
        let found = languages.find_brackets(markdown, line, &tokens);
        let starts: Vec<usize> = found.iter().map(|bracket| bracket.start).collect();
        assert_eq!(starts, [0, 1, 3, 4]);
        assert_ne!(found[0].pair, found[1].pair, "the languages' pairs differ");
        assert_eq!(found[1].pair, found[2].pair);
        assert_eq!(found[0].pair, found[3].pair);
    }

    #[test]
    fn test_builtin_quotes_close_only_in_code() {
        let languages = Languages::builtin();
        let rust = &languages.get("rust").unwrap().config;
        assert_eq!(rust.folding, Folding::Brackets);
        let python = &languages.get("python").unwrap().config;
        assert_eq!(python.folding, Folding::Indentation);
        assert_eq!(rust.line_comment.as_deref(), Some("//"));
        assert!(
            rust.auto_close("x = \"", crate::Context::Code, None)
                .is_some()
        );
        assert!(
            rust.auto_close("x = '", crate::Context::Code, None)
                .is_none(),
            "lifetimes"
        );
        assert!(
            rust.auto_close("// \"", crate::Context::Comment, None)
                .is_none()
        );
        assert!(
            rust.auto_close("f(", crate::Context::Comment, None)
                .is_some()
        );
    }
}
