// Soft dependencies: what a mod lists that patchwork doesn't install with it,
// because its source says it's optional, or doesn't say whether it's needed
// (Nexus Mods' requirements are all like that). Required ones are installed
// with the mod and are in the Dependencies section instead.
//
// A mod with unsure ones the profile doesn't have gets a mark saying how
// many, which opens #requirements-dialog; an expanded list row lists them
// too. Each can be added, or ignored so it isn't pointed out any more.
// Optional ones are listed but never counted. So are required ones the
// profile goes without (`leftOut`: its source lists them, the user said it
// was by mistake), which can be put back. They come from `softDependencies`
// on each mod in main.rs, which is empty until the mod's been locked. So
// are mods its own files say it needs that the user said it doesn't (the
// profile's `notNeeded`, from an issue's "It's not needed"), which can be
// pointed out again.

import { $, h, link } from "./dom.js";
import { activity, listen, run, state, status } from "./state.js";
import { showProfile } from "./profile.js";
import { reopens } from "./nav.js";
import { andList, lang, t } from "./i18n.js";

/** What to call a soft dependency. */
const labelOf = (d) => d.name ?? d.summary?.name ?? d.key ?? d.url ?? "?";

/** The unsure ones the profile doesn't have and that aren't ignored. */
const unsure = (m) => (m.softDependencies ?? []).filter((d) => d.need === "unknown" && !d.installed && !d.ignored);

/** A mark saying how many unsure soft dependencies a mod is missing, or null. */
export function requirementsMark(m) {
  const missing = unsure(m);
  if (!missing.length) return null;
  const title = t("requirements-mark-title", { count: missing.length, mods: andList(missing.map(labelOf)) });
  return h(
    "button",
    {
      type: "button",
      class: "mod-requirements",
      title,
      "aria-label": title,
      onclick: (e) => {
        // it sits on a list row's head, which expands the row when clicked
        e.stopPropagation();
        showRequirements(m.name);
      },
    },
    t("requirements-mark", { count: missing.length }),
  );
}

/** A mod's soft dependencies as a list, for its expanded row and the dialog. */
export function requirementsList(m) {
  const soft = m.softDependencies ?? [];
  const rows = [...soft.map((d) => requirementRow(m, d)), ...notNeededRows(m)];
  if (!rows.length) return null;
  return h("ul", { class: "requirements" }, rows);
}

/** The ids the user said mod `m` (`{ key }`) doesn't need, though its files say it does. */
export const notNeededOf = (m) => state.profile?.notNeeded?.[m.key] ?? [];

/**
 * What the user said mod `m` (a profile's mod or a dependency, `{ key,
 * name }`) doesn't need, though its own files say it does, as rows to
 * point out again; for a dependency's row, as a list of its own.
 */
export function notNeededRows(m) {
  return notNeededOf(m).map((need) =>
    h(
      "li",
      { class: "ignored", "data-need": need },
      h(
        "div",
        { class: "requirement-head" },
        h("span", { class: "requirement-name" }, need),
        h("span", { class: "requirement-need left-out" }, t("requirements-not-needed")),
        h(
          "span",
          { class: "requirement-actions" },
          h(
            "button",
            {
              type: "button",
              title: t("requirements-needed-again-title", { mod: m.name, need }),
              onclick: (e) => setNeeded(m, need, e.target),
            },
            t("requirements-needed-again"),
          ),
        ),
      ),
    ),
  );
}

/** Has `need` pointed out for `m` again while it's missing. */
async function setNeeded(m, need, button) {
  button.disabled = true;
  try {
    const profile = await run("set_needed", { id: state.profile.id, need, keys: [m.key] });
    status(t("requirements-needed-again-done", { mod: m.name, need }));
    changed(profile);
  } catch {
    button.disabled = false;
  }
}

function requirementRow(m, d) {
  if (d.leftOut) return leftOutRow(m, d);
  const page = d.summary?.url ?? d.url;
  const need = t(d.need === "optional" ? "requirements-optional" : "requirements-maybe");
  const same = d.installed && d.installed.toLocaleLowerCase(lang) === labelOf(d).toLocaleLowerCase(lang);
  const have = d.installed
    ? h(
        "span",
        { class: "requirement-have" },
        same ? t("requirements-have") : t("requirements-have-as", { mod: d.installed }),
      )
    : d.ignored
      ? h("span", { class: "muted" }, t("requirements-ignored"))
      : h("span", { class: d.need === "unknown" ? "requirement-missing" : "muted" }, t("requirements-missing"));
  const actions = !d.installed && [
    !d.ignored &&
      d.key &&
      h(
        "button",
        {
          type: "button",
          title: t("requirements-add-title", { mod: labelOf(d) }),
          onclick: (e) => addRequirement(d, e.target),
        },
        t("requirements-add"),
      ),
    h(
      "button",
      {
        type: "button",
        title: t(d.ignored ? "requirements-unignore-title" : "requirements-ignore-title"),
        onclick: (e) => setIgnored(m, d, !d.ignored, e.target),
      },
      t(d.ignored ? "requirements-unignore" : "requirements-ignore"),
    ),
  ];
  return h(
    "li",
    { class: d.installed ? "have" : d.ignored ? "ignored" : "", "data-ident": d.ident },
    h(
      "div",
      { class: "requirement-head" },
      h("span", { class: "requirement-name" }, link(page, labelOf(d))),
      h("span", { class: `requirement-need ${d.need}` }, need),
      have,
      // the page's own note on it, kept to one short line
      d.notes && h("span", { class: "requirement-notes muted", title: d.notes }, d.notes),
      h("span", { class: "requirement-actions" }, actions),
    ),
  );
}

