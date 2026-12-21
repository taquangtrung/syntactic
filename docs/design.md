# Syntactic: Engine Design

Syntactic is unified syntax highlighting for Rust: TextMate and tree-sitter grammars, one set of highlight names. This document describes the TextMate engine as built: written to the behavior `docs/tokenizer-spec.md` specifies, tokenizing as VS Code does, and fast where editors need it. Tree-sitter syntax trees, highlighted by the same names, come with the `tree-sitter` feature.

## Goals

- **Matches VS Code.** Reads the JSON `.tmLanguage.json` and property-list `.tmLanguage` grammars VS Code uses and produces the tokens `vscode-textmate` does. `docs/tokenizer-spec.md` is the contract, and says where Syntactic departs from VS Code; the tests hold Syntactic to VS Code's own output and to `vscode-textmate`'s.
- **Fast where editors need it.** A keystroke re-tokenizes only the lines whose state changed, a line costs about one search per pattern at most, and no line can stall the host.
- **Robust.** Every pattern of every grammar VS Code ships compiles; a pattern that cannot compile never matches instead of failing its grammar; pathological grammars and texts are bounded.
- **Shareable.** A compiled `Grammar` is `Send + Sync` behind an `Arc`; all per-search state lives in a `Tokenizer`, one per thread.
- **Toolkit-free.** No window toolkit, no async runtime, no global mutable state.

## Shape

```text
Registry                    grammars as written, by scope; injections
  │ grammar(scope)
  ▼
Grammar                     one language with every grammar it includes,
  │                         its rule tree resolved, shared (Arc)
  ▼
Rule arena: Vec<Rule>       every rule, by RuleId; includes resolved
  │ each rule's state
  ▼
Scanner                     the patterns a state tries, in order,
  │                         with its walk table, made on first use
  ▼
Pattern                     source and anchors; each variant compiled
  │                         on first use, once across threads
  ▼
Regex                       Rexty (Oniguruma's dialect) or fallback
                            automata (regex-automata) / backtracking
```

Tokenizing a line runs on those:

```text
Tokenizer                   one per thread: a grammar and its searches
  │ tokenize_line / advance_line
  ▼
Pass                        one line: each match closes the innermost
  │                         region or applies a rule, until the line ends
  ├── Stack                 the open regions, the root never closed
  ├── Scanner (scan.rs)     the earliest match of a state's candidates,
  │                         searches kept between positions
  └── Emitter               tokens to a TokenSink as they are made
```

