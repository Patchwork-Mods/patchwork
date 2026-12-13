// The Mods tab's toolbar and search box: filtering by tag, searching and
// sorting.

import { invoke, run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { openProfile } from "./profile.js";
import { renderMods } from "./mods.js";
import { asLink } from "./addlink.js";
import { lang, t } from "./i18n.js";

// Filtering. Mods with any of the profile's hiddenTags go in a collapsed
// section under the rest, which keeps things like libraries out of the way
// without changing the load order. Tags come from each mod's summary, so a
// mod whose summary hasn't been fetched yet stays in the main list until it
// has.

const filterMenu = $("#filter-menu");

const lower = (tags) => tags.map((tag) => tag.toLowerCase());
export const modTags = (m) => m.summary?.categories?.map((c) => c.name) ?? [];

export function isHidden(m) {
  const hidden = lower(state.profile.hiddenTags);
  return hidden.length > 0 && lower(modTags(m)).some((tag) => hidden.includes(tag));
}

/**
 * Lists every tag the profile's mods have, with how many have it, plus any
 * hidden tag none of them have any more so it can still be unticked.
 */
function renderFilterMenu() {
  const p = state.profile;
  const counts = new Map();
  for (const m of p.mods) {
    // the same tag can be spelled differently by different sources
    for (const tag of new Set(lower(modTags(m)))) {
      const entry = counts.get(tag) ?? {
        name: modTags(m).find((name) => name.toLowerCase() === tag),
        n: 0,
      };
      entry.n++;
      counts.set(tag, entry);
    }
  }
  for (const tag of p.hiddenTags) {
    if (!counts.has(tag.toLowerCase())) counts.set(tag.toLowerCase(), { name: tag, n: 0 });
  }
  const tags = [...counts.values()].sort((a, b) => a.name.localeCompare(b.name, lang));
  const hidden = lower(p.hiddenTags);
  const items = filterMenu.querySelector(".menu-items");
  if (!tags.length) {
    items.replaceChildren(
      h("p", { class: "muted menu-note" }, t("mods-filter-no-tags")),
    );
    return;
  }
  items.replaceChildren(
    h("p", { class: "muted menu-note" }, t("mods-filter-hide")),
    ...tags.map((tag) =>
      h(
        "label",
        {},
        h("input", {
          type: "checkbox",
          checked: hidden.includes(tag.name.toLowerCase()),
          onchange: (e) => setHidden(tag.name, e.target.checked).catch(() => {}),
        }),
        h("span", {}, tag.name),
        h("span", { class: "muted" }, String(tag.n)),
      ),
    ),
  );
}

async function setHidden(tag, hide) {
  const p = state.profile;
  const tags = p.hiddenTags.filter((name) => name.toLowerCase() !== tag.toLowerCase());
  if (hide) tags.push(tag);
  await run("set_hidden_tags", { id: p.id, tags });
  if (state.profile !== p) return;
  p.hiddenTags = tags;
  renderMods(p.mods);
}

filterMenu.addEventListener("toggle", () => {
  if (filterMenu.open && state.profile) renderFilterMenu();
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
// chip) are left with it.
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
  if (e.key.length !== 1 || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.target.closest?.('input, textarea, select, [contenteditable], [role="menu"]')) return;
  if (document.querySelector("dialog[open]") || !$("#profile-menu").hidden) return;
  const box = typingTarget();
  if (!box || box.disabled) return;
  if (e.key === " " && !box.value) return;
  e.preventDefault();
  box.focus();
  const end = box.value.length;
  box.setRangeText(e.key, end, end, "end");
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
