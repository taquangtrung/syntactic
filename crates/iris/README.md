# iris

Syntax highlighting for editors, in Rust. iris runs the TextMate grammars VS Code uses and produces the same tokens as VS Code. Each token maps to a highlight name such as `keyword` or `string`, the names tree-sitter uses, so both kinds of grammar share one set of styles.

- Tokens that match VS Code, checked against VS Code's test fixtures.
- Line-by-line tokenizing, so an edit only re-tokenizes the lines that changed.
- Faster than syntect, and faster than giallo once patterns are compiled.
- Tree-sitter support with the same highlight names.
- Language detection, bracket matching, folding, and auto-indent.

## Usage

```toml
[dependencies]
iris = { version = "0.0.1", features = ["grammars"] }
```

```rust
use iris::{Highlighter, Registry, Tokenizer};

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

## Features

- `grammars` bundles 137 grammars: VS Code's, and grammars for languages it lacks, such as TOML, Zig, Nix, and Elixir. Without it, load grammars with `Registry::add_json`.
- `tree-sitter` adds `SyntaxTree` for highlighting with tree-sitter grammars.

## How it works

See the [design doc](https://github.com/taquangtrung/iris/blob/main/docs/design.md) and the [tokenizer spec](https://github.com/taquangtrung/iris/blob/main/docs/tokenizer-spec.md).

## License

MIT or Apache-2.0. The bundled grammars keep their upstream licenses.
