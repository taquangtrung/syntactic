//! Darl's grammar, which syntactic writes itself: each kind of word in
//! its data and schema files is read in the scope a theme colors it by.

use syntactic::{Registry, Tokenizer};

// ========================================================================
// Constants
// ========================================================================

/// A line, a word of it (the first time it appears), and the scope it is
/// read in.
const SAMPLES: &[(&str, &str, &str)] = &[
    (
        "#:schema ./settings.schema.darl",
        "schema",
        "keyword.control.directive.darl",
    ),
    ("# the font", " the font", "comment.line.number-sign.darl"),
    (
        "font-size = 13 # points",
        "font-size",
        "variable.other.property.darl",
    ),
    ("font-size = 13 # points", "13", "constant.numeric.darl"),
    (
        "font-size = 13 # points",
        " points",
        "comment.line.number-sign.darl",
    ),
    ("delay = 300ms", "ms", "keyword.other.unit.darl"),
    ("cache = 512MiB", "512", "constant.numeric.darl"),
    ("share = 25%", "%", "keyword.other.unit.darl"),
    ("theme = dark", "dark", "constant.other.symbol.darl"),
    ("blink = true", "true", "constant.language.boolean.darl"),
    ("shell = null", "null", "constant.language.null.darl"),
    ("lsp {", "lsp", "entity.name.tag.darl"),
    (
        "route \"/users\" {",
        "\"/users\"",
        "string.quoted.double.label.darl",
    ),
    (
        "cursor.blink.rate = 500ms",
        "blink",
        "variable.other.property.darl",
    ),
    (
        "cursor.blink.rate = 500ms",
        ".",
        "punctuation.separator.dot.darl",
    ),
    (
        "{ command = save, keys = \"C-S-s\" }",
        "keys",
        "variable.other.property.darl",
    ),
    (
        "{ command = save, keys = \"C-S-s\" }",
        "save",
        "constant.other.symbol.darl",
    ),
    (
        "url = \"http://${HOST}:8080\"",
        "HOST",
        "constant.other.placeholder.darl",
    ),
    (
        "path = r\"C:\\new\"",
        "\"",
        "punctuation.definition.string.begin.darl",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "type",
        "storage.type.darl",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "Port",
        "entity.name.type.darl",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "Int",
        "support.type.darl",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "where",
        "keyword.control.darl",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "it",
        "variable.language.it.darl",
    ),
    (
        "type Precision = enum { fp32, bf16 }",
        "enum",
        "storage.type.enum.darl",
    ),
    (
        "port: Port @env(\"PORT\") = 8080",
        "env",
        "support.function.annotation.darl",
    ),
    (
        "name: String where matches(it, \"^a\")",
        "matches",
        "support.function.darl",
    ),
    ("tls?: Bool", "?", "keyword.operator.optional.darl"),
    ("port = ${PORT}", "PORT", "constant.other.placeholder.darl"),
    ("url = \"${root.port}\"", "root", "variable.language.darl"),
    (
        "cert: String? where tls ==> present(it)",
        "==>",
        "keyword.operator.darl",
    ),
    (
        "x: Int where it > parent.min",
        "parent",
        "variable.language.darl",
    ),
    ("mode = and", "and", "constant.other.symbol.darl"),
    (
        "def even(n) = n % 2 == 0",
        "def",
        "storage.type.function.darl",
    ),
    (
        "def even(n) = n % 2 == 0",
        "even",
        "entity.name.function.darl",
    ),
    ("version \"1.2\"", "version", "keyword.control.darl"),
    ("env_prefix \"APP_\"", "env_prefix", "keyword.control.darl"),
    (
        "import \"./net.darl\"",
        "import",
        "keyword.control.import.darl",
    ),
    (
        "size: Quantity units { ms: 1 }",
        "units",
        "keyword.control.darl",
    ),
    ("#:darl 0.1", "darl", "keyword.control.directive.darl"),
    ("#:darl 0.1", "0.1", "constant.numeric.version.darl"),
    ("#:darl-x 1", "#", "punctuation.definition.comment.darl"),
    (
        "r\"C:\\path\" = 3",
        "=",
        "punctuation.separator.key-value.darl",
    ),
    ("tls?: Bool", ":", "punctuation.separator.key-value.darl"),
    ("x: Int where it == 2", "it", "variable.language.it.darl"),
];

/// Lines read one after another, a word of the last, and the scope it is
/// read in: what a line leaves open (or does not) carries to the next.
const RUNS: &[(&[&str], &str, &str)] = &[
    (
        &["a = \"open", "b = 1"],
        "b",
        "variable.other.property.darl",
    ),
    (
        &["s = \"\"\"", "  x \"\"\" y", "  \"\"\"", "b = 1"],
        "b",
        "variable.other.property.darl",
    ),
    (
        &["s = \"\"\"", "  x \"\"\" y"],
        "  x \"\"\" y",
        "string.quoted.triple.darl",
    ),
];

// ========================================================================
// Tests
// ========================================================================

#[test]
fn test_each_kind_of_darl_word_reads_in_its_scope() {
    let registry = Registry::bundled();
    let grammar = registry.grammar("source.darl").expect("Darl is bundled");
    let mut wrong = Vec::new();
    for &(line, word, expected) in SAMPLES {
        let tokenized = Tokenizer::new(grammar.clone()).tokenize_line(line, None);
        let read = tokenized
            .tokens
            .iter()
            .find(|token| &line[token.start..token.end] == word)
            .and_then(|token| token.scopes.innermost());
        if read != Some(expected) {
            let tokens: Vec<String> = tokenized
                .tokens
                .iter()
                .map(|token| {
                    format!(
                        "{:?}={:?}",
                        &line[token.start..token.end],
                        token.scopes.innermost()
                    )
                })
                .collect();
            wrong.push(format!(
                "{line}\n  {word:?} read as {read:?}\n  {}",
                tokens.join(" ")
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn test_what_a_line_leaves_open_carries_as_darl_says() {
    let registry = Registry::bundled();
    let grammar = registry.grammar("source.darl").expect("Darl is bundled");
    let mut wrong = Vec::new();
    for &(lines, word, expected) in RUNS {
        let mut tokenizer = Tokenizer::new(grammar.clone());
        let mut state = None;
        let mut last = None;
        for line in lines {
            let tokenized = tokenizer.tokenize_line(line, state.as_ref());
            state = Some(tokenized.state.clone());
            last = Some((*line, tokenized));
        }
        let (line, tokenized) = last.expect("a line");
        let read = tokenized
            .tokens
            .iter()
            .find(|token| &line[token.start..token.end] == word)
            .and_then(|token| token.scopes.innermost());
        if read != Some(expected) {
            wrong.push(format!("{lines:?}\n  {word:?} read as {read:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn test_darl_files_are_found_by_their_extension() {
    let languages = syntactic::Languages::builtin();
    let found = languages.detect("settings.schema.darl", "");
    assert_eq!(found.map(|language| language.id.as_str()), Some("darl"));
}
