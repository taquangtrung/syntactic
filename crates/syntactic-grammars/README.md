# syntactic-grammars

The TextMate grammars bundled with [Syntactic](https://crates.io/crates/syntactic): VS Code 1.145.0's grammars, and grammars for languages VS Code lacks, such as TOML, Kotlin, Zig, Nix, and Elixir.

Do not depend on this crate directly. Enable Syntactic's `grammars` feature, and `Registry::bundled` loads every grammar here:

```toml
[dependencies]
syntactic = { version = "0.1.0", features = ["grammars"] }
```

```rust
use syntactic::Registry;

let registry = Registry::bundled();
let grammar = registry.grammar("source.rust").expect("a bundled grammar");
```

## License

Each grammar keeps its upstream license, all permissive: MIT, BSD, ISC, Apache-2.0, the TextMate bundle license, or the Unlicense. The notices are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). Changes made by Syntactic are MIT or Apache-2.0.
