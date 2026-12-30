// A mod's choices, from the button on its card or row for them (Installer,
// for a FOMOD installer): a page at a time, like the installers mods were
// made for. Also a config file's settings, from the Mod config tab (config.js),
// which are one page of fields. Each change is worked out again by main.rs (the extension in
// core), since picks can show or hide later pages and change what can be
// picked. Nothing's saved until the last page's Save; until then, Ctrl+Z
// and Ctrl+Shift+Z take changes back and make them again. Nothing here knows
// what the choices are for; it draws the form core hands it: groups of items
// to pick, or of fields to set. A config file's settings can come from the
// shared folders (sets) the profile includes. On a synced profile, each
// setting is either synced (everyone has the profile's value) or the
// person's own (the default, kept in its personal layer, only on their
// computers); core saves each where its state says. A row's, a group's and
// the file's ⋯ menus sync them or stop syncing them (sync_config_settings),
// and the chips above show only those changed or synced. A synced setting
// the game changed on this computer is ⟳ ⚠ Out of sync until it's deployed
// again; its ⋯ makes the game's value everyone's or puts the profile's back
// (settle_config_in_game, core's in_game.rs). A synced profile's own values
// are its defaults (the view's `defaults`), which everyone without one of
// their own has: ⋯ makes the person's own the profile's
// (make_config_default), and a row's Reset goes back to the profile's
// default or the mod's (a change like any other, until it's saved).
//
// A row's, a group's and the file's ⋯ also add their settings, as they're
// shown, to the settings to send (send.js), whose tray is at the bottom.
//
// What's saved can change while the form's open: another computer syncing
// the profile changes a setting, say. The form then shows what's saved now,
// with the person's own changes not saved yet still over it (reload()), and
// saving sends only those changes over what's saved by then (latest()), so a
// form opened before someone else's change doesn't put it back.

import { $, h } from "./dom.js";
import { colorPicker } from "./colorpick.js";
import { errorText, invoke, listen, run, state, status } from "./state.js";
import { deployProfile } from "./deploy.js";
import { popupMenu } from "./menu.js";
import { showProfile } from "./profile.js";
import { refreshList } from "./list.js";
import { reopens } from "./nav.js";
import { addToSend, renderTray, sendNow } from "./send.js";
import { t } from "./i18n.js";

/**
 * The form being shown: the mod and choices it's for (or the config file's
 * `path`), what's picked so far, the page that's showing, and the pictures
 * already fetched, by path in the mod.
 */
let open = null;
/** The latest load, so an older one finishing late is ignored. */
let loads = 0;

/** Past this many groups on a page, they fold away (all but the first),
 * like a shader pack's many pages. They do too when some are within
 * others. */
const FOLD_PAST = 3;
/** Past this many settings on a page, there's a box to filter them. */
const FILTER_PAST = 20;

/** The message saying how many of a group's choices can be picked. */
const RULES = {
  exactlyOne: "options-rule-exactly-one",
  atMostOne: "options-rule-at-most-one",
  atLeastOne: "options-rule-at-least-one",
  all: "options-rule-all",
  any: "options-rule-any",
};

/** The message for each badge a choice can have. */
const STATES = {
  required: "options-state-required",
  recommended: "options-state-recommended",
  notUsable: "options-state-not-usable",
  couldBeUsable: "options-state-could-be-usable",
};

/** Mod `key` in the open profile, as it is now. */
const modKeyed = (key) => state.profile?.mods.find((m) => m.key === key);

/** Opens #options-dialog on `m`'s choices `options` (one of `m.options`),
 * starting from what's saved. */
export async function showOptions(m, options) {
  open = {
    id: state.profile.id,
    name: m.name,
    options: options.id,
    title: options.title,
    answers: null,
    // the answers as saved, when they were last loaded
    saved: null,
    view: null,
    page: 0,
    pictures: new Map(),
    // which folded groups are open, by foldKey(); the first is until it's
    // closed
    unfolded: new Map(),
    // the changes as they were before each one made since it was opened,
    // as ownChanges() gives them, to take back with Ctrl+Z (and those
    // taken back, for Ctrl+Shift+Z)
    past: [],
    future: [],
    // what the picture and description beside the groups are of (see
    // preview()), to show again once the form's drawn again
    previewing: null,
  };
  $("#options-title").textContent = t("options-mod-title", { mod: m.name, title: options.title });
  $("#options-page").textContent = "";
  $("#options-groups").replaceChildren(h("p", { class: "muted" }, t("options-loading")));
  $("#options-filter").value = "";
  $("#options-filter").hidden = true;
  preview(null);
  $("#options-warnings").replaceChildren();
  $("#options-summary").textContent = "";
  $("#options-show").hidden = true;
  $("#options-file-more").hidden = true;
  $("#options-next").disabled = true;
  $("#options-back").disabled = true;
  renderTray(false);
  $("#options-dialog").showModal();
  reopens($("#options-dialog"), () => {
    const cur = modKeyed(m.key);
    const opts = cur?.options?.find((o) => o.id === options.id);
    if (opts) return showOptions(cur, opts);
  });
  await load(null);
}

/** Opens #options-dialog on a config file's settings (one of those from
 * config_files in main.rs), starting from what's saved, showing those
 * `show` says (all, changed or synced). */
