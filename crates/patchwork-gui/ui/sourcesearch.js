// Searching the game's sources from the Mods tab's search box, for mods
// that aren't in the profile yet. Every source ticked on the Add mods tab
// is searched at once, as you type after a pause, and what they find shows
// under the mods (#mods-more), merged, with "See all" opening the search on
// the Add mods tab (see openSearch() in browse.js). A link in the box is
// added instead (see addlink.js).

import { sourceName, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { modQuery } from "./toolbar.js";
import { addedMods, failures, openSearch, resultCard, searchAll, sourceNames, ticked } from "./browse.js";
import { searchKinds } from "./kinds.js";
import { t } from "./i18n.js";

const more = $("#mods-more");

/**
 * The search for what's in the box: `{ text, sources, loading, search,
 * previous }`, where `search` is what was found (see searchAll()). Null
 * while the box is empty or holds a link. What the last search found stays
 * up, as `previous`, until the next one's done.
 */
let found = null;

/** The search waiting for the user to stop typing. */
let typing;

/** Brings #mods-more up to date with what's in the box; called by addlink.js. */
export function boxChanged() {
  const text = modQuery();
  clearTimeout(typing);
  if (!text) found = null;
  else if (!sameSearch()) typing = setTimeout(() => searchSources({ scroll: false }), 300);
  render();
}

/** The sources to search changed, on the Add mods tab. */
export function sourcesChanged() {
  if (found && !sameSearch()) boxChanged();
}

/** Whether `found` is a search of what's in the box, of the ticked sources. */
const sameSearch = () =>
  !!found &&
  found.text === modQuery() &&
  found.sources.join() === ticked().join() &&
  found.kinds === searchKinds().join();

/**
 * Searches the ticked sources for what's in the box, showing what they find
 * under the mods, and scrolling to it with `scroll`.
 */
async function searchSources({ scroll = true } = {}) {
  clearTimeout(typing);
  const text = modQuery();
  const list = ticked();
  if (!state.profile || !text || !list.length) return;
  const names = sourceNames(list);
  // what was last found stays up meanwhile
  const previous = found?.search ?? found?.previous ?? null;
  const mine = (found = { text, sources: list, kinds: searchKinds().join(), loading: true, search: null, previous });
  render();
  status(t("browse-searching", { sources: names }));
  const search = await searchAll(list, text);
  if (found !== mine) return;
  mine.loading = false;
  mine.search = search;
  // null means another profile was opened
  if (!search) found = null;
  render();
  if (!search) return;
  const failed = failures(search);
  if (failed.length === list.length) {
    status(t("browse-search-failed", { sources: names, error: failed[0][1] }), true);
    return;
  }
  status(t("source-search-found", { count: search.items.length, sources: names }));
  if (scroll) more.scrollIntoView({ block: "nearest" });
}

function render() {
  const text = modQuery();
  const list = found?.sources ?? ticked();
  more.hidden = !state.profile || !text || !list.length;
  if (more.hidden) return more.replaceChildren();
  const names = sourceNames(list);
  const search = found?.search ?? found?.previous;
  const head = (...rest) =>
    h("div", { class: "row mods-more-head" }, h("strong", {}, t("source-search-from", { sources: names })), ...rest);
  if (!search) {
    return more.replaceChildren(head(), h("p", { class: "muted" }, t("browse-searching", { sources: names })));
  }
  const failed = failures(search);
  if (failed.length === search.sources.length) {
    return more.replaceChildren(
      head(),
      h(
        "p",
        { class: "muted" },
        t("source-search-failed", { sources: names }),
        " ",
        h("button", { type: "button", onclick: () => searchSources() }, t("source-search-try-again")),
      ),
    );
  }
  // Mods already in the profile, and its dependencies (including replaced
  // ones, which another mod stands in for), are in the lists above, so
  // they're left out here; the Add mods tab still shows them. One added
  // from here keeps its card, as "Added", until the results are redrawn.
  // Hidden mods are left out too (see browse.js).
  const added = addedMods();
  const listed = new Set([...added, ...(state.profile.dependencies ?? []).map((d) => d.key)]);
  const items = search.items.filter(
    (item) => !item.hidden && !listed.has(`${item.source}:${item.id}`),
  );
  const labelled = search.sources.length > 1;
  const anyMore = search.sources.some((s) => search.parts[s]?.hasMore);
  more.replaceChildren(
    head(
      h(
        "button",
        {
          type: "button",
          class: "mods-more-all",
          title: t("source-search-all-title"),
          onclick: () => openSearch(search),
        },
        t(anyMore ? "source-search-see-all" : "source-search-open"),
      ),
    ),
    failed.length
      ? h("p", { class: "muted" }, failed.map(([s]) => t("source-search-failed", { sources: sourceName(s) })).join(" "))
      : null,
    items.length
      ? h(
          "ul",
          { class: "result-grid" },
          items.map((item) => resultCard(item, added, { labelled })),
        )
      : h(
          "p",
          { class: "empty" },
          t(search.items.length ? "source-search-have-all" : "source-search-none", {
            sources: names,
            query: search.text,
          }),
        ),
  );
}

// Enter in the box adds the mod for a link (see addlink.js), and otherwise
// searches straight away.
$("#mods-link").addEventListener("submit", (e) => {
  e.preventDefault();
  if (modQuery()) searchSources();
});
