// The histories of changes to undo, which the main window's Ctrl+Z (undo.js)
// and Settings' (autosave.js) both go by: one for each profile, holding its
// mods' changes and the settings changed while it's open (its own, its
// game's and Patchwork's), in the order they were made. With no profile
// open it's the game's (`game:<id>`), and with no game, Patchwork's
// (`app`). Histories last until Patchwork closes.
//
// A change is `{ n, label }`, files undo.rs put back as they were (see
// undo.js), or `{ label, undo, redo }`, which says how to take itself back.
// One made in Settings has the `part` it was made in too (an Autosave) and
// the `key` that was showing there (a game's id, say), so Settings' own
// Undo only takes back changes to what it's showing, and the `tab` to show
// once it's undone.
//
// Nothing here imports the window's modules, so autosave.js (which they
// import) can use it.

import { state } from "./state.js";

/** How many changes each history keeps. */
const KEPT = 100;

/** Each history, as `{ done, undone }`, the latest of each last. */
const histories = new Map();

/** Those told each time a history changes, to show their Undo buttons. */
const watchers = new Set();

/** How many quietly() runs there are now. */
let quiet = 0;

/** The history Ctrl+Z goes by now: the open profile's, or with none, the
 *  game's, or with none, Patchwork's. */
export const here = () => state.profile?.id ?? (state.game ? `game:${state.game}` : "app");

/** History `id`. */
export function history(id) {
  let h = histories.get(id);
  if (!h) {
    h = { done: [], undone: [] };
    histories.set(id, h);
  }
  return h;
}

/** Tells `watch` each time a history changes. */
export function onHistory(watch) {
  watchers.add(watch);
}

const changed = () => {
  for (const watch of watchers) watch();
};

/** Lets undo.rs drop what it kept for `changes`. */
export function forget(changes) {
  const kept = changes.filter((c) => c.n != null).map((c) => c.n);
  if (kept.length) window.__TAURI__.core.invoke("forget_changes", { changes: kept }).catch(() => {});
}

/** Records change `c`, just made, in history `id`, which can't be redone
 *  past it after. */
export function record(id, c) {
  const h = history(id);
  h.done.push(c);
  if (h.done.length > KEPT) forget(h.done.splice(0, h.done.length - KEPT));
  forget(h.undone.splice(0));
  changed();
}

/** The latest change in history `id` to undo (or with `redo`, redo), of
 *  those `match` takes, if it's given. */
export function latest(id, redo, match = null) {
  const h = histories.get(id);
  const from = h ? (redo ? h.undone : h.done) : [];
  return match ? from.findLast(match) : from.at(-1);
}

/** Takes latest() out of history `id` to undo or redo, if there is one. */
export function take(id, redo, match = null) {
  const c = latest(id, redo, match);
  if (!c) return null;
  const h = history(id);
  const from = redo ? h.undone : h.done;
  from.splice(from.lastIndexOf(c), 1);
  changed();
  return c;
}

/** Puts change `c`, taken by take(), where it goes once it's undone (or
 *  with `redo`, redone), or with `failed`, back where it was, to try
 *  again. */
export function put(id, redo, c, failed = false) {
  const h = history(id);
  (redo !== failed ? h.done : h.undone).push(c);
  changed();
}

/** Runs `work` without what it runs being changes of its own, since it's
 *  part of one (a setting being saved, or a change being undone) that's
 *  recorded as one already. */
export async function quietly(work) {
  quiet += 1;
  try {
    return await work();
  } finally {
    quiet -= 1;
  }
}

/** Whether what's run now is part of quietly()'s work. */
export const isQuiet = () => quiet > 0;
