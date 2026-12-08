"""Import VS Code's TextMate grammars into syntactic.

Copies every grammar a VS Code install's built-in extensions contribute,
and those of languages VS Code has none for from the projects that write
them (`UPSTREAM_GRAMMARS`, each at a pinned commit),
unchanged, into `crates/syntactic-grammars/`, with the license of each grammar's upstream
project in `crates/syntactic-grammars/THIRD-PARTY-NOTICES.txt`, and the extensions'
manifests and language configurations beside them, so `crates/syntactic-grammars/` reads
as an extensions folder does; and writes `crates/syntactic-grammars/src/lib.rs`, the table
of the `syntactic-grammars` crate `Registry::bundled` loads them from,
formatted with `rustfmt`.
A grammar whose license is not one syntactic can bundle is left out and
reported.

Run from the repository's root:

    python3 scripts/import_grammars.py [VSCODE_APP_DIR]

where `VSCODE_APP_DIR` is the install's `resources/app` directory.
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path

# ========================================================================
# Constants
# ========================================================================

DEFAULT_APP_DIR = Path("/usr/share/code/resources/app")

NOTICES_NAME = "THIRD-PARTY-NOTICES.txt"

# The folder of `syntactic-grammars` holding the grammars syntactic writes itself,
# which the import lists rather than copies.
OWN_FOLDER = "syntactic"

# The grammars syntactic writes itself, in `OWN_FOLDER`: file and scope.
OWN_GRAMMARS = [
    ("syntaxes/emacs-lisp.tmLanguage.json", "source.emacs.lisp"),
    ("syntaxes/tydal.tmLanguage.json", "source.tydal"),
]

# How the notices name syntactic's own grammars, and their license, syntactic's.
OWN_PROJECT = "taquangtrung/syntactic"
OWN_LICENSE = "MIT OR Apache-2.0"

# What a grammar crate's folder holds besides what the import copies: the
# crate itself, kept when the folder is cleared.
KEPT = {"Cargo.toml", "LICENSE-APACHE", "LICENSE-MIT", OWN_FOLDER, "src"}

# The licenses permissive enough for changes to the grammars to be MIT or
# Apache-2.0, each asking only that its notice be kept.
PERMISSIVE_LICENSES = {
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-3-Clause",
    "ISC",
    "MIT",
    "MIT AND LicenseRef-scancode-boost-original",
    OWN_LICENSE,
    "TextMate Bundle License",
    "Unlicense",
}

# The license of a project VS Code's notices give only together with those
# of everything else in its repository, and the commit its own license is
# read at. Roslyn's notice adds MS-PL and others for the test tools it
# builds with; its Razor grammar is under the repository's own, MIT.
LICENSE_OVERRIDES = {
    "dotnet/roslyn": ("MIT", "25f69003efee876e667212cc37d204b6bb5cc32a"),
}

# The scopes VS Code ships a grammar for under a copyleft license, which a
# permissively licensed one in `UPSTREAM_GRAMMARS` replaces.
REPLACED_SCOPES = {"source.java"}

# The full texts of licenses a notice may name without holding, by SPDX
# id, from the SPDX license list.
LICENSES_DIR = Path("scripts/licenses")

# A phrase each license's text holds, telling whether a notice holds it.
LICENSE_MARKERS = {
    "Apache-2.0": "Apache License",
    "BSD-3-Clause": "Redistribution and use in source and binary forms",
    "MIT": "Permission is hereby granted",
}

# How a converted grammar names the project it was converted from.
UPSTREAM = re.compile(r"converted from https://github\.com/([^/\"\s]+/[^/\"\s]+)")

# The projects grammars came from that their files do not name, by path.
UPSTREAM_OVERRIDES = {
    "javascript/syntaxes/Regular Expressions (JavaScript).tmLanguage": (
        "textmate/javascript.tmbundle"
    ),
}

# The license files an extension published apart from VS Code ships.
EXTENSION_LICENSES = ("LICENSE.txt", "LICENSE", "LICENSE.md", "License.txt")

# How a grammar written as a property list is named.
PLIST_SUFFIXES = (".tmLanguage", ".plist")

# How a grammar written in YAML is named, converted to JSON when imported.
YAML_SUFFIXES = (".YAML-tmLanguage", ".tmLanguage.src.yaml")

# Where a GitHub project's file at a commit is read from.
RAW_URL = "https://raw.githubusercontent.com/{project}/{commit}/{file}"

# How a notice for a project starts: `owner/repo commit - license`.
NOTICE_HEAD = re.compile(r"^(\S+/\S+) (\S+) - (.+)$")

NOTICE_SEPARATOR = "-" * 57

# The license of the grammars VS Code writes itself, those of its source
# repository.
VSCODE_LICENSE = """MIT License

