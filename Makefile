# Everyday tasks; CI runs the same targets.

.PHONY: all lint test doc msrv bench release-checks pre-publish publish

all: lint test doc

# Formatting and lints, warnings failing.
lint:
	cargo fmt --all --check
	cargo clippy -p syntactic -p syntactic-grammars -p syntactic-tests --all-features --all-targets -- -D warnings

# Every test, including bundled grammars, tree-sitter, and Unire, in release.
test:
	cargo test -p syntactic -p syntactic-grammars -p syntactic-tests --all-features --release

# The documentation, warnings failing.
doc:
	RUSTDOCFLAGS="-D warnings" cargo doc -p syntactic -p syntactic-grammars -p syntactic-tests --all-features --no-deps

# The oldest Rust the crates promise to build on, read from the workspace
# Cargo.toml.
MSRV := $(shell sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

# The published crates built on MSRV, so the `rust-version` promise stays
# true.
msrv:
	rustup toolchain install $(MSRV) --profile minimal
	cargo +$(MSRV) check -p syntactic -p syntactic-grammars --all-features --lib --locked

# The grammar benchmark against giallo and syntect.
bench:
	cargo run --release -p syntactic-bench

# The version being released, read from the workspace Cargo.toml.
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

# What both pre-publish and publish check first: a clean tree, a CHANGELOG
# section for VERSION, the crate READMEs and syntactic's syntactic-grammars
# dependency matching VERSION, no tag for it yet, then the lints, the tests,
# and the docs.
release-checks:
	@test -z "$$(git status --porcelain)" || \
		{ echo "release: commit or stash the changes first"; exit 1; }
	@grep -qxF '## $(VERSION)' CHANGELOG.md || \
		{ echo "release: add a '## $(VERSION)' section to CHANGELOG.md"; exit 1; }
	@grep -qxF 'syntactic = { version = "$(VERSION)", features = ["grammars"] }' crates/syntactic/README.md || \
		{ echo "release: set 'syntactic = { version = \"$(VERSION)\", features = [\"grammars\"] }' in crates/syntactic/README.md"; exit 1; }
	@grep -qxF 'syntactic = { version = "$(VERSION)", features = ["grammars"] }' crates/syntactic-grammars/README.md || \
		{ echo "release: set 'syntactic = { version = \"$(VERSION)\", features = [\"grammars\"] }' in crates/syntactic-grammars/README.md"; exit 1; }
	@grep -qF 'syntactic-grammars = { path = "../syntactic-grammars", version = "$(VERSION)"' crates/syntactic/Cargo.toml || \
		{ echo "release: set syntactic-grammars version = \"$(VERSION)\" in crates/syntactic/Cargo.toml"; exit 1; }
	@! git rev-parse -q --verify "refs/tags/v$(VERSION)" >/dev/null || \
		{ echo "release: tag v$(VERSION) exists; bump the version in Cargo.toml"; exit 1; }
	$(MAKE) all

# Everything a release must pass, without uploading: the release checks,
# the files each package holds, and a dry-run publish of syntactic-grammars
# (`syntactic` dry-run requires `syntactic-grammars` to be on crates.io first).
pre-publish: release-checks
	cargo package -p syntactic-grammars --list
	cargo publish -p syntactic-grammars --dry-run
	cargo package -p syntactic --list

# Uploads VERSION of syntactic-grammars then syntactic to crates.io once the release
# checks pass and you confirm, then tags the commit and pushes the tag. No
# dry run first: `cargo publish` packages and builds each crate before it
# uploads. A published version cannot be replaced, only yanked.
publish: release-checks
	@printf 'Publish syntactic-grammars and syntactic %s to crates.io and push tag v%s? [y/N] ' \
		"$(VERSION)" "$(VERSION)"; \
		read answer; \
		case "$$answer" in \
			[yY]|[yY][eE][sS]) ;; \
			*) echo "publish: cancelled"; exit 1 ;; \
		esac
	@cargo publish -p syntactic-grammars
	@cargo publish -p syntactic
	@git tag -a "v$(VERSION)" -m "syntactic $(VERSION)"
	@git push origin "v$(VERSION)"
