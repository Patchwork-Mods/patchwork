#!/usr/bin/env bash
# Builds mintfixed's hook DLL for Deep Rock Galactic and stores it, gzipped,
# as crates/patchwork-drg/assets/hook/hook.dll.gz, with its SHA-256 beside
# it. The DLL is committed so that building Patchwork doesn't need a Windows
# cross-compiler.
#
#   crates/patchwork-drg/hook/build.sh [mintfixed checkout]
#
# Without a checkout it clones mintfixed at $MINTFIXED_REV. A checkout is
# built as it is, so check it out at $MINTFIXED_REV first unless you're
# trying out a newer hook. When updating MINTFIXED_REV, also copy its
# assets/integration over crates/patchwork-drg/assets/integration and
# compare its src/integrate/patches and Meta (mint_lib/src/mod_info.rs)
# with crates/patchwork-drg/src: the hook decodes the pak's `meta` with
# postcard, which isn't self-describing, so the two must match exactly.
#
# Needs Nix: it builds in the flake's `drg-hook` shell (stable Rust with the
# x86_64-pc-windows-gnu target, and mingw-w64).
set -euo pipefail

MINTFIXED_URL=https://github.com/Wasserkleber/mintfixed
MINTFIXED_REV=b8cc6046f835ef241f1a9c9de8fdd05dc7165ab7

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
out="$here/../assets/hook"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [[ $# -ge 1 ]]; then
    src=$(cd "$1" && pwd)
else
    src="$work/mintfixed"
    git clone --quiet "$MINTFIXED_URL" "$src"
    git -C "$src" checkout --quiet "$MINTFIXED_REV"
fi
echo "building the hook from $src at $(git -C "$src" rev-parse --short HEAD)"

# mintfixed's workspace turns on cargo's unstable `bindeps` for its app,
# which embeds the hook. Only the hook is built here, but cargo still reads
# the whole workspace, so RUSTC_BOOTSTRAP lets stable cargo accept it.
nix develop "$root#drg-hook" --command bash -c '
    set -euo pipefail
    cd "$1"
    RUSTC_BOOTSTRAP=1 CARGO_TARGET_DIR="$2/target" \
        cargo build --package hook --release --locked --target x86_64-pc-windows-gnu
    x86_64-w64-mingw32-strip -o "$2/hook.dll" "$2/target/x86_64-pc-windows-gnu/release/hook.dll"
' build-hook "$src" "$work"

mkdir -p "$out"
gzip -9 --no-name --stdout "$work/hook.dll" >"$out/hook.dll.gz"
(cd "$work" && sha256sum hook.dll) >"$out/hook.dll.sha256"
echo "wrote $out/hook.dll.gz ($(du -h "$out/hook.dll.gz" | cut -f1))"
cat "$out/hook.dll.sha256"