Copyright (c) 2015 - present Microsoft Corporation

All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""

# The license of the grammars VS Code writes itself is above; the crates
# the import fills follow the data structures.

# ========================================================================
# Data Structures
# ========================================================================


@dataclass
class Grammar:
    """One grammar an extension contributes, with where it came from."""

    inject_to: list[str]
    license: str
    # Its file, from `root`, as the crate holds it.
    path: Path
    # The folder it is copied from.
    root: Path
    scope: str
    upstream: str

    @property
    def format(self) -> str:
        """How the grammar is written: `Json`, or `Plist` for a property list."""
        return "Plist" if self.path.suffix in PLIST_SUFFIXES else "Json"


@dataclass
class Target:
    """A crate the import fills with the grammars of some licenses."""

    # The crate's folder.
    dir: Path
    # The licenses of the grammars it holds.
    licenses: set[str]
    # What its notices say of the grammars before listing them.
    preface: list[str]
    # Whether it defines the table's types, rather than taking them from
    # `syntactic-grammars`.
    defines_types: bool
    # Whether it also holds the manifests of extensions no crate holds a
    # grammar of.
    takes_rest: bool


@dataclass
class Notice:
    """An upstream project's notice: its commit, license, and full text."""

    commit: str
    license: str
    text: str


@dataclass(frozen=True)
class Upstream:
    """A grammar of a language VS Code has none for, read from the project
    that writes it."""

    # The project, `owner/repo` on GitHub.
    project: str
    # The commit it is read at.
    commit: str
    # The project's license, by SPDX id.
    license: str
    # The grammar's file in the project.
    file: str
    # The folder the crate holds it in, by language.
    folder: str
    scope: str
    inject_to: tuple[str, ...] = ()
    # The project and commit `file` is read from instead, when the
    # project's own grammar is in a format syntactic cannot read and another
    # (a VS Code release) converted it.
    converted_by: tuple[str, str] | None = None


# ========================================================================
# Upstream Grammars
# ========================================================================