export async function showConfig(file, { show = "all" } = {}) {
  const name = file.title ?? file.path.split("/").pop();
  open = {
    id: state.profile.id,
    name,
    path: file.path,
    title: null,
    answers: null,
    // the answers as saved, when they were last loaded
    saved: null,
    // whether there are changes not saved yet
    dirty: false,
    // which settings are shown: all, changed or synced
    show,
    view: null,
    page: 0,
    pictures: new Map(),
    // which folded groups are open, by foldKey(); the first is until it's
    // closed
    unfolded: new Map(),
    // the changes as they were before each one made since it was opened,
    // as ownChanges() gives them, to take back with Ctrl+Z (and those
    // taken back, for Ctrl+Shift+Z)
    past: [],
    future: [],
    // what the picture and description beside the groups are of (see
    // preview()), to show again once the form's drawn again
    previewing: null,
  };
  $("#options-title").textContent = t("config-title", { file: name });
  $("#options-page").textContent = file.path;
  $("#options-groups").replaceChildren(h("p", { class: "muted" }, t("options-loading")));
  $("#options-filter").value = "";
  $("#options-filter").hidden = true;
  preview(null);
  $("#options-warnings").replaceChildren();
  $("#options-summary").textContent = "";
  $("#options-show").hidden = true;
  $("#options-file-more").hidden = true;
  $("#options-next").disabled = true;
  $("#options-back").disabled = true;
  renderTray(true);
  $("#options-dialog").showModal();
  const opened = open;
  reopens($("#options-dialog"), () => showConfig(file, { show: opened.show }));
  await load(null);
}

/** The form `cur` is of, worked out for `answers` (what's saved, if
 * null), by `call` (run, or invoke where a blocker shouldn't be shown). */
async function formFor(cur, answers, call = run) {
  return cur.path
    ? { ...(await call("config_form", { id: cur.id, path: cur.path, answers })), pictures: {} }
    : await call("mod_options", {
        id: cur.id,
        name: cur.name,
        options: cur.options,
        answers,
        have: [...cur.pictures.keys()],
      });
}

/** Works out the form for `answers` (what's saved, if null) and shows it. */
async function load(answers) {
  const cur = open;
  const seq = ++loads;
  let view;
  try {
    view = await formFor(cur, answers);
  } catch (e) {
    if (cur === open) $("#options-groups").replaceChildren(h("p", { class: "error" }, String(e)));
    return;
  }
  if (seq !== loads || cur !== open) return;
  if (answers === null) cur.saved = view.form.answers;
  showView(cur, view);
}

/** Shows `view`, the form worked out for `cur`. */
function showView(cur, view) {
  for (const [path, src] of Object.entries(view.pictures)) cur.pictures.set(path, src);
  cur.view = view;
  cur.answers = view.form.answers;
  cur.page = Math.max(0, Math.min(cur.page, view.form.pages.length - 1));
  render();
}

/** What's different in answers `now` from `saved`: each group's picks, if
 * they're different, and the values that are (undefined where one's gone). */
function ownChanges(now, saved) {
  const was = new Map(saved.map((a) => [a.group, a]));
  const sorted = (items) => [...(items ?? [])].sort();
  const changes = [];
  for (const a of now) {
    const b = was.get(a.group);
    const items = same(sorted(a.items), sorted(b?.items)) ? null : a.items;
    const [av, bv] = [a.values ?? {}, b?.values ?? {}];
    const values = {};
    for (const k of new Set([...Object.keys(av), ...Object.keys(bv)])) {
      if (!same(av[k], bv[k])) values[k] = av[k];
    }
    if (items || Object.keys(values).length) changes.push({ group: a.group, items, values });
  }
  return changes;
}

/** Answers `saved` with `changes` (from ownChanges()) over them. */
function withChanges(saved, changes) {
  const answers = saved.map((a) => ({ ...a, items: [...(a.items ?? [])], values: { ...a.values } }));
  for (const c of changes) {
    let a = answers.find((x) => x.group === c.group);
    if (!a) answers.push((a = { group: c.group, items: [], values: {} }));
    if (c.items) a.items = c.items;
    for (const [k, v] of Object.entries(c.values)) {
      if (v === undefined) delete a.values[k];
      else a.values[k] = v;
    }
  }
  return answers;
}

/** What `cur`'s answers are to save: what's saved now, which may have
 * changed since the form was shown, with the person's changes over it. */
async function latest(cur) {
  const view = await formFor(cur, null);
  return withChanges(view.form.answers, ownChanges(cur.answers, cur.saved));
}

/** Takes in what's typed in the field with focus but not set yet, as
 * leaving it would, before the form's drawn again under it. */
function takeTyping() {
  const el = document.activeElement;
  if (!el?.dataset?.field || !$("#options-groups").contains(el)) return;
  if (!["text", "number"].includes(el.type) && el.tagName !== "TEXTAREA") return;
  if (el.value !== el.defaultValue) el.dispatchEvent(new Event("change"));
}

/** Shows the form again as it's saved now, keeping the person's changes
 * not saved yet over it. */
async function reload() {
  const cur = open;
  if (!cur?.view || !cur.saved) return;
  takeTyping();
  let fresh;
  try {
    fresh = await formFor(cur, null, invoke);
  } catch {
    return;
  }
  if (cur !== open) return;
  // as they are now, with any made while it was being fetched
  const changes = ownChanges(cur.answers, cur.saved);
  cur.saved = fresh.form.answers;
  cur.dirty = changes.length > 0;
  await load(withChanges(cur.saved, changes));
}

// Another computer changed the profile: someone may have changed what's
// shown.
listen("patchwork://synced", ({ payload: e }) => {
  if (e.changed && open && e.profile === open.id) reload();
});

