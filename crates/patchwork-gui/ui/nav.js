// Back and forward through the places the user has been: the game picker, or
// a game's profile and tab, and the dialogs and pages opened there. Mouse
// back/forward buttons, Alt+←/→ and sideways swipes move through them, like
// a browser, each step sliding into place (see slide.js), with pictures of
// the places left (snap.js) for those that aren't drawn anywhere.

import { gameInfo, profilesOf, state } from "./state.js";
import { lastGamePage, openGame, showGames } from "./games.js";
import { switchProfile } from "./profile.js";
import { ADD_TAB, canBrowse, selectTab } from "./browse.js";
import { listTab } from "./list.js";
import { OVERVIEW, overviewShown, showOverview } from "./overview.js";
import { cancelDialog } from "./dom.js";
import { navigate } from "./slide.js";
import { keep } from "./snap.js";

/** Where the user is now. */
export const here = () => ({
  game: state.game,
  profile: state.game ? (state.profile?.id ?? null) : null,
  tab: state.game ? (overviewShown() ? OVERVIEW : (state.tab ?? "mods")) : null,
});

const same = (a, b) => a.game === b.game && a.profile === b.profile && a.tab === b.tab;

const backStack = [];
const forwardStack = [];

// A step starts at once, even while the last one is still loading (a game's
// profile, say): the newer one wins, and the older one, finding it's been
// overtaken (`overtaken`), stops without showing anything. So a swipe back
// straight after a swipe forward doesn't wait for the place it's leaving.

/** How many steps have started. */
let started = 0;
/** The step still loading, if any, and where it's going (`to`: null when
 *  that isn't known until it's there). */
let current = null;

/** The step started last, to check later with `overtaken`. */
export const navigation = () => started;
/** Whether a step has started since `navigation()` said `n`. */
export const overtaken = (n) => n !== started;
/** Whether a step is still loading. */
export const navigating = () => !!current;

/** Where the user is, as Back and Forward see it: where the step still
 *  loading is going, if that's known, since that's where they asked to be. */
const where = () => current?.to ?? here();

/** Runs `task` as step `n` (a new one if not given) to `to` (or somewhere
 *  not known yet), resolving once it's done, failed (which it's said) or
 *  been overtaken. */
async function stepTo(to, task, n = ++started) {
  const mine = (current = { n, to });
  try {
    await task(n);
  } catch {
    // said already (see state.js's run)
  } finally {
    if (current === mine) current = null;
  }
}

/**
 * Runs a navigation the user asked for, remembering where they were so Back
 * can return there.
 */
export async function go(navigate) {
  const from = where();
  const n = ++started;
  // for Back to slide in, before anything changes (see snap.js); a place
  // still loading isn't drawn yet
  if (!current) await keep(from);
  if (overtaken(n)) return;
  // Back can go there straight away, while this is still loading
  backStack.push(from);
  const ahead = forwardStack.splice(0);
  await stepTo(null, async () => {
    try {
      await navigate();
    } finally {
      // nowhere else after all: not a step
      if (!overtaken(n) && same(from, here())) {
        if (backStack.at(-1) === from) backStack.pop();
        forwardStack.push(...ahead);
      }
    }
  }, n);
}

/** Whether a remembered place still exists. */
export function exists(place) {
  // a closed dialog, left behind once it's been moved past
  if (isDialog(place)) return false;
  if (!place.game) return true;
  if (!gameInfo(place.game)) return false;
  return !place.profile || profilesOf(place.game).some((p) => p.id === place.profile);
}

async function restore(place, n) {
  if (!place.game) return showGames();
  if (place.tab === OVERVIEW) {
    if (state.game !== place.game) await openGame(place.game);
    if (!overtaken(n) && !overviewShown()) showOverview();
    return;
  }
  if (state.game !== place.game) await openGame(place.game, place.profile);
  else if (place.profile && state.profile?.id !== place.profile) await switchProfile(place.profile);
  if (overtaken(n)) return;
  const p = state.profile;
  if (
    place.tab === "mods" ||
    p?.lists.some((l) => listTab(l.id) === place.tab) ||
    (place.tab === ADD_TAB && (p || canBrowse()))
  ) {
    selectTab(place.tab);
  }
}

/** Goes to `place` (as `here()` gave it), as a new step. */
const goTo = (place) => go(() => restore(place, navigation()));

/** The place Back would go to: null if nowhere. */
function peekBack() {
  for (let i = backStack.length - 1; i >= 0; i--) if (exists(backStack[i])) return backStack[i];
  return null;
}

/** Moves one step through `from`, pushing where the user was onto `to`. */
function step(from, to) {
  // places that have since been deleted are skipped
  let place;
  while ((place = from.pop()) && !exists(place));
  if (!place) return Promise.resolve();
  to.push(where());
  return stepTo(place, (n) => restore(place, n));
}

// Dialogs and pages are steps too: Back closes the one on top (as its Cancel
// or Escape would), and Forward opens it again if it was opened through
// `reopens`, however it was closed (Back, its own buttons, Escape). Forward
// only reopens one where it was opened: anywhere else it's skipped.

/** How to open each open dialog again, as it was opened, and where. */
const reopeners = new WeakMap();
/** The dialogs opened through `reopens` that haven't sent `close` yet. */
const live = new Set();
/** The dialog Forward is opening again, until it's done (it may load first),
 * so that isn't a new step. */
