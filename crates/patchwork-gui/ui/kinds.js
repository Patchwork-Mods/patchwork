// The kinds of mod a game lists apart, each on a tab of its own, like
// Minecraft's Mods, Resource packs and Shader packs (the game's `tabs`; see
// GameDef::tabs in patchwork-core). Every kind tab shows #tab-mods with
// just its own mods. The first tab is "mods" in state.tab, as for games that
// list every mod together, and also has the mods of kinds without a tab of
// their own; the others are "kind:<id>". Adding (the Add tab's search, the
// Mods tab's search of sources, files added) is for the kind tab last
// shown, `state.kindTab`.

import { gameInfo, state } from "./state.js";
import { t } from "./i18n.js";

/** The first kind tab's key in state.tab. */
export const MODS_TAB = "mods";

const PREFIX = "kind:";

/**
 * The open game's kind tabs, in order, as `{ key, label, kind }`, where
 * `kind` is the kind's id (null for a game that lists every mod together).
 */
export function kindTabs() {
  const game = state.game && gameInfo(state.game);
  const byId = new Map((game?.kinds ?? []).map((k) => [k.id, k]));
  const ids = (game?.tabs ?? []).filter((id) => byId.has(id));
  if (!ids.length) return [{ key: MODS_TAB, label: t("kind-mods"), kind: null }];
  return ids.map((id, i) => ({ key: i ? PREFIX + id : MODS_TAB, label: byId.get(id).plural, kind: id }));
}

/** Whether `key` (a state.tab) is a kind tab. */
export const isKindTab = (key) => key === MODS_TAB || !!key?.startsWith(PREFIX);

/** The kind tab last shown, if the open game still has it, else the first. */
export function shownKindTab() {
  const tabs = kindTabs();
  return tabs.find((tab) => tab.key === state.kindTab) ?? tabs[0];
}

/**
 * How many mods a profile has on each kind tab, from its mods' counts by
 * kind (ProfileInfo::kinds, "" for none), as `{ n, single, plural }` in
 * lower case, in the tabs' order, leaving out tabs with none.
 */
export function tabCounts(kinds) {
  const tabs = kindTabs();
  const game = gameInfo(state.game);
  const byId = new Map((game?.kinds ?? []).map((k) => [k.id, k]));
  const counts = new Map(tabs.map((tab) => [tab.key, 0]));
  for (const [kind, n] of Object.entries(kinds ?? {})) {
    const key = tabs.find((tab, i) => i > 0 && tab.kind === kind)?.key ?? MODS_TAB;
    counts.set(key, counts.get(key) + n);
  }
  return tabs
    .filter((tab) => counts.get(tab.key) > 0)
    .map((tab) => {
      const def = tab.kind && byId.get(tab.kind);
      return {
        n: counts.get(tab.key),
        single: (def?.name ?? "Mod").toLowerCase(),
        plural: tab.label.toLowerCase(),
      };
    });
}

/** What sort of thing mod `m` is: what the profile says, else its source. */
export const kindOf = (m) => m.kind ?? m.sourceKind ?? null;

/** The key of the kind tab mod `m` is on, of `tabs`. */
export function tabOf(m, tabs = kindTabs()) {
  const kind = kindOf(m);
  return tabs.find((tab, i) => i > 0 && tab.kind === kind)?.key ?? MODS_TAB;
}

/** Those of `mods` on the kind tab last shown. */
export function modsOnTab(mods) {
  const tabs = kindTabs();
  if (tabs.length < 2) return mods;
  const key = shownKindTab().key;
  return mods.filter((m) => tabOf(m, tabs) === key);
}

/** The kinds searches look for, from the kind tab last shown: its own, or any. */
export function searchKinds() {
  const kind = shownKindTab().kind;
  return kind ? [kind] : [];
}

/**
 * The kind a mod added from a file is said to be: the kind tab's, unless
 * it's the first, which has any kind there's no other tab for.
 */
export function addedKind() {
  const tab = shownKindTab();
  return tab.key === MODS_TAB ? null : tab.kind;
}
