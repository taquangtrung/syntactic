//! The languages Syntactic knows without being told: how to recognize each
//! one's files, its grammar's scope, and its comments, brackets, and quotes.

// ========================================================================
// Constants
// ========================================================================

/// Round, square, and curly brackets.
const BRACKETS: &[[&str; 2]] = &[["(", ")"], ["[", "]"], ["{", "}"]];

/// Round brackets alone, for Lisps.
const ROUND: &[[&str; 2]] = &[["(", ")"]];

/// C's block comment, which most languages after it kept.
const C_BLOCK: Option<[&str; 2]> = Some(["/*", "*/"]);

/// What leads a doc comment's lines in C's family (`/**`, then ` * `).
const STAR: Option<&str> = Some("*");

/// The XML and HTML comment.
const MARKUP_BLOCK: Option<[&str; 2]> = Some(["<!--", "-->"]);

/// What a language has when its entry does not say.
const EMPTY: Builtin = Builtin {
    aliases: &[],
    block_comment: None,
    brackets: BRACKETS,
    comment_leader: None,
    continued_comments: &[],
    extensions: &[],
    filenames: &[],
    paths: &[],
    fold_by_indentation: false,
    indent_after: &[],
    first_lines: &[],
    id: "",
    interpreters: &[],
    line_comment: None,
    outdent_words: &[],
    quotes: &["\"", "'"],
    scope: "",
    scope_suffix: None,
};

