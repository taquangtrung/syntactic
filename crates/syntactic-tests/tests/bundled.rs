//! The grammars bundled with syntactic: every one reads and every pattern of
//! each compiles, and the built-in languages find theirs.

use syntactic::{Languages, Registry, Tokenizer};

#[test]
fn test_every_bundled_pattern_compiles() {
    let registry = Registry::bundled();
    let mut errors = Vec::new();
    for scope in registry.scopes() {
        let grammar = registry.grammar(scope).expect("a bundled grammar");
        grammar.precompile();
        for (pattern, error) in grammar.pattern_errors() {
            errors.push(format!("{scope}: {pattern:?}: {error}"));
        }
    }
    errors.sort();
    errors.dedup();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn test_builtin_languages_find_their_bundled_grammars() {
    let registry = Registry::bundled();
    let languages = Languages::builtin();
    let mut missing: Vec<&str> = languages
        .iter()
        .filter_map(|language| language.scope.as_deref())
        .filter(|scope| !registry.contains(scope))
        .collect();
    missing.sort_unstable();
    missing.dedup();
    assert!(missing.is_empty(), "no bundled grammar: {missing:?}");
}

#[test]
fn test_a_toml_fence_in_markdown_is_read_as_toml() {
    let registry = Registry::bundled();
    let grammar = registry.grammar("text.html.markdown").expect("markdown");
    let mut tokenizer = Tokenizer::new(grammar);
    let fence = tokenizer.tokenize_line("```toml", None);
    let line = "name = \"syntactic\"";
    let tokenized = tokenizer.tokenize_line(line, Some(&fence.state));
    let key = tokenized
        .tokens
        .iter()
        .find(|token| &line[token.start..token.end] == "name")
        .expect("the key");
    assert_eq!(
        key.scopes.innermost(),
        Some("support.type.property-name.toml")
    );
}

/// A line of each language whose grammar comes from the project that
/// writes it rather than from VS Code, a word of it, and the scope that
/// word is read in: no colorize results check these grammars.
const UPSTREAM_SAMPLES: &[(&str, &str, &str, &str)] = &[
    ("source.cmake", "if(WIN32)", "if", "keyword.cmake"),
    (
        "source.commonlisp",
        "(defun f (x) x)",
        "defun",
        "storage.type.function.defname.commonlisp",
    ),
    (
        "source.emacs.lisp",
        "(defun f (x) x)",
        "defun",
        "keyword.control.define.emacs.lisp",
    ),
    (
        "source.emacs.lisp",
        "(defun my-f (x) x)",
        "my-f",
        "entity.name.function.emacs.lisp",
    ),
    (
        "source.emacs.lisp",
        "(cl-defstruct point x y)",
        "point",
        "entity.name.type.emacs.lisp",
    ),
    (
        "source.elixir",
        "defmodule Foo do",
        "defmodule",
        "keyword.control.module.elixir",
    ),
    (
        "source.erlang",
        "-module(foo).",
        "module",
        "keyword.control.directive.module.erlang",
    ),
    (
        "source.fish",
        "function greet",
        "function",
        "keyword.control.fish",
    ),
    (
        "source.graphql",
        "query Foo { bar }",
        "query",
        "keyword.operation.graphql",
    ),
    (
        "source.haskell",
        "module Main where",
        "module",
        "keyword.other.module.haskell",
    ),
    (
        "source.java",
        "public record Point(int x) {}",
        "record",
        "storage.modifier.java",
    ),
    (
        "source.kdl",
        "node key=1",
        "key",
        "entity.other.attribute-name.kdl",
    ),
    (
        "source.kotlin",
        "fun main() {}",
        "fun",
        "keyword.hard.fun.kotlin",
    ),
    ("source.nginx", "listen 80;", "80", "constant.numeric"),
    ("source.nix", "let x = 1; in x", "let", "keyword.other.nix"),
    ("source.ocaml", "let rec f x = x", "let", "keyword.ocaml"),
    (
        "source.proto",
        "message Foo {}",
        "message",
        "keyword.other.proto",
    ),
    (
        "source.sass",
        "$color: red",
        "$color",
        "variable.other.name",
    ),
    (
        "source.scala",
        "object Main {}",
        "object",
        "keyword.declaration.scala",
    ),
    (
        "source.scheme",
        "(define (f x) x)",
        "define",
        "keyword.control.scheme",
    ),
    (
        "source.ssh-config",
        "Host example",
        "Host",
        "keyword.other.definition.host.ssh-config",
    ),
    (
        "source.sshd-config",
        "PermitRootLogin no",
        "PermitRootLogin",
        "keyword.control.sshd-config",
    ),
    (
        "source.svelte",
        "<script>let x;</script>",
        "let",
        "storage.type.js",
    ),
    (
        "source.terraform",
        "resource \"aws_s3_bucket\" \"b\" {}",
        "resource",
        "storage.type.terraform",
    ),
    (
        "source.toml",
        "[package]",
        "package",
        "support.type.property-name.table.toml",
    ),
    (
        "source.viml",
        "function! Foo()",
        "function",
        "storage.function.viml",
    ),
    (
        "source.wit",
        "interface foo {}",
        "interface",
        "storage.type.wit",
    ),
    ("source.zig", "const x = 1;", "const", "keyword.default.zig"),
    (
        "text.crontab",
        "*/5 * * * * cmd",
        "*/5",
        "constant.numeric.minute.crontab",
    ),
    (
        "text.html.vue",
        "<div v-if=\"x\"></div>",
        "v-if",
        "keyword.control.conditional.vue",
    ),
];

#[test]
fn test_upstream_grammars_read_their_keywords() {
    let registry = Registry::bundled();
    let mut wrong = Vec::new();
    for &(scope, line, word, expected) in UPSTREAM_SAMPLES {
        let grammar = registry.grammar(scope).expect("a bundled grammar");
        let tokenized = Tokenizer::new(grammar).tokenize_line(line, None);
        let read = tokenized
            .tokens
            .iter()
            .find(|token| &line[token.start..token.end] == word)
            .and_then(|token| token.scopes.innermost());
        if read != Some(expected) {
            wrong.push(format!("{scope}: {word:?} read as {read:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn test_a_texts_comments_are_found_as_its_grammar_reads_them() {
    let registry = Registry::bundled();
    let comments = |scope: &str, text: &'static str| -> Vec<&'static str> {
        let grammar = registry.grammar(scope).expect("a bundled grammar");
        syntactic::comment_ranges(&mut Tokenizer::new(grammar), text)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    };
    let rust = "let s = \"// no\"; // yes\n/* one\n   two */ let c = '\"'; // three\n";
    assert_eq!(
        comments("source.rust", rust),
        ["// yes", "/* one", "   two */", "// three"]
    );
    let python = "s = '# no'  # yes\ndef f():\n    \"\"\"Docs.\"\"\"\n";
    assert_eq!(
        comments("source.python", python),
        ["# yes", "\"\"\"Docs.\"\"\""]
    );
}
