// Undo and redo for the main window: Ctrl+Z and Ctrl+Shift+Z (or Ctrl+Y),
// and the status bar's Undo button, shown with what a change says it did.
//
// A change is undone by putting the files it changed back as they were
// (undo.rs, and checkpoint.rs in patchwork-core), so it doesn't have to
// say how to take itself back. Any command in UNDOABLE below is a change
// of its own wherever it's run from: invoke() and invokeResolving() in
// state.js run it through `tracked` (see undoHooks there). To make another command undoable,
// add it there with what to call it. Something done with several commands
// is one change with `change(label, id, work)` around them all.
//
// Changes run one at a time: one started while another is running waits
// for it (clicking Add on a second mod while the first is adding, say),
// since what a change did is what changed between its start and end. Only
// what the running change does itself is part of it: what a `change(label,
// id, work)`'s `work` runs, and the fixes for what was in a command's way
// (see `joined`), which would otherwise wait for themselves.
//
// Each profile has its own history, so undo only takes back changes to
// the one that's open; histories last until Patchwork closes. A change
// can't be undone once what it changed has been changed some other way
// (by a sync, say, or a settings dialog, which keep their own undo; see
// autosave.js), so the undo says so and it's dropped.
//
// A change to what checkpoints don't keep (gui.toml, like the order of a
// game's profiles) says how to take itself back instead: `undoable(label,
// { undo, redo })` records it once it's made. It goes in the history of
// where the user is: the open profile, or with none (the game's
// overview), the game.

import { $ } from "./dom.js";
import { errorText, state, status, undoHooks } from "./state.js";
import { openProfile } from "./profile.js";
import { refreshList } from "./list.js";
import { andList, t } from "./i18n.js";

/**
 * The commands that are changes to undo, each with a function of the
 * command's arguments that says what to call it (or gives null when that use
 * of it isn't one).
 */
const yes = (on) => (on ? "yes" : "no");
const UNDOABLE = {
  add_mod: () => t("undo-change-add-mod"),
  remove_mod: (a) => t("undo-change-remove-mod", { mod: a.name }),
  remove_mods: (a) => t("undo-change-remove-mods", { count: a.names.length }),
  copy_mods: (a) =>
    a.names.length === 1
      ? t("undo-change-paste-mod", { mod: a.names[0] })
      : t("undo-change-paste-mods", { count: a.names.length }),
  set_enabled: (a) => t("undo-change-enable", { enabled: yes(a.enabled), mod: a.name }),
  set_mods_enabled: (a) => t("undo-change-enable-many", { enabled: yes(a.enabled), count: a.names.length }),
  set_priority: (a) => t("undo-change-priority", { mod: a.name }),
  set_version: (a) => t("undo-change-version", { mod: a.name }),
  set_replaces: (a) => t("undo-change-replaces", { mod: a.name }),
  set_ignored: (a) => t("undo-change-ignored", { mod: a.name }),
  set_without: (a) => t("undo-change-without", { mod: a.name }),
  set_needed: (a) => t("undo-change-needed", { need: a.need }),
  set_dependency_enabled: (a) => t("undo-change-enable", { enabled: yes(a.enabled), mod: a.name }),
  set_dependency_version: (a) => t("undo-change-version", { mod: a.name }),
  set_dependencies_enabled: (a) =>
    t("undo-change-enable-dependencies", { enabled: yes(a.enabled), count: a.keys.length }),
  remove_dependency: (a) => t("undo-change-remove-dependency", { mod: a.name }),
  set_mod_options: (a) => t("undo-change-options", { mod: a.name }),
  set_mod_edits: (a) => t("undo-change-edits", { mod: a.name }),
  set_mod_kind: (a) => t("undo-change-kind", { mod: a.name }),
  set_mod_channel: (a) => t("undo-change-mod-channel", { mod: a.name }),
  set_profile_channel: () => t("undo-change-profile-channel"),
  set_config: () => t("undo-change-config"),
  take_sent: () => t("undo-change-take-sent"),
  set_tag_filter: () => t("undo-change-tag-filter"),
  dismiss_update: (a) => t("undo-change-dismiss-update", { mod: a.name }),
  update_mods: () => t("undo-change-update"),
  reorder_mods: () => t("undo-change-reorder"),
  sort_mods: () => t("undo-change-sort"),
  set_list: () => t("undo-change-list"),
  run_action: () => t("undo-change-action"),
  revert_profile: () => t("undo-change-revert"),
  rollback_profile: () => t("undo-change-rollback"),
  add_folder: (a) => t("undo-change-add-folder", { folder: a.name }),
  rename_folder: (a) => t("undo-change-rename-folder", { folder: a.name }),
  remove_folder: () => t("undo-change-remove-folder"),
  set_mod_folder: (a) => t("undo-change-move-mod", { mod: a.name }),
  set_mods_folder: (a) => t("undo-change-move-mods", { count: a.names.length }),
  set_folder_enabled: (a) => t("undo-change-folder-enabled", { enabled: yes(a.enabled) }),
  set_folder_optional: (a) => t("undo-change-folder-optional", { optional: yes(a.optional) }),
  set_personal: (a) => t(a.personal ? "undo-change-personal" : "undo-change-shared"),
  unlink_set: () => t("undo-change-unlink"),
  use_folder: () => t("undo-change-use-folder"),
  // only the fixes that just change the profile
  apply_fix: ({ fix }) =>
    fix.type === "acceptRequirement"
      ? t("undo-change-accept-requirement", { mod: fix.name, dependency: fix.dependency })
      : fix.type === "goWithout"
        ? t("undo-change-go-without", { mods: andList(fix.mods) })
        : fix.type === "notNeeded"
          ? t("undo-change-not-needed", { need: fix.id })
          : null,
};

