//! Tokenizing speed of syntactic against giallo (VS Code's grammars, pure Rust)
//! and syntect (Sublime's grammars, on the same pure-Rust regex engine), on
//! real files kept in `samples/` (their sources and licenses in
//! `samples/SOURCES.txt`), so results do not depend on what a machine has
//! installed. Each engine tokenizes each file whole: once cold, its
//! patterns compiled on the way, then warm, the fastest of several runs.
//!
//! Run with `cargo run --release -p syntactic-bench`. VS Code's grammars are the
//! ones bundled in `crates/syntactic-grammars/`, or an install's when
//! `SYNTACTIC_VSCODE_EXTENSIONS` names its `extensions` folder.

use std::collections::HashMap;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How many warm runs each measurement takes the fastest of: on a busy
/// machine the fastest run is the one least disturbed.
const RUNS: usize = 15;

/// The files tokenized: a name, the file in `samples/`, VS Code's scope for
/// it, and the extension syntect finds its syntax by.
const SAMPLES: &[(&str, &str, &str, &str)] = &[
    ("jquery.js", "jquery.js", "source.js", "js"),
    ("argparse.py", "argparse.py", "source.python", "py"),
    ("editor.rs", "editor.rs", "source.rust", "rs"),
    ("embedding.md", "embedding.md", "text.html.markdown", "md"),
    ("zlib.h", "zlib.h", "source.c", "c"),
];

/// A file to tokenize.
struct Sample {
    /// What the results call it.
    name: &'static str,
    /// Its text.
    text: String,
    /// VS Code's scope for it.
    scope: &'static str,
    /// The extension syntect finds its syntax by.
    extension: &'static str,
}

/// One engine's times for one file.
struct Times {
    /// The first run, compiling patterns on the way.
    cold: Duration,
    /// The fastest warm run.
    warm: Duration,
}

fn main() {
    let dir = std::env::var_os("SYNTACTIC_VSCODE_EXTENSIONS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../syntactic-grammars"));
    let grammars = vscode_grammars(&dir);
    let samples: Vec<Sample> = SAMPLES
        .iter()
        .filter_map(|&(name, path, scope, extension)| {
            Some(Sample {
                name,
                text: fs::read_to_string(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("samples")
                        .join(path),
                )
                .ok()?,
                scope,
                extension,
            })
        })
        .collect();
    println!(
        "{:<13} {:>6} {:>7} | {:>16} | {:>9} | {:>16} | {:>16} | {:>16}",
        "file",
        "lines",
        "KiB",
        "syntactic c/w",
        "restored",
        "syntactic, plain",
        "giallo cold/warm",
        "syntect cold/warm"
    );
    for sample in &samples {
        let syntactic = time_syntactic(&grammars, sample, true);
        let restored = time_syntactic_restored(&grammars, sample);
        let plain = time_syntactic(&grammars, sample, false);
        let giallo = time_giallo(&grammars, sample);
        let syntect = time_syntect(sample);
        println!(
            "{:<13} {:>6} {:>7.1} | {} | {:>9} | {} | {} | {}",
            sample.name,
            sample.text.lines().count(),
            sample.text.len() as f64 / 1024.0,
            show(syntactic.as_ref()),
            restored.map_or("-".to_owned(), |cold| format!(
                "{:.2}",
                cold.as_secs_f64() * 1e3
            )),
            show(plain.as_ref()),
            show(giallo.as_ref()),
            show(syntect.as_ref()),
        );
    }
    println!(
        "\ngiallo reads no injections from VS Code's manifests: compare it with the column without them"
    );
    println!("\ntimes in milliseconds; warm is the fastest of {RUNS} runs");
}

/// A cell of the table: cold and warm milliseconds.
fn show(times: Option<&Times>) -> String {
    match times {
        Some(times) => format!(
            "{:>7.2} {:>8.2}",
            times.cold.as_secs_f64() * 1e3,
            times.warm.as_secs_f64() * 1e3
        ),
        None => format!("{:>16}", "n/a"),
    }
}

/// The fastest of `RUNS` runs of `run`, after the first.
fn warm(mut run: impl FnMut()) -> Duration {
    (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// Every JSON grammar VS Code contributes, as its file and its scope, and
/// which grammars inject into which scopes.
struct Grammars {
    /// Each grammar file, with its scope and its `name`.
    files: Vec<(PathBuf, String, String)>,
    /// Injected grammar scopes, with the scope they inject into.
    injections: Vec<(String, String)>,
}

/// Reads VS Code's contributed grammars.
fn vscode_grammars(dir: &Path) -> Grammars {
    let mut files = Vec::new();
    let mut injections = Vec::new();
    let mut seen = HashMap::new();
    let mut extensions: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|entry| Some(entry.ok()?.path()))
                .collect()
        })
        .unwrap_or_default();
    extensions.sort();
    for extension in extensions {
        let Some(manifest) = fs::read_to_string(extension.join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            continue;
        };
        for grammar in manifest["contributes"]["grammars"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(path) = grammar["path"]
                .as_str()
                .filter(|path| path.ends_with(".json"))
            else {
                continue;
            };
            let path = extension.join(path);
            let Some(json) = fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            else {
                continue;
            };
            let (Some(scope), name) = (json["scopeName"].as_str(), json["name"].as_str()) else {
                continue;
            };
            if seen.insert(scope.to_owned(), ()).is_some() {
                continue;
            }
            let name = name.unwrap_or(scope).to_lowercase();
            files.push((path, scope.to_owned(), name));
            for target in grammar["injectTo"].as_array().into_iter().flatten() {
                if let Some(target) = target.as_str() {
                    injections.push((scope.to_owned(), target.to_owned()));
                }
            }
        }
    }
    Grammars { files, injections }
}

