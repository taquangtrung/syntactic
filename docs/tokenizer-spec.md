# Syntactic: Tokenizer Behavior

This document says what Syntactic's tokenizer produces, not how. It is the contract the engine is built and tested against: the TextMate grammar semantics, as TextMate's manual and the grammars written for it describe them, and the choices Syntactic makes where the grammars leave behavior open. Where those choices are the ones VS Code makes, so that grammars written and tested in VS Code tokenize as their authors saw them, the section says so. The tests that hold the engine to it are listed at the end.

## Terms

A grammar is compiled into rules. A **match rule** has one pattern and scopes its groups. A **region rule** opens with a `begin` pattern and closes with an `end` pattern (a begin/end rule), or stays open across each following line whose start matches its `while` pattern (a begin/while rule); between, the region's own rules apply. A **list rule** stands for the rules it lists. Including another rule, another grammar, or another grammar's repository rule resolves to the rule named.

A **scope stack** is the list of scope names a piece of text sits in, outermost first. A **token** is a run of a line in one scope stack.

A **state** is the stack of regions open at a line's end, outermost first, the grammar's root region at the bottom. Each open region holds:

- its rule;
- its `end` or `while` pattern with references to `begin`'s groups filled in, when it has such references;
- whether its `begin` match reached the end of its line;
- its name scopes, the scope stack of its `begin` and `end`;
- its content scopes, the scope stack of the text inside it.

## A line

A line is tokenized without its line break, from the state the line before it ended in, or for a text's first line from the root region alone, whose name and content scopes are the grammar's scope name. Patterns search the line with a line feed appended, so `$` and `\n` see the end of the line as grammars expect. The tokens cover the line exactly, in order, each nonempty but an empty line's one token; the line feed's own token is dropped, and a line that would have no token gets one, in the scopes it starts in. Tokenizing returns the tokens and the state the line ends in.

## Candidates

At each position the innermost open region tries its **candidates**, in order:

1. for a begin/end region, its `end`, unless the rule says `applyEndPatternLast`;
2. its rules, each list rule replaced by the rules it lists, a list reached again inside itself skipped, and an included rule that names nothing left out, as is a list or region rule some of whose rules name nothing and none of whose rules remain;
3. for a begin/end region with `applyEndPatternLast`, its `end`.

A match rule's candidate is its pattern, a region rule's its `begin`. A begin/while region's `while` is not a candidate: it is checked once, at the line's start (see "While regions").

## The earliest match

Each candidate is searched from the current position. The candidate whose match starts earliest wins; of candidates matching at the same position, the one listed first wins. A match may be empty.

Two anchors depend on where a search is:

- `\A` matches at the line's start only on a text's first line, and only until tokenizing has moved past the start.
- `\G` matches only at the **anchor position**: where the last region opened on this line had its `begin` end, or where a region's `while` last matched, or, at a line's start, position 0 when the innermost region's `begin` reached the end of its line. Elsewhere, and when no anchor position is set, `\G` matches nowhere.

A candidate whose pattern does not compile never matches.

## Injections

A grammar's injections each pair a scope selector (see "Scope selectors") with a rule: those its `injections` key lists, then those of each grammar injected into it, as VS Code's manifests inject them, each with its own `injectionSelector`. Each alternative of a selector is an injection of its own, with that alternative's priority, and the injections are ordered by priority, stably: `L:` first, then those with none, then `R:`.

Where the innermost region's content scopes match an injection's alternative, the injection's rule's candidates are searched too, at the same position, after the region's own. The earliest injected match is kept, injections tried in order, the first of equal starts kept, and a match at the current position ending the search. It beats the region's own earliest match if it starts earlier, or at the same position when its priority is `L:`. An injected rule's `end` candidate is ignored.

## What a match does

When the earliest match is found, with its groups:

**A region's end.** The text before the match takes the region's content scopes. Inside the match, the region's content scopes become its name scopes; `endCaptures` scope the match's groups; then the region closes and the anchor position goes back to what it was when the region opened. If the match did not advance past the current position and the region was opened at that same position on this line, the region stays open instead and the rest of the line takes its content scopes: a grammar whose region closes where it opened would otherwise reopen it forever. This is VS Code's behavior, kept for the grammars written against it.

**A match rule.** The text before the match takes the current content scopes. The match takes those with the rule's name pushed, its groups scoped by `captures`. If the match did not advance, tokenizing stops: the innermost region, unless it is the root, closes, and the rest of the line takes the content scopes of the region then innermost.

