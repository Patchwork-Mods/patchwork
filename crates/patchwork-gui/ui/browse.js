// The Add mods tab: one box that searches every ticked source of the game
// at once as you type, merging what they find, or adds the mod from a link
// pasted into it (see addlink.js). The Mods tab's search box searches the
// same sources (see sourcesearch.js), and "See all" there opens its search
// here. It works without a profile, to look around first; adding a mod
// then asks for one (see askForProfile() in profilestart.js).
//
// Mods can be hidden from it, for good: some are hidden from the start
// (the registry's `hidden/<source>.toml`, like other mod managers), and the
// eye by the Filter menu shows them all again, to unhide one.

import { errorText, gameInfo, invoke, run, sourceName, state, status, windowFixes } from "./state.js";
import { $, chevronIcon, copyString, eyeIcon, eyeOffIcon, h, ms, nextFrame, openExternal } from "./dom.js";
import { onContext } from "./menu.js";
import { renderProfile } from "./profile.js";
import { cardMain, coverShape, renderModsSoon, versionLabel } from "./mods.js";
import { CHANNELS } from "./editmod.js";
import { refreshDetails } from "./details.js";
import { go } from "./nav.js";
import { listOf, listTab, openList } from "./list.js";
import { CONFIG_TAB, openConfig } from "./config.js";
import { profileChanged } from "./settingspage.js";
import { SYNC_TAB, showSyncTab } from "./sync.js";
import { MODS_TAB, isKindTab, kindTabs, searchKinds, shownKindTab } from "./kinds.js";
import { asLink } from "./addlink.js";
import { sourcesChanged } from "./sourcesearch.js";
import { askForProfile } from "./profilestart.js";
import { andList, lang, t } from "./i18n.js";
import { filterMenuLoading, renderFilterMenu, updateFilterMenu } from "./filtermenu.js";

/** The Add mods tab's key in state.tab. */
export const ADD_TAB = "add";

const box = $("#browse-search");
const form = $("#search");

/** The search waiting for the user to stop typing. */
let typing;

/** The sources the open game can be searched on. */
export const sources = () => (state.game && gameInfo(state.game)?.searchSources) || [];

/**
 * The sources the open game could be searched on once they're set up (an
 * API key given): searches leave them out, and the source picker offers to
 * set them up instead.
 */
const unreadySources = () => (state.game && gameInfo(state.game)?.unreadySources) || [];

/** Whether the Add mods tab has anything to offer without a profile. */
export const canBrowse = () => sources().length > 0 || unreadySources().length > 0;

/**
 * The orders `source` can sort its results in, in its own terms, as `{ id,
 * label, by, counts }`: `by` is what it orders by in terms every source
 * shares (like `downloads`), or null for an order only it has, and `counts`
 * what a `rating` sort counts.
 */
const sortsOf = (source) => (state.game && gameInfo(state.game)?.searchSorts?.[source]) || [];

/** `source`'s sort that orders by `by`, if it has one. */
const sortBy = (source, by) => sortsOf(source).find((sort) => sort.by === by);

// Sources can be unticked on the Add mods tab, to leave them out of
// searches; that's remembered for each game, on this computer only.

/** The sources unticked for the open game. */
let unticked = new Set();
/** The game `unticked` is for. */
let untickedGame = null;

const untickedKey = (game) => `pw-unticked-sources:${game}`;

function loadUnticked() {
  const game = state.game;
  if (game === untickedGame) return;
  untickedGame = game;
  unticked = new Set();
  try {
    const saved = JSON.parse(localStorage.getItem(untickedKey(game)) ?? "[]");
    if (Array.isArray(saved)) unticked = new Set(saved);
  } catch {
    // nothing saved, or storage is off: every source is ticked
  }
}

function saveUnticked() {
  try {
    localStorage.setItem(untickedKey(untickedGame), JSON.stringify([...unticked]));
  } catch {
    // only lasts until patchwork closes, then
  }
}

/** The sources searches go to: the ticked ones, or all if none are. */
export function ticked() {
  loadUnticked();
  const on = sources().filter((s) => !unticked.has(s));
  return on.length ? on : sources();
}

/** Names `list` of sources, like "Thunderstore, GitHub and mod.io". */
export function sourceNames(list) {
  return andList(list.map(sourceName));
}

/**
 * Opens a kind's tab ("mods" or another; see kinds.js), a list's tab (see
 * listTab), the Mod config tab, the Add mods tab or the Sync tab; kind tabs all share #tab-mods, and list tabs #tab-list. While a
 * profile's open, Add mods has no tab of its own: it's opened from a kind
 * tab, which stays picked.
 */
export function selectTab(key) {
  const kind = isKindTab(key);
  const list = listOf(key);
  const config = key === CONFIG_TAB;
  const add = key === ADD_TAB;
  const sync = key === SYNC_TAB && !!state.profile?.synced;
  const otherKind = kind && key !== state.kindTab;
  state.tab = key;
  if (kind) state.kindTab = key;
  const picked = add && state.profile ? shownKindTab().key : key;
  for (const tab of document.querySelectorAll("#tabs [role=tab]")) {
    tab.setAttribute("aria-selected", String(tab.dataset.tab === picked));
  }
  $("#tab-mods").hidden = !kind;
  $("#tab-list").hidden = !list;
  $("#tab-config").hidden = !config;
  $("#tab-browse").hidden = !add;
  $("#tab-sync").hidden = !sync;
  clearTimeout(typing);
  if (list) openList(list);
  if (config) openConfig();
  if (add) showSearch();
  if (sync) showSyncTab();
  if (otherKind && state.profile) {
    renderKindTab();
    renderModsSoon();
    // the search of sources under the mods is for the tab's kind
    sourcesChanged();
  }
}