# Each project a grammar is read from: `owner/repo`, commit, and license.
COMMON_LISP = (
    "qingpeng9802/vscode-common-lisp",
    "ad508f15ae8dd0070e6ec9397908499012551e7b",
    "MIT",
)
# The crontab grammar's license is the TextMate bundles' own, word for word.
CRONTAB = (
    "hogashi/vscode-syntax-highlight-crontab",
    "259648f934afdeb4650b2d221895361c195b3c2e",
    "TextMate Bundle License",
)
ERLANG = ("erlang-ls/grammar", "49f7a9ab6a69a11e097482a1e885e2321cbb1dd7", "Apache-2.0")
GRAPHQL = ("graphql/graphiql", "7a6311da0c617e7d2759b59036442c6ef26ced3d", "MIT")
# Archived; read from VS Code 1.80's conversion of its CSON, the last VS
# Code shipped before it took Red Hat's EPL-2.0 grammar.
JAVA = ("atom/language-java", "29f977dc42a7e2568b39bb6fb34c4ef108eb59b3", "MIT")
KDL = ("kdl-org/vscode-kdl", "5276060c388d3a43e7221146316e5023339f4811", "Apache-2.0")
NGINX = (
    "william-voyek/vscode-nginx",
    "eb5b854fc5ef2fe31c181c2ccb2358847e0b3e7d",
    "MIT",
)
SASS = (
    "TheRealSyler/vscode-sass-indented",
    "8a7f8b6a122a0cdac8e550e24f17994b4b2a6389",
    "MIT",
)
SCHEME = ("tinyjiahao/vscode-scheme", "9bd15efa411cef23955df314f8d9399057d068de", "MIT")
# Its manifest says MIT; its license file, which is what holds, the Unlicense.
SSH_CONFIG = (
    "debMan/ssh-config-toolkit",
    "f891e289a3dc22d56e20be47e85a7a635d96ce99",
    "Unlicense",
)
SVELTE = (
    "sveltejs/language-tools",
    "1c895e980e2f5f1bd2247d19d395f2050e072f60",
    "MIT",
)
VUE = ("vuejs/language-tools", "31e5f342f9b505056e807b97c478c366df9d2eee", "MIT")
WIT = (
    "bytecodealliance/vscode-wit",
    "7a1617dd7d1bb03f433f9cf9cd0b4d2c48674bb7",
    "Apache-2.0 WITH LLVM-exception",
)
CMAKE = ("twxs/vs.language.cmake", "8602a1399af2144d72fd25dd6ebb884a6cb62aa6", "MIT")
ELIXIR = (
    "elixir-lsp/vscode-elixir-ls",
    "72c89d1cc38e9e4a4c54d6715e4372338df976e7",
    "MIT",
)
FISH = ("bmalehorn/vscode-fish", "0741d59ecf3d2aa018543747874eb8f34c655612", "MIT")
HASKELL = (
    "haskell/vscode-haskell-syntax-highlighting",
    "36c48222a4b6d09ff7b7747fbf7f06f14a1d3046",
    "BSD-3-Clause",
)
KOTLIN = ("fwcd/vscode-kotlin", "4a7c1538754828c1d22a8bee8ff3400045b4352a", "MIT")
NIX = (
    "nix-community/vscode-nix-ide",
    "065fcba88075f682cdd4db7738f13d2c9e2d5c6a",
    "MIT",
)
OCAML = (
    "ocamllabs/vscode-ocaml-platform",
    "136511c91730d8c09b70808de0f83df2420e2f2d",
    "ISC",
)
# Archived: no fixes will come from it.
PROTO = ("zxh0/vscode-proto3", "5563d58bc5935213a41ab168f321cf9d99c34fcb", "MIT")
SCALA = (
    "scala/vscode-scala-syntax",
    "6dbe37fdda3610967e28717b31697e9699865641",
    "MIT",
)
TAPLO = ("tamasfe/taplo", "08f343be02ce1b20296470396a42f0fa47820449", "MIT")
# The last commit with its TextMate grammar, before the project kept only
# Sublime's format.
TERRAFORM = (
    "SublimeText/Terraform",
    "e33855a6437fc4f3ed6a7356b5b59dbf5bf0d5cc",
    "MIT",
)
VIML = (
    "XadillaX/vscode-language-viml",
    "1ae970943baff74c4ebdb1d127d5ea420dd16148",
    "MIT",
)
# Archived: no fixes will come from it.
ZIG = ("ziglang/vscode-zig", "38309f0b1dc0c1bdc4b23e78594302bf28ef43d1", "MIT")

# Rules added to a downloaded grammar, by its scope: each a rule's name in
# its repository and the rule, included after its own patterns so they match
# first. KDL's grammar leaves a node's braces unscoped, so a theme cannot
# color them as it colors JSON's.
AMENDMENTS = {
    "source.kdl": [
        ("braces", {"name": "punctuation.section.braces.kdl", "match": "[{}]"}),
    ],
}

# What a Markdown code block's grammar is injected into.
MARKDOWN = ("text.html.markdown",)