- **Rule tree.** Compiling a grammar resolves every `include` as `vscode-textmate` does: nested repositories merge, `$self` and `$base` resolve per grammar instance, and a grammar included from another is compiled into the same arena with the `$base` it sees. A rule that includes itself is compiled once. An include of a grammar not compiled yet (Markdown's dozens of fenced languages) stands in for its rules until a scanner first reaches it, and is compiled then: the arena only grows, so what other threads read stays where it is, and a lock keeps one compile at a time.
- **Lazy patterns.** A pattern compiles the first time a search needs it, per variant: whether `\A` may match (the first line) and whether `\G` may (the search starts where the last match ended). A pattern without those anchors has one variant. Its automata, and its prefilter's, build their DFA as searches reach its states rather than whole when compiled, since most patterns search few lines, and build no literal prefilter of their own: lines are short, and the walk and needed texts already skip where a pattern cannot start or match.
- **Scopes.** A token's scopes are a persistent list behind `Arc`: pushing a scope makes one node, copying a stack copies a pointer, and equal stacks usually compare by pointer.

## Translating Oniguruma

Grammars are written for Oniguruma. Syntactic translates each pattern to Rust's dialect, keeping Oniguruma's meaning wherever the two read the same text differently:

| Oniguruma | Rust, as translated |
| --- | --- |
| `^`, `$` are line anchors; `(?m)` lets `.` match newlines | `(?m)` on every pattern; Oniguruma's `(?m)` becomes `(?s)` |
| `^` never matches after a text's final newline | a match there is searched again with `^` held to that |
| POSIX classes and `\p{Alpha}`-style names are Unicode | Unicode properties (`\p{Alphabetic}`, `\p{Cc}`) |
| `\h`, `\<`, `\V` (a letter escape with no meaning) | `\p{ASCII_Hex_Digit}`, a literal `<`, a literal `V` |
| `[[]`, `[--]`, and whitespace in a class under `(?x)` are literals | escaped, so Rust reads them as literals too |
| `\x{FEFF FFFE}` lists code points | one escape per code point |
| `{,n}`, a `{` that is no repetition | `{0,n}`, a literal brace |
| `\g<name>`, a call of a group, recursive | the group's body inlined four levels deep, the copies capturing nothing |
| `\A` and `\G` where the search does not allow them | a character text does not hold, as VS Code does |
| a case-insensitive class reaching U+10FFFF, `[a-z\x7f-\x{10ffff}]` (PHP's names) | the few characters it leaves out, negated, case-insensitivity off: folding the class as written costs milliseconds each time a pattern is read, and made PHP's cold start twenty times slower |

Patterns are written in Oniguruma's dialect and run on `rexty` by default, which backtracks with a step limit for lookaround, back-references, atomic groups, possessive quantifiers, and `\G`, so a runaway pattern costs a missed match rather than a stalled host.

## Searching a state

At each position, a state tries all its patterns and the one matching earliest wins, the earliest pattern winning ties. A rule has 20 to 100 patterns and a line many tokens, so a naive engine runs patterns × tokens searches. Syntactic spends far fewer:

1. **The match cache.** Each pattern's last search on the line is kept: it runs again only once the position passes the match it found, and never again on the line once it found none. A pattern then costs about one search a line.
2. **The walk.** A pattern that can only start with some bytes (its start bytes, found from its translation without compiling it) is looked at only at those bytes: the scanner walks the line from the position and, at each byte, consults the patterns that byte may start, in order. It visits only the bytes the line holds that some pattern may start, jumping between them with `memchr` when they are three or fewer, as for a Markdown injection's backticks, and skips a walk none of whose bytes the line holds. The first time a pattern comes up on a line it is searched from there, as any pattern is, and its cache answers after. A pattern whose bytes the line lacks is never searched, and never compiled until a line has them.
3. **The prefilter.** A backtracking pattern is loosened into one the `regex` crate runs that matches wherever it does: lookarounds dropped (a trailing lookahead kept as what it looks for), atomic groups and possessive quantifiers made ordinary, back-references matching anything, Unicode classes coarsened to their ASCII part plus every non-ASCII character, word boundaries dropped. The automata find candidate places fast; the exact pattern runs only there, anchored, compiled once a first candidate appears. Only where candidates start matters, so the loosened pattern drops its trailing parts that may match nothing and assert nothing (`(`+)(...)*` keeps `` `+ ``), and a search for one stops at its start instead of running to the line's end. A pattern that backtracks only for a one-character lookbehind leading it or a one-character lookahead ending it (`(?<![\w-])(?:...)(?![\w-])`, a fifth of them) moves to the automata once tried 256 times: the lookahead folded in as a character matched past the end and cut off each match, the lookbehind checked against the character before. Building them costs a few times the anchored pattern's compile, so only patterns searched often enough to repay it move.
4. **`\G` split.** Where `\G` may match, only an anchored try at the start depends on where the search started; past the start, the variant where `\G` never matches answers, shares its compiled engine, and its searches are cached like any other's.
5. **Positions first.** The automata find where a match is far faster than they resolve its groups, so a search finds positions only, and groups are resolved for the winning match alone.
6. **Injections.** Which injections apply is worked out once per scope stack.
7. **Unread groups.** Grammars capture far more groups than they read (a JavaScript pattern captures hundreds and reads a few). A pattern compiles with the groups after the highest one its uses read (in `captures`, in names as `$n`, and by an `end` or `while` as `\n`) made to capture nothing, so both engines track fewer; a pattern that names or calls a group keeps them all, as its numbering would change.
8. **Needed texts.** From its parse tree, a pattern knows a few texts at least one of which every match holds (the three backticks of a fenced code block's opener); a line holding none of them is not searched, nor the pattern compiled for it. A Markdown line otherwise tries dozens of fenced openers, one per language.
9. **Line starts.** A pattern every match of which starts where a line does (`^`, or `(^|\G)` past the start) is tried anchored at the line's start alone instead of scanning the line.
10. **ASCII texts.** Most lines of code are all ASCII, on which a Unicode class (`\p{Alphabetic}`, `\w`) matches just its ASCII members. A pattern naming one compiles, for such lines, with each class cut to them, exact there and far smaller to build: its Unicode automata are built only once a line that is not all ASCII needs them.

Together these bring a line to about one regex search per token: counted over the benchmark files, 1.0 to 1.3. A single automaton per state, all its patterns combined, would still search once per token, and would compile every pattern of a rule before its first line, where Syntactic compiles a pattern only once a line may hold its match; so Syntactic searches pattern by pattern. Working out up front which of a walk's patterns a line can match, rather than as the walk reaches them, cost more than it saved (a fifth slower on JavaScript), and is not done.

## State across lines

A line's state is the stack of regions open at its end, shared behind an `Arc`. A line that ends in the state it started in hands that state back, so the states of a long text share nearly everything, and comparing two states is usually a pointer check. After an edit, a host re-tokenizes from the edited line and stops at the first line whose new state equals its old one. The lines between a text's start and the part of it shown need only their states: `Tokenizer::advance_line` gives a line's state without its tokens, as no group of a match changes a state, and skips scoping them, about a tenth faster. A host that holds whole texts instead of tracking each edit keeps a `TokenizedText`: given a text's lines, it re-tokenizes a line only when its text or the state it starts in changed, so code that grows at its end, as a streamed reply does, re-tokenizes its last line.

## Bounds

| What | Bound |
| --- | --- |
| A line's length | 20,000 bytes tokenized (`DEFAULT_MAX_LINE_LENGTH`, as VS Code); the rest keeps its scopes |
| Steps on a line | 1,000 plus 8 per byte; past it the line finishes in its scopes |
| Open regions | `MAX_DEPTH`, 1,024, across lines too; deeper pushes finish the line |
| Backtracking | 100,000 steps a search; past it the search counts as no match |
| Endless loops | VS Code's three guards: pushing the same rule, popping without advancing, matching empty without either |
| Captures | groups tokenized again nest 32 deep; deeper, a group is scoped by its name alone (VS Code's recursion has no bound) |

## Highlight names

Tokens carry full TextMate scopes; a `Highlighter` resolves them to one of a small set of names, the ones tree-sitter grammars use in their highlight queries (`keyword`, `string`, `function.builtin`), so tree-sitter's captures will need no table of their own.

- **Scopes to names.** A fixed table maps scope prefixes to names. A scope takes the rule of its longest listed prefix, and from the innermost scope outward the first listed scope decides. A scope no rule lists, such as `punctuation.definition.string`, takes the name of the scope around it, which is how VS Code's themes color a string's quotes.
- **Host names.** A host lists the names it styles, and a token resolves to an index into that list. A name falls back to its longest dotted prefix the host lists (`keyword.control` to `keyword`); a name with none leaves the token unstyled rather than falling through to an outer scope, so an expression inside a template string never takes the string's color.

## Languages

Syntactic knows about seventy languages on its own, written in its source: how each one's files are recognized, its grammar's standard TextMate scope, and its comments, brackets, and quotes. It reads no file to know them, so a host with no editor installed has them all. A host extends them through the same type: adding a language with a known id replaces it, and a later language wins any name, extension, or file name it shares, so a host's own configuration file, in whatever format it uses, lays its languages over the built-in ones.

- **Detecting a file.** A modeline decides first (`-*- mode: ruby -*-`, `vim: set ft=ruby:`), being the author's own statement; then the file's name, for files whose extension says nothing (`Makefile`, `CMakeLists.txt`); then its longest known extension (`d.ts` before `ts`); then its `#!` line's interpreter, past `env` and without its version; then what its first line starts with (`<?xml`).
- **The language at a token.** From the innermost scope outward, the first scope that starts with a language's grammar scope (`source.js.embedded.html`) or ends with its suffix (`keyword.control.rust`, `meta.embedded.block.rust`) names it, since TextMate scopes end with their language's name. The suffix is the scope's last part unless a language says otherwise (`html` for `text.html.basic`); the longest suffix wins, so `js.jsx` is not `js`.

## Language configuration and brackets

What pair editing needs besides tokens is a language's configuration: comment tokens, brackets, auto-closing pairs with the contexts they do not close in, and surrounding pairs. The built-in languages carry one each; a host may instead read VS Code's `language-configuration.json`, leniently like grammars, with missing pairs falling back as in VS Code. The editing itself (inserting, skipping, wrapping, slurping) stays with the host, which owns the buffer and the cursor; Syntactic answers the questions those edits ask.

- **Context.** A token is code, a comment, or a string by the innermost of its scopes with one of the words VS Code's standard token types look for (`comment`, `string`, `regex`, `meta.embedded`), so code embedded in a template string is code again.
- **Auto-closing.** The longest opener the typed text ends with closes, unless the context is one the pair is not in, the next character is not one the language closes before, or the pair is a quote typed after a word character (an apostrophe).
- **Finding brackets.** Brackets count only in code tokens, the longest delimiter first (`{{` over `{`), and a delimiter written as a word only as a whole word. A host keeps each line's brackets beside its tokens and refinds them when the line is retokenized.
- **Embedded brackets.** Found through the languages, each code token's brackets are those of the language its scopes name, so a Lisp block in Markdown has Lisp's. Every language's pairs take ids no other language's take, so a bracket never matches another language's.
- **Matching.** A scan from a bracket nests pairs that open in its direction; a closer of a nested pair also ends the pairs left unclosed inside it, and a closer of no nested pair other than the one sought is skipped as a stray (`>` in `{{> partial}}`). Skipping keeps matching the same in both directions. The enclosing pair of a position is the nearest unmatched opener before it whose match is after it. Every scan stays within a number of lines either side of where it starts (`DEFAULT_SCAN_LINES` when a host has no bound of its own), so a file of unclosed openers costs no more per call however long it is.
- **Depth.** Nesting runs line by line like tokenizing: a line's brackets nest in the pairs open at the line before's end, by the rules matching scans with, and hand on the pairs open at its own. After an edit a host re-nests from the edited line until a line ends in the state it ended in before. A state keeps at most 256 open pairs, forgetting the outermost, so a file of unclosed brackets costs no more per line.

## Folding

A fold hides the lines after the one it opens on, which stays shown, up to its end. A language's configuration says which of two ways its code folds, since an editor has no syntax tree from TextMate grammars to fold by.

- **By brackets.** A pair whose brackets span lines folds the lines up to its closer's, which stays shown with the closer; pairs nest as in matching, and of the pairs opening on one line only the widest folds.
- **By indentation.** For languages whose blocks are indented (Python, YAML, Haskell): a line folds the lines after it indented deeper, blank lines among them, up to the last line that is not blank. VS Code's off-side languages fold this way.

## Indentation

Enter's result is VS Code's: the new line's indentation (kept, one level deeper, or shallower), text it starts with, indentation it drops, and whether the text after the cursor moves to a line of its own. It comes from what is before the cursor, in the order it is tested. A language configuration's Enter rules (`onEnterRules`) go first, the first whose patterns match the text before the cursor, after it, and the line before deciding; they are JavaScript patterns, read with the Oniguruma translation, close enough for every rule VS Code ships. A rule's appended text replaces the level `indent` adds, as in VS Code, so a JSDoc line's ` * ` stays at the comment's indentation; a lone tab appended stands for that level. Then a comment the language continues goes on, at the line's indentation: a line comment starting with a continued prefix (Rust's `///`) starts the new line with it, and a block comment led line by line (`/**`, then ` * ` lines) with its leader, unless closed before the cursor; when the closer is all after the cursor (`/**|*/`) it moves to a line of its own. Then a pair opened before the cursor and still open indents the new line, and when the pair's closer is next after the cursor (`{|}`) the closer moves to a line of its own at the old level. Else the code before the cursor ending with one of the language's indenting endings (Python's `:`, a shell's `then`) indents, a trailing comment aside and a word ending only as a whole word, as does the text before the cursor matching the configuration's `increaseIndentPattern`. Matching a closer typed at a line's start to its opener's indentation needs no rule: the host has the match. A line closing a block without a bracket (Python's `else:`, a shell's `fi`) starts in code with one of the language's outdenting words, as a whole word, or matches its `decreaseIndentPattern`; the host indents it a level less than the block once, when the word is typed and the line is still at the block's indentation. Of `indentationRules`, `indentNextLinePattern` and `unIndentedLinePattern`, which three of VS Code's configurations write, are not read.

## Bundled grammars

With the `grammars` feature, `Registry::bundled` holds VS Code's grammars, injections included, from a crate of their own, `syntactic-grammars`, licensed MIT or Apache-2.0 as Syntactic is with each upstream notice kept. Every one is permissively licensed: where VS Code's copy is not (Java's, Red Hat's under EPL-2.0), the grammar is the permissive one VS Code shipped before (atom's, read from VS Code 1.80's conversion). Syntactic itself holds none of them, so a host with no editor installed highlights every language VS Code does. A grammar is read from its text the first time a host asks for it, so a bundled registry costs microseconds to make, and a host pays only for the languages it highlights. They are VS Code's own copies, not their upstream projects': those are the versions the colorize tests check against, VS Code's manifests say which grammar injects into which, and VS Code has already converted each from whatever format its project writes (CSON, YAML, generated) to JSON. For a language VS Code has no grammar for, the grammar is its VS Code extension's, from the project that writes it at a pinned commit (TOML's from taplo, OCaml's from the OCaml Platform), filed by license as VS Code's are, and converted to JSON where its project writes YAML; Emacs Lisp's grammar is Syntactic's own, kept in `syntactic-grammars/syntactic/` and licensed as Syntactic is; no colorize results check these, so the bundled tests check that each compiles and reads a sample of its language.

- **Importing.** `scripts/import_grammars.py` copies the grammars of a VS Code install into the two crates by license, with the extensions' manifests and language configurations, so each crate's folder reads as VS Code's extensions folder does, and writes each crate's `src/lib.rs`, the table the registry reads them from. Rerunning it on a newer install updates them.
- **Licenses.** Each grammar keeps its upstream project's license, recorded with the project's commit in its crate's `THIRD-PARTY-NOTICES.txt`, from VS Code's own notices. A notice naming a license without its text (VS Code's notices sometimes list only copyrights) gets the text, from SPDX's in `scripts/licenses/`. All are permissive (MIT, BSD, ISC, Apache, the TextMate bundle license, the Unlicense). Where VS Code's notices give a project only together with everything else in its repository (Roslyn's, with MS-PL for its test tools), the grammar's own license is recorded, Razor's MIT.
- **Improving.** A grammar changed for speed must keep its tokens, which the colorize tests check: they read both crates' folders.

## Tree-sitter

With the `tree-sitter` feature, a `SyntaxTree` holds one text's parse in a `TreeSitterGrammar`, a grammar with its highlights query, compiled once and shared. A host tells the tree of each edit (`edit`, tree-sitter's `InputEdit`), then parses again, from a string or from a function giving the text's chunks (a rope), and tree-sitter reuses what the edits left standing. The highlights of a byte range are the query's captures there: each capture's name (`function.method`) resolves to the host's highlight names through the same `Highlighter`, by its longest prefix of whole dotted parts the host styles, so one set of names styles both kinds of grammar. Outer spans come first and inner ones after, so where spans overlap a later one wins, and on one range the earliest pattern wins, as tree-sitter's highlighting has it. The tree itself is the host's for the rest, the node around a position for structural text objects above all. Syntactic bundles no tree-sitter grammar: a host brings the grammar crates it wants, each shipping its highlights query.

## Verification

- **Conformance.** `vscode-textmate`'s 64 first-mate tests (MIT), every token's text and scopes, all passing.
- **Grammars VS Code does not ship.** For each language bundled from another project, and Java's grammar, a sample file in `tests/fixtures/oracle/samples/`, written for Syntactic, against the tokens `vscode-textmate` 9.3.2 with `vscode-oniguruma` 1.7.0 (the versions VS Code 1.145 runs) produced for it with the bundled grammars and injections: 30 files, 4,531 tokens, all matching. `scripts/oracle/tokenize.mjs` makes them again.
- **Random grammars.** Hundreds of grammars generated from seeds, nesting every kind of rule and pattern that matches empty, looks around, or anchors, on random texts: every line's tokens cover it in order, tokenizing ends within its bounds and gives the same result again, and `advance_line` gives the same states. Random selectors parse without failing.
- **Real grammars.** VS Code's colorize tests (MIT) for the bundled version: real files against the tokens VS Code produced, using the bundled grammars and VS Code's injections; all 107 whose bundled grammar is VS Code's match (Java's is not), and with an install's grammars (`SYNTACTIC_VSCODE_EXTENSIONS`) all 108. Every pattern of every bundled grammar compiles.
- **Real configurations.** Every language configuration VS Code ships, bundled beside the grammars, reads, and over the colorize files every bracket matched one way matches back.
- **Built-in languages.** Over the colorize files the built-in languages know, each is detected as a language whose scope names one of VS Code's grammars, and its tokens are in that language or one embedded in it.
- **Benchmarks.** `cargo run --release -p syntactic-bench` tokenizes real files, kept in the repo with their licenses (`crates/syntactic-bench/samples/`), with Syntactic, giallo (VS Code's grammars, pure Rust), and syntect (Sublime's grammars), cold and warm. Syntactic is faster than syntect on every file. Warm, it is faster than giallo on every file; cold, it is faster on Python, C, and Rust, and about 1.05 times slower on JavaScript and 1.12 on Markdown. giallo panics on 14 of VS Code's grammars and reads none of VS Code's injections.

## Open

- **Cold start.** Most of it is compiling patterns, the backtracking ones above all: each backtracking pattern builds its prefilter as well as its exact engine. Neither engine's compiled form can be saved; what Syntactic works out without compiling can (`Grammar::analysis`, restored with `Registry::restore`), which cuts a cold start by 5 to 25%.