// Add on a kind tab opens the search for that kind, and the arrow above
// the search goes back to the tab.
$("#mods-add").addEventListener("click", () => go(() => selectTab(ADD_TAB)));
$("#browse-back").addEventListener("click", () => go(() => selectTab(shownKindTab().key)));

// Escape goes back too, unless something else wants it: a menu or dialog
// open (looked for before their own handlers close them), a job to cancel
// (deploy.js), or text in the box (Escape clears that first).
let escapeTaken = false;
window.addEventListener(
  "keydown",
  (e) => {
    if (e.key !== "Escape") return;
    escapeTaken = !!document.querySelector("dialog[open], details.menu[open], .context-menu:not([hidden])");
  },
  true,
);
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
  const back = $("#browse-back");
  if (escapeTaken || $("#tab-browse").hidden || back.hidden || !back.offsetParent || state.job) return;
  if (e.target.matches?.("input, textarea, select, [contenteditable]") && e.target.value) return;
  e.preventDefault();
  back.click();
});

/** Says what the kind tab shown is for, where the Mods tab says "mods". */
function renderKindTab() {
  const kind = shownKindTab().label;
  $("#mod-search").placeholder = t("mods-search-kind", { kind });
  $("#mods-add").textContent = t("mods-add-kind", { kind });
  $("#browse-back").textContent = t("browse-back", { kind });
  $("#browse-back").title = t("browse-back-title", { kind });
}

/** The text to search for: what's in the box, unless it's a link. */
const boxText = () => (asLink(box.value) ? "" : box.value.trim());

/** Whether `found` is a search of what the tab would search for now. */
const current = (found) =>
  !!found &&
  found.text === boxText() &&
  found.sort === (form.elements.sort.value || null) &&
  found.sources.join() === ticked().join() &&
  found.kinds.join() === kindsNow().join();

/** The kinds a search looks for now: the kind tab's, with a profile open. */
const kindsNow = () => (state.profile ? searchKinds() : []);

/** Shows the Add mods tab's search, searching again if it's out of date. */
function showSearch() {
  const list = sources();
  form.hidden = !canBrowse();
  // with only sources to set up, the form shows just the offers to
  form.classList.toggle("only-set-up", !list.length);
  const kind = state.profile ? shownKindTab().label : t("kind-mods");
  box.placeholder = list.length ? t("mods-search-kind", { kind }) : t("browse-paste-link");
  renderSourcePicker();
  renderSorts();
  renderFilterCount();
  if (!list.length) return renderResults(null);
  // The search shown already is only brought up to date, as after adding
  // one of its mods, so the cards (and where it's scrolled to) stay.
  if (state.search && state.search === shownSearch) renderAddStates();
  else if (state.search) renderResults(state.search);
  // the tab opens on the sources' home pages, which is a search with no text
  if (!current(state.search) && !asLink(box.value)) searchNow();
}

/**
 * A toggle per source, when there's more than one to search, and a button
 * for each source that needs setting up before it can be.
 */
function renderSourcePicker() {
  const list = sources();
  const unready = unreadySources();
  const on = ticked();
  const picker = $("#source-picker");
  picker.hidden = list.length < 2 && !unready.length;
  picker.replaceChildren(
    ...list.map((s) =>
      h(
        "button",
        {
          type: "button",
          class: "source-toggle",
          "aria-pressed": String(on.includes(s)),
          title: t(
            on.includes(s) ? (on.length > 1 ? "browse-source-off" : "browse-source-only") : "browse-source-on",
            { source: sourceName(s) },
          ),
          onclick: () => toggleSource(s),
        },
        sourceName(s),
      ),
    ),
    ...unready.map((s) =>
      h(
        "button",
        {
          type: "button",
          class: "source-toggle source-set-up",
          title: t("browse-source-set-up-title", { source: sourceName(s) }),
          onclick: () => setUpSource(s),
        },
        t("browse-source-set-up", { source: sourceName(s) }),
      ),
    ),
  );
}

/**
 * Opens Settings at `source`'s fields, as a blocker's Open Settings does.
 * Saving them there brings the source into searches (see
 * pw-sources-changed below).
 */
async function setUpSource(source) {
  try {
    await windowFixes.sourceSettings({ source, name: sourceName(source) });
  } catch (err) {
    status(errorText(err), true);
  }
}

// A source's settings changing (an API key given or taken away, say) can
// make it ready to search, or not: the game's sources are brought up to
// date, and the search with them.
window.addEventListener("pw-sources-changed", async () => {
  try {
    state.overview = await invoke("overview");
  } catch {
    return;
  }
  if (!state.game) return;
  renderTabs();
  if (state.tab === ADD_TAB) showSearch();
  if (state.profile) sourcesChanged();
});

/** Ticks or unticks `source`, and searches again; the last one stays ticked. */
function toggleSource(source) {
  const on = ticked();
  if (on.includes(source)) {
    if (on.length < 2) return;
    unticked.add(source);
  } else {
    unticked.delete(source);
  }
  saveUnticked();
  renderSourcePicker();
  renderSorts();
  renderFilterCount();
  sourcesChanged();
  if (!asLink(box.value)) searchNow();
}

// The Sort menu: one item per order, the one in use ticked and named in the
// button. What's picked is kept in the form's hidden `sort` field, which a
// search reads.

const sortMenu = $("#browse-sort");
const sortItems = () => sortMenu.querySelectorAll("[data-sort]");

/** Offers only the orders some ticked source can sort by. */
function renderSorts() {
  const on = ticked();
  for (const item of sortItems()) {
    item.hidden = !!item.dataset.sort && !on.some((s) => sortBy(s, item.dataset.sort));
  }
  const picked = [...sortItems()].find((item) => item.dataset.sort === form.elements.sort.value);
  if (!picked || picked.hidden) setSort("");
}