# Each language's grammar, those it includes, and its Markdown code
# blocks', as its VS Code extension contributes them.
UPSTREAM_GRAMMARS = [
    Upstream(
        *COMMON_LISP,
        "syntaxes/commonlisp.tmLanguage.json",
        "common-lisp",
        "source.commonlisp",
    ),
    Upstream(
        *COMMON_LISP,
        "syntaxes/cl_codeblock.tmLanguage.json",
        "common-lisp",
        "markdown.commonlisp.codeblock",
        MARKDOWN,
    ),
    Upstream(*CRONTAB, "syntaxes/crontab.tmLanguage", "crontab", "text.crontab"),
    Upstream(*ERLANG, "Erlang.plist", "erlang", "source.erlang"),
    Upstream(*GRAPHQL, "packages/vscode-graphql-syntax/grammars/graphql.json", "graphql", "source.graphql"),
    Upstream(
        *GRAPHQL,
        "packages/vscode-graphql-syntax/grammars/graphql.js.json",
        "graphql",
        "inline.graphql",
        ("source.js", "source.ts", "source.js.jsx", "source.tsx", "text.html.vue"),
    ),
    Upstream(
        *GRAPHQL,
        "packages/vscode-graphql-syntax/grammars/graphql.markdown.codeblock.json",
        "graphql",
        "inline.graphql.markdown.codeblock",
        MARKDOWN,
    ),
    Upstream(
        *JAVA,
        "extensions/java/syntaxes/java.tmLanguage.json",
        "java",
        "source.java",
        converted_by=("microsoft/vscode", "1.80.0"),
    ),
    Upstream(*KDL, "syntaxes/kdl.tmLanguage.json", "kdl", "source.kdl"),
    Upstream(*NGINX, "syntaxes/nginx.tmLanguage.json", "nginx", "source.nginx"),
    Upstream(*SASS, "syntaxes/sass.tmLanguage.json", "sass", "source.sass"),
    Upstream(*SCHEME, "syntaxes/scheme.tmLanguage", "scheme", "source.scheme"),
    Upstream(
        *SCHEME,
        "syntaxes/scheme.markdown.tmLanguage.json",
        "scheme",
        "markdown.scheme.codeblock",
        MARKDOWN,
    ),
    Upstream(
        *SSH_CONFIG,
        "syntaxes/ssh-config.tmLanguage.json",
        "ssh-config",
        "source.ssh-config",
    ),
    Upstream(
        *SSH_CONFIG,
        "syntaxes/sshd-config.tmLanguage.json",
        "ssh-config",
        "source.sshd-config",
    ),
    Upstream(*SVELTE, "packages/svelte-vscode/syntaxes/svelte.tmLanguage.src.yaml", "svelte", "source.svelte"),
    Upstream(
        *SVELTE,
        "packages/svelte-vscode/syntaxes/markdown-svelte.json",
        "svelte",
        "markdown.svelte.codeblock",
        MARKDOWN,
    ),
    Upstream(
        *SVELTE,
        "packages/svelte-vscode/syntaxes/markdown-svelte-js.json",
        "svelte",
        "markdown.svelte.codeblock.script",
        MARKDOWN,
    ),
    Upstream(
        *SVELTE,
        "packages/svelte-vscode/syntaxes/markdown-svelte-css.json",
        "svelte",
        "markdown.svelte.codeblock.style",
        MARKDOWN,
    ),
    Upstream(*VUE, "extensions/vscode/syntaxes/vue.tmLanguage.json", "vue", "text.html.vue"),
    Upstream(
        *VUE,
        "extensions/vscode/syntaxes/vue-directives.json",
        "vue",
        "vue.directives",
        ("text.html.vue", "text.html.markdown", "text.html.derivative"),
    ),
    Upstream(
        *VUE,
        "extensions/vscode/syntaxes/vue-interpolations.json",
        "vue",
        "vue.interpolations",
        ("text.html.vue", "text.html.markdown", "text.html.derivative"),
    ),
    Upstream(
        *VUE,
        "extensions/vscode/syntaxes/vue-sfc-script-leading-operator-fix.json",
        "vue",
        "vue.sfc.script.leading-operator-fix",
        ("text.html.vue",),
    ),
    Upstream(
        *VUE,
        "extensions/vscode/syntaxes/vue-sfc-style-variable-injection.json",
        "vue",
        "vue.sfc.style.variable.injection",
        ("text.html.vue",),
    ),
    Upstream(
        *VUE, "extensions/vscode/syntaxes/markdown-vue.json", "vue", "markdown.vue.codeblock", MARKDOWN
    ),
    Upstream(*WIT, "syntaxes/wit.tmLanguage.json", "wit", "source.wit"),
    Upstream(*CMAKE, "syntaxes/CMake.tmLanguage", "cmake", "source.cmake"),
    Upstream(*ELIXIR, "syntaxes/elixir.json", "elixir", "source.elixir"),
    Upstream(*ELIXIR, "syntaxes/eex.json", "elixir", "text.elixir"),
    Upstream(*ELIXIR, "syntaxes/html-eex.json", "elixir", "text.html.elixir"),
    Upstream(*FISH, "syntaxes/fish.tmLanguage.json", "fish", "source.fish"),
    Upstream(
        *FISH, "syntaxes/codeblock.json", "fish", "markdown.fish.codeblock", MARKDOWN
    ),
    Upstream(*HASKELL, "syntaxes/haskell.YAML-tmLanguage", "haskell", "source.haskell"),
    Upstream(
        *HASKELL,
        "syntaxes/codeblock-haskell.json",
        "haskell",
        "markdown.haskell.codeblock",
        MARKDOWN,
    ),
    Upstream(*KOTLIN, "syntaxes/kotlin.tmLanguage.json", "kotlin", "source.kotlin"),
    Upstream(
        *KOTLIN,
        "syntaxes/kotlin-codeblock.json",
        "kotlin",
        "markdown.kotlin.codeblock",
        MARKDOWN,
    ),
    Upstream(*NIX, "dist/nix.tmLanguage.json", "nix", "source.nix"),
    Upstream(*NIX, "dist/injection.json", "nix", "markdown.nix.codeblock", MARKDOWN),
    Upstream(*OCAML, "syntaxes/ocaml.json", "ocaml", "source.ocaml"),
    Upstream(
        *OCAML, "syntaxes/ocaml.interface.json", "ocaml", "source.ocaml.interface"
    ),
    Upstream(*OCAML, "syntaxes/ocamldoc.json", "ocaml", "source.ocaml.ocamldoc"),
    Upstream(
        *OCAML,
        "syntaxes/ocaml-markdown-codeblock.json",
        "ocaml",
        "markdown.ocaml.codeblock",
        MARKDOWN,
    ),
    Upstream(*PROTO, "syntaxes/proto3.tmLanguage.json", "proto", "source.proto"),
    Upstream(
        *PROTO,
        "syntaxes/proto3.codeblock.json",
        "proto",
        "markdown.codeblock.proto",
        MARKDOWN,
    ),
    Upstream(*SCALA, "syntaxes/Scala.tmLanguage.json", "scala", "source.scala"),
    Upstream(*TAPLO, "editors/vscode/toml.tmLanguage.json", "toml", "source.toml"),
    Upstream(
        *TAPLO,
        "editors/vscode/toml.markdown.tmLanguage.json",
        "toml",
        "markdown.toml.codeblock",
        MARKDOWN,
    ),
    Upstream(
        *TAPLO,
        "editors/vscode/toml.frontmatter.tmLanguage.json",
        "toml",
        "markdown.toml.frontmatter.codeblock",
        MARKDOWN,
    ),
    Upstream(*TERRAFORM, "Terraform.tmLanguage", "terraform", "source.terraform"),
    Upstream(*VIML, "syntaxes/viml.tmLanguage.json", "viml", "source.viml"),
    Upstream(*VIML, "syntaxes/help.tmLanguage.json", "viml", "text.vim-help"),
    Upstream(*ZIG, "syntaxes/zig.tmLanguage.json", "zig", "source.zig"),
]