function render() {
  const { view, page: at, name } = open;
  const form = view.form;
  const pages = form.pages;
  const page = pages[at];
  // Along with the name the choices give the mod, like an installer's, if
  // it's something else. A config file's is its own name, and the mod it's
  // from.
  if (open.path) {
    $("#options-title").textContent = view.mod
      ? t("config-title-from", { file: form.title, mod: view.mod })
      : t("config-title", { file: form.title });
  } else {
    const args = { mod: name, title: view.title, name: form.title };
    $("#options-title").textContent = t(
      form.title && form.title !== name ? "options-mod-title-named" : "options-mod-title",
      args,
    );
  }
  $("#options-page").textContent = page
    ? pages.length > 1
      ? t("options-step", { step: at + 1, steps: pages.length, page: page.title })
      : page.title
    : "";
  // Each change draws the form again, so the field that had focus gets it
  // back, as tabbing out of one changes it.
  const focused = document.activeElement?.dataset?.field;
  // Giving focus back previews what has it, which needn't be what was
  // shown (what the pointer's on, say).
  const previewing = open.previewing;
  $("#options-groups").replaceChildren(
    ...(page
      ? groupsView(page.groups)
      : [h("p", { class: "muted" }, t("options-none"))]),
    h("p", { id: "options-no-match", class: "muted", hidden: true }, t("options-no-match")),
  );
  if (focused) {
    const again = [...$("#options-groups").querySelectorAll("[data-field]")].find(
      (el) => el.dataset.field === focused,
    );
    again?.focus();
  }
  const fields = page?.groups.flatMap((g) => g.fields ?? []) ?? [];
  $("#options-filter").hidden = fields.length <= FILTER_PAST;
  filter();
  const still = previewing && previewed(page, previewing);
  if (still) preview(...still);
  else {
    const first = page?.groups.find((g) => g.fields?.length) ?? null;
    const picks = page?.groups.flatMap((g) => (g.items ?? []).map((i) => [i, g])) ?? [];
    const item = picks.find(([i]) => i.picked) ?? picks[0];
    if (item) preview(item[0], null, item[1]);
    else preview(fields[0] ?? null, first);
  }

  $("#options-warnings").replaceChildren(
    ...form.warnings.map((w) => h("li", { class: "warning" }, w)),
  );
  // core's summary, then a sentence of the window's
  $("#options-summary").textContent = [form.summary, view.saved || open.path ? "" : t("options-until-saved")]
    .filter(Boolean)
    .join(" ");
  renderShow(fields.length > 0);
  renderFileMore();
  $("#options-back").disabled = at === 0;
  // A form of one page, like a config file's, has nowhere to go back to.
  $("#options-back").hidden = pages.length <= 1;
  const last = at >= pages.length - 1;
  $("#options-next").textContent = t(last ? "options-save" : "options-next");
  $("#options-next").disabled = false;
  renderReset();
  renderTray(Boolean(open.path));
}

/** The shared set changes are saved in, if core saves them in one rather
 * than the profile. */
function savingIn() {
  const to = open.path && open.view.saveTo;
  return to && to !== "profile" ? open.view.sets.find((s) => s.id === to.set) : null;
}

/** "yes" if personal settings go to all the person's linked computers, for messages. */
const devices = () => (state.profile?.devicesLinked ? "yes" : "no");

/** Whether the open config file's profile is synced, so its settings are
 * each synced or the person's own. */
const syncedProfile = () => Boolean(open.path && state.profile?.synced);

/** Undo all changes, for what's saved where changes are being saved: on a
 * synced profile, the person's own. */
function renderReset() {
  const { view } = open;
  const set = savingIn();
  const mine = syncedProfile() && view.settings.some((s) => s.yours != null);
  $("#options-reset").hidden = open.path
    ? !(syncedProfile() ? mine : set ? set.edited : view.own)
    : !view.saved;
  $("#options-reset").textContent = t(open.path ? "options-undo-all" : "options-reset");
  $("#options-reset").title = !open.path
    ? t("options-reset-title")
    : syncedProfile() || set?.personal
      ? t("options-reset-personal-title")
      : set
        ? t("options-reset-set-title", { set: set.name })
        : t(view.sets.length ? "options-reset-sets-title" : "options-reset-config-title");
}

// What's synced. A place in the file is `{ group, setting }`, either left
// out for the whole file or a group, as core's Spot; the view's `synced`
// are the rules for the file (SyncRule in core), each a place with
// exceptions under it.

const depth = (at) => (at.group == null ? 0 : at.setting == null ? 1 : 2);

/** Whether `outer` is `at` or has it inside it. */
const covers = (outer, at) =>
  outer.group == null ||
  (outer.group === at.group && (outer.setting == null || outer.setting === at.setting));

/** Whether `at` is synced: what the most specific rule or exception over it
 * says, an exception winning a tie (as `is_synced` in core's synced.rs). */
function isSynced(at) {
  let best = null;
  const consider = (d, synced) => {
    if (!best || d > best.d || (d === best.d && best.synced && !synced)) best = { d, synced };
  };
  for (const rule of open.view.synced ?? []) {
    if (!covers(rule, at)) continue;
    consider(depth(rule), true);
    for (const e of rule.except ?? []) if (covers(e, at)) consider(depth(e), false);
  }
  return best?.synced ?? false;
}

/** Whether a rule syncs something over `at` (so if it isn't synced, it's an
 * exception), or anything inside it. */
const ruleOver = (at) => (open.view.synced ?? []).some((r) => covers(r, at) && depth(r) < depth(at));
const anyInside = (at) => (open.view.synced ?? []).some((r) => covers(at, r));

/** Syncs everything at `at` (named `name`) for everyone, or stops that,
 * saving what's changed but not saved first, so what's pinned is what's
 * shown, then shows the form again as it's saved. */
async function syncAt(at, sync, name) {
  const cur = open;
  try {
    const profile = await run("sync_config_settings", {
      id: cur.id,
      path: cur.path,
      at,
      sync,
      answers: cur.dirty ? await latest(cur) : null,
    });
    if (cur !== open) return;
    cur.dirty = false;
    status(t(sync ? "config-now-synced" : "config-sync-stopped", { name }));
    if (state.profile?.id === cur.id) showProfile(profile);
    await load(null);
  } catch (e) {
    status(errorText(e), true);
  }
}

/** Deals with what the game changed synced setting `at` (named `name`) to
 * on this computer: makes it everyone's (`share`), or deploys the profile,
 * putting the profile's value back. */