/** Picks the order `sort` ("" for the sources' own), without searching. */
function setSort(sort) {
  form.elements.sort.value = sort;
  for (const item of sortItems()) item.setAttribute("aria-checked", String(item.dataset.sort === sort));
  const picked = [...sortItems()].find((item) => item.dataset.sort === sort);
  sortMenu.querySelector("summary").textContent = sort
    ? t("browse-sort-summary", { sort: picked.querySelector("span").textContent })
    : t("browse-sort");
}

for (const item of sortItems()) {
  item.addEventListener("click", () => {
    sortMenu.open = false;
    if (item.dataset.sort === form.elements.sort.value) return;
    setSort(item.dataset.sort);
    searchNow();
  });
}

/**
 * Replaces the tabs, staying on the open one if it's still there: one for
 * each kind of mod the game lists apart (or just Mods), one for each of the
 * game's ordered lists, Config if the game has config files, Sync if the
 * profile's synced, then the profile's Settings. With no profile, it's Mods, then Add mods if there are
 * sources to look through.
 */
export function renderTabs() {
  const p = state.profile;
  const kinds = p ? kindTabs() : [{ key: MODS_TAB, label: t("kind-mods") }];
  const lists = p?.lists ?? [];
  const config = !!p?.hasConfig;
  const add = !!p || canBrowse();
  const tab = (key, label) =>
    h("button", { role: "tab", "data-tab": key, onclick: () => go(() => selectTab(key)) }, label);
  $("#tabs").replaceChildren(
    ...kinds.map((k) => tab(k.key, k.label)),
    ...lists.map((l) => tab(listTab(l.id), l.title)),
    ...(config ? [tab(CONFIG_TAB, t("tab-config"))] : []),
    ...(!p && add ? [tab(ADD_TAB, t("tab-add"))] : []),
    ...(p?.synced ? [tab(SYNC_TAB, t("tab-sync"))] : []),
  );
  $("#browse-back").hidden = !p;
  if (!kinds.some((k) => k.key === state.kindTab)) state.kindTab = MODS_TAB;
  if (p) renderKindTab();
  const open = listOf(state.tab);
  const still = isKindTab(state.tab)
    ? kinds.some((k) => k.key === state.tab)
    : open
      ? lists.some((l) => l.id === open)
      : state.tab === CONFIG_TAB
        ? config
        : state.tab === SYNC_TAB
          ? !!p?.synced
          : state.tab === ADD_TAB && add;
  selectTab(still ? state.tab : MODS_TAB);
  profileChanged();
}

// A search of several sources: `{ text, sort, sources, parts, items }`,
// where `parts` has each source's own search by id, as `{ query, items,
// total, hasMore, sort, counts, taken }` or `{ error }` if it failed, where
// `sort` is what the source ordered by in shared terms (see sortsOf), and `items`
// is what's been shown of them, merged. `taken` counts the source's items
// merged so far.

/** Which field of a mod each sort orders by, highest first. */
const SORT_KEYS = {
  downloads: (item) => item.downloads ?? -1,
  rating: (item) => item.rating ?? -1,
  updated: (item) => (item.updated ? Date.parse(item.updated) : -1),
};

/**
 * Takes the items of `found`'s sources that haven't been merged yet,
 * merging them: by the sort's field, when every source sorted by it,
 * otherwise taking turns, so each source's best matches come first.
 */
function merge(found) {
  const parts = found.sources.map((s) => found.parts[s]).filter((part) => part && !part.error);
  const lists = parts.map((part) => {
    const fresh = part.items.slice(part.taken);
    part.taken = part.items.length;
    return fresh;
  });
  const by = SORT_KEYS[found.sort];
  // ratings only compare when they count the same thing
  const same = (part) => part.sort === found.sort && part.counts === parts[0].counts;
  if (by && parts.every(same)) {
    // a stable sort keeps each source's own order between ties
    return lists.flat().sort((a, b) => by(b) - by(a));
  }
  const merged = [];
  for (let i = 0; lists.some((l) => i < l.length); i++) {
    for (const l of lists) if (i < l.length) merged.push(l[i]);
  }
  return merged;
}

const hasMore = (found) => found.sources.some((s) => found.parts[s]?.hasMore);

/** How many mods match across every source, if they all say. */
function totalOf(found) {
  const parts = found.sources.map((s) => found.parts[s]).filter((part) => !part.error);
  return parts.every((part) => part.total != null)
    ? parts.reduce((n, part) => n + part.total, 0)
    : null;
}

/** Sources `found` couldn't search, as `[source, error]`. */
export const failures = (found) =>
  found.sources.filter((s) => found.parts[s]?.error).map((s) => [s, found.parts[s].error]);

/** Searches one source, for searchAll(). */
async function searchPart(source, text, sort, kinds) {
  try {
    const filter = await filterOf(source);
    const query = {
      game: state.game,
      source,
      text,
      // one that can't sort this way sticks to its own order; core finds the
      // source's own sort for what to order by
      sort: sort && sortBy(source, sort) ? sort : null,
      categories: filter.only,
      excludedCategories: filter.hide,
      kinds,
      page: 0,
      // with a profile open, only mods that run on its version and loader
      profile: state.profile?.id ?? null,
    };
    const page = await invoke("search", { query });
    const used = sortsOf(source).find((s) => s.id === page.sort);
    return {
      query,
      items: markHidden(page),
      total: page.total,
      hasMore: page.has_more,
      sort: used?.by ?? null,
      counts: used?.counts ?? null,
      taken: 0,
    };
  } catch (e) {
    return { error: String(e), items: [], hasMore: false, taken: 0 };
  }
}

