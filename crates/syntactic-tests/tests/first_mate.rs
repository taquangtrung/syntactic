//! The first-mate conformance tests VS Code's `vscode-textmate` runs: each
//! loads some grammars, tokenizes some lines, and expects each token's text
//! and scopes exactly (`tests/fixtures/first-mate`, MIT licensed).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use syntactic::{Registry, Tokenizer};

/// Where the tests and their grammars are.
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/first-mate")
}

/// Runs one test, returning a description of each line that differs.
fn run(test: &Value) -> Vec<String> {
    let dir = fixtures();
    let mut registry = Registry::new();
    let mut root = test["grammarScopeName"].as_str().map(str::to_owned);
    for path in test["grammars"].as_array().into_iter().flatten() {
        let path = path.as_str().expect("a path");
        let text = fs::read_to_string(dir.join(path)).expect("a grammar file");
        let scope = registry.add_json(&text).expect("a grammar");
        if test["grammarPath"].as_str() == Some(path) {
            root = Some(scope);
        }
    }
    let root = root.expect("a root grammar");
    for injector in test["grammarInjections"].as_array().into_iter().flatten() {
        registry.inject(injector.as_str().expect("a scope"), &root);
    }
    let grammar = registry.grammar(&root).expect("the root grammar");
    let mut tokenizer = Tokenizer::new(grammar);
    let mut state = None;
    let mut failures = Vec::new();
    for case in test["lines"].as_array().expect("lines") {
        let line = case["line"].as_str().expect("a line");
        let tokenized = tokenizer.tokenize_line(line, state.as_ref());
        let actual: Vec<(String, Vec<String>)> = tokenized
            .tokens
            .iter()
            .map(|token| {
                let scopes = token
                    .scopes
                    .to_vec()
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                (line[token.start..token.end].to_owned(), scopes)
            })
            .collect();
        let expected: Vec<(String, Vec<String>)> = case["tokens"]
            .as_array()
            .expect("tokens")
            .iter()
            .map(|token| {
                let value = token["value"].as_str().expect("a value").to_owned();
                let scopes = token["scopes"]
                    .as_array()
                    .expect("scopes")
                    .iter()
                    .map(|scope| scope.as_str().expect("a scope").to_owned())
                    .collect();
                (value, scopes)
            })
            .filter(|(value, _)| line.is_empty() || !value.is_empty())
            .collect();
        if actual != expected {
            failures.push(format!(
                "line {line:?}\n  expected {expected:?}\n  actual   {actual:?}"
            ));
        }
        state = Some(tokenized.state);
    }
    failures
}

#[test]
fn test_first_mate_conformance() {
    let tests: Value = serde_json::from_str(
        &fs::read_to_string(fixtures().join("tests.json")).expect("tests.json"),
    )
    .expect("valid JSON");
    let tests = tests.as_array().expect("a list");
    let mut failed = Vec::new();
    for test in tests {
        let failures = run(test);
        if !failures.is_empty() {
            failed.push(format!(
                "{}:\n{}",
                test["desc"].as_str().unwrap_or("?"),
                failures.join("\n")
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} tests failed:\n\n{}",
        failed.len(),
        tests.len(),
        failed.join("\n\n")
    );
}