/// Every built-in language, by id.
pub(crate) const BUILTINS: &[Builtin] = &[
    Builtin {
        id: "bat",
        scope: "source.batchfile",
        aliases: &["batch", "batchfile", "cmd"],
        extensions: &["bat", "cmd"],
        line_comment: Some("@REM"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "bibtex",
        scope: "text.bibtex",
        aliases: &["bib"],
        extensions: &["bib"],
        line_comment: Some("%"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "c",
        scope: "source.c",
        extensions: &["c", "h"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "clojure",
        scope: "source.clojure",
        extensions: &["clj", "cljs", "cljc", "edn"],
        line_comment: Some(";"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "cmake",
        scope: "source.cmake",
        extensions: &["cmake"],
        filenames: &["CMakeLists.txt"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "coffeescript",
        scope: "source.coffee",
        indent_after: &["->", "=>"],
        fold_by_indentation: true,
        scope_suffix: Some("coffee"),
        aliases: &["coffee"],
        extensions: &["coffee", "cson"],
        interpreters: &["coffee"],
        line_comment: Some("#"),
        block_comment: Some(["###", "###"]),
        outdent_words: &["else"],
        ..EMPTY
    },
    Builtin {
        id: "common-lisp",
        scope: "source.commonlisp",
        filenames: &["dune", "dune-project", "dune-workspace"],
        aliases: &["lisp"],
        extensions: &["lisp", "lsp", "cl", "asd"],
        interpreters: &["sbcl", "clisp"],
        line_comment: Some(";"),
        block_comment: Some(["#|", "|#"]),
        brackets: ROUND,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "cpp",
        scope: "source.cpp",
        aliases: &["c++"],
        extensions: &[
            "cc", "cpp", "cxx", "c++", "hh", "hpp", "hxx", "h++", "ipp", "ino", "metal",
        ],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "crontab",
        scope: "text.crontab",
        extensions: &["crontab"],
        filenames: &["crontab"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "csharp",
        scope: "source.cs",
        aliases: &["c#", "cs"],
        extensions: &["cs", "csx"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        continued_comments: &["///"],
        ..EMPTY
    },
    Builtin {
        id: "css",
        scope: "source.css",
        extensions: &["css"],
        block_comment: C_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "cuda-cpp",
        scope: "source.cuda-cpp",
        aliases: &["cuda"],
        extensions: &["cu", "cuh"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "dart",
        scope: "source.dart",
        extensions: &["dart"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        continued_comments: &["///"],
        ..EMPTY
    },
    Builtin {
        id: "diff",
        scope: "source.diff",
        aliases: &["patch"],
        extensions: &["diff", "patch", "rej"],
        brackets: &[],
        quotes: &[],
        ..EMPTY
    },
    Builtin {
        id: "dockerfile",
        scope: "source.dockerfile",
        aliases: &["docker"],
        extensions: &["dockerfile", "containerfile"],
        filenames: &["Dockerfile", "Containerfile"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "dotenv",
        scope: "source.dotenv",
        extensions: &["env"],
        filenames: &[".env"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "elixir",
        scope: "source.elixir",
        indent_after: &["do", "->"],
        extensions: &["ex", "exs"],
        interpreters: &["elixir"],
        line_comment: Some("#"),
        outdent_words: &["else", "end"],
        ..EMPTY
    },
    Builtin {
        id: "emacs-lisp",
        scope: "source.emacs.lisp",
        scope_suffix: Some("emacs.lisp"),
        aliases: &["elisp"],
        extensions: &["el"],
        filenames: &[".emacs", "_emacs"],
        line_comment: Some(";"),
        brackets: &[["(", ")"], ["[", "]"]],
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "erlang",
        scope: "source.erlang",
        extensions: &["erl", "hrl", "escript"],
        filenames: &["rebar.config", "Emakefile"],
        interpreters: &["escript"],
        line_comment: Some("%"),
        ..EMPTY
    },
    Builtin {
        id: "fish",
        scope: "source.fish",
        extensions: &["fish"],
        interpreters: &["fish"],
        line_comment: Some("#"),
        outdent_words: &["else", "end"],
        ..EMPTY
    },
    Builtin {
        id: "fsharp",
        scope: "source.fsharp",
        indent_after: &["=", "->"],
        fold_by_indentation: true,
        aliases: &["f#"],
        extensions: &["fs", "fsi", "fsx"],
        line_comment: Some("//"),
        block_comment: Some(["(*", "*)"]),
        quotes: &["\""],
        continued_comments: &["///"],
        ..EMPTY
    },
    Builtin {
        id: "git-commit",
        scope: "text.git-commit",
        filenames: &["COMMIT_EDITMSG", "MERGE_MSG", "TAG_EDITMSG"],
        line_comment: Some("#"),
        quotes: &[],
        ..EMPTY
    },
    Builtin {
        id: "git-rebase",
        scope: "text.git-rebase",
        filenames: &["git-rebase-todo"],
        line_comment: Some("#"),
        quotes: &[],
        ..EMPTY
    },
    Builtin {
        id: "go",
        scope: "source.go",
        aliases: &["golang"],
        extensions: &["go"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\"", "'", "`"],
        ..EMPTY
    },
    Builtin {
        id: "graphql",
        scope: "source.graphql",
        aliases: &["gql"],
        extensions: &["graphql", "graphqls", "gql"],
        line_comment: Some("#"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "groovy",
        scope: "source.groovy",
        extensions: &["groovy", "gvy", "gradle"],
        filenames: &["Jenkinsfile"],
        interpreters: &["groovy"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "handlebars",
        scope: "text.html.handlebars",
        scope_suffix: Some("handlebars"),
        aliases: &["hbs"],
        extensions: &["handlebars", "hbs"],
        block_comment: Some(["{{!--", "--}}"]),
        brackets: &[["<!--", "-->"], ["{{", "}}"], ["{", "}"], ["(", ")"]],
        ..EMPTY
    },
    Builtin {
        id: "haskell",
        scope: "source.haskell",
        indent_after: &["where", "do", "of", "="],
        fold_by_indentation: true,
        extensions: &["hs", "lhs"],
        interpreters: &["runhaskell", "runghc"],
        line_comment: Some("--"),
        block_comment: Some(["{-", "-}"]),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "hlsl",
        scope: "source.hlsl",
        extensions: &["hlsl", "hlsli", "fx", "fxh"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "html",
        scope: "text.html.basic",
        scope_suffix: Some("html"),
        extensions: &["html", "htm", "xhtml", "shtml", "ejs", "liquid", "mustache"],
        first_lines: &["<!DOCTYPE html", "<html"],
        block_comment: MARKUP_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "html-eex",
        scope: "text.html.elixir",
        scope_suffix: Some("html.elixir"),
        extensions: &["eex", "heex", "leex"],
        block_comment: MARKUP_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "ignore",
        scope: "source.ignore",
        extensions: &["dockerignore", "ignore", "npmignore"],
        filenames: &[
            ".gitignore",
            ".dockerignore",
            ".eslintignore",
            ".npmignore",
            ".prettierignore",
            ".stylelintignore",
            ".vscodeignore",
            ".ignore",
            ".rgignore",
            ".fdignore",
        ],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "ini",
        scope: "source.ini",
        aliases: &["conf"],
        extensions: &[
            "ini",
            "cfg",
            "automount",
            "editorconfig",
            "link",
            "mount",
            "netdev",
            "network",
            "path",
            "scope",
            "service",
            "slice",
            "socket",
            "swap",
            "target",
            "timer",
        ],
        filenames: &[
            ".gitconfig",
            ".editorconfig",
            ".flake8",
            ".npmrc",
            ".pypirc",
        ],
        line_comment: Some(";"),
        ..EMPTY
    },
    Builtin {
        id: "java",
        scope: "source.java",
        extensions: &["java"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "javascript",
        scope: "source.js",
        aliases: &["js", "node"],
        extensions: &["js", "mjs", "cjs"],
        interpreters: &["node", "nodejs", "deno", "bun"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\"", "'", "`"],
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "javascriptreact",
        scope: "source.js.jsx",
        scope_suffix: Some("js.jsx"),
        aliases: &["jsx"],
        extensions: &["jsx"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\"", "'", "`"],
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "json",
        scope: "source.json",
        extensions: &["json", "json5", "webmanifest", "avsc", "geojson", "har"],
        filenames: &[
            ".babelrc",
            ".eslintrc",
            "composer.lock",
            ".prettierrc",
            "flake.lock",
        ],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "jsonc",
        scope: "source.json.comments",
        scope_suffix: Some("json.comments"),
        extensions: &["jsonc", "code-workspace"],
        filenames: &["tsconfig.json", "jsconfig.json", ".jshintrc", ".swcrc"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "jsonl",
        scope: "source.json.lines",
        scope_suffix: Some("json.lines"),
        extensions: &["jsonl", "ndjson"],
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "julia",
        scope: "source.julia",
        indent_after: &["do"],
        extensions: &["jl"],
        interpreters: &["julia"],
        line_comment: Some("#"),
        block_comment: Some(["#=", "=#"]),
        outdent_words: &["else", "elseif", "end", "catch", "finally"],
        ..EMPTY
    },
    Builtin {
        id: "kdl",
        scope: "source.kdl",
        extensions: &["kdl"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "kotlin",
        scope: "source.kotlin",
        extensions: &["kt", "kts"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "latex",
        scope: "text.tex.latex",
        aliases: &["tex"],
        extensions: &["tex", "ltx", "sty", "cls", "bbx", "cbx"],
        line_comment: Some("%"),
        quotes: &[],
        ..EMPTY
    },
    Builtin {
        id: "less",
        scope: "source.css.less",
        scope_suffix: Some("less"),
        extensions: &["less"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "log",
        scope: "text.log",
        extensions: &["log"],
        brackets: &[],
        quotes: &[],
        ..EMPTY
    },
    Builtin {
        id: "lua",
        scope: "source.lua",
        indent_after: &["then", "do", "else", "repeat"],
        extensions: &["lua"],
        interpreters: &["lua", "luajit"],
        line_comment: Some("--"),
        block_comment: Some(["--[[", "]]"]),
        outdent_words: &["else", "elseif", "end", "until"],
        ..EMPTY
    },
    Builtin {
        id: "makefile",
        scope: "source.makefile",
        aliases: &["make", "makefile-gmake"],
        extensions: &["mk", "mak"],
        filenames: &["Makefile", "GNUmakefile", "Justfile"],
        interpreters: &["make"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "markdown",
        scope: "text.html.markdown",
        scope_suffix: Some("markdown"),
        aliases: &["md", "gfm"],
        extensions: &["md", "markdown", "mdown", "mkd", "mkdn", "mdx"],
        block_comment: MARKUP_BLOCK,
        quotes: &["`"],
        ..EMPTY
    },
    Builtin {
        id: "nginx",
        scope: "source.nginx",
        extensions: &["nginx"],
        filenames: &["nginx.conf"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "nix",
        scope: "source.nix",
        extensions: &["nix"],
        line_comment: Some("#"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "objective-c",
        scope: "source.objc",
        aliases: &["objc"],
        extensions: &["m"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "objective-cpp",
        scope: "source.objcpp",
        aliases: &["objcpp", "objc++"],
        extensions: &["mm"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "ocaml",
        scope: "source.ocaml",
        indent_after: &["=", "->", "then", "else", "do"],
        aliases: &["tuareg", "caml"],
        extensions: &["ml", "mll", "mly"],
        interpreters: &["ocaml"],
        block_comment: Some(["(*", "*)"]),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "ocaml.interface",
        scope: "source.ocaml.interface",
        scope_suffix: Some("ocaml.interface"),
        extensions: &["mli"],
        block_comment: Some(["(*", "*)"]),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "perl",
        scope: "source.perl",
        extensions: &["pl", "pm", "t"],
        interpreters: &["perl"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "php",
        scope: "text.html.php",
        scope_suffix: Some("php"),
        extensions: &["php", "phtml"],
        interpreters: &["php"],
        first_lines: &["<?php"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "powershell",
        scope: "source.powershell",
        aliases: &["pwsh", "ps1"],
        extensions: &["ps1", "psm1", "psd1"],
        interpreters: &["pwsh", "powershell"],
        line_comment: Some("#"),
        block_comment: Some(["<#", "#>"]),
        ..EMPTY
    },
    Builtin {
        id: "protobuf",
        scope: "source.proto",
        aliases: &["proto"],
        extensions: &["proto"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "pug",
        scope: "text.pug",
        fold_by_indentation: true,
        aliases: &["jade"],
        extensions: &["pug", "jade"],
        line_comment: Some("//-"),
        ..EMPTY
    },
    Builtin {
        id: "python",
        scope: "source.python",
        indent_after: &[":"],
        fold_by_indentation: true,
        aliases: &["py"],
        extensions: &["py", "pyw", "pyi", "mojo", "star"],
        filenames: &[
            "SConstruct",
            "SConscript",
            "BUILD",
            "WORKSPACE",
            "WORKSPACE.bazel",
        ],
        interpreters: &["python", "pypy"],
        line_comment: Some("#"),
        outdent_words: &["else", "elif", "except", "finally"],
        ..EMPTY
    },
    Builtin {
        id: "r",
        scope: "source.r",
        extensions: &["r"],
        interpreters: &["rscript"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "raku",
        scope: "source.perl.6",
        scope_suffix: Some("perl.6"),
        aliases: &["perl6"],
        extensions: &["raku", "rakumod", "rakutest", "rakudoc", "p6", "pm6"],
        interpreters: &["raku", "perl6"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "razor",
        scope: "text.html.cshtml",
        extensions: &["cshtml", "razor"],
        block_comment: Some(["@*", "*@"]),
        ..EMPTY
    },
    Builtin {
        id: "restructuredtext",
        scope: "source.rst",
        fold_by_indentation: true,
        aliases: &["rst"],
        extensions: &["rst"],
        line_comment: Some(".."),
        quotes: &["`"],
        ..EMPTY
    },
    Builtin {
        id: "ruby",
        scope: "source.ruby",
        indent_after: &["do", "|"],
        aliases: &["rb"],
        extensions: &["rb", "rake", "gemspec", "ru"],
        filenames: &["Gemfile", "Rakefile", "Vagrantfile"],
        interpreters: &["ruby"],
        line_comment: Some("#"),
        block_comment: Some(["=begin", "=end"]),
        outdent_words: &["else", "elsif", "end", "ensure", "rescue"],
        ..EMPTY
    },
    Builtin {
        id: "rust",
        scope: "source.rust",
        aliases: &["rs"],
        extensions: &["rs"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        comment_leader: STAR,
        continued_comments: &["///", "//!"],
        ..EMPTY
    },
    Builtin {
        id: "sass",
        scope: "source.sass",
        extensions: &["sass"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        fold_by_indentation: true,
        ..EMPTY
    },
    Builtin {
        id: "scala",
        scope: "source.scala",
        extensions: &["scala", "sc", "mill"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "scheme",
        scope: "source.scheme",
        extensions: &["scm", "ss", "sld"],
        interpreters: &["guile", "racket"],
        line_comment: Some(";"),
        block_comment: Some(["#|", "|#"]),
        brackets: &[["(", ")"], ["[", "]"]],
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "scss",
        scope: "source.css.scss",
        scope_suffix: Some("scss"),
        extensions: &["scss"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "shaderlab",
        scope: "source.shaderlab",
        extensions: &["shader"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "shell",
        scope: "source.shell",
        indent_after: &["then", "do", "else"],
        aliases: &["sh", "bash", "zsh", "shellscript"],
        extensions: &["sh", "bash", "zsh", "ksh", "envrc"],
        filenames: &[
            ".bashrc",
            ".bash_profile",
            ".bash_aliases",
            ".profile",
            ".zshrc",
            ".zshenv",
            ".zprofile",
            "APKBUILD",
        ],
        interpreters: &["sh", "bash", "zsh", "dash", "ksh", "ash"],
        line_comment: Some("#"),
        quotes: &["\"", "'", "`"],
        outdent_words: &["else", "elif", "fi", "done", "esac"],
        ..EMPTY
    },
    Builtin {
        id: "sql",
        scope: "source.sql",
        extensions: &["sql"],
        line_comment: Some("--"),
        block_comment: C_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "ssh-config",
        scope: "source.ssh-config",
        filenames: &["ssh_config"],
        paths: &[".ssh/config"],
        line_comment: Some("#"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "sshd-config",
        scope: "source.sshd-config",
        filenames: &["sshd_config"],
        line_comment: Some("#"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "svelte",
        scope: "source.svelte",
        extensions: &["svelte"],
        block_comment: MARKUP_BLOCK,
        quotes: &["\"", "'", "`"],
        ..EMPTY
    },
    Builtin {
        id: "swift",
        scope: "source.swift",
        extensions: &["swift"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        comment_leader: STAR,
        continued_comments: &["///"],
        ..EMPTY
    },
    Builtin {
        id: "terraform",
        scope: "source.terraform",
        aliases: &["tf", "hcl"],
        extensions: &["tf", "tfvars", "hcl", "nomad"],
        line_comment: Some("#"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "toml",
        scope: "source.toml",
        extensions: &["toml"],
        filenames: &["Cargo.lock", "Pipfile", "uv.lock", "poetry.lock"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "tydal",
        scope: "source.tydal",
        extensions: &["tdl"],
        line_comment: Some("#"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "typescript",
        scope: "source.ts",
        aliases: &["ts"],
        extensions: &["ts", "mts", "cts"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\"", "'", "`"],
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "typescriptreact",
        scope: "source.tsx",
        aliases: &["tsx"],
        extensions: &["tsx"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\"", "'", "`"],
        comment_leader: STAR,
        ..EMPTY
    },
    Builtin {
        id: "vb",
        scope: "source.asp.vb.net",
        scope_suffix: Some("asp.vb.net"),
        aliases: &["visual-basic", "vbnet"],
        extensions: &["vb", "vbs", "bas"],
        line_comment: Some("'"),
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "vim",
        scope: "source.viml",
        scope_suffix: Some("viml"),
        aliases: &["viml", "vimscript"],
        extensions: &["vim"],
        filenames: &[".vimrc", "_vimrc", ".gvimrc"],
        line_comment: Some("\""),
        quotes: &["'"],
        ..EMPTY
    },
    Builtin {
        id: "vue",
        scope: "text.html.vue",
        extensions: &["vue"],
        block_comment: MARKUP_BLOCK,
        quotes: &["\"", "'", "`"],
        ..EMPTY
    },
    Builtin {
        id: "wat",
        scope: "text.wat",
        extensions: &["wat", "wast"],
        line_comment: Some(";;"),
        block_comment: Some(["(;", ";)"]),
        ..EMPTY
    },
    Builtin {
        id: "wit",
        scope: "source.wit",
        extensions: &["wit"],
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        quotes: &["\""],
        ..EMPTY
    },
    Builtin {
        id: "xml",
        scope: "text.xml",
        extensions: &[
            "xml",
            "xsd",
            "xsl",
            "xslt",
            "svg",
            "plist",
            "csproj",
            "tmlanguage",
            "atom",
            "fsproj",
            "gpx",
            "kml",
            "props",
            "resx",
            "storyboard",
            "targets",
            "vbproj",
            "wsdl",
        ],
        first_lines: &["<?xml"],
        block_comment: MARKUP_BLOCK,
        ..EMPTY
    },
    Builtin {
        id: "yaml",
        scope: "source.yaml",
        indent_after: &[":"],
        fold_by_indentation: true,
        aliases: &["yml"],
        extensions: &["yaml", "yml"],
        filenames: &[".clang-format", ".clangd", ".clang-tidy", "Procfile"],
        line_comment: Some("#"),
        ..EMPTY
    },
    Builtin {
        id: "zig",
        scope: "source.zig",
        extensions: &["zig", "zon"],
        line_comment: Some("//"),
        quotes: &["\""],
        continued_comments: &["///", "//!"],
        ..EMPTY
    },
];

// ========================================================================
// Data Structures
// ========================================================================

/// A built-in language as written, every list static.
pub(crate) struct Builtin {
    /// Other names it goes by, in modelines and lookups.
    pub aliases: &'static [&'static str],
    /// Its block comment's delimiters.
    pub block_comment: Option<[&'static str; 2]>,
    /// Its bracket pairs.
    pub brackets: &'static [[&'static str; 2]],
    /// What leads each line of its block comments opened with their
    /// opener and it, which Enter continues.
    pub comment_leader: Option<&'static str>,
    /// The line comments Enter continues, by what they start with.
    pub continued_comments: &'static [&'static str],
    /// The extensions of its files, lowercase, without the dot.
    pub extensions: &'static [&'static str],
    /// The names of its files that have no telling extension.
    pub filenames: &'static [&'static str],
    /// The endings of its files' paths, `/`-separated, where neither name
    /// nor extension tells it (`.ssh/config`).
    pub paths: &'static [&'static str],
    /// Whether its blocks are indented rather than bracketed.
    pub fold_by_indentation: bool,
    /// What code ending a line indents the next.
    pub indent_after: &'static [&'static str],
    /// What its files' first line starts with, ignoring ASCII case.
    pub first_lines: &'static [&'static str],
    /// Its id.
    pub id: &'static str,
    /// The interpreters a script's `#!` line runs it with.
    pub interpreters: &'static [&'static str],
    /// The token starting its line comments.
    pub line_comment: Option<&'static str>,
    /// The words that, starting a line, close the block it is in.
    pub outdent_words: &'static [&'static str],
    /// Its quotes, each closing itself.
    pub quotes: &'static [&'static str],
    /// Its TextMate grammar's scope.
    pub scope: &'static str,
    /// What its tokens' scopes end with, when not its scope's last part.
    pub scope_suffix: Option<&'static str>,
}