/**
 * Searches every one of `list` of sources at once for `text`, for the kind
 * of mod the kind tab shown is for (see kinds.js), returning what they
 * found (see above), or null if another game was opened meanwhile. A
 * source that fails doesn't stop the others.
 */
export async function searchAll(list, text, sort = null) {
  const game = state.game;
  const kinds = kindsNow();
  const results = await Promise.all(list.map((s) => searchPart(s, text, sort, kinds)));
  if (state.game !== game) return null;
  const found = { text, sort, kinds, sources: list, parts: {}, items: [], loading: false };
  list.forEach((s, i) => (found.parts[s] = results[i]));
  found.items = merge(found);
  return found;
}

/** Opens the Add mods tab showing `found` (from searchAll()), to see more of it. */
export function openSearch(found) {
  box.value = found.text;
  setSort(found.sort ?? "");
  state.search = found;
  // what was in the box before, like a link's files, is forgotten
  box.dispatchEvent(new Event("input"));
  return go(() => selectTab(ADD_TAB));
}

// A fix offering to search for a mod (one a mod needs that couldn't be
// found by its id, say): opens the Add mods tab with what it found.
// It's done once the search is showing: the user picks from it.
windowFixes.searchMods = async (fix, id) => {
  if (state.profile?.id !== id) return false;
  status(fix.doing);
  const found = await searchAll(ticked(), fix.text);
  if (found && state.profile?.id === id) await openSearch(found);
  return { done: null };
};

/** Counts the tab's searches, so an older one finishing late is ignored. */
let searchSeq = 0;

/**
 * Starts a new search of what's in the box, replacing the results. Gives
 * the search, or null if it was overtaken or didn't run.
 */
async function search() {
  const list = ticked();
  if (!state.game || !list.length) return null;
  const seq = ++searchSeq;
  const sort = form.elements.sort.value || null;
  status(t("browse-searching", { sources: sourceNames(list) }));
  const started = performance.now();
  const found = await searchAll(list, boxText(), sort);
  const fetched = performance.now();
  if (!found || seq !== searchSeq) return null;
  state.search = found;
  if (state.tab === ADD_TAB) renderResults(found);
  await nextFrame();
  const failed = failures(found);
  if (failed.length === list.length) {
    status(t("browse-search-failed", { sources: sourceNames(list), error: failed[0][1] }), true);
    return found;
  }
  const total = totalOf(found);
  status(
    t("browse-searched", {
      count: total ?? found.items.length,
      fetched: ms(fetched - started),
      rendered: ms(performance.now() - fetched),
    }),
  );
  return found;
}

/** Adds the next page of each source that has more to the bottom. */
async function loadMore() {
  const found = state.search;
  if (!found || found.loading || !hasMore(found)) return;
  found.loading = true;
  status(t("browse-loading-more"));
  try {
    await Promise.all(
      found.sources.map(async (s) => {
        const part = found.parts[s];
        if (!part?.hasMore) return;
        const query = { ...part.query, page: part.query.page + 1 };
        try {
          const page = await invoke("search", { query });
          // Mods can shift between pages while scrolling, so skip ones already had.
          const had = new Set(part.items.map(key));
          part.items.push(...markHidden(page).filter((item) => !had.has(key(item))));
          part.query = query;
          part.total = page.total;
          part.hasMore = page.has_more;
        } catch {
          // what it found so far stays; it just stops there
          part.hasMore = false;
        }
      }),
    );
  } finally {
    found.loading = false;
  }
  if (state.search !== found) return;
  const items = merge(found);
  found.items.push(...items);
  if (state.tab === ADD_TAB) {
    const added = addedMods();
    const labelled = found.sources.length > 1;
    const shown = items.filter(shows);
    $("#results").append(...shown.map((item) => resultCard(item, added, { labelled })));
    if (shown.length) $("#results > .empty")?.remove();
    renderHiddenToggle();
    showMore(found);
  }
  status(t("browse-showing", { count: totalOf(found) ?? found.items.length, shown: found.items.length }));
}

/** The search whose results #results shows. */
let shownSearch = null;

/** Shows a search's results, or nothing without one. */
function renderResults(found) {
  const errors = $("#search-errors");
  const fresh = found !== shownSearch;
  shownSearch = found;
  if (!found) {
    $("#results").replaceChildren();
    $("#more").hidden = true;
    errors.hidden = true;
    return;
  }
  const added = addedMods();
  // with several sources, each card says which it's from
  const labelled = found.sources.length > 1;
  const shown = found.items.filter(shows);
  $("#results").dataset.covers = coverShape(found.sources);
  $("#results").replaceChildren(...shown.map((item) => resultCard(item, added, { labelled })));
  if (!shown.length) {
    $("#results").append(h("p", { class: "empty" }, t(found.items.length ? "browse-all-hidden" : "browse-none-found")));
  }
  renderHiddenToggle();
  const failed = failures(found);
  errors.hidden = !failed.length;
  errors.replaceChildren(
    ...failed.flatMap(([s, err], i) => [
      i ? h("br") : null,
      t("browse-search-failed", { sources: sourceName(s), error: err }),
    ]),
  );
  // a new search starts at the top; the same one redrawn stays where it was
  if (fresh) $("#browse-scroll").scrollTop = 0;
  showMore(found);
}

const key = (item) => `${item.source}:${item.id}`;
export const addedMods = () => new Set((state.profile?.mods ?? []).map(key));

/**
 * Whether one of the files of search result `item` is in `added`, like
 * `nexus:17230/Engine Fixes - SKSE64 Preloader` for `nexus:17230`: ids that
 * pick one of a mod's files have it after a slash.
 */
const fileAdded = (item, added) => [...added].some((k) => k.startsWith(`${key(item)}/`));

