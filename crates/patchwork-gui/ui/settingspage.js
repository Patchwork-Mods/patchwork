// Settings: one page for every place settings apply to, each a part of
// its own (a .settings-scope in #settings-dialog): Patchwork's own
// (settings.js), a game's (games.js) and the open profile's (setup.js).
// The nav on the left lists each part's sections under its name: always
// Patchwork's, then the game's when there's one in view (the open one, or
// the one whose card it was opened from), then the open profile's.
//
// The gears and Ctrl+, open it where the user is (openSettingsHere()):
// on the open profile, the game's home page or the game picker. Each part
// fills itself in the first time it's shown each time the page opens
// (its `load`), and saves and undoes on its own (see autosave.js).

import { $, h } from "./dom.js";
import { errorText, state, status } from "./state.js";
import { autosave } from "./autosave.js";
import { openPage } from "./page.js";
import { reopens } from "./nav.js";
import { t } from "./i18n.js";
import { advanced, onAdvanced } from "./advanced.js";

const dialog = $("#settings-dialog");
const groups = $("#settings-nav-groups");

/**
 * Each part, by name ("app", "game", "profile"), in the nav's order:
 * `{ root, sections(context), title(context), load(context) }`, where
 * `sections` lists `[key, message id]` for its nav (or `[key, message id,
 * { advanced: true }]` for one only listed while Settings → Advanced is
 * on, or while it's showing, say opened by a blocker's fix), `title` is its
 * name there and `load` fills it in for `context`.
 */
const scopes = new Map();

/** What the page is about: the game's id and the profile's, if any. */
let context = { game: null, profile: null };
/** The part and section showing, as `{ scope, tab }`. */
let shown = { scope: "app", tab: null };
/** The parts filled in since the page opened (or its context changed). */
const loaded = new Set();
/** The section each part was last left on, to open it there again. */
const lastTab = new Map();

/** Adds part `name` to the page; see `scopes`. Its root is `#settings-<name>`. */
export function defineScope(name, spec) {
  const root = $(`#settings-${name}`);
  scopes.set(name, { root, ...spec });
  // undoing something in another section shows that section
  root.addEventListener("tab", (e) => {
    if (shown.scope !== name || shown.tab === e.detail) return;
    shown = { scope: name, tab: e.detail };
    lastTab.set(name, e.detail);
    renderNav();
  });
}

/** Part `spec`'s sections the nav lists now; see `scopes`. */
function listed(spec, name) {
  return spec
    .sections(context)
    .filter(([tab, , opts]) => !opts?.advanced || advanced() || (shown.scope === name && shown.tab === tab));
}

/** Whether part `name` has anything to be about in `context`. */
const available = (name) => name === "app" || !!context[name];

/** The game and profile the page would be about, from where the user is,
 *  or about game `game` if given (from its card, say). */
function contextFor(game) {
  const picker = !$("#games-screen").hidden;
  const id = game ?? (picker ? null : state.game);
  const profile = !picker && id && state.profile?.game === id ? state.profile.id : null;
  return { game: id ?? null, profile };
}

/** Whether the page is open on part `name`. */
export const showing = (name) => dialog.open && shown.scope === name;

/** The game the page is about, if any. */
export const shownGame = () => context.game;

/**
 * Opens Settings on part `scope` ("app", "game" or "profile"), at section
 * `tab` if given, otherwise where that part was last left. It's about
 * `game` if given, otherwise where the user is; while it's open, it stays
 * about what it was opened on. A part that can't be shown (a profile's,
 * with none open) gives way to the one before it.
 */
export async function openSettingsPage({ scope = "app", tab, game } = {}) {
  const next = dialog.open && game === undefined ? context : contextFor(game);
  if (!dialog.open || next.game !== context.game || next.profile !== context.profile) loaded.clear();
  context = next;
  if (scope === "profile" && !context.profile) scope = "game";
  if (scope === "game" && !context.game) scope = "app";
  await show(scope, tab);
  openPage(dialog);
  const about = context.game;
  reopens(dialog, () => openSettingsPage({ ...shown, game: about }).catch(() => {}));
}

/** Opens Settings where the user is: on the open profile, the game (on its
 *  home page) or Patchwork's own (on the game picker). */
export function openSettingsHere() {
  const where = contextFor();
  const overview = !$("#profile-overview").hidden;
  const scope = where.profile && !overview ? "profile" : where.game ? "game" : "app";
  return openSettingsPage({ scope });
}

