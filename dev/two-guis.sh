#!/usr/bin/env bash
# Runs several patchwork GUIs side by side, each with its own PATCHWORK_HOME,
# so they act as separate PCs and can sync profiles with each other.
#
# usage: dev/two-guis.sh [--fresh] [--no-build] [name...]
#
#   name...     the instances to start (default: a b); each keeps its state
#               in target/two-guis/<name>, which lasts between runs
#   --fresh     wipe the instances' homes first, for a clean start
#   --no-build  use the binaries from the last run as they are
#
# The binaries are copied to target/two-guis/bin first, so rebuilding while
# they run doesn't change them under the GUIs or their daemons. Each GUI's
# output goes to target/two-guis/<name>/gui.log. Ctrl-C (or closing every
# window) stops the GUIs and their daemons.
#
# Don't turn on "start at login" in these: the login service has one fixed
# name, so it would replace your real one. And deploying goes to the real
# game folders, which both instances find.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
base=$root/target/two-guis
bin=$base/bin

fresh=false
build=true
names=()
for arg in "$@"; do
    case $arg in
        --fresh) fresh=true ;;
        --no-build) build=false ;;
        -h | --help)
            sed -n '2,/^set -e/p' "$0" | sed '$d; s/^# \{0,1\}//'
            exit 0
            ;;
        -*)
            echo "unknown option: $arg" >&2
            exit 2
            ;;
        *) names+=("$arg") ;;
    esac
done
((${#names[@]})) || names=(a b)

if $build; then
    cargo build --manifest-path "$root/Cargo.toml" -p patchwork-gui -p patchwork-cli
    mkdir -p "$bin"
    for exe in patchwork-gui patchwork; do
        # replaced rather than written over, which a running daemon's
        # binary can't be
        cp "$root/target/debug/$exe" "$bin/.$exe.new"
        mv -f "$bin/.$exe.new" "$bin/$exe"
    done
elif [[ ! -x $bin/patchwork-gui ]]; then
    echo "nothing built yet: run without --no-build first" >&2
    exit 1
fi

# daemons left from an earlier run may be an older build
stop_daemons() {
    for name in "${names[@]}"; do
        [[ -d $base/$name ]] || continue
        PATCHWORK_HOME=$base/$name timeout 10 "$bin/patchwork" daemon stop \
            >/dev/null 2>&1 || true
    done
}
stop_daemons

if $fresh; then
    for name in "${names[@]}"; do
        rm -rf "${base:?}/$name"
    done
fi

pids=()
cleanup() {
    trap - EXIT INT TERM
    ((${#pids[@]})) && kill "${pids[@]}" 2>/dev/null || true
    wait 2>/dev/null || true
    stop_daemons
}
trap cleanup EXIT INT TERM

for name in "${names[@]}"; do
    home=$base/$name
    mkdir -p "$home"
    # started by path, so a daemon it starts runs this copy too
    PATCHWORK_HOME=$home "$bin/patchwork-gui" >"$home/gui.log" 2>&1 &
    pids+=($!)
    echo "$name: pid $!, home $home"
done
echo "for one's CLI: PATCHWORK_HOME=$base/<name> $bin/patchwork ..."
echo "Ctrl-C to stop them all"

wait