async function settleInGame(at, share, name) {
  const cur = open;
  try {
    const profile = await run("settle_config_in_game", { id: cur.id, path: cur.path, at, share });
    if (state.profile?.id === cur.id) showProfile(profile);
    if (share) status(t("config-in-game-shared", { name }));
    else await deployProfile(cur.id);
    if (cur === open) await load(null);
  } catch (e) {
    status(errorText(e), true);
  }
}

/** For a synced setting the game changed here, what to do about it. */
function inGameItems(at, name) {
  // Only config files have settings a game can change; mods' choices don't.
  if (!open.path) return [];
  const own = open.view.settings.find((s) => s.group === at.group && s.field === at.setting);
  if (own?.inGame == null) return [];
  return [
    open.view.canSync && { label: t("options-in-game-share"), run: () => settleInGame(at, true, name) },
    { label: t("options-in-game-put-back"), run: () => settleInGame(at, false, name) },
  ];
}

/** The ⋯ button for something with `items()` in its menu, or nothing if
 * it'd have none. */
function moreButton(items) {
  if (!items().some((i) => i && i !== "-")) return null;
  return h(
    "button",
    {
      type: "button",
      class: "options-more",
      title: t("options-more-title"),
      "aria-label": t("options-more-title"),
      "aria-haspopup": "menu",
      onclick: (e) => {
        // not the row's control, nor a fold's toggle
        e.preventDefault();
        e.stopPropagation();
        popupMenu(e.currentTarget, items());
      },
    },
    "⋯",
  );
}

/** Syncing or not, for a setting, a group or the file at `at`, named
 * `name`, where the profile lets this computer change that. */
function syncItems(at, name) {
  if (!open.path || !open.view.canSync) return [];
  const synced = isSynced(at);
  const whole = depth(at) === 2 ? "" : depth(at) === 1 ? "-group" : "-file";
  return [
    !synced && { label: t(`options-sync-keep${whole}`, { name }), run: () => syncAt(at, true, name) },
    (synced || (whole && anyInside(at))) && {
      label: t(`options-sync-stop${whole}`, { name }),
      run: () => syncAt(at, false, name),
    },
  ];
}

/** Adding everything at `at` (a setting, a group or the file), named
 * `name`, to the settings to send, as it's shown. */
function sendItems(at, name) {
  if (!open.path) return [];
  const whole = depth(at) === 2 ? "" : depth(at) === 1 ? "-group" : "-file";
  return [
    "-",
    {
      label: t(`options-send${whole}`, { name }),
      run: () => {
        const settings = {};
        for (const group of open.view.form.pages.flatMap((p) => p.groups)) {
          for (const field of group.fields ?? []) {
            if (field.type === "preset" || !covers(at, { group: group.id, setting: field.id })) continue;
            (settings[group.id] ??= {})[field.id] = field.value;
          }
        }
        // a whole file has nothing more to collect: it goes at once
        if (depth(at) === 0) sendNow(open.path, settings);
        else addToSend(open.path, settings);
      },
    },
  ];
}

/** Whether `a` and `b` are the same value. */
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** The profile's default for setting `field` in `group`, on a synced
 * profile: what whoever hasn't changed it has. */
const profileDefault = (group, field) =>
  syncedProfile() ? open.view.defaults?.[group.id]?.[field.id] : undefined;

/** Whether setting `field` in `group` has for its default what the mod
 * first wrote (its own copy, or what was first seen of the game's), since
 * the file doesn't name one: so it might not be the mod's real default. */
const firstSeen = (group, field) =>
  open?.path != null && open.view?.firstSeen?.[group.id]?.[field.id] !== undefined;

/** The saved state of setting `field` in `group`, if it has one. */
const ownState = (group, field) =>
  open.view.settings.find((s) => s.group === group.id && s.field === field.id);

/** Makes the person's own values for everything at `at` (named `name`) the
 * profile's defaults, saving what's changed but not saved first, then shows
 * the form again as it's saved. */
async function makeDefault(at, name) {
  const cur = open;
  try {
    const profile = await run("make_config_default", {
      id: cur.id,
      path: cur.path,
      at,
      answers: cur.dirty ? await latest(cur) : null,
    });
    if (cur !== open) return;
    cur.dirty = false;
    status(t("config-made-default", { name }));
    if (state.profile?.id === cur.id) showProfile(profile);
    await load(null);
  } catch (e) {
    status(errorText(e), true);
  }
}

/** Whether the person has values of their own at `at` (that aren't synced)
 * that could be the profile's defaults. */
function canMakeDefault(at) {
  if (!syncedProfile() || !open.view.canSync) return false;
  if (open.dirty) return true;
  return open.view.settings.some((s) => {
    const here = { group: s.group, setting: s.field };
    return s.yours != null && covers(at, here) && !isSynced(here);
  });
}

/** Making the person's own at `at` (a group or the file) the profile's
 * defaults. */
function defaultItems(at, name) {
  if (!open.path || !canMakeDefault(at)) return [];
  return [
    "-",
    {
      label: t(depth(at) === 1 ? "options-make-default-group" : "options-make-default-file", { name }),
      run: () => makeDefault(at, name),
    },
  ];
}

/** A setting's Reset, to the profile's default or the mod's, and making
 * the person's own the profile's default. `set` changes its value. */
function fieldDefaultItems(group, field, set) {
  if (!open.path || field.type === "preset") return [];
  const at = { group: group.id, setting: field.id };
  const synced = syncedProfile() && isSynced(at);
  if (synced && !open.view.canSync) return [];
  const profile = synced ? undefined : profileDefault(group, field);
  const mod = field.default;
  const own = ownState(group, field);
  return [
    "-",
    profile !== undefined &&
      !same(field.value, profile) && {
        label: t("options-reset-profile", { value: shown(field, profile) }),
        run: () => set(profile),
      },
    mod != null &&
      !same(field.value, mod) &&
      !(profile !== undefined && same(profile, mod)) && {
        label: firstSeen(group, field)
          ? t(synced ? "options-reset-first-everyone" : "options-reset-first", { value: shown(field, mod) })
          : t(synced ? "options-reset-mod-everyone" : "options-reset-mod", { value: shown(field, mod) }),
        run: () => set(mod),
      },
    syncedProfile() &&
      open.view.canSync &&
      !synced &&
      (own?.yours != null || (profile !== undefined && !same(field.value, profile))) && {
        label: t("options-make-default"),
        run: () => makeDefault(at, field.title),
      },
  ];
}

