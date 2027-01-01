#!/usr/bin/env bash
# Builds one of wasm/'s extensions for release and writes what publishing it
# needs. extension.yml runs it; it works locally too (in the dev shell).
#
#   extension-release.sh <crate> <owner/repo> <out dir>
#
# The crate needs a [package.metadata.patchwork] table (name, description,
# games). This writes <out dir>/<id>.wasm, the component, and
# <out dir>/<id>.toml, its registry listing, which points at
# https://github.com/<owner/repo>/releases/download/<tag>/<id>.wasm. It
# copies the listing to registry/extensions/ too, and prints the tag
# (ext-<id>-v<version>) on stdout.
#
# The listing's id, hosts and hash come from the built component, through
# `patchwork extension listing`: $PATCHWORK names the CLI to run it with,
# which has to have the wasm feature; without it, one is built.
set -euo pipefail
crate=$1 repo=$2 out=$3
root=$(cd "$(dirname "$0")/.." && pwd)

package=$(cargo metadata --manifest-path "$root/wasm/Cargo.toml" --no-deps --format-version 1 \
    | jq -c --arg c "$crate" '.packages[] | select(.name == $c)')
if [[ -z $package ]]; then
    echo "wasm/ has no crate $crate" >&2
    exit 1
fi
meta=$(jq -c '.metadata.patchwork // empty' <<< "$package")
if [[ -z $meta ]]; then
    echo "$crate has no [package.metadata.patchwork], so it isn't released" >&2
    exit 1
fi
version=$(jq -r .version <<< "$package")
name=$(jq -r '.name // empty' <<< "$meta")
description=$(jq -r '.description // ""' <<< "$meta")
if [[ -z $name ]]; then
    echo "$crate's [package.metadata.patchwork] has no name" >&2
    exit 1
fi
games=()
while IFS= read -r game; do
    [[ -n $game ]] && games+=(--game "$game")
done < <(jq -r '.games // [] | .[]' <<< "$meta")

cargo build --manifest-path "$root/wasm/Cargo.toml" --release --target wasm32-wasip2 \
    --locked -p "$crate" >&2
built="$root/wasm/target/wasm32-wasip2/release/$crate.wasm"

if [[ -z ${PATCHWORK:-} ]]; then
    cargo build --manifest-path "$root/Cargo.toml" --locked -p patchwork-cli \
        --no-default-features --features wasm >&2
    PATCHWORK="$root/target/debug/patchwork"
fi

# The component says its own id; the listing and the file are named by it.
# The crate's name has to match, so the tag is right before it's known.
id=$crate
tag="ext-$id-v$version"
mkdir -p "$out"
cp "$built" "$out/$id.wasm"
# A scratch home, so nothing of the user's is read or written.
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
PATCHWORK_HOME=$home "$PATCHWORK" extension listing "$out/$id.wasm" \
    --url "https://github.com/$repo/releases/download/$tag/$id.wasm" \
    --version "$version" --name "$name" --description "$description" \
    --homepage "https://github.com/$repo/tree/main/wasm/$crate" \
    "${games[@]}" > "$out/$id.toml"
said=$(sed -n 's/^id = "\(.*\)"$/\1/p' "$out/$id.toml")
if [[ $said != "$id" ]]; then
    echo "the component's id is $said, not the crate's name ($crate)" >&2
    exit 1
fi
mkdir -p "$root/registry/extensions"
{
    echo "# Written by packaging/extension-release.sh when $tag was released;"
    echo "# release a new version rather than editing this."
    cat "$out/$id.toml"
} > "$root/registry/extensions/$id.toml.new"
mv "$root/registry/extensions/$id.toml.new" "$root/registry/extensions/$id.toml"
echo "$tag"
