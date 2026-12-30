// The Mods tab's toolbar and search box: filtering by tag, searching and
// sorting.

import { invoke, run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { openProfile } from "./profile.js";
import { renderMods } from "./mods.js";
import { asLink } from "./addlink.js";
import { lang, t } from "./i18n.js";
import { renderFilterMenu, updateFilterMenu } from "./filtermenu.js";

// Filtering. Mods with any of the profile's hiddenTags, or, when it has
// shownTags, with none of those, go in a collapsed section under the rest,
// which keeps things like libraries out of the way without changing the
// load order. Tags come from each mod's summary, so a mod whose summary
// hasn't been fetched yet stays in the main list until it has.

const filterMenu = $("#filter-menu");

const lower = (tags) => tags.map((tag) => tag.toLowerCase());
export const modTags = (m) => m.summary?.categories?.map((c) => c.name) ?? [];

export function isHidden(m) {
  const p = state.profile;
  const hidden = lower(p.hiddenTags);
  const shown = lower(p.shownTags);
  if ((!hidden.length && !shown.length) || !m.summary) return false;
  const tags = lower(modTags(m));
  if (tags.some((tag) => hidden.includes(tag))) return true;
  return shown.length > 0 && !tags.some((tag) => shown.includes(tag));
}

/** The Mods tab's side of the Filter menu (see filtermenu.js). */
const tagFilter = {
  isOn: (_, tag, kind) => lower(kind === "only" ? state.profile.shownTags : state.profile.hiddenTags).includes(tag),
  toggle: (_, tag, kind) => toggleTag(tag, kind).catch(() => {}),
  clear: () => setTagFilter([], []).catch(() => {}),
  count: () => (state.profile ? state.profile.shownTags.length + state.profile.hiddenTags.length : 0),
  empty: t("mods-filter-no-tags"),
};

/**
 * Lists every tag the profile's mods have, with how many have it, plus any
 * shown or hidden tag none of them have any more so it can still be turned
 * off. Rows go by the tag in lower case, since different sources can spell
 * the same one differently.
 */
function renderTagFilter() {
  const p = state.profile;
  const counts = new Map();
  for (const m of p.mods) {
    for (const tag of new Set(lower(modTags(m)))) {
      const entry = counts.get(tag) ?? {
        id: tag,
        name: modTags(m).find((name) => name.toLowerCase() === tag),
        count: 0,
      };
      entry.count++;
      counts.set(tag, entry);
    }
  }
  for (const tag of [...p.shownTags, ...p.hiddenTags]) {
    const id = tag.toLowerCase();
    if (!counts.has(id)) counts.set(id, { id, name: tag, count: 0 });
  }
  const rows = [...counts.values()].sort((a, b) => a.name.localeCompare(b.name, lang));
  renderFilterMenu(filterMenu, { ...tagFilter, sections: [{ key: "tags", rows }] });
}

/** Turns `kind` ("only" or "hide") on or off for `tag` (in lower case). */
function toggleTag(tag, kind) {
  const p = state.profile;
  const name = filterMenu.querySelector(`.category[data-id="${CSS.escape(tag)}"] .name`)?.textContent ?? tag;
  const without = (tags) => tags.filter((t) => t.toLowerCase() !== tag);
  const shown = without(p.shownTags);
  const hidden = without(p.hiddenTags);
  const on = !tagFilter.isOn(null, tag, kind);
  // a tag can't be both shown alone and hidden
  if (on) (kind === "only" ? shown : hidden).push(name);
  return setTagFilter(shown, hidden);
}

async function setTagFilter(shown, hidden) {
  const p = state.profile;
  await run("set_tag_filter", { id: p.id, shown, hidden });
  if (state.profile !== p) return;
  p.shownTags = shown;
  p.hiddenTags = hidden;
  updateFilterMenu(filterMenu, tagFilter);
  renderMods(p.mods);
}

/** Brings the Filter button's count up to date. */
export const renderTagFilterCount = () => updateFilterMenu(filterMenu, tagFilter);

filterMenu.addEventListener("toggle", () => {
  if (filterMenu.open && state.profile) renderTagFilter();
});

// The search box is also where links are pasted to add a mod (see
// addlink.js); while it holds one, the mods aren't narrowed down.
export const modSearch = $("#mod-search");
export const modQuery = () => (asLink(modSearch.value) ? "" : modSearch.value.trim());

/** Whether the box held a link last time, when the mods shown were all of them. */
let wasLink = false;

modSearch.addEventListener("input", () => {
  if (!state.profile) return;
  const isLink = !!asLink(modSearch.value);
  // editing a link doesn't change which mods are shown
  if (isLink && wasLink) return;
  wasLink = isLink;
  renderMods(state.profile.mods);
});

modSearch.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && modSearch.value) {
    e.stopPropagation();
    modSearch.value = "";
    modSearch.dispatchEvent(new Event("input"));
  }
});

