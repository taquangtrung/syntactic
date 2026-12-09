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
        "font-size: 13 # points",
        "font-size",
        "variable.other.property.darl",
    ),
    ("font-size: 13 # points", "13", "constant.numeric.darl"),
    (
        "font-size: 13 # points",
        " points",
        "comment.line.number-sign.darl",
    ),
    ("delay: 300ms", "ms", "keyword.other.unit.darl"),
    ("cache: 512MiB", "512", "constant.numeric.darl"),
    ("share: 25%", "%", "keyword.other.unit.darl"),
    ("theme: dark", "dark", "constant.other.symbol.darl"),
    ("blink: true", "true", "constant.language.boolean.darl"),
    ("shell: null", "null", "constant.language.null.darl"),
    ("lsp {", "lsp", "entity.name.tag.darl"),
    (
        "route \"/users\" {",
        "\"/users\"",
        "string.quoted.double.label.darl",
    ),
    (
        "cursor.blink.rate: 500ms",
        "blink",
        "variable.other.property.darl",
    ),
    (
        "cursor.blink.rate: 500ms",
        ".",
        "punctuation.separator.dot.darl",
    ),
    (
        "{ command: save, keys: \"C-S-s\" }",
        "keys",
        "variable.other.property.darl",
    ),
    (
        "{ command: save, keys: \"C-S-s\" }",
        "save",
        "constant.other.symbol.darl",
    ),
    (
        "url: \"http://${HOST}:8080\"",
        "HOST",
        "constant.other.placeholder.darl",
    ),
    (
        "path: r\"C:\\new\"",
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
fn test_darl_files_are_found_by_their_extension() {
    let languages = syntactic::Languages::builtin();
    let found = languages.detect("settings.schema.darl", "");
    assert_eq!(found.map(|language| language.id.as_str()), Some("darl"));
}
