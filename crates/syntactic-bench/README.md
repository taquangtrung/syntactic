# syntactic-bench

Benchmark comparing `syntactic` (with `unire`) against `giallo` and `syntect` on real source files in `samples/`.

## Running

```bash
cargo run --release -p syntactic-bench
```

By default, `syntactic-bench` loads VS Code's grammars from `crates/syntactic-grammars/`. Set `SYNTACTIC_VSCODE_EXTENSIONS` to a VS Code `extensions` directory to use an installed VS Code grammar set instead.

## Results

Measured with `cargo run --release -p syntactic-bench` (times in milliseconds, `cold / warm`; `syntactic (cached)` is a cold start after restoring a saved `Analysis`):

| File          | syntactic      | syntactic (cached) | giallo         | syntect         |
|:--------------|---------------:|-------------------:|---------------:|----------------:|
| `jquery.js`   | 102.86 / 84.57 |              92.75 |  98.53 / 71.17 | 553.53 / 513.75 |
| `argparse.py` |   12.42 / 9.00 |              10.72 |  22.53 / 11.87 | 184.86 / 161.37 |
| `editor.rs`   |    7.54 / 6.31 |               6.90 |   10.47 / 6.35 | 128.73 / 102.90 |

`giallo` panicked on 14 bundled grammars (`source.dotenv`, `text.tex.latex`, `text.log`, `markdown.math.block`, `markdown.math.inline`, `markdown.math.codeblock`, `source.php`, `source.rst`, `documentation.injection.ts`, `documentation.injection.js.jsx`, `source.yaml.1.2`, `source.yaml.1.1`, `source.yaml.1.0`, `source.yaml.embedded`). The run aborted in `regex-automata` after `editor.rs` before reporting `embedding.md` and `zlib.h`.