/** Whether setting `field` in `group` is changed: on a synced profile, from
 * the profile's default (so it's what the person changed, not what the
 * profile did); otherwise from the mod's default, or if the profile
 * changes it. */
function isChanged(group, field, own) {
  const profile = profileDefault(group, field);
  if (profile !== undefined) return !same(field.value, profile);
  return changed(field) || own?.yours != null || own?.profile != null;
}

/** The file's own ⋯, beside where it's deployed. */
function renderFileMore() {
  const button = $("#options-file-more");
  const items = () => [
    ...syncItems({}, open.view.form.title),
    ...defaultItems({}, open.view.form.title),
    ...sendItems({}, open.view.form.title),
  ];
  button.hidden = !items().some((i) => i && i !== "-");
  button.onclick = (e) => popupMenu(e.currentTarget, items());
}

/** The All / Changed / Synced chips, for a config file's fields; Synced
 * only on a synced profile. */
function renderShow(fields) {
  const box = $("#options-show");
  box.setAttribute("aria-label", t("options-show-label"));
  box.hidden = !open.path || !fields;
  if (box.hidden) return;
  if (!syncedProfile() && open.show === "synced") open.show = "all";
  for (const button of box.querySelectorAll("button")) {
    button.setAttribute("aria-pressed", String(button.dataset.show === open.show));
    if (button.dataset.show === "synced") button.hidden = !syncedProfile();
  }
}

$("#options-show").addEventListener("click", (e) => {
  const button = e.target.closest("button[data-show]");
  if (!button || !open?.view) return;
  open.show = button.dataset.show;
  renderShow(true);
  filter();
});

/** A group's items, as radio buttons or checkboxes. */
function groupView(group, index) {
  const single = group.pick === "exactlyOne" || group.pick === "atMostOne";
  const input = `options-group-${index}`;
  const items = group.items.map((item) => {
    const locked = item.state === "required" || item.state === "notUsable" || group.pick === "all";
    return h(
      "label",
      {
        class: item.state === "notUsable" ? "options-item disabled" : "options-item",
        onmouseenter: () => preview(item, null, group),
        onfocusin: () => preview(item, null, group),
      },
      h("input", {
        type: single ? "radio" : "checkbox",
        name: input,
        value: item.id,
        checked: item.picked,
        disabled: locked,
        onchange: () => pick(group, input),
      }),
      h("span", {}, item.title),
      STATES[item.state] && h("span", { class: "badge" }, t(STATES[item.state])),
    );
  });
  if (group.pick === "atMostOne") {
    items.push(
      h(
        "label",
        { class: "options-item" },
        h("input", {
          type: "radio",
          name: input,
          value: "",
          checked: !group.items.some((i) => i.picked),
          onchange: () => pick(group, input),
        }),
        h("span", { class: "muted" }, t("options-none-picked")),
      ),
    );
  }
  return h(
    "fieldset",
    { class: "options-group" },
    h("legend", {}, group.title),
    h("p", { class: "muted" }, RULES[group.pick] && t(RULES[group.pick])),
    ...items,
  );
}

/** Takes what's checked in a group into the answers and works them out
 * again. */
function pick(group, input) {
  const items = [...document.querySelectorAll(`input[name="${input}"]:checked`)]
    .map((i) => i.value)
    .filter(Boolean);
  answer(group, (a) => ({ ...a, items }));
}

/** Replaces `group`'s answer with what `change` makes of it (an empty one,
 * if it hasn't got one), and works them out again. */
function answer(group, change) {
  open.past.push(ownChanges(open.answers, open.saved));
  open.future = [];
  open.dirty = true;
  const at = open.answers.findIndex((a) => a.group === group.id);
  const answers = [...open.answers];
  const changed = change(at < 0 ? { group: group.id, items: [] } : answers[at]);
  if (at < 0) answers.push(changed);
  else answers[at] = changed;
  open.answers = answers;
  load(answers);
}

/** Takes back (or with `redo`, makes again) the latest change made in the
 * form since it was opened. Nothing's saved until Save, as with any
 * change. They're kept as the person's changes over what's saved, so
 * one that came from another computer meanwhile stays. */
function stepForm(redo) {
  if (!open?.view || !open.saved) return;
  const [from, to] = redo ? [open.future, open.past] : [open.past, open.future];
  const changes = from.pop();
  if (!changes) return;
  to.push(ownChanges(open.answers, open.saved));
  open.answers = withChanges(open.saved, changes);
  open.dirty = changes.length > 0;
  load(open.answers);
}

// Ctrl+Z and Ctrl+Shift+Z (or Ctrl+Y) in the form, except in a box with
// typing in it, where they undo the typing. The main window's and
// Settings' own undo are for what's saved, so they don't see these.
$("#options-dialog").addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.defaultPrevented) return;
  const key = e.key.toLowerCase();
  const redo = (key === "z" && e.shiftKey) || (key === "y" && !e.shiftKey);
  if (!redo && !(key === "z" && !e.shiftKey)) return;
  const el = e.target;
  const typing =
    (el.matches?.("textarea") ||
      (el.matches?.("input") && !/^(checkbox|radio|range|color|button|submit|file|hidden)$/.test(el.type))) &&
    el.value !== el.defaultValue;
  if (typing) return;
  e.preventDefault();
  e.stopPropagation();
  stepForm(redo);
});

