// Picking which version of a pack (a Minecraft modpack, say) to import, in
// a dialog of its own: every version in a list, narrowed by game version,
// loader, channel and a search on the version number. A link that pins a
// version starts with that one picked, or else the pack's default.

import { $, ago, h } from "./dom.js";
import { lang, t } from "./i18n.js";

const dialog = $("#pack-version-dialog");
const form = $("#pack-version-form");
const list = $("#pack-version-list");
const count = $("#pack-version-count");
const empty = $("#pack-version-empty");
const filters = {
  game: form.elements["pack-game-version"],
  loader: form.elements["pack-loader"],
  channel: form.elements["pack-channel"],
  search: form.elements["pack-search"],
};

/** The pack being picked from (as find_pack gives it) and its rows. */
let open = null;

/** Newest first: numbered versions by their numbers, then the rest (snapshots and the like). */
function byNewest(a, b) {
  const numbered = (v) => /^\d+(\.\d+)+$/.test(v);
  if (numbered(a) !== numbered(b)) return numbered(a) ? -1 : 1;
  return b.localeCompare(a, lang, { numeric: true });
}

/** `select`'s options: "All" and then each of `values`, with how many versions have it. */
function fillFilter(select, all, values, countOf) {
  select.replaceChildren(
    h("option", { value: "" }, all),
    ...values.map((v) => h("option", { value: v }, t("pack-version-filter-choice", { value: v, count: countOf(v) }))),
  );
  // a filter with one choice or none narrows nothing
  select.closest(".field").hidden = values.length < 2;
}

const CHANNELS = { release: ["release"], beta: ["release", "beta"] };

/** The number of the version picked, if one is. */
const pickedNumber = () => open?.rows.find((r) => r.radio.checked)?.v.number ?? null;

/** Shows the rows the filters let through, keeping the pick if it's one of them. */
function applyFilters() {
  const game = filters.game.value;
  const loader = filters.loader.value;
  const channels = CHANNELS[filters.channel.value];
  const search = filters.search.value.trim().toLowerCase();
  let shown = 0;
  for (const { v, row } of open.rows) {
    const show =
      (!game || v.gameVersions.includes(game)) &&
      (!loader || v.loaders.includes(loader)) &&
      (!channels || channels.includes(v.channel)) &&
      (!search || v.number.toLowerCase().includes(search));
    row.hidden = !show;
    if (show) shown += 1;
  }
  const current = open.rows.find((r) => r.radio.checked);
  if (!current || current.row.hidden) {
    const first = open.rows.find((r) => !r.row.hidden);
    for (const r of open.rows) r.radio.checked = r === first;
  }
  const total = open.rows.length;
  count.textContent =
    shown === total ? t("pack-version-count", { count: total }) : t("pack-version-count-shown", { shown, count: total });
  empty.hidden = shown > 0;
  form.querySelector("[type=submit]").disabled = !pickedNumber();
}

function row(v, chosen) {
  const radio = h("input", { type: "radio", name: "pack-version", value: v.number, checked: v.number === chosen });
  const games = v.gameVersions.join(", ");
  const el = h(
    "label",
    { class: "pack-version" },
    radio,
    h(
      "span",
      { class: "pack-version-number" },
      v.number,
      v.number === chosen ? h("span", { class: "badge" }, open.found.pinned === v.number ? "linked" : "default") : "",
      v.channel !== "release" ? h("span", { class: "badge" }, v.channel) : "",
    ),
    h("span", { class: "pack-version-games muted", title: games }, games),
    h("span", { class: "pack-version-loaders muted" }, v.loaders.join(", ")),
    h("span", { class: "pack-version-date muted", title: v.published ?? "" }, v.published ? ago(v.published) : ""),
  );
  return { v, row: el, radio };
}

/**
 * Asks which version of `found` to import; resolves with its number, or
 * null if the user cancels.
 */
export function pickPackVersion(found) {
  const versions = found.versions;
  const chosen = found.pinned ?? found.default ?? versions[0]?.number;
  open = { found, rows: [] };
  form.reset();
  $("#pack-version-title").textContent = t("pack-version-title-pack", { pack: found.name });

  const tally = (key) => {
    const counts = new Map();
    for (const v of versions) for (const x of v[key]) counts.set(x, (counts.get(x) ?? 0) + 1);
    return counts;
  };
  const games = tally("gameVersions");
  fillFilter(filters.game, t("pack-version-channel-any"), [...games.keys()].sort(byNewest), (g) => games.get(g));
  const loaders = tally("loaders");
  fillFilter(filters.loader, t("pack-version-channel-any"), [...loaders.keys()].sort(), (l) => loaders.get(l));
  filters.channel.closest(".field").hidden = versions.every((v) => v.channel === "release");

  open.rows = versions.map((v) => row(v, chosen));
  list.replaceChildren(...open.rows.map((r) => r.row));
  applyFilters();
  dialog.returnValue = "";
  dialog.showModal();
  open.rows.find((r) => r.radio.checked)?.row.scrollIntoView({ block: "nearest" });
  filters.game.closest(".field").hidden ? filters.search.focus() : filters.game.focus();

  return new Promise((resolve) => {
    dialog.addEventListener(
      "close",
      () => {
        const picked = dialog.returnValue === "import" ? pickedNumber() : null;
        open = null;
        resolve(picked);
      },
      { once: true },
    );
  });
}

for (const el of Object.values(filters)) el.addEventListener("input", () => open && applyFilters());

form.querySelector("[value=cancel]").addEventListener("click", () => dialog.close());

form.addEventListener("submit", (e) => {
  e.preventDefault();
  if (!pickedNumber()) return;
  dialog.close("import");
});

// double-clicking a version imports it
list.addEventListener("dblclick", (e) => {
  if (e.target.closest(".pack-version")) form.requestSubmit();
});
