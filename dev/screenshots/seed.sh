#!/usr/bin/env bash
# Makes the demo data the README's screenshots are taken from: two
# PATCHWORK_HOMEs, "a" (the one shown) and "b" (a friend it syncs with), in
# target/screenshots, so nothing of your own data shows up in them.
#
# usage: dev/screenshots/seed.sh [--no-build]
#
# Wipes and remakes both homes. Needs the network (it downloads the mods).
# Games are found the usual way (`game detect`), so the library shows what's
# installed here. Silksong gets an empty stand-in folder in place of the game
# (target/screenshots/games/silksong), which shoot.py deploys to; real game
# folders are never deployed to.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
base=$root/target/screenshots
bin=$root/target/debug/patchwork

[[ ${1-} == --no-build ]] || cargo build --manifest-path "$root/Cargo.toml" -p patchwork-cli -p patchwork-gui

rm -rf "${base:?}/games"
for name in a b; do
    [[ -d $base/$name ]] && PATCHWORK_HOME=$base/$name timeout 10 "$bin" daemon stop >/dev/null 2>&1 || true
    rm -rf "${base:?}/$name"
    mkdir -p "$base/$name"
done

a() { PATCHWORK_HOME=$base/a "$bin" "$@"; }
b() { PATCHWORK_HOME=$base/b "$bin" "$@"; }
# add <profile> <mod>...: one at a time, as `add` takes one
add() {
    local profile=$1
    shift
    for mod in "$@"; do a add -p "$profile" "$mod"; done
}

echo "== games"
a game detect >/dev/null
b game detect >/dev/null
a sync me Alex
b sync me Sam

echo "== Minecraft: Fabulously Optimized"
a profile import https://modrinth.com/modpack/fabulously-optimized \
    --game minecraft --name "Fabulously Optimized"
a profile new "minecraft/Create with friends" --env version=1.21.1 --env loader=neoforge
add "minecraft/Create with friends" modrinth:create modrinth:jei modrinth:jade \
    modrinth:sophisticated-backpacks modrinth:farmers-delight
a profile new "minecraft/Vanilla+ survival" --env version=1.21.4 --env loader=fabric
add "minecraft/Vanilla+ survival" modrinth:sodium modrinth:lithium modrinth:iris \
    modrinth:xaeros-minimap modrinth:appleskin modrinth:mouse-tweaks modrinth:complementary-reimagined

echo "== Lethal Company: Friday night LC"
lc=(-p "lethal-company/Friday night LC")
a profile new "lethal-company/Friday night LC"
add "lethal-company/Friday night LC" \
    thunderstore:notnotnotswipez-MoreCompany \
    thunderstore:FlipMods-ReservedItemSlotCore \
    thunderstore:FlipMods-ReservedFlashlightSlot \
    thunderstore:FlipMods-ReservedWalkieSlot \
    thunderstore:FlipMods-TooManyEmotes \
    thunderstore:x753-More_Suits \
    thunderstore:sunnobunno-YippeeMod \
    thunderstore:x753-Mimics \
    thunderstore:malco-Lategame_Upgrades \
    thunderstore:AinaVT-LethalConfig
a folder add "${lc[@]}" "Inventory slots" \
    FlipMods-ReservedItemSlotCore FlipMods-ReservedFlashlightSlot FlipMods-ReservedWalkieSlot
a folder add "${lc[@]}" "Cosmetics" \
    x753-More_Suits FlipMods-TooManyEmotes sunnobunno-YippeeMod

# share it with b, so the Sync tab has someone in it
ticket_file=$base/ticket
PATCHWORK_HOME=$base/a "$bin" sync share "${lc[@]}" >"$ticket_file" 2>&1 &
share=$!
trap 'kill $share 2>/dev/null || true' EXIT
for _ in $(seq 60); do
    ticket=$(grep -oE '[a-z0-9]{100,}' "$ticket_file" | head -1 || true)
    [[ -n $ticket ]] && break
    sleep 1
done
[[ -n ${ticket-} ]] || { echo "no ticket from sync share:" >&2; cat "$ticket_file" >&2; exit 1; }
b sync join "$ticket"
kill $share 2>/dev/null || true
wait $share 2>/dev/null || true
a sync name "$(b sync id | grep -oE '[a-z0-9]{40,}' | head -1)" Sam
a folder optional "${lc[@]}" Cosmetics
a folder personal "${lc[@]}" AinaVT-LethalConfig

echo "== Hollow Knight: Silksong"
mkdir -p "$base/games/silksong"
a game set-path hollow-knight-silksong "$base/games/silksong"
a profile new "hollow-knight-silksong/Second playthrough"
add "hollow-knight-silksong/Second playthrough" \
    thunderstore:silksong_modding-ModMenu \
    thunderstore:XiaohaiMod-ShowDamage_HealthBar \
    thunderstore:Vitaxses-QoL \
    thunderstore:x753-FreeCompass \
    thunderstore:homothety-Benchwarp \
    thunderstore:Yoraiz0r-Completionist_Map \
    thunderstore:RatherChaotic-SilksongCustomizer \
    thunderstore:cometcake575-SimpleEnemyRando \
    thunderstore:SSMP-SSMP

echo "== downloading"
a profile list | sed -E 's/^[* ] //' | while read -r profile; do
    a lock -p "$profile" >/dev/null
done

echo "done: PATCHWORK_HOME=$base/a $bin ..."