/** Where a setting's value comes from, when it's a shared folder's. */
const sharedNote = (shared) =>
  h(
    "small",
    { class: "options-shared muted" },
    t(shared.overridden ? "options-over-set" : "options-from-set", { set: shared.set }),
  );

/** A synced profile's setting `field` in `group`: ⟳ Synced, ● Yours (if
 * the person has a value of their own), or nothing. */
function stateNote(group, field) {
  if (!syncedProfile()) return null;
  const at = { group: group.id, setting: field.id };
  const own = open.view.settings.find((s) => s.group === group.id && s.field === field.id);
  const shared = open.view.shared.find((s) => s.group === group.id && s.field === field.id);
  if (isSynced(at) && own?.inGame != null) {
    const everyone = shown(field, own.profile ?? field.value);
    return h(
      "small",
      {
        class: "options-state synced out-of-sync",
        title: t("options-out-of-sync-title", { yours: shown(field, own.inGame), everyone }),
      },
      t("options-out-of-sync"),
    );
  }
  if (isSynced(at)) {
    const yours = own?.yours != null ? shown(field, own.yours) : null;
    return h(
      "small",
      {
        class: "options-state synced",
        title: [
          t(open.view.canSync ? "options-synced-title" : "options-synced-followed-title"),
          yours != null && t("options-synced-yours-kept", { value: yours }),
        ]
          .filter(Boolean)
          .join(" "),
      },
      t("options-synced"),
    );
  }
  if (own?.yours == null) return shared && !shared.personal ? sharedNote(shared) : null;
  const from = shared?.personal && shared.id !== open.id ? shared.set : null;
  return h(
    "small",
    { class: "options-state mine", title: t("options-mine-title", { devices: devices() }) },
    from
      ? t("options-mine-from", { set: from })
      : t(ruleOver(at) ? "options-mine-except" : "options-mine"),
  );
}

/** What finds the `index`th group, `group`, again once the form's drawn
 * again, for whether it's folded. Groups can share an id (a shader pack's
 * pages are all `""`), so it's by title too. */
const foldKey = (group, index) => JSON.stringify([index, group.id, group.title]);

/** A page's groups, nested in the sections they're `within` (like a
 * shader pack's menus within menus): a group goes in the one before it
 * when that's the section it's in (its `section`), or else in a section
 * that's only a title, shared with the groups beside it in the same one.
 * Sections go by id, not title, so two can share a title. */
function groupsView(groups) {
  const fold = groups.length > FOLD_PAST || groups.some((g) => g.within?.length);
  const top = [];
  // The sections being filled, outermost first: their ids, after those of
  // the sections they're in, and where what's in them goes.
  const sections = [];
  const add = (el) => (sections.length ? sections.at(-1).body.append(el) : top.push(el));
  const starts = (path, within) =>
    path.length <= within.length && path.every((id, i) => id === within[i]);
  groups.forEach((group, index) => {
    const within = group.within ?? [];
    const ids = within.map((s) => s.id);
    while (sections.length && !starts(sections.at(-1).path, ids)) sections.pop();
    for (let depth = sections.at(-1)?.path.length ?? 0; depth < within.length; depth++) {
      const path = ids.slice(0, depth + 1);
      const section = foldView(JSON.stringify(["section", ...path]), within[depth].title, [], false);
      add(section);
      sections.push({ path, body: section.lastChild });
    }
    if (group.kind !== "fields") return add(groupView(group, index));
    // A section's by its path, like those that are only a title, since
    // where it is among the groups changes as others are shown or hidden.
    const key =
      group.section != null ? JSON.stringify(["section", ...ids, group.section]) : foldKey(group, index);
    const el = fieldsView(group, key, fold, index === 0 && !within.length);
    add(el);
    if (el.tagName === "DETAILS" && group.section != null) {
      sections.push({ path: [...ids, group.section], body: el.lastChild });
    }
  });
  // what's changed in a folded group counts what's in those within it
  for (const el of top.flatMap((t) => [t, ...t.querySelectorAll("details")])) {
    const count = el.querySelectorAll("[data-changed]").length;
    if (el.tagName === "DETAILS" && count > 0) {
      el.firstChild.append(h("small", { class: "muted" }, t("options-changed-count", { count })));
    }
  }
  return top;
}

/** A group that folds away under `title` (with `more`, its ⋯, if it has
 * one), remembering whether it's open by `key`, with `children` in it. */
function foldView(key, title, children, openFirst, more = null) {
  return h(
    "details",
    {
      class: "options-group options-fields",
      open: open.unfolded.get(key) ?? openFirst,
      "data-fold": key,
      "data-open-first": openFirst,
      // Opening them to show what the filter finds isn't the person's.
      ontoggle: (e) => {
        if (open && !narrowed()) open.unfolded.set(key, e.target.open);
      },
    },
    h("summary", {}, title, more),
    h("div", { class: "options-group-body" }, ...children),
  );
}

/** What picking `preset` field's preset `id` changes: the values it
 * sets that the settings (in any group with `group`'s id) aren't at
 * already. */
function presetChanges(group, preset, id) {
  const values = preset.presets.find((p) => p.id === id)?.values ?? {};
  const now = new Map(
    open.view.form.pages
      .flatMap((p) => p.groups)
      .filter((g) => g.id === group.id)
      .flatMap((g) => g.fields ?? [])
      .map((f) => [f.id, JSON.stringify(f.value)]),
  );
  return Object.fromEntries(
    Object.entries(values).filter(([f, v]) => now.get(f) !== JSON.stringify(v)),
  );
}

/** Whether a field's at something other than its default. */
const changed = (field) =>
  field.default != null && JSON.stringify(field.value) !== JSON.stringify(field.default);

/** A group's fields, each with something to set it with that suits it. When
 * `fold`, it folds away (open at first if `openFirst`, and remembered by
 * `foldAt`), and groupsView() says how many of them are changed. */