/**
 * The open profile's dependency that search result `item` is, if it's only
 * there because other mods need it (not one another mod stands in for).
 */
const dependencyOf = (item) =>
  (state.profile?.dependencies ?? []).find((d) => d.key === key(item) && !d.inProfile && !d.replacedBy);

/** Search results by their cards, so the cards can be brought up to date. */
const cardItems = new WeakMap();

/**
 * A search result, with a button to add it unless it's in `added` (see
 * addedMods()), and one to pick how to add it (a version, say) first. A
 * dependency the profile already has says so, and adds it to the list.
 * With `labelled`, it says which source it's from, for results from
 * several.
 */
export function resultCard(item, added, { labelled = false } = {}) {
  const card = h(
    "li",
    { class: item.hidden ? "result hidden-mod" : "result", "data-key": key(item), tabindex: "-1" },
    cardMain(item),
    labelled && h("span", { class: "result-source" }, sourceName(item.source)),
    h(
      "button",
      {
        type: "button",
        class: "hide-toggle",
        title: t(item.hidden ? "browse-unhide-title" : "browse-hide-title"),
        "aria-label": t(item.hidden ? "browse-unhide-label" : "browse-hide-label", { mod: item.name }),
        onclick: () => setHidden(item, card, !item.hidden),
      },
      item.hidden ? eyeIcon() : eyeOffIcon(),
    ),
    h("small", { class: "result-note muted", hidden: true }),
    h(
      "div",
      { class: "result-actions" },
      h("button", { type: "button", class: "add", onclick: () => addResult(item, card) }),
      h(
        "button",
        {
          type: "button",
          class: "add-options",
          "aria-expanded": "false",
          title: t("browse-options-title"),
          "aria-label": t("browse-options-label", { mod: item.name }),
          onclick: () => toggleOptions(item, card),
        },
        chevronIcon(),
      ),
    ),
  );
  cardItems.set(card, item);
  renderAddState(card, item, added);
  onContext(card, () => {
    const add = card.querySelector("button.add");
    const options = card.querySelector("button.add-options");
    return [
      { label: add.textContent, disabled: add.disabled || add.hidden, run: () => add.click() },
      !options.hidden && {
        label: t(card.querySelector(".result-options") ? "browse-options-hide" : "browse-options-show"),
        run: () => options.click(),
      },
      {
        label: t(item.hidden ? "browse-unhide" : "browse-hide"),
        run: () => setHidden(item, card, !item.hidden),
      },
      "-",
      item.url && {
        label: t("browse-view-on", { source: sourceName(item.source) }),
        title: item.url,
        run: () => openExternal(item.url),
      },
      item.author_url && {
        label: t("browse-author-page"),
        title: item.author_url,
        run: () => openExternal(item.author_url),
      },
      item.url && { label: t("browse-copy-link"), run: () => copyString(item.url, t("browse-copied-link")) },
    ];
  });
  return card;
}

/**
 * Sets `card`'s Add button and note from whether its mod is in the profile:
 * Added, already there as a dependency (Add to list), or not yet.
 */
function renderAddState(card, item, added = addedMods()) {
  const add = card.querySelector("button.add");
  const options = card.querySelector("button.add-options");
  const note = card.querySelector(".result-note");
  const isAdded = added.has(key(item));
  const dep = !isAdded && dependencyOf(item);
  card.classList.toggle("is-added", isAdded);
  card.classList.toggle("is-dependency", !!dep);
  add.disabled = isAdded;
  add.textContent = t(isAdded ? "browse-added" : dep ? "browse-add-to-list" : "browse-add");
  add.title = dep
    ? t("browse-add-to-list-title")
    : !isAdded && fileAdded(item, added)
      ? t("browse-add-another")
      : "";
  options.hidden = isAdded;
  note.hidden = !dep;
  note.textContent = dep
    ? t("browse-dependency", {
        version: dep.version || "none",
        count: dep.neededBy.length,
      })
    : "";
  note.title = dep && dep.neededBy.length
    ? t("browse-dependency-title", { mods: andList(dep.neededBy) })
    : "";
  if (isAdded) closeOptions(card);
}

/**
 * Brings the shown cards' Add buttons up to date with the profile, as after
 * adding a mod, without drawing them again: that would lose the scroll and
 * any card that's part way through adding.
 */
function renderAddStates() {
  const added = addedMods();
  for (const card of $("#results").children) {
    const item = cardItems.get(card);
    if (item && !adding.has(card) && !card.querySelector(".result-files")) renderAddState(card, item, added);
  }
}

/**
 * The cards whose Add is under way, or waiting for another mod's to finish
 * (see undo.js): adding another mod redraws the rest, which mustn't turn
 * their buttons back on.
 */
const adding = new WeakSet();

/** Makes sure there's a profile to add to, asking for one in `card`; says whether there is. */
async function haveProfile(card) {
  if (state.profile) return true;
  return !!(await askForProfile(card));
}

/** Adds mod `modId` of search result `item`, with `options`; returns whether it was. */
async function addFile(item, modId, { version = null, enabled = true, channel = null } = {}) {
  const p = state.profile;
  status(t("browse-adding", { mod: item.name }));
  const added = await run("add_mod", { id: p.id, source: item.source, modId, version, enabled, channel }).catch(
    () => null,
  );
  if (!added) return false;
  status(t(enabled ? "browse-added-mod" : "browse-added-off", { mod: added.name }));
  if (state.profile?.id === p.id) {
    state.profile = added.profile;
    renderProfile();
    refreshDetails();
  }
  return true;
}

/**
 * The card's Add button: adds the mod as the options under it say, if
 * they're open. Otherwise it adds the latest version, or when the mod has
 * several files to choose between (a Nexus mod with a plugin and a
 * preloader, say) lists them in the card, where each can be added in turn.
 */