let reopening = null;

/**
 * Notes that `dialog` (a modal or a page) was just opened, and that
 * `reopen()` opens it again the same way, for Forward once it's closed.
 * Call it as the dialog opens.
 */
export function reopens(dialog, reopen) {
  if (reopening !== dialog) {
    forwardStack.length = 0;
    // one closed just now to make way for this (another page), its close
    // event still to come, isn't somewhere Forward goes either
    for (const d of live) if (d !== dialog && !d.open) reopeners.get(d).skip = true;
  }
  reopeners.set(dialog, { reopen, at: here() });
  if (live.has(dialog)) return;
  live.add(dialog);
  dialog.addEventListener("close", function closed() {
    // open again already (reopened at once): still the same step
    if (dialog.open) return;
    dialog.removeEventListener("close", closed);
    live.delete(dialog);
    const entry = reopeners.get(dialog);
    reopeners.delete(dialog);
    if (entry && !entry.skip) forwardStack.push({ reopen: entry.reopen, at: entry.at, dialog });
  });
}

/** A dialog or page closed, to open again on Forward. */
const isDialog = (entry) => "reopen" in entry;

/** The modal dialog on top, if any: the one the pointer or focus is in,
 * since everything under a modal is inert. */
function topModal(target) {
  const open = [...document.querySelectorAll("dialog[open]:not(.page)")];
  if (!open.length) return null;
  const within = (el) => el?.closest?.("dialog[open]:not(.page)");
  return within(target) ?? within(document.activeElement) ?? open.at(-1);
}

/** A settings page that's open (see page.js). */
const page = () => document.querySelector("dialog.page[open]");

/** Closes `dialog` as Back does (it's remembered for Forward as it closes). */
function closeForBack(dialog) {
  if (dialog.classList.contains("page")) dialog.close();
  else cancelDialog(dialog);
}

// What Back and Forward would do from here, without doing it, so slide.js
// can show it happening (and under the fingers, for a swipe) before
// `runAction` does it:
//   { kind: "dialog", dialog }  Back closes the dialog or page on top
//   { kind: "reopen", dialog }  Forward opens a dialog Back closed again
//   { kind: "place", place }    a step to another place
// with `dir`, "back" or "forward". Null when there's nothing to do.

/** What Back would do, with the pointer or focus in `target`. */
export function backAction(target) {
  const dialog = topModal(target) ?? page();
  if (dialog) return { dir: "back", kind: "dialog", dialog };
  const place = peekBack();
  return place && { dir: "back", kind: "place", place };
}

/** What Forward would do, with the pointer or focus in `target`. */
export function forwardAction(target) {
  if (topModal(target)) return null;
  for (let i = forwardStack.length - 1; i >= 0; i--) {
    const entry = forwardStack[i];
    if (isDialog(entry)) {
      // reopened only where it was closed: anywhere else it's skipped
      if (same(entry.at, here())) return { dir: "forward", kind: "reopen", dialog: entry.dialog, entry };
      continue;
    }
    if (page()) return null;
    if (exists(entry)) return { dir: "forward", kind: "place", place: entry };
  }
  // On the games with nowhere ahead, Forward goes back into the game left
  // last, as a new step.
  const last = !state.game && !page() && lastGamePage();
  return last && exists(last) ? { dir: "forward", kind: "place", place: last, fresh: true } : null;
}

/** Does what `backAction` or `forwardAction` said, at once. For a reopen,
 * returns a promise that settles once the dialog's open and filled in (or
 * it didn't open, its mod gone, say). */
export function runAction(action) {
  if (action.kind === "dialog") return closeForBack(action.dialog);
  if (action.kind === "reopen") {
    // the dialogs skipped on the way are forgotten
    const at = forwardStack.lastIndexOf(action.entry);
    if (at < 0) return;
    forwardStack.length = at;
    const { dialog } = action.entry;
    reopening = dialog;
    let done;
    try {
      done = Promise.resolve(action.entry.reopen());
    } catch (e) {
      done = Promise.reject(e);
    }
    const over = () => {
      if (reopening === dialog) reopening = null;
    };
    done.then(over, over);
    // settles once it's open and filled in, or didn't open
    return done.catch(() => {});
  }
  if (action.fresh) return goTo(action.place);
  return action.dir === "back" ? back() : forward();
}

export const back = () => step(backStack, forwardStack);
export const forward = () => step(forwardStack, backStack);

// Mouse buttons 3 and 4 are back and forward. Their default is cancelled so
// the webview doesn't try to navigate the page itself.
const NAV_BUTTONS = { 3: "back", 4: "forward" };
for (const type of ["mousedown", "auxclick"]) {
  document.addEventListener(type, (e) => {
    if (NAV_BUTTONS[e.button]) e.preventDefault();
  });
}
document.addEventListener("mouseup", (e) => {
  const dir = NAV_BUTTONS[e.button];
  if (!dir) return;
  e.preventDefault();
  navigate(dir, e.target);
});

document.addEventListener("keydown", (e) => {
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const dir = e.key === "ArrowLeft" ? "back" : e.key === "ArrowRight" ? "forward" : null;
  if (!dir) return;
  e.preventDefault();
  navigate(dir, e.target);
});
