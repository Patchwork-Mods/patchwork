// Back and forward through the places the user has been: the game picker, or
// a game's profile and tab, and the dialogs and pages opened there. Mouse
// back/forward buttons and Alt+←/→ move through them, like a browser.

import { gameInfo, profilesOf, state } from "./state.js";
import { openGame, showGames } from "./games.js";
import { switchProfile } from "./profile.js";
import { ADD_TAB, canBrowse, selectTab } from "./browse.js";
import { listTab } from "./list.js";
import { OVERVIEW, overviewShown, showOverview } from "./overview.js";
import { cancelDialog } from "./dom.js";
import { slideNav } from "./slide.js";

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
export const goTo = (place) => go(() => restore(place));

/** Where Back (or Forward) would go, without going: null if nowhere, and
 *  `{ dialog: true }` for a dialog that Forward would open again. */
function peek(stack) {
  for (let i = stack.length - 1; i >= 0; i--) {
    if (isDialog(stack[i]) && stack === forwardStack) return { dialog: true };
    if (exists(stack[i])) return stack[i];
  }
  return null;
}
export const peekBack = () => peek(backStack);
export const peekForward = () => peek(forwardStack);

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
  if (!dialog.open && reopen) forwardStack.push({ reopen, at });
}

function moveBack(target) {
  const dialog = topModal(target) ?? page();
  if (dialog) closeForBack(dialog);
  else if (!slideNav("back")) back();
}

function moveForward(target) {
  if (topModal(target)) return;
  const next = forwardStack.at(-1);
  if (next && isDialog(next)) {
    forwardStack.pop();
    if (!same(next.at, here())) return moveForward(target);
    reopening = true;
    try {
      Promise.resolve(next.reopen()).catch(() => {});
    } finally {
      reopening = false;
    }
  } else if (!page() && !slideNav("forward")) {
    forward();
  }
}

export const back = () => step(backStack, forwardStack);
export const forward = () => step(forwardStack, backStack);

// Mouse buttons 3 and 4 are back and forward. Their default is cancelled so
// the webview doesn't try to navigate the page itself.
const NAV_BUTTONS = { 3: moveBack, 4: moveForward };
for (const type of ["mousedown", "auxclick"]) {
  document.addEventListener(type, (e) => {
    if (NAV_BUTTONS[e.button]) e.preventDefault();
  });
}
document.addEventListener("mouseup", (e) => {
  const move = NAV_BUTTONS[e.button];
  if (!move) return;
  e.preventDefault();
  move(e.target);
});

document.addEventListener("keydown", (e) => {
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const move = e.key === "ArrowLeft" ? moveBack : e.key === "ArrowRight" ? moveForward : null;
  if (!move) return;
  e.preventDefault();
  move(e.target);
});
