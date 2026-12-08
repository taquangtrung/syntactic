# Syntactic

An incremental code syntax engine for editors, in Rust. Syntactic provides syntax highlighting, through TextMate and optional tree-sitter grammars, and the language features an editor builds on it: language detection, bracket matching, folding, auto-closing pairs, what Enter does, and telling code from comments and strings.

This is the development repository. To use the library, see the [crate README](crates/syntactic/README.md).

## Layout

```text
crates/syntactic/            the library
crates/syntactic-grammars/   the grammars Syntactic bundles
crates/syntactic-bench/      benchmark against giallo and syntect
docs/                        tokenizer spec and engine design
scripts/                     grammar import and test oracle
```

## Development

```bash
cargo test -p syntactic --features grammars,tree-sitter
cargo clippy --workspace --all-targets --features syntactic/grammars,syntactic/tree-sitter
cargo run --release -p syntactic-bench
make msrv  # the published crates built on the oldest Rust they support
```

The tests compare Syntactic against VS Code's colorize fixtures, vscode-textmate's conformance tests, and tokens recorded from vscode-textmate. To test with the grammars of a VS Code install, set `SYNTACTIC_VSCODE_EXTENSIONS` to its `extensions` folder.

To update the bundled grammars, run `python3 scripts/import_grammars.py`. To regenerate the oracle tokens, run `npm install --prefix scripts/oracle` and `node scripts/oracle/tokenize.mjs`.

## License

MIT or Apache-2.0. The bundled grammars keep their upstream licenses, listed in [THIRD-PARTY-NOTICES.txt](crates/syntactic-grammars/THIRD-PARTY-NOTICES.txt).