# ========================================================================
# Functions
# ========================================================================


TARGETS = [
    Target(
        dir=Path("crates/syntactic-grammars"),
        licenses=PERMISSIVE_LICENSES,
        preface=[
            "Changes syntactic makes to them are licensed MIT OR Apache-2.0, as syntactic is;",
            "each grammar keeps its upstream notice below.",
        ],
        defines_types=True,
        takes_rest=True,
    ),
]


def main() -> None:
    """Imports the grammars of the install named on the command line."""
    app_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_APP_DIR
    version = json.loads((app_dir / "package.json").read_text())["version"]
    notices = read_notices(app_dir / "ThirdPartyNotices.txt")
    vscode = f"microsoft/vscode {version}"
    notices[vscode.lower()] = Notice(version, "MIT", VSCODE_LICENSE)
    for project, (license, commit) in LICENSE_OVERRIDES.items():
        text = project_license(project, commit)
        head = f"{project} {commit} - {license}"
        notices[project.lower()] = Notice(commit, license, f"{head}\n\n{text}")
    extensions = app_dir / "extensions"
    grammars = [
        grammar
        for grammar in read_grammars(extensions, notices, vscode)
        if grammar.scope not in REPLACED_SCOPES
    ]
    with tempfile.TemporaryDirectory() as staging:
        upstream = fetch_upstream(Path(staging), notices) + own_grammars(notices)
        shipped = {grammar.scope for grammar in grammars}
        for grammar in upstream:
            if grammar.scope in shipped:
                raise SystemExit(f"{grammar.scope}: VS Code ships a grammar for it")
        import_into_targets(extensions, grammars + upstream, notices, version)


