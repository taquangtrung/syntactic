# iris

Syntax highlighting for editors, in Rust. iris runs VS Code's TextMate grammars and produces the same tokens as VS Code.

This is the development repository. To use the library, see the [crate README](crates/iris/README.md).

## Layout

```text
crates/iris/            the library
crates/iris-grammars/   the grammars iris bundles
crates/iris-bench/      benchmark against giallo and syntect
docs/                   tokenizer spec and engine design
scripts/                grammar import and test oracle
```

## Development

```bash
cargo test -p iris --features grammars,tree-sitter
cargo clippy --workspace --all-targets --features iris/grammars,iris/tree-sitter
cargo run --release -p iris-bench
```

The tests compare iris against VS Code's colorize fixtures, vscode-textmate's conformance tests, and tokens recorded from vscode-textmate. To test with the grammars of a VS Code install, set `IRIS_VSCODE_EXTENSIONS` to its `extensions` folder.

To update the bundled grammars, run `python3 scripts/import_grammars.py`. To regenerate the oracle tokens, run `npm install --prefix scripts/oracle` and `node scripts/oracle/tokenize.mjs`.

## License

MIT or Apache-2.0. The bundled grammars keep their upstream licenses, listed in [THIRD-PARTY-NOTICES.txt](crates/iris-grammars/THIRD-PARTY-NOTICES.txt).