async function addResult(item, card) {
  adding.add(card);
  try {
    await addTo(item, card);
  } finally {
    adding.delete(card);
  }
}

async function addTo(item, card) {
  const button = card.querySelector("button.add");
  button.disabled = true;
  if (!state.profile) {
    if (!(await haveProfile(card))) {
      button.disabled = false;
      return;
    }
    // Opening the new profile may have redrawn the results, so carry on in the new card.
    const fresh = $("#results").querySelector(`[data-key="${CSS.escape(key(item))}"]`);
    if (fresh && fresh !== card) return fresh.querySelector("button.add").click();
  }
  const panel = card.querySelector(".result-options");
  if (panel) {
    const done = await addFile(item, panel.fileId(), panel.picked());
    if (done) renderAddState(card, item);
    else button.disabled = false;
    return;
  }
  status(t("browse-looking-up", { mod: item.name }));
  const choices = await fileChoices(item);
  if (!choices) {
    button.disabled = false;
    return;
  }
  if (choices.length < 2) {
    if (await addFile(item, choices[0]?.id ?? item.id)) renderAddState(card, item);
    else button.disabled = false;
    return;
  }
  status(t("browse-pick-files"));
  const added = addedMods();
  const files = h(
    "div",
    { class: "result-files stack" },
    h("small", { class: "muted" }, t("browse-which-files")),
    ...choices.map((c) => {
      const isAdded = added.has(`${item.source}:${c.id}`);
      return h(
        "button",
        {
          type: "button",
          disabled: isAdded,
          title: c.description ?? null,
          onclick: async (e) => {
            const b = e.currentTarget;
            b.disabled = true;
            if (await addFile(item, c.id)) b.classList.add("added");
            else b.disabled = false;
          },
        },
        c.name,
      );
    }),
  );
  files.querySelectorAll("button:disabled").forEach((b) => b.classList.add("added"));
  card.querySelector(".result-actions").replaceWith(files);
  files.querySelector("button:enabled")?.focus();
}

/** The files `item` could be added as (see file_choices), or null if that failed. */
const fileChoices = (item) =>
  run("file_choices", { id: state.profile.id, source: item.source, modId: item.id }).catch(() => null);

function closeOptions(card) {
  card.querySelector(".result-options")?.remove();
  card.querySelector("button.add-options")?.setAttribute("aria-expanded", "false");
}

/**
 * Opens or closes the options for adding `item`, above its card's Add
 * button: which file, for a mod with several; which version, for sources
 * that list them, and the update channel it then follows; and whether it's
 * turned on once it's added.
 */
async function toggleOptions(item, card) {
  const toggle = card.querySelector("button.add-options");
  if (card.querySelector(".result-options")) return closeOptions(card);
  if (!state.profile) {
    if (!(await haveProfile(card))) return;
    // Opening the new profile may have redrawn the results, so carry on in the new card.
    const fresh = $("#results").querySelector(`[data-key="${CSS.escape(key(item))}"]`);
    if (fresh && fresh !== card) return fresh.querySelector("button.add-options").click();
  }
  toggle.setAttribute("aria-expanded", "true");
  const panel = h("div", { class: "result-options stack" }, h("small", { class: "muted" }, t("browse-loading")));
  card.querySelector(".result-actions").before(panel);
  const choices = await fileChoices(item);
  if (!panel.isConnected) return;
  if (!choices) return closeOptions(card);

  const added = addedMods();
  const field = (label, control) => h("label", { class: "field" }, h("span", {}, label), control);
  const files = choices.length > 1
    ? h(
        "select",
        { name: "file" },
        choices.map((c) =>
          h(
            "option",
            { value: c.id, title: c.description ?? null, disabled: added.has(`${item.source}:${c.id}`) },
            added.has(`${item.source}:${c.id}`) ? t("browse-file-added", { file: c.name }) : c.name,
          ),
        ),
      )
    : null;
  if (files) files.value = choices.find((c) => !added.has(`${item.source}:${c.id}`))?.id ?? choices[0].id;
  const version = h("select", { name: "version" }, h("option", { value: "" }, t("browse-loading-versions")));
  const versionField = field(t("browse-version"), version);
  const profileChannel = state.profile.channel ?? "release";
  const named = (id) => CHANNELS.find((c) => c.id === id)?.name ?? id;
  const channel = h(
    "select",
    { name: "channel", title: t("browse-channel-title") },
    h("option", { value: "" }, t("browse-channel-profile", { channel: named(profileChannel) })),
    CHANNELS.map((c) => h("option", { value: c.id }, c.name)),
  );
  const channelField = field(t("browse-updates"), channel);
  const enabled = h("input", { type: "checkbox", name: "enabled", checked: true });

  panel.fileId = () => files?.value ?? choices[0]?.id ?? item.id;
  panel.picked = () => ({
    version: version.value || null,
    channel: channelField.hidden ? null : channel.value || null,
    enabled: enabled.checked,
  });

  /** Lists the versions of the file picked, once they're in. */
  let asked = 0;
  const loadVersions = async () => {
    const seq = ++asked;
    version.disabled = true;
    version.replaceChildren(h("option", { value: "" }, t("browse-loading-versions")));
    const versions = await run("mod_versions", {
      id: state.profile.id,
      source: item.source,
      modId: panel.fileId(),
    }).catch(() => null);
    if (seq !== asked || !panel.isConnected) return;
    // a source that doesn't list versions only has the latest
    versionField.hidden = channelField.hidden = versions === null || !versions?.length;
    version.disabled = false;
    version.replaceChildren(
      h("option", { value: "" }, versions?.length ? t("browse-latest-version", { version: versionLabel(versions[0]) }) : t("browse-latest")),
      ...(versions ?? []).map((v) => h("option", { value: v.number, title: v.short ? v.number : null }, versionLabel(v))),
    );
  };
  files?.addEventListener("change", loadVersions);
  // a pinned version doesn't update, so the channel only matters for Latest
  version.addEventListener("change", () => (channel.disabled = !!version.value));

  panel.replaceChildren(
    files ? field(t("browse-file"), files) : "",
    versionField,
    channelField,
    h("label", { class: "row" }, enabled, h("span", {}, t("browse-turn-on"))),
  );
  loadVersions();
  (files ?? version).focus();
}