// Ctrl+F or / goes to the search box of the game picker or whichever tab is
// open. / only does while nothing else is being typed in, so it can still be
// typed itself.
document.addEventListener("keydown", (e) => {
  const find = (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f";
  const slash = e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey;
  if (!find && !slash) return;
  if (slash && e.target.closest?.("input, textarea, select, [contenteditable]")) return;
  if (document.querySelector("dialog[open]")) return;
  const box = !$("#games-screen").hidden
    ? $("#game-search")
    : $("#main").hidden
      ? null
      : !$("#tab-mods").hidden
        ? !$("#mods-link").hidden && modSearch
        : !$("#tab-browse").hidden
          ? $("#browse-search")
          : !$("#tab-config").hidden
            ? $("#config-filter")
            : null;
  if (!box) return;
  e.preventDefault();
  box.focus();
  box.select();
});

// Typing while no field has focus types into the one box the page has: the
// game picker's search, the Mods tab's search (or, with no profile yet, the
// box that starts one), the Add mods tab's search or the Mod config tab's filter.
// Nothing happens while the game path form is also asking for input, as then
// there are two. Space is left alone (it presses buttons) until the box holds
// something, and keys another handler already took (e.g. digits on a priority
// chip) are left with it. On the game picker Backspace counts too: it goes to
// the search box and takes the last character off (Ctrl+Backspace, the last word).
function typingTarget() {
  if (!$("#games-screen").hidden) return $("#game-search");
  if ($("#main").hidden) return null;
  if (!$("#tab-browse").hidden) return $("#browse-search");
  if (!$("#tab-config").hidden) return $("#config-filter");
  if ($("#tab-mods").hidden || !$("#game-path").hidden) return null;
  if (!$("#no-profile").hidden) return $("#no-profile-start input");
  return !$("#mods-link").hidden && state.profile ? modSearch : null;
}

document.addEventListener("keydown", (e) => {
  if (e.defaultPrevented || e.isComposing) return;
  const back = e.key === "Backspace" && !$("#games-screen").hidden;
  if (back ? e.metaKey || e.altKey : e.key.length !== 1 || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.target.closest?.('input, textarea, select, [contenteditable], [role="menu"]')) return;
  if (document.querySelector("dialog[open]") || !$("#profile-menu").hidden) return;
  const box = typingTarget();
  if (!box || box.disabled) return;
  if (e.key === " " && !box.value) return;
  e.preventDefault();
  box.focus();
  const end = box.value.length;
  if (back) {
    box.setSelectionRange(end, end);
    if (!end) return;
    // Ctrl+Backspace takes the last word, and the spaces after it
    const start = e.ctrlKey ? box.value.replace(/\S*\s*$/, "").length : end - 1;
    box.setRangeText("", start, end, "end");
  } else {
    box.setRangeText(e.key, end, end, "end");
  }
  box.dispatchEvent(new Event("input", { bubbles: true }));
});

// Sorting. It rearranges the mods once rather than keeping them sorted, so
// they can be moved around by hand afterwards. Like any change, it can be
// undone (see undo.js).

const sortMenu = $("#sort-menu");

/** Sorts by `keys`, which are also what the messages saying so go by. */
async function sortMods(keys) {
  const id = state.profile.id;
  // as a Fluent variant key: "updated:desc name" is updated-desc_name
  const sort = keys.join("_").replaceAll(":", "-");
  sortMenu.open = false;
  sortMenu.setAttribute("aria-busy", "true");
  status(t("mods-sorting", { sort }));
  try {
    const before = await run("sort_mods", { id, keys });
    await openProfile(id);
    if (!before) {
      status(t("mods-sorted-already", { sort }));
      return;
    }
    status(t("mods-sorted", { sort }));
  } finally {
    sortMenu.removeAttribute("aria-busy");
  }
}

/**
 * Offers only the sorts that can tell the profile's mods apart: by what
 * their sources give (tags, when they were updated, dependencies), and by
 * source only if there's more than one. See list_sorts in main.rs.
 */
async function renderSortMenu() {
  const sorts = await invoke("list_sorts", { id: state.profile.id });
  for (const item of sortMenu.querySelectorAll("[data-keys]")) {
    const fields = item.dataset.keys.split(" ").map((k) => k.split(":")[0]);
    item.hidden = !fields.every((f) => sorts.includes(f));
  }
}

sortMenu.addEventListener("toggle", () => {
  // if it can't be worked out, every sort stays on offer
  if (sortMenu.open && state.profile) renderSortMenu().catch(() => {});
});

for (const item of sortMenu.querySelectorAll("[data-keys]")) {
  item.addEventListener("click", () => sortMods(item.dataset.keys.split(" ")).catch(() => {}));
}

// <details> doesn't close by itself when you click elsewhere or press Escape.
for (const menu of document.querySelectorAll("details.menu")) {
  document.addEventListener("click", (e) => {
    if (!menu.contains(e.target)) menu.open = false;
  });
  menu.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && menu.open) {
      menu.open = false;
      menu.querySelector("summary").focus();
    }
  });
}
