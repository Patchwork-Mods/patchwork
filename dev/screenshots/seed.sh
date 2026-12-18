#!/usr/bin/env bash
# Makes the demo data the README's screenshots are taken from: two
# PATCHWORK_HOMEs, "a" (the one shown) and "b" (a friend it syncs with), in
# target/screenshots, so nothing of your own data shows up in them.
#
# usage: dev/screenshots/seed.sh [--no-build]
#
# Wipes and remakes both homes. Needs the network (it downloads the mods).
# The library shows a fixed set of games (GAMES below), not what's installed
# here: each gets an empty stand-in folder (target/screenshots/games/<id>)
# in place of the game, so the shots come out the same on any machine.
# shoot.py deploys Silksong's profile to its stand-in; real game folders are
# never touched. (shoot.py also hides the real Steam and launchers from the
# window, so it doesn't find more as it starts.)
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

# The library's "Installed": a spread of what patchwork mods, the ones the
# profiles below are for included.
GAMES=(
    lethal-company hollow-knight-silksong risk-of-rain-2 baldurs-gate-3
    skyrim-se fallout-4 valheim cult-of-the-lamb content-warning peak repo
    subnautica dyson-sphere-program celeste
)

echo "== games"
for game in "${GAMES[@]}"; do
    mkdir -p "$base/games/$game"
    a game set-path "$game" "$base/games/$game" >/dev/null
done
b game set-path lethal-company "$base/games/lethal-company" >/dev/null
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
# more profiles, for the game overview's shot
a profile new "hollow-knight-silksong/Co-op with SSMP"
add "hollow-knight-silksong/Co-op with SSMP" \
    thunderstore:SSMP-SSMP \
    thunderstore:silksong_modding-ModMenu \
    thunderstore:XiaohaiMod-ShowDamage_HealthBar
a profile new "hollow-knight-silksong/Enemy randomizer"
add "hollow-knight-silksong/Enemy randomizer" \
    thunderstore:cometcake575-SimpleEnemyRando \
    thunderstore:homothety-Benchwarp \
    thunderstore:x753-FreeCompass

echo "== Risk of Rain 2: Monsoon with friends"
a profile new "risk-of-rain-2/Monsoon with friends"
add "risk-of-rain-2/Monsoon with friends" \
    thunderstore:TeamMoonstorm-Starstorm2 \
    thunderstore:KingEnderBrine-ProperSave \
    thunderstore:DropPod-LookingGlass \
    thunderstore:EnforcerGang-Enforcer \
    thunderstore:Paladin_Alliance-PaladinMod \
    thunderstore:MagnusMagnuson-BiggerBazaar \
    thunderstore:AceOfShades-QuickRestart

echo "== downloading"
a profile list | sed -E 's/^[* ] //' | while read -r profile; do
    a lock -p "$profile" >/dev/null
done

echo "done: PATCHWORK_HOME=$base/a $bin ..."
