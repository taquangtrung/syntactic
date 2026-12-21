# Changelog

Notable changes to Syntactic, newest first. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

- Add `TokenizedText`, a text kept tokenized line by line: updating it with the text's new lines re-tokenizes only the lines whose text or start state changed, for hosts that hold whole texts, such as streamed code, rather than tracking each edit.
- Add `Languages::find`, the language a Markdown fence names: by id, alias, or extension.
- Read each bundled grammar the first time it is asked for, so `Registry::bundled` takes microseconds rather than tens of milliseconds.

## 0.2.2

- Migrate the regex engine from `unire` to `rexty` 0.2.0, the same engine under its new name; matching and the public API are unchanged.

## 0.2.1

- Read a Darl 0.1 entry, `key = value`, in the Darl grammar.

## 0.2.0

- Rename the Tydal grammar to Darl (`source.darl`, `.darl`).
- Follow the Darl specification in the Darl grammar.

## 0.1.0

First release.
