# Syntactic

An incremental code syntax engine for editors, in Rust. Syntactic highlights code as VS Code does, and provides the language features an editor builds on its tokens: language detection, brackets, folding, and what typing and Enter do. TextMate and optional tree-sitter grammars map tokens to one shared set of highlight names such as `keyword` or `string`, so both kinds of grammar share one set of styles.

Highlighting:

- Tokens that match VS Code, checked against VS Code's test fixtures.
- Line-by-line tokenizing, so an edit only re-tokenizes the lines that changed.
- Faster than syntect, and faster than giallo once patterns are compiled.
- Tree-sitter support with the same highlight names.

Language features:

- Language detection for about ninety languages, from a file's name, extension, `#!` line, or modeline, and the language of code embedded in another, such as CSS in HTML.
- Bracket matching across lines, and each bracket's depth for coloring brackets.
- Folding by brackets or by indentation.
- Auto-closing pairs, and wrapping a selection in a pair.
- What Enter does: indenting after an opener, splitting between brackets, going on with a comment, and outdenting a typed closer. It indents as you type; it is not a formatter.
- Whether a spot is in code, a comment, or a string.
- Each language's comment tokens, brackets, and pairs, built in or read from a VS Code `language-configuration.json`.

## Usage

```toml
[dependencies]
syntactic = { version = "0.2.1", features = ["grammars"] }
```

### Highlighting

```rust
use syntactic::{Highlighter, Registry, Tokenizer};

let registry = Registry::bundled();
let grammar = registry.grammar("source.rust").expect("a bundled grammar");
let highlighter = Highlighter::new(&["keyword", "function", "string"]);
let mut tokenizer = Tokenizer::new(grammar);

let mut state = None;
for line in ["fn main() {", "    println!(\"hi\");", "}"] {
    let tokenized = tokenizer.tokenize_line(line, state.as_ref());
    for token in &tokenized.tokens {
        let name = highlighter.highlight(&token.scopes);
        println!("{:?} {name:?}", &line[token.start..token.end]);
    }
    state = Some(tokenized.state);
}
```

### Language features

A file's language gives its grammar and its brackets; the brackets found in each line's code, skipping comments and strings, give its folds and matching pairs.

```rust
use syntactic::{
    DEFAULT_SCAN_LINES, Languages, Position, Registry, Tokenizer, fold_by_brackets,
    matching_bracket,
};

let languages = Languages::builtin();
let lines = ["fn main() {", "    run();", "}"];
let rust = languages.detect("main.rs", lines[0]).expect("Rust");

let registry = Registry::bundled();
let scope = rust.scope.as_deref().expect("a grammar scope");
let mut tokenizer = Tokenizer::new(registry.grammar(scope).expect("a bundled grammar"));

let mut state = None;
let brackets: Vec<_> = lines
    .iter()
    .map(|line| {
        let tokenized = tokenizer.tokenize_line(line, state.as_ref());
        let found = languages.find_brackets(rust, line, &tokenized.tokens);
        state = Some(tokenized.state);
        found
    })
    .collect();

// One fold, opening on line 0 and hiding line 1.
let folds = fold_by_brackets(&brackets);
// The `{` at the end of line 0 closes at the start of line 2.
let close = matching_bracket(&brackets, Position { line: 0, offset: 10 }, DEFAULT_SCAN_LINES);
```

`rust.config` holds what typing and Enter do: `auto_close` and `surrounding_pair` for pairs, `enter_action` and `outdents` for indenting.

## Features

- `grammars` bundles 137 grammars: VS Code's, and grammars for languages it lacks, such as TOML, Zig, Nix, and Elixir. Without it, load grammars with `Registry::add_json`.
- `tree-sitter` adds `SyntaxTree` for highlighting with tree-sitter grammars.

## How it works

See the [design doc](https://github.com/taquangtrung/syntactic/blob/main/docs/design.md) and the [tokenizer spec](https://github.com/taquangtrung/syntactic/blob/main/docs/tokenizer-spec.md).

## Minimum Rust version

Rust 1.88 or newer. Raising it is a minor-version change, noted in the changelog.

## License

MIT or Apache-2.0. The bundled grammars keep their upstream licenses.