/// syntactic: VS Code's grammars, a fresh tokenizer per run, with VS Code's
/// injections when `inject` says.
fn time_syntactic(grammars: &Grammars, sample: &Sample, inject: bool) -> Option<Times> {
    let mut registry = syntactic::Registry::new();
    for (path, _, _) in &grammars.files {
        let _ = registry.add_json(&fs::read_to_string(path).ok()?);
    }
    for (injector, target) in grammars.injections.iter().filter(|_| inject) {
        registry.inject(injector, target);
    }
    let run = |grammar: &std::sync::Arc<syntactic::Grammar>| {
        let mut tokenizer = syntactic::Tokenizer::new(grammar.clone());
        let mut tokens = Vec::new();
        let mut state = None;
        for line in sample.text.lines() {
            state = Some(tokenizer.tokenize_line_into(line, state.as_ref(), &mut tokens));
            black_box(&tokens);
        }
    };
    let start = Instant::now();
    let grammar = registry.grammar(sample.scope).ok()?;
    run(&grammar);
    let cold = start.elapsed();
    Some(Times {
        cold,
        warm: warm(|| run(&grammar)),
    })
}

/// syntactic cold, with the analysis a first run worked out restored, as a host
/// keeping it between runs does.
fn time_syntactic_restored(grammars: &Grammars, sample: &Sample) -> Option<Duration> {
    let mut registry = syntactic::Registry::new();
    for (path, _, _) in &grammars.files {
        let _ = registry.add_json(&fs::read_to_string(path).ok()?);
    }
    for (injector, target) in &grammars.injections {
        registry.inject(injector, target);
    }
    let run = |grammar: &std::sync::Arc<syntactic::Grammar>| {
        let mut tokenizer = syntactic::Tokenizer::new(grammar.clone());
        let mut tokens = Vec::new();
        let mut state = None;
        for line in sample.text.lines() {
            state = Some(tokenizer.tokenize_line_into(line, state.as_ref(), &mut tokens));
            black_box(&tokens);
        }
    };
    let first = registry.grammar(sample.scope).ok()?;
    run(&first);
    let saved = first.analysis().to_bytes();
    registry.restore(syntactic::Analysis::from_bytes(&saved)?);
    let start = Instant::now();
    let grammar = registry.grammar(sample.scope).ok()?;
    run(&grammar);
    Some(start.elapsed())
}

/// giallo: VS Code's grammars, highlighting with an empty theme, so its
/// time is its tokenizing plus little else.
fn time_giallo(grammars: &Grammars, sample: &Sample) -> Option<Times> {
    // giallo panics on some of VS Code's grammars: each is tried alone
    // first, and only those it reads are given to it.
    let usable = |path: &Path| {
        std::panic::catch_unwind(|| {
            let mut registry = giallo::Registry::default();
            registry.add_grammar_from_path(path).is_ok() && {
                registry.link_grammars();
                true
            }
        })
        .unwrap_or(false)
    };
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut registry = giallo::Registry::default();
    let mut name = None;
    let mut refused = Vec::new();
    for (path, scope, grammar_name) in &grammars.files {
        if !usable(path) {
            refused.push(scope.clone());
            continue;
        }
        if registry.add_grammar_from_path(path).is_ok() && scope == sample.scope {
            name = Some(grammar_name.clone());
        }
    }
    std::panic::set_hook(hook);
    if !refused.is_empty() && sample.name == SAMPLES[0].0 {
        eprintln!(
            "giallo panics on {} grammars: {}",
            refused.len(),
            refused.join(", ")
        );
    }
    registry
        .add_theme_from_bytes(
            br##"{"name": "bench", "type": "dark", "colors": {"editor.foreground": "#ffffff", "editor.background": "#000000"}, "tokenColors": []}"##,
        )
        .ok()?;
    registry.link_grammars();
    let options = giallo::HighlightOptions::new(name?, giallo::ThemeVariant::Single("bench"));
    let start = Instant::now();
    black_box(registry.highlight(&sample.text, &options).ok()?);
    let cold = start.elapsed();
    Some(Times {
        cold,
        warm: warm(|| {
            black_box(registry.highlight(&sample.text, &options).ok());
        }),
    })
}

/// syntect: its own Sublime grammars, parsing only.
fn time_syntect(sample: &Sample) -> Option<Times> {
    use syntect::parsing::{ParseState, SyntaxSet};
    use syntect::util::LinesWithEndings;
    let set = SyntaxSet::load_defaults_newlines();
    let syntax = set.find_syntax_by_extension(sample.extension)?;
    let run = || {
        let mut state = ParseState::new(syntax);
        for line in LinesWithEndings::from(&sample.text) {
            black_box(state.parse_line(line, &set).ok());
        }
    };
    let start = Instant::now();
    run();
    let cold = start.elapsed();
    Some(Times {
        cold,
        warm: warm(run),
    })
}
