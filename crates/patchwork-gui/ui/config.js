// The Mod config tab, for games with config files (like the ones BepInEx makes
// for each mod): every config file the profile could deploy, each opening
// the options dialog (form.js) on its settings. The profile only keeps the
// settings changed, and deploying applies them; settings changed in game
// are read back before the next deploy. Which files are config, and how
// they're read, is up to the game's data and extensions.

import { $, gearIcon, h } from "./dom.js";
import { run, state } from "./state.js";
import { showConfig, showOptions } from "./form.js";
import { showProfile } from "./profile.js";
import { andList, t } from "./i18n.js";
import { openTake } from "./send.js";

/** The tab key for the Mod config tab. */
export const CONFIG_TAB = "config";

/** The latest load, so an older one finishing late is ignored. */
let loads = 0;
/** The files last loaded, for filtering without loading again. */
let files = [];

/** Loads and shows the open profile's config files. */
export async function openConfig() {
  const p = state.profile;
  if (!p?.hasConfig) return;
  const seq = ++loads;
  $("#config-files").replaceChildren(h("li", { class: "muted" }, t("config-looking")));
  let found;
  try {
    found = await run("config_files", { id: p.id });
  } catch (e) {
    if (seq === loads) $("#config-files").replaceChildren(h("li", { class: "error" }, String(e)));
    return;
  }
  if (seq !== loads || state.profile?.id !== p.id || state.tab !== CONFIG_TAB) return;
  files = found;
  renderConfig();
}

function renderConfig() {
  const filter = $("#config-filter").value.trim().toLowerCase();
  const shown = files.filter(
    (f) =>
      !filter ||
      [f.path, f.title, f.mod, f.owner].some((s) => s?.toLowerCase().includes(filter)),
  );
  $("#config-empty").hidden = files.length > 0;
  $("#config-files").replaceChildren(
    ...shown.map((f) =>
      h(
        "li",
        {
          class: f.missing ? "config-file missing" : "config-file",
          // The whole row opens it, badges and gaps included; the button
          // is there for the keyboard. Other buttons (Forget) do their own.
          onclick: (e) => {
            if (!f.missing && !e.target.closest("button:not(.config-open)")) showConfig(f);
          },
        },
        h(
          "button",
          {
            type: "button",
            class: "config-open",
            disabled: f.missing,
            title: t(f.missing ? "config-missing-title" : "config-open-title"),
          },
          h("span", { class: "config-title" }, f.title ?? f.path.split("/").pop()),
          h("span", { class: "config-path muted" }, f.path),
        ),
        (f.mod ?? f.owner) &&
          h(
            "span",
            {
              class: "badge",
              title: f.mod ? t("config-mod-copy", { mod: f.mod }) : t("config-owner-title", { mod: f.owner }),
            },
            f.mod ?? f.owner,
          ),
        f.edited && h("span", { class: "badge config-edited" }, t(f.missing ? "config-not-there" : "config-changed")),
        f.sets?.length > 0 &&
          h(
            "span",
            {
              class: "badge",
              title: t("config-sets-title", { count: f.sets.length, sets: andList(f.sets) }),
            },
            f.sets.join(", "),
          ),
        f.edited &&
          f.missing &&
          h(
            "button",
            {
              type: "button",
              class: "config-forget",
              onclick: () => forget(f),
            },
            t("config-forget"),
          ),
      ),
    ),
  );
}

/** Forgets the settings changed in a file that isn't there any more. */
async function forget(f) {
  // Showing the profile again loads the tab again.
  showProfile(await run("set_config", { id: state.profile.id, path: f.path, answers: null }));
}

$("#config-filter").addEventListener("input", renderConfig);
$("#config-from-code").addEventListener("click", () => openTake());

// Each mod's own settings: a button on its card, and a chip for each on its
// list row. They cover all of the mod's settings: its sets of choices (like SMF's options or a FOMOD
// installer, from the profile) and the config files for it (see `owner` in
// config_files), which are loaded in the background after the profile is,
// like its conflicts. They only show when there's something. A card's
// button opens one thing straight away, or a menu of them.

/** Each mod's config files by name, for the profile they were loaded for. */
let owned = { id: null, byMod: new Map() };

/** The settings button of each mod on screen, and the mod, by name. */
const buttons = new Map();

/** The settings chips of each mod on screen, and the mod, by name. */
const chipLists = new Map();

/** The latest owner load, so an older one finishing late is ignored. */
let ownerLoads = 0;

/** Loads which config files are each of the open profile's mods'. */
export async function loadModConfigs() {
  const p = state.profile;
  if (!p) return;
  const seq = ++ownerLoads;
  let list = [];
  if (p.hasConfig) {
    try {
      list = await run("config_files", { id: p.id });
    } catch {
      // the game isn't set up, say; the Mod config tab tells why
    }
  }
  if (seq !== ownerLoads || state.profile?.id !== p.id) return;
  const byMod = new Map();
  for (const f of list) {
    if (f.owner && !f.missing) byMod.set(f.owner, [...(byMod.get(f.owner) ?? []), f]);
  }
  owned = { id: p.id, byMod };
  for (const [name, { button, m }] of buttons) {
    if (button.isConnected) fillSettings(button, m);
    else buttons.delete(name);
  }
  for (const [name, { el, m }] of chipLists) {
    if (el.isConnected) fillChips(el, m);
    else chipLists.delete(name);
  }
}

const filesOwned = () => (owned.id === state.profile?.id ? owned.byMod : new Map());