def import_into_targets(
    extensions: Path, grammars: list[Grammar], notices: dict[str, Notice], version: str
) -> None:
    """Fills each target crate with the grammars of its licenses, their
    notices, manifests, and table."""
    known = set().union(*(target.licenses for target in TARGETS))
    for grammar in grammars:
        if grammar.license not in known:
            print(f"left out {grammar.scope}: {grammar.license} ({grammar.upstream})")
    owners = {
        target.dir: {g.path.parts[0] for g in grammars if g.license in target.licenses}
        for target in TARGETS
    }
    for target in TARGETS:
        bundled = [g for g in grammars if g.license in target.licenses]
        for entry in target.dir.iterdir() if target.dir.exists() else []:
            if entry.name not in KEPT:
                shutil.rmtree(entry) if entry.is_dir() else entry.unlink()
        for grammar in bundled:
            copied = target.dir / grammar.path
            copied.parent.mkdir(parents=True, exist_ok=True)
            if grammar.root != target.dir:
                shutil.copyfile(grammar.root / grammar.path, copied)
        owned = owners[target.dir]
        others = set().union(*(o for dir, o in owners.items() if dir != target.dir))
        copy_manifests(extensions, target, owned, others - owned)
        write_notices(target, bundled, notices, version)
        table = target.dir / "src" / "lib.rs"
        write_table(target, table, bundled, version)
        subprocess.run(["rustfmt", "--edition", "2024", str(table)], check=True)
        print(f"{target.dir}: {len(bundled)} grammars of VS Code {version}")


def read_notices(path: Path) -> dict[str, Notice]:
    """The notices of a third-party notices file, by lowercase project."""
    notices = {}
    for block in path.read_text(encoding="utf-8").split(NOTICE_SEPARATOR):
        text = block.strip()
        head = NOTICE_HEAD.match(text.split("\n", 1)[0]) if text else None
        if head:
            project, commit, license = head.groups()
            notices[project.lower()] = Notice(commit, license.strip(), text)
    return notices


def read_grammars(
    extensions: Path, notices: dict[str, Notice], vscode: str
) -> list[Grammar]:
    """The grammars the extensions contribute, each with its upstream and
    license: the project it was converted from, else VS Code itself; a
    project with no notice has license `unknown`."""
    grammars: dict[str, Grammar] = {}
    for manifest_path in sorted(extensions.glob("*/package.json")):
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        extension = manifest_path.parent
        own = extension_notice(extension, manifest)
        if own:
            notices[own[0].lower()] = own[1]
        for entry in manifest.get("contributes", {}).get("grammars", []):
            file = (extension / entry["path"]).resolve()
            path = file.relative_to(extensions.resolve())
            header = file.read_text(encoding="utf-8")[:3000]
            converted = UPSTREAM.search(header)
            upstream = UPSTREAM_OVERRIDES.get(str(path)) or (
                converted.group(1) if converted else own[0] if own else vscode
            )
            notice = notices.get(upstream.lower())
            grammar = Grammar(
                inject_to=entry.get("injectTo", []),
                license=notice.license if notice else "unknown",
                path=path,
                root=extensions,
                scope=entry["scopeName"],
                upstream=upstream,
            )
            known = grammars.setdefault(grammar.scope, grammar)
            if known.path != grammar.path:
                raise SystemExit(f"{grammar.scope}: both {known.path} and {path}")
    return list(grammars.values())


def fetch_upstream(staging: Path, notices: dict[str, Notice]) -> list[Grammar]:
    """Downloads each of `UPSTREAM_GRAMMARS` into `staging`, as the crate
    will hold it, and adds its project's notice to `notices`."""
    grammars = []
    for entry in UPSTREAM_GRAMMARS:
        name = Path(entry.file).name
        project, commit = entry.converted_by or (entry.project, entry.commit)
        text = read_raw(project, commit, entry.file)
        suffix = next((s for s in YAML_SUFFIXES if name.endswith(s)), None)
        if suffix:
            name = name.removesuffix(suffix) + ".tmLanguage.json"
            text = yaml_to_json(text)
        text = amend(text, entry.scope)
        path = Path(entry.folder) / "syntaxes" / name
        fetched = staging / path
        fetched.parent.mkdir(parents=True, exist_ok=True)
        fetched.write_text(text, encoding="utf-8")
        if entry.project.lower() not in notices:
            license = project_license(entry.project, entry.commit)
            head = f"{entry.project} {entry.commit} - {entry.license}"
            notices[entry.project.lower()] = Notice(
                entry.commit, entry.license, f"{head}\n\n{license}"
            )
        grammars.append(
            Grammar(
                inject_to=list(entry.inject_to),
                license=entry.license,
                path=path,
                root=staging,
                scope=entry.scope,
                upstream=entry.project,
            )
        )
    return grammars


