// Tokenizes each sample in `crates/syntactic-tests/tests/fixtures/oracle/samples/`
// with vscode-textmate, the engine VS Code runs, and the grammars bundled
// in `crates/syntactic-grammars/`, injections included, writing the tokens to
// `crates/syntactic-tests/tests/fixtures/oracle/results/` for syntactic's tests to match.
// syntactic uses the results only; none of vscode-textmate's code.
//
// Run from the repository's root, once its packages are installed:
//
//     npm install --prefix scripts/oracle
//     node scripts/oracle/tokenize.mjs

import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";

const require = createRequire(path.resolve("scripts/oracle/package.json"));
const textmate = require("vscode-textmate");
const oniguruma = require("vscode-oniguruma");

const GRAMMARS = "crates/syntactic-grammars";
const FIXTURES = "crates/syntactic-tests/tests/fixtures/oracle";

// The grammar each sample is tokenized with.
const SCOPES = {
  "App.vue": "text.html.vue",
  "CMakeLists.txt": "source.cmake",
  "Counter.svelte": "source.svelte",
  "Main.hs": "source.haskell",
  "Main.kt": "source.kotlin",
  "Main.scala": "source.scala",
  "Point.java": "source.java",
  "api.proto": "source.proto",
  "app.ex": "source.elixir",
  "config.fish": "source.fish",
  "config.kdl": "source.kdl",
  "crontab": "text.crontab",
  "default.nix": "source.nix",
  "fences.md": "text.html.markdown",
  "init.el": "source.emacs.lisp",
  "list.ml": "source.ocaml",
  "main.tf": "source.terraform",
  "main.zig": "source.zig",
  "nginx.conf": "source.nginx",
  "query.js": "source.js",
  "sample.toml": "source.toml",
  "schema.graphql": "source.graphql",
  "server.erl": "source.erlang",
  "settings.vim": "source.viml",
  "ssh_config": "source.ssh-config",
  "sshd_config": "source.sshd-config",
  "style.sass": "source.sass",
  "util.lisp": "source.commonlisp",
  "util.scm": "source.scheme",
  "world.wit": "source.wit",
};

// Each bundled grammar's file and the scopes it is injected into, read
// from the table the import writes.
function bundled() {
  const table = fs.readFileSync(path.join(GRAMMARS, "src/lib.rs"), "utf8");
  const entry = /inject_to: &\[(.*?)\],\s*scope: "(.*?)",\s*source: include_str!\("\.\.\/(.*?)"\)/gs;
  const grammars = new Map();
  for (const [, injectTo, scope, file] of table.matchAll(entry)) {
    const targets = [...injectTo.matchAll(/"(.*?)"/g)].map((m) => m[1]);
    grammars.set(scope, { file: path.join(GRAMMARS, file), targets });
  }
  return grammars;
}

async function main() {
  const wasm = fs.readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm"));
  await oniguruma.loadWASM(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength));
  const grammars = bundled();
  const registry = new textmate.Registry({
    onigLib: Promise.resolve({
      createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns),
      createOnigString: (text) => new oniguruma.OnigString(text),
    }),
    loadGrammar: async (scope) => {
      const grammar = grammars.get(scope);
      if (!grammar) return null;
      return textmate.parseRawGrammar(fs.readFileSync(grammar.file, "utf8"), grammar.file);
    },
    getInjections: (scope) =>
      [...grammars].filter(([, grammar]) => grammar.targets.includes(scope)).map(([s]) => s),
  });
  const results = path.join(FIXTURES, "results");
  fs.mkdirSync(results, { recursive: true });
  for (const [name, scope] of Object.entries(SCOPES)) {
    const grammar = await registry.loadGrammar(scope);
    if (!grammar) throw new Error(`no grammar ${scope} for ${name}`);
    const text = fs.readFileSync(path.join(FIXTURES, "samples", name), "utf8");
    let state = textmate.INITIAL;
    const lines = [];
    for (const line of text.split("\n").slice(0, -1)) {
      const tokenized = grammar.tokenizeLine(line, state);
      lines.push(tokenized.tokens.map((token) => [token.startIndex, token.scopes.join(" ")]));
      state = tokenized.ruleStack;
    }
    const out = { scope, lines };
    fs.writeFileSync(path.join(results, `${name}.json`), JSON.stringify(out, null, 1) + "\n");
  }
  console.log(`tokenized ${Object.keys(SCOPES).length} samples`);
}

main();