function fieldsView(group, foldAt, fold, openFirst) {
  const fields = group.fields.map((field) => {
    // A preset isn't a setting: picking one sets what it sets.
    const set = (value) =>
      answer(group, (a) => ({
        ...a,
        values: {
          ...a.values,
          ...(field.type === "preset" ? presetChanges(group, field, value) : { [field.id]: value }),
        },
      }));
    const key = JSON.stringify([group.id, field.id]);
    const at = { group: group.id, setting: field.id };
    const synced = Boolean(open.path) && isSynced(at);
    const control = fieldControl(field, set, key);
    // Someone who only follows the profile can't change a synced one.
    if (synced && !open.view.canSync) {
      for (const el of [control, ...control.querySelectorAll("input, select, textarea")]) el.disabled = true;
    }
    const toggle = field.type === "toggle";
    const shared = open.path
      ? open.view.shared.find((s) => s.group === group.id && s.field === field.id)
      : null;
    const own = open.path
      ? open.view.settings.find((s) => s.group === group.id && s.field === field.id)
      : null;
    const note = open.path && (syncedProfile() ? stateNote(group, field) : shared && sharedNote(shared));
    return h(
      "label",
      {
        class: toggle ? "options-field options-item" : "options-field",
        "data-changed": open.path ? isChanged(group, field, own) : changed(field),
        "data-synced": synced,
        "data-search": [field.title, field.id, field.description]
          .filter(Boolean)
          .join("\n")
          .toLowerCase(),
        onmouseenter: () => preview(field, group),
        onfocusin: () => preview(field, group),
      },
      toggle && control,
      h("span", {}, field.title, note),
      !toggle && control,
      moreButton(() => [
        ...inGameItems(at, field.title),
        ...syncItems(at, field.title),
        ...fieldDefaultItems(group, field, set),
        ...sendItems(at, field.title),
      ]),
    );
  });
  // Groups can share an id (a shader pack's pages are all ""), and then
  // syncing one would sync them all.
  const groups = open.path ? open.view.form.pages.flatMap((p) => p.groups) : [];
  const alone = group.id !== "" && groups.filter((g) => g.id === group.id).length === 1;
  const more = alone
    ? moreButton(() => [
        ...syncItems({ group: group.id }, group.title),
        ...defaultItems({ group: group.id }, group.title),
        ...sendItems({ group: group.id }, group.title),
      ])
    : null;
  if (!fold) {
    return h(
      "fieldset",
      { class: "options-group options-fields" },
      h("legend", {}, group.title, more),
      ...fields,
    );
  }
  return foldView(foldAt, group.title, fields, openFirst, more);
}

/** The words being filtered by, if any. */
const filtering = () => $("#options-filter").value.trim().toLowerCase().split(/\s+/).filter(Boolean);

/** The words being filtered by, as filter() uses them. */
const filterWords = () => ($("#options-filter").hidden ? [] : filtering());

/** Whether the form's narrowed to some of its settings, by the filter or
 * by Changed/Synced, so its groups are opened for that, not by hand. */
const narrowed = () => filterWords().length > 0 || (open?.path ? open.show : "all") !== "all";

/** Shows only the settings with every word typed in the filter, and the
 * groups with any of them, opening folded ones while it does. */
function filter() {
  const words = filterWords();
  const show = open.path ? open.show : "all";
  const narrow = narrowed();
  let any = false;
  for (const group of $("#options-groups").querySelectorAll(".options-fields")) {
    let shown = 0;
    for (const field of group.querySelectorAll("[data-search]")) {
      field.hidden =
        !words.every((w) => field.dataset.search.includes(w)) ||
        (show === "changed" && !("changed" in field.dataset)) ||
        (show === "synced" && !("synced" in field.dataset));
      if (!field.hidden) shown += 1;
    }
    group.hidden = shown === 0;
    any ||= shown > 0;
    if (group.dataset.fold) {
      const unfolded = open.unfolded.get(group.dataset.fold);
      group.open = narrow ? true : (unfolded ?? "openFirst" in group.dataset);
    }
  }
  $("#options-no-match").hidden = any || !narrow;
}

$("#options-filter").addEventListener("input", () => {
  if (open?.view) filter();
});
// Enter would submit the dialog's form, closing it.
$("#options-filter").addEventListener("keydown", (e) => {
  if (e.key === "Enter") e.preventDefault();
});

/** What sets `field`: `set` gets the value it's changed to. `key` finds it
 * again once the form's drawn again. */
function fieldControl(field, set, key) {
  const value = field.value;
  switch (field.type) {
    case "toggle":
      return h("input", {
        type: "checkbox",
        checked: value === true,
        "data-field": key,
        onchange: (e) => set(e.target.checked),
      });
    case "int":
    case "float": {
      const whole = field.type === "int";
      return h("input", {
        type: "number",
        class: "options-number",
        value: String(value),
        min: field.min,
        max: field.max,
        step: field.step ?? (whole ? 1 : "any"),
        "data-field": key,
        onchange: (e) => {
          const n = whole ? Number.parseInt(e.target.value, 10) : Number(e.target.value);
          // Left as it was, if it isn't a number at all; core says what's
          // wrong with ones that are, but are out of range.
          if (e.target.value.trim() === "" || !Number.isFinite(n)) e.target.value = String(value);
          else set(n);
        },
      });
    }
    case "text":
      return h(field.multiline ? "textarea" : "input", {
        type: field.multiline ? null : "text",
        class: "options-text",
        value: field.multiline ? null : value,
        rows: field.multiline ? 4 : null,
        "data-field": key,
        onchange: (e) => set(e.target.value),
        // A textarea's text is its contents rather than an attribute.
      }, field.multiline ? String(value) : null);
    case "choice":
      if (field.slider && field.choices.length > 1) return sliderControl(field, set, key);
      return h(
        "select",
        { "data-field": key, onchange: (e) => set(e.target.value) },
        ...field.choices.map((c) =>
          h("option", { value: c.id, selected: c.id === value }, c.title),
        ),
      );
    case "preset":
      // Custom is what it is when the settings match none of them, which
      // can't be picked.
      return h(
        "select",
        { "data-field": key, onchange: (e) => set(e.target.value) },
        ...field.presets.map((p) =>
          h("option", { value: p.id, selected: p.id === value }, p.title),
        ),
        h("option", { value: "", selected: !value, disabled: true }, t("options-custom")),
      );
    case "color": {
      const rgb = String(value).slice(0, 7);
      const alpha = String(value).slice(7) || "ff";
      const picker = colorPicker({
        "data-field": key,
        onchange: (e) => set(field.alpha ? e.target.value + alpha : e.target.value),
      });
      picker.value = rgb;
      if (!field.alpha) return picker;
      const opacity = h("input", {
        type: "range",
        class: "options-alpha",
        min: 0,
        max: 255,
        value: Number.parseInt(alpha, 16),
        title: t("options-opacity"),
        "data-field": `${key}alpha`,
        onchange: (e) => set(rgb + Number(e.target.value).toString(16).padStart(2, "0")),
      });
      return h("span", { class: "options-color" }, picker, opacity);
    }
    default:
      return h("span", { class: "muted" }, String(value));
  }
}