**A region rule's `begin`.** The text before the match takes the current content scopes. A region opens: its name scopes are the current content scopes with the rule's name pushed, and the match takes them, its groups scoped by `beginCaptures`. The anchor position becomes the match's end. The region's content scopes are its name scopes with its `contentName` pushed. Its `end` or `while`, if it refers to `begin`'s groups, is resolved now (see "References to begin's groups"). If the match did not advance and a region of the same rule was opened at the same position, with only regions opened there in between, the new region closes again and the rest of the line takes the content scopes then innermost: the rule would otherwise reopen itself without end.

After any match that advanced, the current position moves to its end, and from then on `\A` no longer matches. When no candidate matches, the rest of the line takes the innermost region's content scopes.

## Groups and captures

A rule's captures map group numbers to a name, maybe with patterns of their own. A region rule without `beginCaptures`, `endCaptures`, or `whileCaptures` uses its `captures` for each it lacks. They scope a match's groups in group order:

- a group that took no part in the match, or matched empty, or has no capture, is skipped;
- a group starting past the end of the whole match stops the captures;
- groups nest: a group ending at or before where the next group starts is closed first, its text taking the scope stack it opened with;
- text not inside any open group takes the scopes of the group around it, else the match's;
- a group with patterns is tokenized again with them: from the group's start, on the line up to the group's end, inside a region of those patterns whose name scopes are the match's scopes with the capture's name pushed and whose content scopes push the capture's `contentName` onto those. What it tokenizes is part of the line's tokens, but it changes nothing of the line's state: the regions it opens close at the group's end.

A name is one or more scope names separated by spaces. In a name, `$n` and `${n:/downcase}` or `${n:/upcase}` stand for group `n`'s text, its leading dots dropped, the text changed to lower or upper case as asked; a reference past the match's groups is kept as written, and a `$` with no group after it is itself.

## References to begin's groups

An `end` or `while` pattern that holds `\n`, a back-reference to `begin`'s group `n`, is resolved when the region opens: each `\n` becomes group `n`'s text, escaped to match literally, and an absent group's text is empty. The resolved pattern is the region's for the rest of its life, across lines.

## While regions

At the start of each line, before anything else, each open begin/while region is checked, outermost first. Its resolved `while` is searched from the current position, `\G` matching where the anchor position is. If it does not match, that region and every region inside it close, and the check ends. If it matches, the text before the match takes the region's content scopes, the match takes them too, its groups scoped by `whileCaptures`, the anchor position becomes the match's end, and the current position moves to the match's end if that is past it.

## Scope selectors

A scope selector is a list of alternatives separated by `,` or `|`. An alternative may open with `L:` or `R:`, a priority; it is a sequence of terms, all of which must hold. A term is a path of scope names (`source.rust meta.function`), a parenthesized selector, or a term prefixed with `-`, holding when that term does not.

VS Code stops reading a selector at a `|` outside parentheses; Syntactic reads it as it reads `,`, as the selector's form says, and no bundled grammar writes one. Characters that begin no part of a selector, a `)` closing nothing, and a priority anywhere but before an alternative are skipped.

A path holds in a scope stack when its names match scopes of the stack in order, not necessarily adjacent. A name matches a scope when it equals the scope or is a prefix of it ending where one of the scope's dotted parts does: `string` matches `string.quoted.double`, not `stringy`.

## Bounds

Some grammars, or some texts, would make tokenizing take without end or grow a state without bound. Syntactic stops them; well-formed grammars on ordinary text never reach these:

- **Line length.** A line longer than the tokenizer's limit, by default 20,000 bytes as VS Code's, is one token in the scopes it starts in, and leaves its state unchanged.
- **Depth.** At most `MAX_DEPTH` regions are open at once. A `begin` that would open one more finishes the line in the current content scopes instead.
- **Steps.** A line may take a number of matches proportional to its length, beyond a fixed allowance. A line that would take more is finished in the current content scopes.
- **Captures.** A group tokenized again inside groups tokenized again more than 32 deep is scoped by its capture's name alone. A capture whose patterns match its own text again would otherwise tokenize it again without end; VS Code's recursion has no such bound.

## Verification

The tests that hold the engine to this document:

- **VS Code's colorize fixtures**: real files with the tokens VS Code produced, for the grammars bundled from the VS Code version they come from.
- **first-mate's fixtures**: Atom's TextMate tests, grammar by grammar.
- **vscode-textmate's tokens** for a sample file in each language whose grammar VS Code does not ship, made by `scripts/oracle/tokenize.mjs`.
- **Samples of each upstream grammar**: a line in each language with the scope its keyword must take.
- **Invariants on generated grammars and texts**: tokens cover each line in order and are nonempty, tokenizing ends within its bounds, and a state tokenized again gives the same result.