// Hiding mods. Each search page says which of its items are hidden, and
// each item keeps that as `hidden`, so cards for it on either tab agree.

/** Marks the items of a page from the `search` command that are hidden. */
function markHidden(page) {
  const hidden = new Set(page.hidden ?? []);
  for (const item of page.items) item.hidden = hidden.has(item.id);
  return page.items;
}

/** Whether the Add mods tab shows hidden mods too; remembered on this computer. */
let showHidden = false;
try {
  showHidden = localStorage.getItem("showHiddenMods") === "true";
} catch {
  // storage is off: hidden mods stay hidden
}

/** Whether the Add mods tab shows `item`. */
const shows = (item) => showHidden || !item.hidden;

/** The eye that shows hidden mods, with how many of the results are. */
function renderHiddenToggle() {
  const button = $("#show-hidden");
  const n = state.search?.items.filter((item) => item.hidden).length ?? 0;
  button.setAttribute("aria-pressed", String(showHidden));
  button.replaceChildren(showHidden ? eyeIcon() : eyeOffIcon(), n ? h("span", { class: "count" }, String(n)) : null);
  button.title = t(showHidden ? "browse-leave-hidden-title" : "browse-show-hidden-title", { count: n });
  button.setAttribute("aria-label", t(showHidden ? "browse-leave-hidden-label" : "browse-show-hidden-label"));
}

$("#show-hidden").addEventListener("click", () => {
  showHidden = !showHidden;
  try {
    localStorage.setItem("showHiddenMods", String(showHidden));
  } catch {
    // only lasts until patchwork closes, then
  }
  if (state.search) renderResults(state.search);
  renderHiddenToggle();
});

/** Hides search result `item` for good, or unhides it, from its `card`. */
async function setHidden(item, card, hidden) {
  const ok = await run("set_mod_hidden", { game: state.game, key: key(item), hidden })
    .then(() => true)
    .catch(() => false);
  if (!ok) return;
  item.hidden = hidden;
  status(t(hidden ? "browse-hid" : "browse-unhid", { mod: item.name }));
  // the Mods tab's results never show hidden mods
  if (hidden && !(showHidden && card.closest("#results"))) {
    const next = card.nextElementSibling ?? card.previousElementSibling;
    card.remove();
    next?.querySelector(".hide-toggle")?.focus({ preventScroll: true });
  } else {
    const fresh = resultCard(item, addedMods(), { labelled: !!card.querySelector(".result-source") });
    card.replaceWith(fresh);
    fresh.querySelector(".hide-toggle").focus({ preventScroll: true });
  }
  if (state.tab === ADD_TAB) renderHiddenToggle();
}

// #more sits under the results while there are more pages, and loads the
// next one once it's within a screen of coming into view.
const moreObserver = new IntersectionObserver(
  (entries) => {
    if (entries.some((e) => e.isIntersecting)) loadMore().catch(() => {});
  },
  { root: $("#browse-scroll"), rootMargin: "0px 0px 100% 0px" },
);
function showMore(found) {
  const more = $("#more");
  const any = hasMore(found);
  more.hidden = !any;
  // Observing again re-checks it, in case a page didn't push it out of reach.
  moreObserver.unobserve(more);
  if (any) moreObserver.observe(more);
}

// Filtering by category. Each source does its own filtering, so paging and
// the number of mods found stay right, and has its own categories. A
// source's filter starts out hiding the categories the Mods tab's filter
// hides, matched by name; changing it here only lasts until the profile is
// opened again.

const filterMenu = $("#source-filter");

/** Each source's categories for each game, by "game:source", once asked for. */
const categoryLists = new Map();

/** The categories `source` can filter by, sorted by name. */
function categoriesOf(source) {
  const game = state.game;
  const k = `${game}:${source}`;
  if (!categoryLists.has(k)) {
    const list = invoke("search_categories", { game, source })
      .then((categories) => categories.sort((a, b) => a.name.localeCompare(b.name, lang)))
      // a failed fetch is tried again next time
      .catch((e) => (categoryLists.delete(k), Promise.reject(e)));
    categoryLists.set(k, list);
  }
  return categoryLists.get(k);
}

/** `source`'s filter, starting it from the profile's hidden tags if it's new. */
async function filterOf(source) {
  const p = state.profile;
  const game = state.game;
  if (state.filters[source]) return state.filters[source];
  let hide = [];
  if (p?.hiddenTags.length) {
    const hidden = p.hiddenTags.map((tag) => tag.toLowerCase());
    // not knowing the categories just means searching without hiding any
    const categories = await categoriesOf(source).catch(() => []);
    hide = categories.filter((c) => hidden.includes(c.name.toLowerCase())).map((c) => c.id);
  }
  // another search may have started it while this was waiting
  if (state.profile === p && state.game === game) state.filters[source] ??= { only: [], hide };
  return state.filters[source] ?? { only: [], hide };
}

/** Add mods' side of the Filter menu (see filtermenu.js): a section per source. */
const sourceFilter = {
  isOn: (source, id, kind) => !!state.filters[source]?.[kind].includes(id),
  toggle: (source, id, kind) => setFilter(source, id, kind),
  clear: () => clearFilter(),
  // how many categories the ticked sources' filters show alone or hide
  count: () =>
    ticked().reduce((n, s) => {
      const filter = state.filters[s];
      return n + (filter ? filter.only.length + filter.hide.length : 0);
    }, 0),
};