/** A choice of many along a scale (a shader pack's `sliders`): a slider
 * over the choices, in their order, with the one it's on beside it. It's
 * set once it's let go of. */
function sliderControl(field, set, key) {
  const at = Math.max(
    0,
    field.choices.findIndex((c) => c.id === field.value),
  );
  const label = h("output", {}, field.choices[at].title);
  const slider = h("input", {
    type: "range",
    min: 0,
    max: field.choices.length - 1,
    step: 1,
    value: at,
    "aria-valuetext": field.choices[at].title,
    "data-field": key,
    oninput: (e) => {
      const title = field.choices[Number(e.target.value)].title;
      label.textContent = title;
      e.target.setAttribute("aria-valuetext", title);
    },
    onchange: (e) => set(field.choices[Number(e.target.value)].id),
  });
  return h("span", { class: "options-slider" }, slider, label);
}

/** Shows an item's or field's picture and description beside the groups,
 * with a field's defaults: the mod's, and on a synced profile the
 * profile's, where it changes it (`group` is the field's). */
function preview(item, group = null, from = group) {
  if (open) open.previewing = item ? previewKey(from, item) : null;
  const picture = $("#options-picture");
  const src = item?.image && open?.pictures.get(item.image);
  picture.hidden = !src;
  if (src) picture.src = src;
  else picture.removeAttribute("src");
  let text = item ? item.description || t("options-no-description") : "";
  const preset = item?.type === "preset" && item.presets.find((p) => p.id === item.value);
  if (preset) text += `\n\n${preset.title}${preset.description ? `: ${preset.description}` : ""}`;
  const mod = item && "default" in item && item.default != null ? shown(item, item.default) : null;
  const own = group && open?.path && syncedProfile() ? ownState(group, item) : null;
  const profile =
    own?.profile != null && !isSynced({ group: group.id, setting: item.id })
      ? shown(item, own.profile)
      : null;
  const first = group && firstSeen(group, item);
  if (mod != null && profile != null)
    text += `\n\n${t(first ? "options-first-defaults" : "options-defaults", { mod, profile })}`;
  else if (mod != null) text += `\n\n${t(first ? "options-first-default" : "options-default", { value: mod })}`;
  else if (profile != null) text += `\n\n${t("options-profile-default", { value: profile })}`;
  $("#options-description").textContent = text;
}

/** What finds `item` (an item or field) of group `group` again once the
 * form's drawn again. */
const previewKey = (group, item) => JSON.stringify([group?.id ?? null, item.id]);

/** The arguments to preview() again what `key` (from previewKey()) is of on
 * `page`, if it's still there. */
function previewed(page, key) {
  for (const g of page?.groups ?? []) {
    for (const i of g.items ?? []) if (previewKey(g, i) === key) return [i, null, g];
    for (const f of g.fields ?? []) if (previewKey(g, f) === key) return [f, g];
  }
  return null;
}

/** `value` as `field` shows it: a choice by its title. */
export function shown(field, value) {
  if (field.type === "choice") return field.choices.find((c) => c.id === value)?.title ?? value;
  if (field.type === "toggle") return t(value ? "options-on" : "options-off");
  return String(value);
}

$("#options-back").addEventListener("click", () => {
  if (!open?.view || open.page === 0) return;
  open.page -= 1;
  render();
});

$("#options-next").addEventListener("click", async () => {
  if (!open?.view) return;
  if (open.page < open.view.form.pages.length - 1) {
    open.page += 1;
    render();
    return;
  }
  await save(
    open.answers,
    !open.path
      ? t("options-saved", { mod: open.name, title: open.title })
      : savingIn() && !savingIn().personal
        ? t("config-saved-in", { file: open.name, set: savingIn().name })
        : t("config-saved", { file: open.name }),
  );
});

$("#options-reset").addEventListener("click", () =>
  save(
    null,
    open.path
      ? t("config-reset-done", { file: open.name })
      : t("options-reset-done", { mod: open.name, title: open.title }),
  ),
);

/** Saves `answers` (or forgets them, if null) and closes the dialog. */
async function save(answers, message) {
  const cur = open;
  const { id, name, options, path } = cur;
  $("#options-next").disabled = true;
  try {
    if (answers) answers = await latest(cur);
    const profile = path
      ? await run("set_config", { id, path, answers })
      : await run("set_mod_options", { id, name, options, answers });
    $("#options-dialog").close();
    if (state.profile?.id === id) {
      // Showing the profile loads the open list or Mod config tab again.
      showProfile(profile);
      if (!path) refreshList();
    }
    status(message);
  } catch {
    $("#options-next").disabled = false;
  }
}

$("#options-dialog").addEventListener("close", () => {
  open = null;
});