/** A required one the profile goes without, which can be put back. */
function leftOutRow(m, d) {
  const page = d.summary?.url ?? d.url;
  return h(
    "li",
    { class: "ignored", "data-ident": d.ident },
    h(
      "div",
      { class: "requirement-head" },
      h("span", { class: "requirement-name" }, link(page, labelOf(d))),
      h("span", { class: "requirement-need left-out" }, t("requirements-left-out")),
      d.installed && h("span", { class: "requirement-have" }, t("requirements-have-as", { mod: d.installed })),
      h(
        "span",
        { class: "requirement-actions" },
        h(
          "button",
          {
            type: "button",
            title: t("requirements-put-back-title", { mod: m.name }),
            onclick: (e) => putBack(m, d, e.target),
          },
          t("requirements-put-back"),
        ),
      ),
    ),
  );
}

/** The mod named `name` in the open profile, as it is now. */
const modNamed = (name) => state.profile?.mods.find((m) => m.name === name);

let shownIn = null;

function showRequirements(name) {
  shownIn = name;
  fillDialog();
  const dialog = $("#requirements-dialog");
  if (!dialog.open) {
    dialog.showModal();
    reopens(dialog, () => showRequirements(name));
  }
}

function fillDialog() {
  const m = shownIn && modNamed(shownIn);
  if (!m) {
    $("#requirements-dialog").close();
    return;
  }
  $("#requirements-title").textContent = t("requirements-title-mod", { mod: m.name });
  const soft = m.softDependencies ?? [];
  const unsureToo = soft.some((d) => d.need === "unknown");
  const optionalToo = soft.some((d) => d.need === "optional" && !d.leftOut);
  const leftOutToo = soft.some((d) => d.leftOut);
  const intro = [
    unsureToo && t("requirements-intro-unsure"),
    optionalToo && t("requirements-intro-optional"),
    leftOutToo && t("requirements-intro-left-out"),
    notNeededOf(m).length > 0 && t("requirements-intro-not-needed"),
    t("requirements-intro"),
  ].filter(Boolean);
  $("#requirements-body").replaceChildren(h("p", { class: "muted" }, intro.join(" ")), requirementsList(m));
}

$("#requirements-dialog").addEventListener("close", () => {
  shownIn = null;
});

/** Shows `profile` once a change to it is done, and the dialog with it. */
function changed(profile) {
  if (state.profile?.id !== profile.id) return;
  showProfile(profile);
  if (shownIn) fillDialog();
}

async function addRequirement(d, button) {
  const [source, ...rest] = d.key.split(":");
  button.disabled = true;
  const { id } = state.profile;
  status(t("requirements-adding", { mod: labelOf(d) }));
  try {
    const added = await run("add_mod", { id, source, modId: rest.join(":") });
    status(t("requirements-added", { mod: added.name }));
    changed(added.profile);
  } catch {
    button.disabled = false;
  }
}

async function setIgnored(m, d, ignored, button) {
  button.disabled = true;
  try {
    const profile = await run("set_ignored", { id: state.profile.id, name: m.name, ident: d.ident, ignored });
    status(
      t(ignored ? "requirements-now-ignored" : "requirements-now-unignored", { mod: m.name, requirement: labelOf(d) }),
    );
    changed(profile);
  } catch {
    button.disabled = false;
  }
}

/** Installs `d`, which `m` went without, with it again. */
async function putBack(m, d, button) {
  button.disabled = true;
  status(t("requirements-putting-back", { mod: m.name, requirement: labelOf(d) }));
  try {
    const profile = await run("set_without", {
      id: state.profile.id,
      name: m.name,
      dependency: d.key,
      without: false,
    });
    status(t("requirements-put-back-done", { mod: m.name, requirement: labelOf(d) }));
    changed(profile);
  } catch {
    button.disabled = false;
  }
}

// Locking a mod for the first time says what it may need, once. It's kept
// in Activity's Needs you, since the status bar moves on quickly, until
// dismissed or until the mod has nothing left to point out (each is added or
// ignored).

/** The mods that said what they may need, as { profile, name, missing }. */
let notices = [];

listen("patchwork://event", ({ payload: e }) => {
  if (e.kind !== "maybeNeeded") return;
  notices = notices.filter((n) => n.profile !== e.profile || n.name !== e.name);
  notices.push({ profile: e.profile, name: e.name, missing: e.missing });
  renderNotices();
});

/**
 * The names of what of `n.missing` is still to add or ignore. The event can
 * come before the profile shown has the mod or its soft dependencies, so
 * one it doesn't know of yet still counts.
 */
function stillMissing(n) {
  const soft = modNamed(n.name)?.softDependencies ?? [];
  return n.missing.flatMap((label) => {
    // the core's label, which doesn't look at the summary
    const d = soft.find((d) => (d.name ?? d.key ?? d.url) === label);
    if (!d) return [label];
    return d.installed || d.ignored ? [] : [labelOf(d)];
  });
}

/** Gives Activity the open profile's notices, dropping the ones with
 * nothing left. */
export function renderNotices() {
  const p = state.profile;
  const items = [];
  notices = notices.filter((n) => {
    if (n.profile !== p?.id) return true;
    const missing = stillMissing(n);
    if (!missing.length) return false;
    items.push({
      severity: "notice",
      kind: "maybeNeeded",
      message: t("requirements-notice", { mod: n.name, mods: andList(missing) }),
      profile: n.profile,
      mods: [n.name],
      buttons: () =>
        h(
          "button",
          { type: "button", title: t("requirements-review-title"), onclick: () => showRequirements(n.name) },
          t("requirements-review"),
        ),
      dismiss: () => {
        notices = notices.filter((o) => o !== n);
        renderNotices();
      },
    });
    return true;
  });
  activity.problems("notices", items);
}