/** Shows section `tab` of part `scope` (by default where it was left),
 *  filling the part in first if it hasn't been since the page opened. */
async function show(scope, tab) {
  const spec = scopes.get(scope);
  const sections = spec.sections(context);
  // asked for by name, any; where it was left, only one that's listed
  const left = listed(spec, scope);
  tab =
    [tab].find((key) => sections.some(([k]) => k === key)) ??
    [lastTab.get(scope)].find((key) => left.some(([k]) => k === key)) ??
    left[0][0];
  if (!loaded.has(scope)) {
    loaded.add(scope);
    try {
      await spec.load(context);
    } catch (err) {
      loaded.delete(scope);
      throw err;
    }
  }
  const before = shown.scope;
  for (const [name, other] of scopes) other.root.hidden = name !== scope;
  shown = { scope, tab };
  lastTab.set(scope, tab);
  autosave(spec.root).selectTab(tab);
  renderNav();
  if (before !== scope) dialog.dispatchEvent(new CustomEvent("scope", { detail: scope }));
  dialog.scrollTop = 0;
}

/** Shows `tab` of `scope`, saying in the status bar if it can't be. */
function pick(scope, tab) {
  show(scope, tab).catch((err) => status(errorText(err), true));
}

/** The nav: each part that's about something, with its sections, and the
 *  showing part's header (its name and the section's). */
function renderNav() {
  const group = ([name, spec]) => {
    const title = spec.title(context);
    return h(
      "div",
      { class: "settings-nav-group", "data-scope": name },
      h("h3", { class: "settings-nav-title", title }, title),
      ...listed(spec, name).map(([tab, id]) =>
        h(
          "button",
          {
            type: "button",
            "data-tab": tab,
            "aria-current": shown.scope === name && shown.tab === tab ? "page" : null,
            onclick: () => pick(name, tab),
          },
          t(id),
        ),
      ),
    );
  };
  groups.replaceChildren(...[...scopes].filter(([name]) => available(name)).map(group));
  const spec = scopes.get(shown.scope);
  const section = spec.sections(context).find(([k]) => k === shown.tab);
  spec.root.querySelector(".settings-scope-name").textContent = spec.title(context);
  spec.root.querySelector(".settings-title h2").textContent = section ? t(section[1]) : "";
}

/**
 * Catches the page up with the open profile, if it's open: it's about the
 * one shown now (another, once one is duplicated or deleted, say), and the
 * profile's part is filled in again if it's showing. Called each time a
 * profile is shown (see renderTabs() in browse.js).
 */
export function profileChanged() {
  if (!dialog.open || !context.game) return;
  const profile = state.profile?.game === context.game ? state.profile.id : null;
  if (profile !== context.profile) {
    context = { ...context, profile };
    loaded.delete("profile");
  }
  if (shown.scope !== "profile") return renderNav();
  if (!profile) return pick("game");
  if (!loaded.has("profile")) return pick("profile", shown.tab);
  scopes.get("profile").load(context).catch(() => {});
  renderNav();
}

/**
 * Fills the showing part in again from what's saved (F5), unless a text box
 * in it has typing that isn't saved yet, which that would lose. Gives
 * whether it did.
 */
export async function reloadSettings() {
  if (!dialog.open) return false;
  const typing = [...dialog.querySelectorAll("input, textarea")].some(
    (el) => !["checkbox", "radio", "range", "color", "button"].includes(el.type) && el.value !== el.defaultValue,
  );
  if (typing) return false;
  loaded.delete(shown.scope);
  await show(shown.scope, shown.tab);
  return true;
}

/** Says the nav's names again, after a part's name changes. */
export function renameScopes() {
  if (dialog.open) renderNav();
}

// sections come and go with Advanced
onAdvanced(() => {
  if (dialog.open) renderNav();
});

dialog.querySelector(".settings-nav .back").addEventListener("click", () => dialog.close());
dialog.addEventListener("close", () => loaded.clear());

// Ctrl+, opens Settings from anywhere but another dialog, as in most apps.
document.addEventListener("keydown", (e) => {
  if (e.key !== "," || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.defaultPrevented) return;
  if (document.querySelector("dialog[open]:not(.page)")) return;
  e.preventDefault();
  openSettingsHere().catch((err) => status(errorText(err), true));
});

for (const gear of ["#app-settings", "#game-settings", "#overview-settings"]) {
  $(gear).addEventListener("click", () => openSettingsHere().catch((err) => status(errorText(err), true)));
}