/** The settings a mod has: its installer options and the config files it owns. */
export function settingsOf(m) {
  const fileName = (f) => f.title ?? f.path.split("/").pop();
  const all = [
    ...(m.options ?? []).map((o) => ({
      label: o.title,
      about: t("config-pick-options", { title: o.title }),
      open: () => showOptions(m, o),
    })),
    ...(filesOwned().get(m.name) ?? []).map((f) => ({
      label: fileName(f),
      about: f.edited ? t("config-changed-here", { path: f.path }) : f.path,
      edited: f.edited,
      open: () => showConfig(f),
      path: f.path,
    })),
  ];
  // Files with the same title are told apart by the folders they're in,
  // less those they all share: config/debugify.json and
  // config/yosbr/config/debugify.json are "debugify.json" and
  // "debugify.json (yosbr/config)".
  for (const s of all) {
    const same = all.filter((other) => other.path && other.label === s.label);
    if (!s.path || same.length < 2) continue;
    const dirs = same.map((o) => o.path.split("/").slice(0, -1));
    let shared = 0;
    while (dirs.every((d) => shared < d.length && d[shared] === dirs[0][shared])) shared++;
    const folder = s.path.split("/").slice(shared, -1).join("/");
    if (folder) s.shown = t("config-same-title", { title: s.label, folder });
  }
  for (const s of all) s.label = s.shown ?? s.label;
  return all;
}

/** A mod's settings button (a cog), hidden while it has none. */
export function settingsButton(m) {
  const button = h(
    "button",
    { type: "button", class: "mod-settings", hidden: true, "aria-haspopup": "menu" },
    gearIcon(),
  );
  button.addEventListener("click", (e) => {
    // it sits on a list row, which expands when clicked
    e.stopPropagation();
    const all = settingsOf(m);
    if (all.length === 1) all[0].open();
    else if (all.length > 1) openMenu(button, all);
  });
  buttons.set(m.name, { button, m });
  fillSettings(button, m);
  return button;
}

function fillSettings(button, m) {
  const all = settingsOf(m);
  button.hidden = !all.length;
  button.classList.toggle("edited", all.some((s) => s.edited));
  button.title =
    all.length === 1
      ? t("config-button-one", { mod: m.name, setting: all[0].label, about: all[0].about })
      : t("config-button-many", { mod: m.name, settings: all.map((s) => s.label).join(", ") });
  button.setAttribute("aria-label", button.title);
}

/**
 * A mod's settings for its list row: a chip for each, named, so it's plain
 * what's there without opening anything. While the row's closed, only the
 * ones changed here keep their chips (.quiet ones are hidden, see
 * default.css), and one gear stands for the rest, opening one or a menu
 * of them. Empty while it has none.
 */
export function settingsChips(m) {
  const el = h("span", { class: "setting-chips" });
  chipLists.set(m.name, { el, m });
  fillChips(el, m);
  return el;
}

function fillChips(el, m) {
  const all = settingsOf(m);
  const rest = all.filter((s) => !s.edited);
  const gear =
    rest.length > 0 &&
    h(
      "button",
      {
        type: "button",
        class: "setting-chips-more",
        title:
          rest.length === 1
            ? t("config-button-one", { mod: m.name, setting: rest[0].label, about: rest[0].about })
            : t("config-button-many", { mod: m.name, settings: rest.map((s) => s.label).join(", ") }),
        "aria-haspopup": rest.length > 1 ? "menu" : null,
        onclick: (e) => {
          // it sits on a list row, which expands when clicked
          e.stopPropagation();
          if (rest.length === 1) rest[0].open();
          else openMenu(e.currentTarget, rest);
        },
      },
      gearIcon(),
    );
  if (gear) gear.setAttribute("aria-label", gear.title);
  el.replaceChildren(
    ...all.map((s) =>
      h(
        "button",
        {
          type: "button",
          class: s.edited ? "setting-chip edited" : "setting-chip quiet",
          title: s.about,
          "aria-label": t("config-chip-label", { mod: m.name, setting: s.label }),
          onclick: (e) => {
            // it sits on a list row, which expands when clicked
            e.stopPropagation();
            s.open();
          },
        },
        gearIcon(),
        h("span", {}, s.label),
      ),
    ),
    ...(gear ? [gear] : []),
  );
}

// The menu a settings button opens when there's more than one thing. It's
// put on the page itself, so a card's edges don't cut it off.

/** The open menu, if any. */
let menu = null;

function closeMenu() {
  menu?.remove();
  menu = null;
}

function openMenu(button, all) {
  closeMenu();
  menu = h(
    "div",
    { class: "settings-menu", role: "menu" },
    all.map((s) =>
      h(
        "button",
        {
          type: "button",
          role: "menuitem",
          class: s.edited ? "edited" : null,
          title: s.about,
          onclick: () => {
            closeMenu();
            s.open();
          },
        },
        s.label,
      ),
    ),
  );
  document.body.append(menu);
  // below the button, or above it if there isn't room, kept on screen
  const at = button.getBoundingClientRect();
  const { offsetWidth: w, offsetHeight: ht } = menu;
  const left = Math.max(4, Math.min(at.right - w, innerWidth - w - 4));
  const top = at.bottom + 4 + ht > innerHeight ? Math.max(4, at.top - 4 - ht) : at.bottom + 4;
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;
  menu.querySelector("button").focus();
}

document.addEventListener("click", (e) => {
  if (menu && !menu.contains(e.target)) closeMenu();
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && menu) closeMenu();
});
// it'd be left behind on scrolling
document.addEventListener("scroll", closeMenu, true);
