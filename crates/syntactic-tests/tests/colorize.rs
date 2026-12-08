//! VS Code's colorize tests: real files tokenized with VS Code's own
//! grammars, against the tokens VS Code produced for them
//! (`tests/fixtures/colorize`, MIT licensed, from the VS Code version whose
//! grammars are read). The grammars are the bundled ones, in
//! `crates/syntactic-grammars/`, laid out as VS Code's extensions folder is, or
//! an install's when `SYNTACTIC_VSCODE_EXTENSIONS` names its `extensions` folder.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use syntactic::{
    BracketState, Brackets, DEFAULT_SCAN_LINES, EnterAction, Indent, LanguageConfig, Languages,
    Position, Registry, Tokenizer, fold_by_brackets, fold_by_indentation, matching_bracket,
};

/// The fixtures whose bundled grammar is not the VS Code version's, so
/// match only with an install's grammars: Java's is atom's (MIT), which VS
/// Code shipped until 1.80, where VS Code's is now Red Hat's (EPL-2.0).
const NOT_VSCODE_GRAMMARS: &[&str] = &["basic.java"];

/// Where VS Code's built-in extensions are: the crate of bundled grammars,
/// unless `SYNTACTIC_VSCODE_EXTENSIONS` names an install's.
fn extensions_dirs() -> Vec<PathBuf> {
    match std::env::var_os("SYNTACTIC_VSCODE_EXTENSIONS") {
        Some(dir) => vec![PathBuf::from(dir)],
        None => vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../syntactic-grammars")],
    }
}

/// VS Code's grammars, and which grammar each file name or extension
/// tokenizes with.
struct VsCode {
    /// Every contributed grammar.
    registry: Registry,
    /// The grammar's scope, by language id.
    scope_of_language: HashMap<String, String>,
    /// The language id, by file extension (with its dot) or file name.
    language_of_file: HashMap<String, String>,
    /// Each language's configuration, or why it could not be read, by
    /// language id.
    config_of_language: HashMap<String, Result<LanguageConfig, String>>,
}

/// Reads every extension's contributed languages and grammars.
fn load(dirs: &[PathBuf]) -> VsCode {
    let mut registry = Registry::new();
    let mut scope_of_language = HashMap::new();
    let mut language_of_file = HashMap::new();
    let mut config_of_language = HashMap::new();
    let mut injections = Vec::new();
    let mut entries: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|dir| fs::read_dir(dir).expect("an extensions folder"))
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    entries.sort();
    for extension in entries {
        let Ok(manifest) = fs::read_to_string(extension.join("package.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<Value>(&manifest) else {
            continue;
        };
        let contributes = &manifest["contributes"];
        for language in contributes["languages"].as_array().into_iter().flatten() {
            let Some(id) = language["id"].as_str() else {
                continue;
            };
            if let Some(path) = language["configuration"].as_str() {
                let config = fs::read_to_string(extension.join(path))
                    .map_err(|error| error.to_string())
                    .and_then(|json| {
                        LanguageConfig::from_json(&json).map_err(|error| error.to_string())
                    });
                config_of_language.insert(id.to_owned(), config);
            }
            for key in ["extensions", "filenames"] {
                for name in language[key].as_array().into_iter().flatten() {
                    if let Some(name) = name.as_str() {
                        language_of_file
                            .entry(name.to_lowercase())
                            .or_insert_with(|| id.to_owned());
                    }
                }
            }
        }
        for grammar in contributes["grammars"].as_array().into_iter().flatten() {
            let Some(path) = grammar["path"].as_str() else {
                continue;
            };
            let Ok(text) = fs::read_to_string(extension.join(path)) else {
                continue;
            };
            let added = match path.ends_with(".json") {
                true => registry.add_json(&text),
                false => registry.add_plist(&text),
            };
            let Ok(scope) = added else { continue };
            if let Some(language) = grammar["language"].as_str() {
                scope_of_language.insert(language.to_owned(), scope.clone());
            }
            for target in grammar["injectTo"].as_array().into_iter().flatten() {
                if let Some(target) = target.as_str() {
                    injections.push((scope.clone(), target.to_owned()));
                }
            }
        }
    }
    for (injector, target) in injections {
        registry.inject(&injector, &target);
    }
    VsCode {
        registry,
        scope_of_language,
        language_of_file,
        config_of_language,
    }
}

/// The language id VS Code gives `file`.
fn language_for<'a>(vscode: &'a VsCode, file: &str) -> Option<&'a String> {
    let lower = file.to_lowercase();
    vscode.language_of_file.get(&lower).or_else(|| {
        let dot = lower.rfind('.')?;
        vscode.language_of_file.get(&lower[dot..])
    })
}