function renderFilterCount() {
  updateFilterMenu(filterMenu, sourceFilter);
}

/**
 * Lists each ticked source's categories, under its name when there are
 * several; each category can be shown on its own (along with any others
 * shown on their own) or hidden.
 */
async function renderSourceFilter() {
  const list = ticked();
  filterMenuLoading(filterMenu);
  const loaded = await Promise.all(
    list.map(async (s) => {
      try {
        const [categories] = await Promise.all([categoriesOf(s), filterOf(s)]);
        return categories;
      } catch {
        return null;
      }
    }),
  );
  if (!filterMenu.open || ticked().join() !== list.join()) return;
  const named = list.length > 1;
  const sections = list.map((source, i) => {
    const categories = loaded[i];
    const title = named ? sourceName(source) : null;
    if (!categories) return { key: source, title, note: t("browse-categories-failed"), rows: [] };
    if (!categories.length && !named) return { key: source, note: t("browse-no-categories"), rows: [] };
    return { key: source, title, rows: categories.map((c) => ({ id: c.id, name: c.name })) };
  });
  renderFilterMenu(filterMenu, { ...sourceFilter, sections, empty: t("browse-no-categories-many") });
}

/** Turns `kind` ("only" or "hide") on or off for a category, and searches again. */
function setFilter(source, id, kind) {
  const filter = state.filters[source];
  const other = kind === "only" ? "hide" : "only";
  const on = !filter[kind].includes(id);
  filter[kind] = filter[kind].filter((c) => c !== id);
  if (on) filter[kind].push(id);
  // a category can't be both shown alone and hidden
  filter[other] = filter[other].filter((c) => c !== id);
  renderFilterCount();
  searchNow();
}

function clearFilter() {
  for (const s of ticked()) state.filters[s] = { only: [], hide: [] };
  renderFilterCount();
  searchNow();
}

filterMenu.addEventListener("toggle", () => {
  if (filterMenu.open && sources().length) renderSourceFilter().catch(() => {});
});

// Searches as you type, waiting for a short pause so each keystroke doesn't
// hit every source; Enter, or changing the sort, searches straight away. A
// link in the box isn't searched for: Enter adds it (see addlink.js).
function searchNow() {
  clearTimeout(typing);
  search().catch(() => {});
}

/** Runs the Add mods tab's search again (F5), if it's showing one. */
export function searchAgain() {
  if (state.tab !== ADD_TAB || !sources().length || asLink(box.value)) return;
  searchNow();
}

/** What's in the box changed; called by addlink.js. */
export function browseChanged() {
  clearTimeout(typing);
  if (state.tab !== ADD_TAB || !sources().length || asLink(box.value)) return;
  if (current(state.search)) return;
  typing = setTimeout(searchNow, 300);
}

// The keyboard in a list of result cards: ↓ from the search box goes to the
// first card, the arrow keys move between cards (↑ from the first goes back
// to the box), and Enter on a card adds it, as its Add button would. Tab
// still goes through each card's own buttons.

/** The result cards on screen in the list `card` is in. */
const cardsBeside = (card) =>
  [...card.parentElement.children].filter((li) => li.matches(".result") && li.offsetParent !== null);

box.addEventListener("keydown", (e) => {
  if (e.key !== "ArrowDown" || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
  const first = [...$("#results").querySelectorAll(":scope > li.result")].find((li) => li.offsetParent !== null);
  if (!first) return;
  e.preventDefault();
  first.focus();
});

document.addEventListener("keydown", (e) => {
  if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
  const card = e.target.matches?.("li.result") ? e.target : null;
  if (!card) return;
  if (e.key === "Enter") {
    const add = card.querySelector("button.add");
    if (!add || add.disabled || add.hidden) return;
    e.preventDefault();
    add.click();
    return;
  }
  const cards = cardsBeside(card);
  const at = cards.indexOf(card);
  // in a grid, ↑/↓ go a row at a time and ←/→ a card at a time
  const across = cards.filter((li) => li.offsetTop === card.offsetTop).length;
  const rtl = getComputedStyle(card).direction === "rtl";
  const step = {
    ArrowDown: across,
    ArrowUp: -across,
    ArrowRight: rtl ? -1 : 1,
    ArrowLeft: rtl ? 1 : -1,
    Home: -at,
    End: cards.length - 1 - at,
  }[e.key];
  if (step === undefined) return;
  e.preventDefault();
  const to = at + step;
  if (to < 0) {
    if (e.key === "ArrowUp" && card.closest("#results") && box.offsetParent) box.focus();
    return;
  }
  cards[Math.min(to, cards.length - 1)]?.focus();
});

// Enter with text in the box searches straight away, and when that finds
// just one mod that isn't in the profile yet, adds it, so a mod known by
// name is added from the keyboard alone.
$("#browse-link").addEventListener("submit", (e) => {
  e.preventDefault();
  if (asLink(box.value)) return;
  clearTimeout(typing);
  const text = boxText();
  const found = current(state.search) && !state.search.loading ? Promise.resolve(state.search) : search();
  found
    .then((found) => {
      if (!text || found !== state.search || !current(found) || state.tab !== ADD_TAB || hasMore(found)) return;
      const cards = [...$("#results").querySelectorAll(":scope > li.result")];
      const add = cards.length === 1 && cards[0].querySelector("button.add");
      if (add && !add.disabled && !add.hidden && !cards[0].querySelector(".result-files")) add.click();
    })
    .catch(() => {});
});
form.addEventListener("submit", (e) => {
  e.preventDefault();
  searchNow();
});
