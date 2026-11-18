# iris-grammars

The TextMate grammars bundled with [iris](https://crates.io/crates/iris): VS Code 1.145.0's grammars, and grammars for languages VS Code lacks, such as TOML, Kotlin, Zig, Nix, and Elixir.

Do not depend on this crate directly. Enable iris's `grammars` feature, and `Registry::bundled` loads every grammar here:

```toml
[dependencies]
iris = { version = "0.0.1", features = ["grammars"] }
```

```rust
use iris::Registry;

let registry = Registry::bundled();
let grammar = registry.grammar("source.rust").expect("a bundled grammar");
```

## License

Each grammar keeps its upstream license, all permissive: MIT, BSD, ISC, Apache-2.0, the TextMate bundle license, or the Unlicense. The notices are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). Changes made by iris are MIT or Apache-2.0.
