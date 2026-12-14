// The Filter menu the Mods tab and the Add mods tab share: categories (the
// profile's mods' tags, or each source's own), each with Only and Hide
// toggles, under a heading with Clear, and how many are on in the button.
// What the toggles mean is up to the tab; see toolbar.js and browse.js.

import { h } from "./dom.js";
import { t } from "./i18n.js";

/**
 * Fills `menu` (a `details.menu`). `filter` is the tab's:
 *
 * - `sections`: `[{ key, title?, note?, rows: [{ id, name, count? }] }]`, a
 *   section's title shown over its rows and its note in place of them
 * - `empty`: what to say when no section has any rows (or notes)
 * - `isOn(key, id, kind)`: whether `kind` ("only" or "hide") is on for a row
 * - `toggle(key, id, kind)`: turns it on or off; the tab then calls
 *   updateFilterMenu()
 * - `clear()`: turns them all off
 * - `count()`: how many are on, for the button
 */
export function renderFilterMenu(menu, filter) {
  const sections = filter.sections.map(({ key, title, note, rows }) => {
    const head = title && h("div", { class: "muted menu-note category-source" }, title);
    if (note) return [head, h("p", { class: "muted menu-note" }, note)];
    if (!rows.length) return [];
    // Buttons are updated in place rather than redrawn, since a click on one
    // that's gone counts as a click outside, which closes the menu.
    const toggle = (row, kind, label, title) =>
      h(
        "button",
        { type: "button", class: `toggle ${kind}`, title, onclick: () => filter.toggle(key, row.id, kind) },
        label,
      );
    return [
      head,
      ...rows.map((row) =>
        h(
          "div",
          { class: "category", "data-section": key, "data-id": row.id },
          h("span", { class: "name" }, row.name),
          row.count != null && h("span", { class: "muted count" }, String(row.count)),
          toggle(row, "only", t("filter-only"), t("filter-only-title", { category: row.name })),
          toggle(row, "hide", t("filter-hide"), t("filter-hide-title", { category: row.name })),
        ),
      ),
    ];
  });
  const all = sections.flat().filter(Boolean);
  const clear = h("button", { type: "button", class: "clear", onclick: () => filter.clear() }, t("filter-clear"));
  menu
    .querySelector(".menu-items")
    .replaceChildren(
      h("div", { class: "menu-head" }, h("span", { class: "muted menu-note" }, t("filter-categories")), clear),
      all.length ? h("div", { class: "categories" }, all) : h("p", { class: "muted menu-note" }, filter.empty),
    );
  updateFilterMenu(menu, filter);
}

/** Says in `menu` (if it's open) and its button which toggles are on. */
export function updateFilterMenu(menu, filter) {
  for (const row of menu.querySelectorAll(".category")) {
    for (const kind of ["only", "hide"]) {
      const on = filter.isOn(row.dataset.section, row.dataset.id, kind);
      row.querySelector(`.${kind}`).setAttribute("aria-pressed", String(on));
    }
  }
  const n = filter.count();
  const clear = menu.querySelector(".clear");
  if (clear) clear.disabled = !n;
  menu.querySelector("summary").textContent = t("filter-summary", { count: n });
}

/** A note in place of the categories while they load. */
export function filterMenuLoading(menu) {
  menu
    .querySelector(".menu-items")
    .replaceChildren(h("p", { class: "muted menu-note" }, t("filter-loading")));
}
