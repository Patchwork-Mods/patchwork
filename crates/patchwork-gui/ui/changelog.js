// Mods' changelogs: a mod's whole history, from the Changelog button on its
// list row, and the notes deploy.js shows before an update.

import { run, state } from "./state.js";
import { $, chevronIcon, h, link } from "./dom.js";
import { reopens } from "./nav.js";
import { lang, t } from "./i18n.js";

/**
 * When an entry's version came out, as a <time>: `released` is a timestamp,
 * or a `YYYY-MM-DD` day when that's all the changelog said. A timestamp's
 * exact time is in its tooltip.
 */
function releasedTime(released) {
  const dayOnly = /^\d{4}-\d{2}-\d{2}$/.test(released);
  const date = new Date(dayOnly ? `${released}T00:00:00` : released);
  if (Number.isNaN(date.getTime())) return null;
  return h(
    "time",
    {
      class: "changelog-date",
      datetime: released,
      title: dayOnly ? null : date.toLocaleString(lang, { dateStyle: "full", timeStyle: "short" }),
    },
    date.toLocaleDateString(lang, { year: "numeric", month: "short", day: "numeric" }),
  );
}

/**
 * Changelog entries (from changelog.rs) as elements. Their HTML has been
 * made safe there, and links in it open in the browser rather than the app
 * (dom.js). An entry with a version or date can be folded away by clicking
 * its heading; they start open.
 */
export function renderEntries(entries) {
  return entries.map((e) => {
    const notes = h("div", { class: "changelog-notes" });
    notes.innerHTML = e.html;
    const released = e.released && releasedTime(e.released);
    if (!e.version && !released) return h("section", { class: "changelog-entry" }, notes);
    return h(
      "details",
      { class: "changelog-entry", open: true },
      h("summary", {}, chevronIcon(), e.version && h("h4", {}, e.version), released),
      notes,
    );
  });
}

/** Opens or closes every foldable entry in `box`. */
function foldAll(box, open) {
  for (const d of box.querySelectorAll("details.changelog-entry")) d.open = open;
}

/** Shows #changelog-dialog's Expand all / Collapse all while it has more than one entry to fold. */
function showFoldButtons(body) {
  const many = body.querySelectorAll("details.changelog-entry").length > 1;
  $("#changelog-expand-all").hidden = !many;
  $("#changelog-collapse-all").hidden = !many;
}

$("#changelog-expand-all").onclick = () => foldAll($("#changelog-body"), true);
$("#changelog-collapse-all").onclick = () => foldAll($("#changelog-body"), false);

/** Which mod #changelog-dialog was last opened for, so a slow fetch for another is dropped. */
let showing = null;

/** Opens #changelog-dialog on `m`'s whole changelog, newest first. */
export async function showChangelog(m) {
  const key = m.key;
  showing = key;
  const body = $("#changelog-body");
  $("#changelog-title").textContent = t("changelog-title-mod", { mod: m.name });
  body.replaceChildren(h("p", { class: "muted" }, t("changelog-loading")));
  showFoldButtons(body);
  $("#changelog-dialog").showModal();
  reopens($("#changelog-dialog"), () => {
    const cur = state.profile?.mods.find((x) => x.key === key);
    if (cur) return showChangelog(cur);
  });
  let entries;
  try {
    entries = await run("mod_changelog", { id: state.profile.id, key });
  } catch (e) {
    if (showing === key) body.replaceChildren(h("p", { class: "error" }, String(e)));
    return;
  }
  if (showing !== key) return;
  const url = m.summary?.url;
  body.replaceChildren(
    ...(entries.length
      ? renderEntries(entries)
      : [
          h(
            "p",
            { class: "muted" },
            t("changelog-none", { mod: m.name }),
            url && [" ", link(url, t("update-mod-page"))],
          ),
        ]),
  );
  showFoldButtons(body);
}