def amend(text: str, scope: str) -> str:
    """The grammar `text`, of `scope`, with the rules `AMENDMENTS` adds to
    it; unchanged where it adds none."""
    rules = AMENDMENTS.get(scope)
    if not rules:
        return text
    grammar = json.loads(text)
    for name, rule in rules:
        grammar["repository"][name] = rule
        grammar["patterns"].append({"include": f"#{name}"})
    return json.dumps(grammar, indent=2, ensure_ascii=False) + "\n"


def yaml_to_json(text: str) -> str:
    """A grammar written in YAML, as JSON. PyYAML is needed only here."""
    import yaml

    return json.dumps(yaml.safe_load(text), indent=2, ensure_ascii=False) + "\n"


def own_grammars(notices: dict[str, Notice]) -> list[Grammar]:
    """The grammars syntactic writes itself, listed where `syntactic-grammars` keeps
    them, with their notice added to `notices`."""
    text = f"{OWN_PROJECT} - {OWN_LICENSE}\n\nWritten for syntactic and licensed as syntactic is."
    notices[OWN_PROJECT.lower()] = Notice("", OWN_LICENSE, text)
    root = TARGETS[0].dir
    return [
        Grammar(
            inject_to=[],
            license=OWN_LICENSE,
            path=Path(OWN_FOLDER) / file,
            root=root,
            scope=scope,
            upstream=OWN_PROJECT,
        )
        for file, scope in OWN_GRAMMARS
    ]


def read_raw(project: str, commit: str, file: str) -> str:
    """The text of `file` in GitHub's `project` at `commit`."""
    url = RAW_URL.format(project=project, commit=commit, file=file)
    with urllib.request.urlopen(url) as response:
        return response.read().decode("utf-8")


def project_license(project: str, commit: str) -> str:
    """The text of `project`'s license file at `commit`."""
    for name in EXTENSION_LICENSES:
        try:
            return read_raw(project, commit, name).strip()
        except urllib.error.HTTPError as error:
            if error.code != 404:
                raise
    raise SystemExit(f"{project}: no license file at {commit}")


def copy_manifests(
    extensions: Path, target: Target, owned: set[str], elsewhere: set[str]
) -> None:
    """Copies into `target` the manifest and language configurations of
    each extension contributing languages or grammars that goes there: one
    whose grammars it holds, or, for the crate taking the rest, one of VS
    Code's own that no crate holds a grammar of."""
    for manifest_path in sorted(extensions.glob("*/package.json")):
        extension = manifest_path.parent
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        contributes = manifest.get("contributes", {})
        if not (contributes.get("grammars") or contributes.get("languages")):
            continue
        if extension.name in elsewhere:
            continue
        if extension.name not in owned and (
            not target.takes_rest or license_file(extension)
        ):
            continue
        paths = [Path("package.json")] + [
            Path(language["configuration"])
            for language in contributes.get("languages", [])
            if "configuration" in language
        ]
        for path in paths:
            source = (extension / path).resolve()
            copied = target.dir / source.relative_to(extensions.resolve())
            copied.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, copied)


def license_file(extension: Path) -> Path | None:
    """The license file of an extension published apart from VS Code,
    which ships one; `None` for one of VS Code's own."""
    return next(
        (path for name in EXTENSION_LICENSES if (path := extension / name).exists()),
        None,
    )


