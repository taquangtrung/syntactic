//! Tydal's grammar, which syntactic writes itself: each kind of word in
//! its data and schema files is read in the scope a theme colors it by.

use syntactic::{Registry, Tokenizer};

// ========================================================================
// Constants
// ========================================================================

/// A line, a word of it (the first time it appears), and the scope it is
/// read in.
const SAMPLES: &[(&str, &str, &str)] = &[
    (
        "#:schema ./settings.schema.tdl",
        "schema",
        "keyword.control.directive.tydal",
    ),
    ("# the font", " the font", "comment.line.number-sign.tydal"),
    (
        "font-size: 13 # points",
        "font-size",
        "variable.other.property.tydal",
    ),
    ("font-size: 13 # points", "13", "constant.numeric.tydal"),
    (
        "font-size: 13 # points",
        " points",
        "comment.line.number-sign.tydal",
    ),
    ("delay: 300ms", "ms", "keyword.other.unit.tydal"),
    ("cache: 512MiB", "512", "constant.numeric.tydal"),
    ("share: 25%", "%", "keyword.other.unit.tydal"),
    ("theme: dark", "dark", "constant.other.symbol.tydal"),
    ("blink: true", "true", "constant.language.boolean.tydal"),
    ("shell: null", "null", "constant.language.null.tydal"),
    ("lsp {", "lsp", "entity.name.tag.tydal"),
    (
        "route \"/users\" {",
        "\"/users\"",
        "string.quoted.double.label.tydal",
    ),
    (
        "cursor.blink.rate: 500ms",
        "blink",
        "variable.other.property.tydal",
    ),
    (
        "cursor.blink.rate: 500ms",
        ".",
        "punctuation.separator.dot.tydal",
    ),
    (
        "{ command: save, keys: \"C-S-s\" }",
        "keys",
        "variable.other.property.tydal",
    ),
    (
        "{ command: save, keys: \"C-S-s\" }",
        "save",
        "constant.other.symbol.tydal",
    ),
    (
        "url: \"http://${HOST}:8080\"",
        "HOST",
        "constant.other.placeholder.tydal",
    ),
    (
        "path: r\"C:\\new\"",
        "\"",
        "punctuation.definition.string.begin.tydal",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "type",
        "storage.type.tydal",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "Port",
        "entity.name.type.tydal",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "Int",
        "support.type.tydal",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "where",
        "keyword.control.tydal",
    ),
    (
        "type Port = Int where 1 <= it <= 65535",
        "it",
        "variable.language.it.tydal",
    ),
    (
        "type Precision = enum { fp32, bf16 }",
        "enum",
        "storage.type.enum.tydal",
    ),
    (
        "port: Port @env(\"PORT\") = 8080",
        "env",
        "support.function.annotation.tydal",
    ),
    (
        "name: String where matches(it, \"^a\")",
        "matches",
        "support.function.tydal",
    ),
    ("tls?: Bool", "?", "keyword.operator.optional.tydal"),
];

// ========================================================================
// Tests
// ========================================================================

#[test]
fn test_each_kind_of_tydal_word_reads_in_its_scope() {
    let registry = Registry::bundled();
    let grammar = registry.grammar("source.tydal").expect("Tydal is bundled");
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
fn test_tydal_files_are_found_by_their_extension() {
    let languages = syntactic::Languages::builtin();
    let found = languages.detect("settings.schema.tdl", "");
    assert_eq!(found.map(|language| language.id.as_str()), Some("tydal"));
}