/// The scope of the grammar VS Code tokenizes `file` with.
fn scope_for(vscode: &VsCode, file: &str) -> Option<String> {
    let language = language_for(vscode, file)?;
    vscode.scope_of_language.get(language).cloned()
}

/// The colorize fixtures' file names, sorted, and the folder they are in.
fn fixture_names() -> (PathBuf, Vec<String>) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/colorize");
    let mut names: Vec<String> = fs::read_dir(fixtures.join("fixtures"))
        .expect("fixtures")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    (fixtures, names)
}

/// The tokens of `text` as VS Code's results write them: each token's text
/// and its scopes joined by spaces, empty tokens left out.
fn tokens(tokenizer: &mut Tokenizer, text: &str) -> Vec<(String, String)> {
    let mut state = None;
    let mut out = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let tokenized = tokenizer.tokenize_line(line, state.as_ref());
        // VS Code's results merge neighbouring tokens of the same scopes
        // within a line.
        let mut line_tokens: Vec<(String, String)> = Vec::new();
        for token in &tokenized.tokens {
            if token.start == token.end {
                continue;
            }
            let text = &line[token.start..token.end];
            let scopes = token.scopes.to_vec().join(" ");
            match line_tokens.last_mut() {
                Some((last_text, last_scopes)) if *last_scopes == scopes => {
                    last_text.push_str(text);
                }
                _ => line_tokens.push((text.to_owned(), scopes)),
            }
        }
        out.extend(line_tokens);
        state = Some(tokenized.state);
    }
    out
}

#[test]
fn test_every_vscode_pattern_compiles() {
    let vscode = load(&extensions_dirs());
    let mut scopes: Vec<&String> = vscode.scope_of_language.values().collect();
    scopes.sort();
    scopes.dedup();
    let mut errors = Vec::new();
    for scope in scopes {
        let grammar = vscode.registry.grammar(scope).expect("a grammar");
        grammar.precompile();
        for (pattern, error) in grammar.pattern_errors() {
            errors.push(format!("{scope}: {pattern:?}: {error}"));
        }
    }
    errors.sort();
    errors.dedup();
    assert!(
        errors.is_empty(),
        "{} patterns failed:\n{}",
        errors.len(),
        errors.join("\n")
    );
}

