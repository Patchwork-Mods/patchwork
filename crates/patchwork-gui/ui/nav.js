// Back and forward through the places the user has been: the game picker, or
// a game's profile and tab, and the dialogs and pages opened there. Mouse
// back/forward buttons, Alt+←/→ and sideways swipes move through them, like
// a browser, each step sliding into place (see slide.js).

import { gameInfo, profilesOf, state } from "./state.js";
import { lastGamePage, openGame, showGames } from "./games.js";
import { switchProfile } from "./profile.js";
import { ADD_TAB, canBrowse, selectTab } from "./browse.js";
import { listTab } from "./list.js";
import { OVERVIEW, overviewShown, showOverview } from "./overview.js";
import { cancelDialog } from "./dom.js";
import { navigate } from "./slide.js";

/** Where the user is now. */
export const here = () => ({
  game: state.game,
  profile: state.game ? (state.profile?.id ?? null) : null,
  tab: state.game ? (overviewShown() ? OVERVIEW : (state.tab ?? "mods")) : null,
});

const same = (a, b) => a.game === b.game && a.profile === b.profile && a.tab === b.tab;

const backStack = [];
const forwardStack = [];
/** Navigations run one at a time, so quick presses don't trip over each other. */
let queue = Promise.resolve();

function enqueue(task) {
  queue = queue.then(task).catch(() => {});
  return queue;
}

/**
 * Runs a navigation the user asked for, remembering where they were so Back
 * can return there.
 */
export function go(navigate) {
  return enqueue(async () => {
    const from = here();
    try {
      await navigate();
    } finally {
      if (!same(from, here())) {
        backStack.push(from);
        forwardStack.length = 0;
      }
    }
  });
}

/** Whether a remembered place still exists. */
export function exists(place) {
  // a dialog closed by Back, left behind once it's been moved past
  if (isDialog(place)) return false;
  if (!place.game) return true;
  if (!gameInfo(place.game)) return false;
  return !place.profile || profilesOf(place.game).some((p) => p.id === place.profile);
}

async function restore(place) {
  if (!place.game) return showGames();
  if (place.tab === OVERVIEW) {
    if (state.game !== place.game) await openGame(place.game);
    if (!overviewShown()) showOverview();
    return;
  }
  if (state.game !== place.game) await openGame(place.game, place.profile);
  else if (place.profile && state.profile?.id !== place.profile) await switchProfile(place.profile);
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
const goTo = (place) => go(() => restore(place));

/** The place Back would go to: null if nowhere. */
function peekBack() {
  for (let i = backStack.length - 1; i >= 0; i--) if (exists(backStack[i])) return backStack[i];
  return null;
}

/** Moves one step through `from`, pushing where the user was onto `to`. */
function step(from, to) {
  return enqueue(async () => {
    // places that have since been deleted are skipped
    let place;
    while ((place = from.pop()) && !exists(place));
    if (!place) return;
    to.push(here());
    await restore(place);
  });
}

// Dialogs and pages are steps too: Back closes the one on top (as its Cancel
// or Escape would), and Forward opens it again if it was opened through
// `reopens`. Forward only reopens one where it was closed: anywhere else it's
// forgotten.

/** How to open each dialog again, as it was last opened. */
const reopeners = new WeakMap();
/** Set while Forward reopens a dialog, so that isn't a new step. */
let reopening = false;

/**
 * Notes that `dialog` (a modal or a page) was just opened, and that
 * `reopen()` opens it again the same way, for Forward after Back closes it.
 * Call it as the dialog opens.
 */
export function reopens(dialog, reopen) {
  reopeners.set(dialog, reopen);
  if (!reopening) forwardStack.length = 0;
}

/** A dialog or page closed by Back, to open again on Forward. */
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

/** Closes `dialog` as Back does, remembering how to open it again. */
function closeForBack(dialog) {
  const at = here();
  const reopen = reopeners.get(dialog);
  if (dialog.classList.contains("page")) dialog.close();
  else cancelDialog(dialog);
  // a busy dialog stays open
  if (!dialog.open && reopen) forwardStack.push({ reopen, at, dialog });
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

/** Does what `backAction` or `forwardAction` said, at once. */
export function runAction(action) {
  if (action.kind === "dialog") return closeForBack(action.dialog);
  if (action.kind === "reopen") {
    // the dialogs skipped on the way are forgotten
    const at = forwardStack.lastIndexOf(action.entry);
    if (at < 0) return;
    forwardStack.length = at;
    reopening = true;
    try {
      Promise.resolve(action.entry.reopen()).catch(() => {});
    } finally {
      reopening = false;
    }
    return;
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