def extension_notice(extension: Path, manifest: dict) -> tuple[str, Notice] | None:
    """The project and notice of an extension published apart from VS Code,
    which ships its own license file; `None` for one of VS Code's own."""
    license_path = license_file(extension)
    repository = manifest.get("repository", {})
    url = repository.get("url", "") if isinstance(repository, dict) else repository
    project = re.search(r"github\.com/([^/]+/[^/.]+)", url)
    if license_path is None or project is None:
        return None
    text = license_path.read_text(encoding="utf-8").strip()
    version = manifest.get("version", "")
    license = manifest.get("license", "unknown")
    head = f"{project.group(1)} {version} - {license}"
    return project.group(1), Notice(version, license, f"{head}\n\n{text}")


def write_notices(
    target: Target, grammars: list[Grammar], notices: dict[str, Notice], version: str
) -> None:
    """Writes the notices of `target`: each of its grammars' upstream
    notices, once a project, with the grammars taken from it."""
    lines = [
        f"The grammars in this directory are copied from VS Code {version}",
        "(https://github.com/microsoft/vscode), which took most of them from the",
        "projects below, and, for languages VS Code has no grammar for, from the",
        "projects that write them, each at the commit its notice names.",
        "Each grammar keeps the license of the project it came from.",
        *target.preface,
        "The extension manifests (package.json) and language configurations beside",
        "them are VS Code's, under its license, the microsoft/vscode notice below,",
        "except those of an extension listed with a license of its own.",
        "",
    ]
    by_upstream: dict[str, list[Grammar]] = {}
    for grammar in grammars:
        by_upstream.setdefault(grammar.upstream, []).append(grammar)
    for upstream in sorted(by_upstream, key=str.lower):
        files = sorted(str(g.path) for g in by_upstream[upstream])
        notice = notices[upstream.lower()]
        lines += [NOTICE_SEPARATOR, "", f"Grammars: {', '.join(files)}", ""]
        lines += [notice.text, ""]
        # A notice naming licenses without their text gets it, as they ask.
        for license in notice.license.split(" AND "):
            marker = LICENSE_MARKERS.get(license)
            if marker and marker not in notice.text:
                text = (LICENSES_DIR / f"{license}.txt").read_text(encoding="utf-8")
                lines += [f"The text of {license}:", "", text.strip(), ""]
    (target.dir / NOTICES_NAME).write_text("\n".join(lines), encoding="utf-8")


def write_table(
    target: Target, path: Path, grammars: list[Grammar], version: str
) -> None:
    """Writes `path`, the table of `target`'s grammars, with the types it is
    written in when the crate defines them."""
    entries = []
    for grammar in sorted(grammars, key=lambda g: g.scope):
        inject_to = ", ".join(json.dumps(scope) for scope in grammar.inject_to)
        entries.append(
            "    Bundled {\n"
            f"        format: Format::{grammar.format},\n"
            f"        inject_to: &[{inject_to}],\n"
            f"        scope: {json.dumps(grammar.scope)},\n"
            f'        source: include_str!("../{grammar.path}"),\n'
            "    },\n"
        )
    imports = "use syntactic_grammars::{Bundled, Format};\n\n"
    if target.defines_types:
        imports = ""
    types = TYPES if target.defines_types else ""
    path.write_text(
        f"""//! VS Code {version}'s TextMate grammars, and those of languages it has
//! none for, bundled for syntactic: copied by
//! syntactic's `scripts/import_grammars.py`, which writes this file. Each keeps
//! the license of the project it came from, listed in
//! `THIRD-PARTY-NOTICES.txt`; syntactic loads them with `Registry::bundled`.

{imports}// ========================================================================
// Constants
// ========================================================================

/// Every bundled grammar, by scope.
pub const BUNDLED: &[Bundled] = &[
{"".join(entries)}];
{types}""",
        encoding="utf-8",
    )


# The types the tables are written in, defined by `syntactic-grammars`.
TYPES = """
// ========================================================================
// Data Structures
// ========================================================================

/// A bundled grammar.
pub struct Bundled {
    /// How the grammar is written.
    pub format: Format,
    /// The scopes it is injected into: VS Code's `injectTo`.
    pub inject_to: &'static [&'static str],
    /// Its scope.
    pub scope: &'static str,
    /// The grammar, as written.
    pub source: &'static str,
}

/// How a bundled grammar is written.
pub enum Format {
    /// JSON, a `.tmLanguage.json`.
    Json,
    /// An XML property list, a `.tmLanguage`.
    Plist,
}
"""

if __name__ == "__main__":
    main()
