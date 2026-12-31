# Checks to run before pushing (`just check`) and before releasing
# (`just release-check`). The tools all come with the dev shell (flake.nix).
# Run `just` for the list.

set shell := ["bash", "-euo", "pipefail", "-c"]

# The workspace version, which a release's tag must match.
version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1`
msrv := `sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml | head -n1`

[doc("List the recipes")]
default:
    @just --list --unsorted

[doc("What CI checks on every pull request (check.yml), but the other platforms")]
check: fmt clippy test ui deny wasm

[doc("Formatting")]
fmt:
    cargo fmt --all --check

[doc("Lints, warnings included")]
clippy:
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo clippy -p patchwork-builtin --features wasm --all-targets --locked -- -D warnings

[doc("The tests")]
test:
    cargo test --workspace --locked
    cargo test -p patchwork-builtin --features wasm --lib --locked extensions

# A workspace of its own, for wasm32-wasip2 (patchwork-wasm's tests build it).
[doc("The WebAssembly extensions and their SDK (wasm/): formatting and lints")]
wasm:
    cargo fmt --manifest-path wasm/Cargo.toml --all --check
    cargo clippy --manifest-path wasm/Cargo.toml --target wasm32-wasip2 --all-targets --locked -- -D warnings

# There's no build step to catch a syntax error in the UI before it runs.
[doc("That the GUI's JavaScript modules parse")]
ui:
    status=0; for f in crates/patchwork-gui/ui/*.js; do node --check "$f" || status=1; done; exit $status

[doc("Dependencies' licenses, sources and advisories, as pull requests check them")]
deny:
    cargo deny --all-features --exclude patchwork-drg check

# Builds into target/msrv, so it doesn't churn the usual build.
[doc("Build with the oldest Rust we support (rust-version in Cargo.toml)")]
msrv:
    #!/usr/bin/env bash
    set -euo pipefail
    export CARGO_TARGET_DIR=target/msrv
    if command -v nix >/dev/null; then
        nix shell .#msrv-toolchain -c cargo check --workspace --all-targets --locked
    elif command -v rustup >/dev/null; then
        cargo +{{msrv}} check --workspace --all-targets --locked
    else
        echo "msrv: needs nix or rustup to get Rust {{msrv}}" >&2
        exit 1
    fi

# `check`, the MSRV, and the release-only steps below. `tag` is the release's
# tag, the workspace version by default.
[doc("Everything a release runs that can fail, short of building every platform")]
release-check tag=version: check msrv deny-release release-build licenses (release-plan tag)
    @echo "release-check: all passed for {{tag}}"

# Each frontend with its `release` features, which leave out DRG (check.yml
# with `releasing`).
[doc("The dependencies as releases ship them")]
deny-release:
    for frontend in cli gui; do \
        cargo deny --manifest-path "crates/patchwork-$frontend/Cargo.toml" \
            --no-default-features --features release check; \
    done

[doc("Lint the frontends with the features releases build them with")]
release-build:
    for frontend in cli gui; do \
        cargo clippy -p "patchwork-$frontend" --no-default-features --features release \
            --all-targets --locked -- -D warnings; \
    done

# Fails on a dependency whose license cargo-about can't work out, which
# cargo deny's clarifications don't cover: see packaging/about.toml.
[doc("Write the license notices releases ship (packaging/licenses.sh)")]
licenses:
    packaging/licenses.sh

# That `tag` matches the version, and that CHANGELOG.md has a section for it
# (the release notes and the update dialog).
[doc("dist's plan for the release")]
release-plan tag=version:
    #!/usr/bin/env bash
    set -euo pipefail
    # As release.yml's plan job runs it, but `check`, which has no side effects
    # (`dist plan` wants a v in the tag, which our tags don't have).
    plan=$(dist host --steps=check --tag={{tag}} --output-format=json)
    if [[ -z $(jq -r '.announcement_changelog // ""' <<< "$plan") ]]; then
        echo "release-plan: CHANGELOG.md has no '## {{tag}}' section" >&2
        exit 1
    fi
    echo "release-plan: dist plans {{tag}}: $(jq -r '[.releases[].app_name] | join(", ")' <<< "$plan")"
