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
// Changes run one at a time. Anything run while one is running (a fix for
// what was in its way, say) is part of it.
//
// Each profile has its own history, so undo only takes back changes to
// the one that's open; histories last until Patchwork closes. A change
// can't be undone once what it changed has been changed some other way
// (by a sync, say, or a settings dialog, which keep their own undo; see
// autosave.js), so the undo says so and it's dropped.

import { $ } from "./dom.js";
import { errorText, state, status, undoHooks } from "./state.js";
import { openProfile } from "./profile.js";
import { refreshList } from "./list.js";

/**
 * The commands that are changes to undo, each with what to call it, or a
 * function of the command's arguments that says (or gives null when that
 * use of it isn't one).
 */
const UNDOABLE = {
  add_mod: "adding a mod",
  remove_mod: (a) => `removing ${a.name}`,
  remove_mods: (a) => `removing ${a.names.length} mods`,
  copy_mods: (a) => (a.names.length === 1 ? `pasting ${a.names[0]}` : `pasting ${a.names.length} mods`),
  set_enabled: (a) => `turning ${a.enabled ? "on" : "off"} ${a.name}`,
  set_mods_enabled: (a) => `turning ${a.enabled ? "on" : "off"} ${a.names.length} mods`,
  set_priority: (a) => `the priority of ${a.name}`,
  set_version: (a) => `the version of ${a.name}`,
  set_replaces: (a) => `what ${a.name} replaces`,
  set_ignored: (a) => `a requirement of ${a.name}`,
  set_mod_options: (a) => `the options of ${a.name}`,
  set_mod_edits: (a) => `the changes to ${a.name}`,
  set_mod_kind: (a) => `what kind of mod ${a.name} is`,
  set_mod_channel: (a) => `${a.name}'s channel`,
  set_profile_channel: () => "the profile's channel",
  set_config: "the config",
  set_hidden_tags: "the hidden tags",
  dismiss_update: (a) => `dismissing an update to ${a.name}`,
  update_mods: "updating mods",
  reorder_mods: "moving mods",
  sort_mods: "sorting the mods",
  set_list: "rearranging the list",
  run_action: "sorting the list",
  revert_profile: "reverting",
  rollback_profile: "rolling back",
  add_folder: (a) => `making the folder ${a.name}`,
  rename_folder: (a) => `renaming a folder to ${a.name}`,
  remove_folder: "removing a folder",
  set_mod_folder: (a) => `moving ${a.name} between folders`,
  set_mods_folder: (a) => `moving ${a.names.length} mods between folders`,
  set_folder_enabled: (a) => `turning ${a.enabled ? "on" : "off"} a folder`,
  set_folder_optional: (a) => `making a folder ${a.optional ? "optional" : "required"}`,
  set_personal: (a) => (a.personal ? "keeping a mod to yourself" : "sharing a mod with everyone"),
  unlink_set: "unlinking a folder",
  use_folder: "adding a folder from another profile",
  // only the fixes that just change the profile
  apply_fix: ({ fix }) => (fix.type === "acceptRequirement" ? `accepting ${fix.name}'s version of ${fix.dependency}` : null),
};

/** How many changes each profile's history keeps. */
const KEPT = 100;

const call = (command, args) => window.__TAURI__.core.invoke(command, args);

/** Each profile's history, as `{ done, undone }` of `{ n, label }`, the latest of each last. */
const histories = new Map();

function history(id) {
  let h = histories.get(id);
  if (!h) {
    h = { done: [], undone: [] };
    histories.set(id, h);
  }
  return h;
}

/** Lets undo.rs drop what it kept for `changes`. */
function forget(changes) {
  if (changes.length) call("forget_changes", { changes: changes.map((c) => c.n) }).catch(() => {});
}

/** The change running now, which the next waits for. */
let running = Promise.resolve();
/** Whether one's running, so what's run from it is part of it. */
let inside = false;
/** Whether a change was just made, for the next status to offer to undo. */
let fresh = false;

/**
 * Runs `work` as a change to undo, called `label`, in profile `id`'s
 * history. Resolves to what `work` does.
 */
export function change(label, id, work) {
  if (inside || !id) return work();
  const next = running.then(async () => {
    inside = true;
    // without a checkpoint it's done all the same, just not undoably
    const n = await call("begin_change").catch(() => null);
    try {
      return await work();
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
  const named = UNDOABLE[command];
  const label = typeof named === "function" ? named(args) : named;
  if (!label) return work();
  const id = args?.id ?? state.profile?.id;
  return change(label, id, work);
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
  const id = state.profile?.id;
  if (!id) return;
  const next = running.then(async () => {
    const h = history(id);
    const [from, to] = redo ? [h.undone, h.done] : [h.done, h.undone];
    const c = from.pop();
    if (!c) {
      status(`Nothing to ${redo ? "redo" : "undo"}`);
      return;
    }
    try {
      await call("undo_change", { n: c.n, redo });
    } catch (e) {
      // changed since, so it never can be
      forget([c]);
      status(`Couldn't ${redo ? "redo" : "undo"} ${c.label}: ${errorText(e)}`, true);
      return;
    }
    to.push(c);
    if (state.profile?.id === id) {
      await openProfile(id, { keepSearch: true }).catch(() => {});
      refreshList();
    }
    status(`${redo ? "Redid" : "Undid"} ${c.label}`);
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
  const c = !isError && fresh && state.profile && history(state.profile.id).done.at(-1);
  fresh = false;
  button.hidden = !c;
  if (c) button.title = `Undo ${c.label} (Ctrl+Z)`;
}

undoHooks.tracked = tracked;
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