#[test]
fn test_vscode_colorize_fixtures() {
    let vscode = load(&extensions_dirs());
    let (fixtures, names) = fixture_names();
    let (mut passed, mut failed, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    for name in &names {
        let result_name = match name.rfind('.') {
            Some(dot) if dot > 0 => format!("{}_{}.json", &name[..dot], &name[dot + 1..]),
            _ => format!("{name}.json"),
        };
        let Ok(expected) = fs::read_to_string(fixtures.join("results").join(&result_name)) else {
            skipped.push(format!("{name}: no result"));
            continue;
        };
        let Some(scope) = scope_for(&vscode, name) else {
            skipped.push(format!("{name}: no grammar"));
            continue;
        };
        let bundled = std::env::var_os("SYNTACTIC_VSCODE_EXTENSIONS").is_none();
        if bundled && NOT_VSCODE_GRAMMARS.contains(&name.as_str()) {
            skipped.push(format!("{name}: the bundled grammar is not VS Code's"));
            continue;
        }
        let grammar = vscode.registry.grammar(&scope).expect("a grammar");
        let mut tokenizer = Tokenizer::new(grammar.clone());
        let text = fs::read_to_string(fixtures.join("fixtures").join(name)).expect("a fixture");
        let actual = tokens(&mut tokenizer, &text);
        let expected: Vec<(String, String)> = serde_json::from_str::<Value>(&expected)
            .expect("a result")
            .as_array()
            .expect("tokens")
            .iter()
            .map(|token| {
                (
                    token["c"].as_str().unwrap_or("").to_owned(),
                    token["t"].as_str().unwrap_or("").to_owned(),
                )
            })
            .filter(|(text, _)| !text.is_empty())
            .collect();
        if actual == expected {
            passed.push(name.clone());
            continue;
        }
        let at = actual
            .iter()
            .zip(&expected)
            .position(|(a, e)| a != e)
            .unwrap_or(actual.len().min(expected.len()));
        let errors: Vec<String> = grammar
            .pattern_errors()
            .into_iter()
            .map(|(pattern, error)| format!("  pattern {pattern:?}: {error}"))
            .collect();
        failed.push(format!(
            "{name} ({scope}) differs at token {at} of {}:\n  expected {:?}\n  actual   {:?}\n{}",
            expected.len(),
            expected.get(at),
            actual.get(at),
            errors.join("\n")
        ));
    }
    eprintln!(
        "colorize: {} passed, {} failed, {} skipped",
        passed.len(),
        failed.len(),
        skipped.len()
    );
    for line in &skipped {
        eprintln!("skipped {line}");
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn test_every_vscode_language_configuration_is_read() {
    let vscode = load(&extensions_dirs());
    let mut failed: Vec<String> = vscode
        .config_of_language
        .iter()
        .filter_map(|(language, config)| Some(format!("{language}: {}", config.as_ref().err()?)))
        .collect();
    failed.sort();
    assert!(
        !vscode.config_of_language.is_empty(),
        "no configuration found"
    );
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn test_brackets_match_both_ways_in_colorize_fixtures() {
    let vscode = load(&extensions_dirs());
    let (fixtures, names) = fixture_names();
    let (mut found, mut matched) = (0, 0);
    let mut failed = Vec::new();
    for name in &names {
        let (Some(scope), Some(Ok(config))) = (
            scope_for(&vscode, name),
            language_for(&vscode, name)
                .and_then(|language| vscode.config_of_language.get(language)),
        ) else {
            continue;
        };
        let brackets = Brackets::new(&config.brackets);
        let mut tokenizer = Tokenizer::new(vscode.registry.grammar(&scope).expect("a grammar"));
        let text = fs::read_to_string(fixtures.join("fixtures").join(name)).expect("a fixture");
        let mut state = None;
        let mut lines = Vec::new();
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let tokenized = tokenizer.tokenize_line(line, state.as_ref());
            lines.push(brackets.find(line, &tokenized.tokens));
            state = Some(tokenized.state);
        }
        let texts: Vec<&str> = text.split('\n').collect();
        for fold in fold_by_brackets(&lines)
            .into_iter()
            .chain(fold_by_indentation(&texts, 4))
        {
            if fold.end <= fold.start || fold.end >= lines.len() {
                failed.push(format!(
                    "{name}: fold {fold:?} out of {} lines",
                    lines.len()
                ));
            }
        }
        let mut nesting = BracketState::default();
        let mut depths = Vec::new();
        for line in &lines {
            let nested = nesting.nest(line);
            depths.push(nested.depths);
            nesting = nested.state;
        }
        for (number, line) in lines.iter().enumerate() {
            for (index, bracket) in line.iter().enumerate() {
                found += 1;
                let at = Position {
                    line: number,
                    offset: bracket.start,
                };
                let Some(partner) = matching_bracket(&lines, at, DEFAULT_SCAN_LINES) else {
                    continue;
                };
                matched += 1;
                if matching_bracket(&lines, partner, DEFAULT_SCAN_LINES) != Some(at) {
                    failed.push(format!("{name}: {at:?} matches {partner:?}, not back"));
                }
                let partner_index = lines[partner.line]
                    .iter()
                    .position(|other| other.start == partner.offset)
                    .expect("the partner");
                let depth = depths[number][index];
                if bracket.is_open && depth != depths[partner.line][partner_index] {
                    failed.push(format!("{name}: {at:?} and {partner:?} nest apart"));
                }
            }
        }
    }
    eprintln!("brackets: {matched} of {found} matched");
    assert!(found > 0, "no brackets found");
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn test_builtin_languages_agree_with_vscode() {
    let vscode = load(&extensions_dirs());
    let languages = Languages::builtin();
    let (fixtures, names) = fixture_names();
    let (mut checked, mut unknown) = (0, Vec::new());
    let mut failed = Vec::new();
    for name in &names {
        if scope_for(&vscode, name).is_none() {
            continue;
        }
        let text = fs::read_to_string(fixtures.join("fixtures").join(name)).expect("a fixture");
        let Some(language) = languages.detect(name, &text) else {
            unknown.push(name.as_str());
            continue;
        };
        // syntactic's scope for the file names a real grammar, and the file's
        // tokens are in its language or one embedded in it.
        let scope = language.scope.as_deref().expect("a scope");
        let Ok(grammar) = vscode.registry.grammar(scope) else {
            failed.push(format!("{name}: {} names no grammar: {scope}", language.id));
            continue;
        };
        checked += 1;
        let mut tokenizer = Tokenizer::new(grammar);
        let (mut own, mut unresolved, mut total) = (0, 0, 0);
        let mut state = None;
        for line in text.split('\n') {
            let tokenized = tokenizer.tokenize_line(line, state.as_ref());
            for token in &tokenized.tokens {
                total += 1;
                match languages.language_at(&token.scopes) {
                    Some(at) if at.id == language.id => own += 1,
                    Some(_) => {}
                    None => unresolved += 1,
                }
            }
            state = Some(tokenized.state);
        }
        if own == 0 || unresolved * 10 > total {
            failed.push(format!(
                "{name}: of {total} tokens, {own} in {} and {unresolved} in none",
                language.id
            ));
        }
    }
    eprintln!("languages: {checked} files checked, not built in: {unknown:?}");
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn test_enter_indents_after_real_tokens() {
    let vscode = load(&extensions_dirs());
    let languages = Languages::builtin();
    let comment = |prefix: &str, split| EnterAction {
        append: prefix.to_owned(),
        split,
        ..EnterAction::default()
    };
    let keep = EnterAction::default;
    let cases = [
        (
            "x.py",
            "if ready:  # go",
            None,
            EnterAction::new(Indent::Indent, false),
        ),
        ("x.py", "s = \"a:\"", None, keep()),
        (
            "x.rs",
            "fn f() {}",
            Some(8),
            EnterAction::new(Indent::Indent, true),
        ),
        ("x.rs", "let s = \"{\";", None, keep()),
        (
            "x.rs",
            "match x {",
            None,
            EnterAction::new(Indent::Indent, false),
        ),
        ("x.rs", "    /// Docs.", None, comment("/// ", false)),
        ("x.rs", "let s = \"/// x\";", None, keep()),
        ("x.ts", "/** */", Some(3), comment(" * ", true)),
        ("x.ts", "/** Docs.", None, comment(" * ", false)),
        ("x.ts", "x = a /** b */", None, keep()),
    ];
    for (file, line, cursor, expected) in cases {
        let language = languages.detect(file, "").expect("a language");
        let scope = language.scope.as_deref().expect("a scope");
        let mut tokenizer = Tokenizer::new(vscode.registry.grammar(scope).expect("a grammar"));
        let tokens = tokenizer.tokenize_line(line, None).tokens;
        let brackets = languages.find_brackets(language, line, &tokens);
        let cursor = cursor.unwrap_or(line.len());
        let action = language
            .config
            .enter_action(line, &tokens, &brackets, cursor, None);
        assert_eq!(action, expected, "{line}");
    }
}

#[test]
fn test_enter_follows_vscode_language_configurations() {
    let vscode = load(&extensions_dirs());
    let config = |id: &str| {
        vscode.config_of_language[id]
            .as_ref()
            .expect("a configuration")
    };
    // (language, line, cursor, line before, expected)
    let cases = [
        (
            "typescript",
            "/** */",
            3,
            None,
            (Indent::Keep, " * ", 0, true),
        ),
        (
            "typescript",
            "   * Docs.",
            10,
            Some("/**"),
            (Indent::Keep, "* ", 0, false),
        ),
        ("typescript", "   */", 5, None, (Indent::Keep, "", 1, false)),
        (
            "typescript",
            "    f();",
            8,
            Some("if (x)"),
            (Indent::Outdent, "", 0, false),
        ),
        (
            "typescript",
            "f(a, b)",
            6,
            None,
            (Indent::Indent, "", 0, true),
        ),
        (
            "typescript",
            "f(a, b)",
            4,
            None,
            (Indent::Indent, "", 0, false),
        ),
        (
            "python",
            "    def f(x):",
            13,
            None,
            (Indent::Indent, "", 0, false),
        ),
        ("ruby", "  def f", 7, None, (Indent::Indent, "", 0, false)),
    ];
    for (id, line, cursor, previous, (indent, append, remove, split)) in cases {
        // Tokens and brackets aside: what the configuration says alone.
        let action = config(id).enter_action(line, &[], &[], cursor, previous);
        let expected = EnterAction {
            append: append.to_owned(),
            indent,
            remove,
            split,
        };
        assert_eq!(action, expected, "{id}: {line}");
    }
    let code = |line: &str| {
        [syntactic::Token {
            start: 0,
            end: line.len(),
            scopes: Default::default(),
        }]
    };
    for (id, line, expected) in [("ruby", "  end", true), ("ruby", "  ending", false)] {
        assert_eq!(
            config(id).outdents(line, &code(line)),
            expected,
            "{id}: {line}"
        );
    }
}

#[test]
fn test_typed_lines_outdent_after_real_tokens() {
    let vscode = load(&extensions_dirs());
    let languages = Languages::builtin();
    let cases = [
        ("x.py", "    else:", true),
        ("x.py", "    elsewhere = 1", false),
        ("x.py", "    \"else\"", false),
        ("x.sh", "  fi", true),
        ("x.rb", "  end", true),
        ("x.rs", "    else {", false),
    ];
    for (file, line, expected) in cases {
        let language = languages.detect(file, "").expect("a language");
        let scope = language.scope.as_deref().expect("a scope");
        let mut tokenizer = Tokenizer::new(vscode.registry.grammar(scope).expect("a grammar"));
        let tokens = tokenizer.tokenize_line(line, None).tokens;
        assert_eq!(language.config.outdents(line, &tokens), expected, "{line}");
    }
}