/** How many changes each profile's history keeps. */
const KEPT = 100;

const call = (command, args) => window.__TAURI__.core.invoke(command, args);

/**
 * Each profile's (or game's: see `here`) history, as `{ done, undone }` of
 * `{ n, label }`, or `{ label, undo, redo }` for one that says how to take
 * itself back, the latest of each last.
 */
const histories = new Map();

function history(id) {
  let h = histories.get(id);
  if (!h) {
    h = { done: [], undone: [] };
    histories.set(id, h);
  }
  return h;
}

/** The history Ctrl+Z goes by: the open profile's, or with none, the game's. */
const here = () => state.profile?.id ?? (state.game ? `game:${state.game}` : null);

/** Lets undo.rs drop what it kept for `changes`. */
function forget(changes) {
  const kept = changes.filter((c) => c.n != null).map((c) => c.n);
  if (kept.length) call("forget_changes", { changes: kept }).catch(() => {});
}

/**
 * Records a change already made that checkpoints don't keep, called
 * `label`, in the history of where the user is: `undo()` and `redo()`
 * take it back and make it again (and draw it).
 */
export function undoable(label, { undo, redo }) {
  const id = here();
  if (id) record(id, { label, undo, redo });
}

/** The change running now, which the next waits for. */
let running = Promise.resolve();
/** Whether what's run now is part of the running change (see `joined`). */
let inside = false;
/** Whether a change was just made, for the next status to offer to undo. */
let fresh = false;

/**
 * Runs `work` as a change to undo, called `label`, in profile `id`'s
 * history. Resolves to what `work` does.
 */
export function change(label, id, work) {
  return queued(label, id, work, true);
}

/**
 * Runs `work` as change `label` once those before it are done, with what
 * it runs part of it if `open`; otherwise only `joined` work is. `work` is
 * given whether it's part of a change.
 */
function queued(label, id, work, open) {
  if (inside || !id) return work(inside);
  const next = running.then(async () => {
    inside = open;
    // without a checkpoint it's done all the same, just not undoably
    const n = await call("begin_change").catch(() => null);
    try {
      return await work(true);
    } finally {
      inside = false;
      if (n !== null && (await call("end_change", { n }).catch(() => false))) record(id, { n, label });
    }
  });
  running = next.catch(() => {});
  return next;
}

/** Runs `work`, command `command` with `args`, as a change if it's one of UNDOABLE. */
function tracked(command, args, work) {
  const label = UNDOABLE[command]?.(args);
  if (!label) return work(inside);
  const id = args?.id ?? state.profile?.id;
  return queued(label, id, work, false);
}

/**
 * Runs `work` as part of the running change, for a command run as one
 * (`tracked` gave its work `true`) to apply a fix for what was in its way:
 * what the fix runs can't wait for the change, which is waiting for it.
 * Anything else started meanwhile is part of it too.
 */
async function joined(work) {
  const was = inside;
  inside = true;
  try {
    return await work();
  } finally {
    inside = was;
  }
}

function record(id, c) {
  const h = history(id);
  h.done.push(c);
  if (h.done.length > KEPT) forget(h.done.splice(0, h.done.length - KEPT));
  forget(h.undone.splice(0));
  fresh = true;
}

/** Undoes (or with `redo`, redoes) the open profile's latest change. */
export function step(redo) {
  const id = here();
  if (!id) return;
  const next = running.then(async () => {
    const h = history(id);
    const [from, to] = redo ? [h.undone, h.done] : [h.done, h.undone];
    const c = from.pop();
    if (!c) {
      status(t(redo ? "redo-nothing" : "undo-nothing"));
      return;
    }
    try {
      if (c.n == null) await (redo ? c.redo() : c.undo());
      else await call("undo_change", { n: c.n, redo });
    } catch (e) {
      // changed since, so it never can be
      forget([c]);
      status(t(redo ? "redo-failed" : "undo-failed", { change: c.label, error: errorText(e) }), true);
      return;
    }
    to.push(c);
    if (c.n != null && state.profile?.id === id) {
      await openProfile(id, { keepSearch: true }).catch(() => {});
      refreshList();
    }
    status(t(redo ? "redo-done" : "undo-done", { change: c.label }));
  });
  running = next.catch(() => {});
  return next;
}

/**
 * For status() in state.js: shows the Undo button with a message about a
 * change just made, and hides it with any other.
 */
function offerUndo(isError) {
  const button = $("#undo");
  const c = !isError && fresh && here() && history(here()).done.at(-1);
  fresh = false;
  button.hidden = !c;
  if (c) button.title = t("undo-title", { change: c.label });
}

undoHooks.tracked = tracked;
undoHooks.joined = joined;
undoHooks.offerUndo = offerUndo;

$("#undo").addEventListener("click", () => {
  $("#undo").hidden = true;
  step(false);
});

/** Whether `el` is a box with typing in it, like autosave.js's: one whose
 *  text isn't what it started with. */
const typedIn = (el) =>
  (el.matches?.("textarea") ||
    (el.matches?.("input") && !/^(checkbox|radio|range|color|button|submit|file|hidden)$/.test(el.type))) &&
  el.value !== el.defaultValue;

// Ctrl+Z and Ctrl+Shift+Z (or Ctrl+Y) anywhere in the main window, except
// in a box with typing in it, where they undo the typing.
document.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.defaultPrevented) return;
  const key = e.key.toLowerCase();
  const redo = (key === "z" && e.shiftKey) || (key === "y" && !e.shiftKey);
  if (!redo && !(key === "z" && !e.shiftKey)) return;
  if (document.querySelector("dialog[open]") || $("#main").hidden) return;
  if (typedIn(e.target) || e.target.closest?.("[contenteditable]")) return;
  e.preventDefault();
  step(redo);
});
