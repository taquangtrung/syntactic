//! iris against vscode-textmate, the engine VS Code runs: each sample in
//! `tests/fixtures/oracle/samples/`, a file in a language whose grammar VS
//! Code does not ship (or ships another of), tokenized as
//! `scripts/oracle/tokenize.mjs` had vscode-textmate tokenize it with the
//! grammars bundled in `crates/iris-grammars/`. The colorize tests hold
//! VS Code's own grammars to VS Code's tokens; these hold the rest.

#![cfg(feature = "grammars")]

use std::fs;
use std::path::Path;

use iris::{Languages, Registry, Tokenizer};
use serde_json::Value;

/// The oracle's fixtures.
fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/oracle")
}

#[test]
fn test_samples_tokenize_as_vscode_textmate_does() {
    let registry = Registry::bundled();
    let languages = Languages::builtin();
    let mut failures = Vec::new();
    let mut checked = 0;
    let mut results: Vec<_> = fs::read_dir(fixtures().join("results"))
        .expect("results")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    results.sort();
    for result in results {
        let name = result.file_stem().and_then(|s| s.to_str()).expect("a name");
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(&result).expect("a result")).expect("JSON");
        let scope = expected["scope"].as_str().expect("a scope");
        let sample = fixtures().join("samples").join(name);
        let text = fs::read_to_string(&sample).expect("a sample");
        let detected = languages
            .detect(&sample, text.lines().next().unwrap_or(""))
            .and_then(|language| language.scope.clone());
        if detected.as_deref() != Some(scope) {
            failures.push(format!("{name}: detected as {detected:?}, not {scope}"));
        }
        let mut tokenizer = Tokenizer::new(registry.grammar(scope).expect("bundled"));
        let mut state = None;
        let lines = expected["lines"].as_array().expect("lines");
        for (number, (line, wanted)) in text.lines().zip(lines).enumerate() {
            let tokenized = tokenizer.tokenize_line(line, state.as_ref());
            let actual: Vec<(usize, String)> = tokenized
                .tokens
                .iter()
                .map(|token| (token.start, token.scopes.to_vec().join(" ")))
                .collect();
            let wanted: Vec<(usize, String)> = wanted
                .as_array()
                .expect("tokens")
                .iter()
                .map(|token| {
                    let start = token[0].as_u64().expect("a start") as usize;
                    (start, token[1].as_str().expect("scopes").to_owned())
                })
                .collect();
            if actual != wanted {
                let at = actual.iter().zip(&wanted).position(|(a, w)| a != w);
                let at = at.unwrap_or(actual.len().min(wanted.len()));
                failures.push(format!(
                    "{name} line {}: {line:?}\n  token {at}: iris {:?}\n  vscode-textmate {:?}",
                    number + 1,
                    actual.get(at),
                    wanted.get(at),
                ));
                break;
            }
            state = Some(tokenized.state);
        }
        checked += 1;
    }
    assert!(checked >= 30, "only {checked} samples");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
