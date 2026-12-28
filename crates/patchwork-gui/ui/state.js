// What's open, and talking to main.rs.

import { $, h } from "./dom.js";
import { t } from "./i18n.js";

/**
 * A command's error that has a blocker (see blockers.rs). It reads as its
 * message, like every other command's error, wherever it's shown.
 */
class BlockedError extends Error {
  constructor({ message, blocker }) {
    super(message);
    this.blocker = blocker;
  }

  toString() {
    return this.message;
  }
}

/**
 * A command's error for having been called off (see blockers.rs), which
 * reads as its message like BlockedError.
 */
export class CommandCancelled extends Error {
  toString() {
    return this.message;
  }
}

/**
 * A command's error for waiting on files the user has to download from the
 * browser (see lock_msg in main.rs): not a failure, so `run` says it
 * without making it an error. downloads.js has been sent the files as
 * patchwork://pending, and the mods' rows show they're waiting.
 */
export class WaitingForDownloads extends Error {
  toString() {
    return this.message;
  }
}

/** The messages of Cancelled errors, which status() doesn't keep in Activity. */
const cancellations = new Set();

/**
 * What `invokeResolving` fails with when the user cancels a blocker:
 * cancelling isn't news, so it's only said in the status bar.
 */
export class Cancelled extends Error {
  constructor(blocker) {
    super(t("blocker-cancelled", { title: blocker.title }));
    cancellations.add(this.message);
  }
}

/**
 * What undo.js does, which it puts here: `tracked(command, args, work)`
 * runs `work` as a change to undo if `command` is one, giving it whether
 * it's part of one, `joined(work)` runs `work` as part of the running
 * change, and `offerUndo(isError)` shows or hides the status bar's Undo
 * button with each status.
 */
export const undoHooks = {
  tracked: (_command, _args, work) => work(false),
  joined: (work) => work(),
  offerUndo: () => {
    $("#undo").hidden = true;
  },
};

/**
 * Runs a command in main.rs, as a change to undo if it's one (see
 * undo.js). Errors with blockers come as BlockedErrors, and ones for
 * having been called off as CommandCancelled, and ones for waiting on
 * downloads from the browser as WaitingForDownloads.
 */
export function invoke(command, args) {
  return undoHooks.tracked(command, args, () => invokeUntracked(command, args));
}

/** `invoke` without making it a change, for what's already in one. */
async function invokeUntracked(command, args) {
  try {
    return await window.__TAURI__.core.invoke(command, args);
  } catch (e) {
    if (e?.blocker) throw new BlockedError(e);
    if (e?.cancelled) throw new CommandCancelled(e.message);
    if (e?.waiting) throw new WaitingForDownloads(e.message);
    throw e;
  }
}
export const { listen } = window.__TAURI__.event;

export const state = {
  overview: null,
  /** The game being looked at, or null on the game picker. */
  game: null,
  profile: null,
  /** The open tab: "mods" or another kind's (see kinds.js), a list's (see
   * listTab in list.js), "config", "add" or "sync". */
  tab: "mods",
  /** The kind tab last shown, which adding mods is for; see kinds.js. */
  kindTab: "mods",
  /** What the open list's tab is showing, from list in main.rs. */
  list: null,
  /** The Add mods tab's last search, from searchAll() in browse.js. */
  search: null,
  /**
   * Each source's category filter, as `{ only, hide }` lists of category ids.
   * One that hasn't been set yet starts out hiding what the Mods tab hides.
   */
  filters: {},
  /**
   * The deploy or undeploy that's running, as `{ button, cancelled }`:
   * the selector of the button showing Cancel for it ("#deploy" or "#play"),
   * and whether that's been clicked. Null when there isn't one.
   */
  job: null,
};

/**
 * What activity.js does, which it puts here so anything can report to it
 * without importing it: `event(e)` adds an event to Activity (see
 * activity.js for what one holds). Until it's loaded, events wait in
 * `early`. `actions` has what an event's button does, by its `action.type`:
 * `{ label, title, run(action, event), hidden?(action, event),
 * disabled?(action, event), busyLabel? }`, put here by the module it's
 * about.
 *
 * Others keep their own records of what happened and give them to Recent
 * with `recent(name, entries, clear)`, again whenever they change: each
 * entry is shaped like an event, with its `time`, and `clear()` forgets
 * them when Activity's Clear is clicked. `downloading(count)` says how many
 * downloads are running or waiting on the user, for the button's `↓ n`.
 *
 * Problems (what needs the user, true until it's dealt with) come from
 * `problems(name, list)`, again whenever they change, each
 * `{ severity, message, profile, mods, kind, buttons?(), dismiss?() }`:
 * severity "error", "warning" or "notice"; the profile it's about by id
 * (null for the app's); the names of the mods it's about; its kind, as
 * data-kind; `buttons()` making the buttons that deal with it; and
 * `dismiss()` if it can be put aside. Only the open profile's are shown.
 *
 * `open({ mod })` opens the page, at mod `mod`'s problems if given.
 */
export const activity = {
  early: [],
  actions: {},
  /** Entries for Recent kept elsewhere, by who gave them: `{ entries, clear }`. */
  sources: {},
  /** Problems, by who gave them. */
  problemSources: {},
  /** How many downloads are running or waiting on the user. */
  busy: 0,
  event(e) {
    this.early.push(e);
  },
  recent(name, entries, clear) {
    this.sources[name] = { entries, clear };
    this.changed();
  },
  downloading(count) {
    this.busy = count;
    this.changed();
  },
  problems(name, list) {
    this.problemSources[name] = list;
    this.changed();
  },
  /** Put here by activity.js, to show what's changed. */
  changed() {},
  open() {},
};

/**
 * Says `text` in the status bar. An error is also kept in Activity, since
 * the next message replaces it here, unless `record` is false (for one
 * that's put there some other way).
 */
export function status(text, isError = false, { record = isError } = {}) {
  const el = $("#status");
  // One line, however long the message: the bar mustn't grow. The whole of
  // it is the tooltip, and an error kept in Activity opens it there.
  el.textContent = String(text).split("\n", 1)[0];
  el.title = text;
  el.classList.toggle("error", isError);
  // cancelling a blocker isn't news
  const recorded = record && !cancellations.has(text);
  const opens = isError && recorded;
  el.classList.toggle("opens", opens);
  if (opens) {
    el.setAttribute("role", "button");
    el.tabIndex = 0;
    el.title = `${text}\n\n${t("status-error-open")}`;
  } else {
    el.removeAttribute("role");
    el.removeAttribute("tabindex");
  }
  // An undo only makes sense next to the message it's about.
  undoHooks.offerUndo(isError);
  if (recorded) activity.event({ kind: "error", message: text, failed: true });
}

/**
 * Says `message` in the status bar, and keeps it in Activity as a `kind`
 * event ("deploy", "undeploy" or "sync") about profile `profile` (an id),
 * with its warnings if there are any.
 */
export function showWarnings(message, warnings, { kind = "deploy", profile = state.profile?.id } = {}) {
  const count = warnings.length;
  status(count ? t("status-with-warnings", { message, count }) : message);
  activity.event({ kind, profile, message, details: warnings });
}

/** Runs a command, showing its error in the status bar if it fails (or, if
 * it's waiting on downloads, saying so). */
export async function run(command, args) {
  try {
    return await invokeResolving(command, args);
  } catch (e) {
    status(errorText(e), !(e instanceof WaitingForDownloads));
    throw e;
  }
}

/** What to show for an error from a command or `invokeResolving`. */
export const errorText = (e) => (e instanceof Error ? e.message : String(e));

/**
 * Runs a command, and when something's in the way of it (a blocker; see
 * blockers.rs), asks the user which of its fixes to apply, applies it and
 * tries again. A blocker with no fixes is one the user sees to themselves,
 * so they're just asked whether to try again. Fails with an Error saying
 * what was in the way if they cancel, with the command's error if a fix
 * didn't clear it, or with the command's error as it is otherwise.
 *
 * A fix can have something done once the command's gone through (like
 * deploying again after a game's folder moved). That's done before this
 * resolves, or, given an `after` list, put there for the caller to do.
 */
export function invokeResolving(command, args, options) {
  // one change, with the fixes it took
  return undoHooks.tracked(command, args, (inChange) => resolving(command, args, options, inChange));
}

/** `invokeResolving`'s work; `inChange` says whether it's part of a change to undo. */
async function resolving(command, args, { after } = {}, inChange = false) {
  // What a change runs to clear its way is part of it (and mustn't wait
  // for it, which is waiting for this).
  const part = inChange ? undoHooks.joined : (work) => work();
  const tried = new Set();
  const key = (fix) => JSON.stringify(fix);
  const followUps = [];
  for (;;) {
    let result;
    try {
      result = await invokeUntracked(command, args);
    } catch (e) {
      const blocker = e?.blocker;
      if (!blocker) throw e;
      // Something already fixed being in the way again means the fix
      // didn't clear it.
      if (blocker.fixes.some((fix) => tried.has(key(fix)))) throw new Error(e.message);
      const id = args?.id ?? state.profile?.id;
      const choice = await chooseFix(blocker, id);
      if (choice === null) throw new Cancelled(blocker);
      if (choice === TRY_AGAIN) continue;
      tried.add(key(choice));
      status(choice.doing);
      const retry = await part(() => applyFix(choice, id));
      if (retry?.afterwards) {
        followUps.push(retry.afterwards);
        continue;
      }
      // the fix did what was asked itself
      if (retry && typeof retry === "object") return retry.done;
      if (!retry) throw new Cancelled(blocker);
      continue;
    }
    if (after) after.push(...followUps);
    else for (const followUp of followUps) await part(followUp);
    return result;
  }
}

/**
 * How the window applies the fixes main.rs can't, by the fix's type (see
 * core's fix.rs): functions taking the fix and the profile id, resolving to
 * whether what it was for can be tried again. The modules with the UI each
 * one needs put them here. One that needs something done once what it was
 * for has gone through resolves to `{ afterwards }`, a function doing it
 * (see `invokeResolving`). One that does what was asked itself (like
 * going back to a deploy with a choice the command didn't have) resolves
 * to `{ done }`, which is what the command gives instead.
 */
export const windowFixes = {};

/**
 * What #blocker-dialog shows under a fix's blocker before it's picked, by
 * the fix's type: functions taking the fix and the profile id, resolving to
 * a node (like the files an undeploy takes out). The modules that know how
 * put them here.
 */
export const fixPreviews = {};

/**
 * Applies `fix` (see core's fix.rs) for profile `id`, in the window or
 * through apply_fix. Resolves to whether to try what it was for again.
 */
export async function applyFix(fix, id) {
  const inWindow = windowFixes[fix.type];
  if (inWindow) return inWindow(fix, id);
  await invokeResolving("apply_fix", { id, fix });
  return true;
}

/**
 * Offers to turn on keeping profiles up to date in the background, if it's
 * off (the daemon isn't set up to start at login, say), now that profile
 * `id` is set to be kept up to date. Without it, it's only kept up to date
 * while the app's open. Resolves to whether it was turned on.
 */
export async function offerKeepInBackground(id) {
  const blocker = await invoke("keep_in_background_blocker").catch(() => null);
  if (!blocker) return false;
  const fix = await chooseFix(blocker, id, t("blocker-not-now"));
  if (!fix || fix === TRY_AGAIN) return false;
  status(fix.doing);
  try {
    await applyFix(fix, id);
  } catch (e) {
    status(errorText(e), true);
    return false;
  }
  status(t("keep-background-on"));
  return true;
}

/** What `chooseFix` resolves to for a blocker's Try again. */
const TRY_AGAIN = "tryAgain";

/**
 * Shows `blocker` (for profile `id`) in #blocker-dialog, with a button for
 * each of its fixes, the first one primary, or Try again if it has none.
 * Resolves to the fix picked, TRY_AGAIN, or null if cancelled, which says
 * `cancel`.
 */
function chooseFix(blocker, id, cancel = t("cancel")) {
  const dialog = $("#blocker-dialog");
  $("#blocker-title").textContent = blocker.title;
  $("#blocker-detail").textContent = blocker.detail;
  const buttons = blocker.fixes.length
    ? blocker.fixes.map((fix, i) =>
        h("button", { value: `fix-${i}`, class: i === 0 ? "primary" : "" }, fix.label),
      )
    : [h("button", { value: TRY_AGAIN, class: "primary" }, t("blocker-try-again"))];
  // the primary button goes last, by Cancel's opposite end
  $("#blocker-actions").replaceChildren(
    h("button", { value: "cancel" }, cancel),
    ...buttons.reverse(),
  );
  showPreviews(blocker, id);
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener(
      "close",
      () => {
        const value = dialog.returnValue;
        if (value === TRY_AGAIN) return resolve(TRY_AGAIN);
        resolve(value.startsWith("fix-") ? blocker.fixes[Number(value.slice(4))] : null);
      },
      { once: true },
    ),
  );
}

/** Counts showPreviews calls, so an old one doesn't fill a newer dialog. */
let previews = 0;

/** Fills #blocker-preview with what `fixPreviews` show for `blocker`'s fixes. */
async function showPreviews(blocker, id) {
  const mine = ++previews;
  const preview = $("#blocker-preview");
  const shown = blocker.fixes.filter((fix) => fixPreviews[fix.type]);
  preview.replaceChildren();
  preview.hidden = !shown.length;
  const nodes = await Promise.all(
    shown.map((fix) =>
      fixPreviews[fix.type](fix, id).catch((e) => h("p", { class: "error" }, errorText(e))),
    ),
  );
  // a dialog for another blocker might be open by now
  if (mine === previews) preview.replaceChildren(...nodes);
}

const SOURCE_NAMES = {
  thunderstore: "Thunderstore",
  nexus: "Nexus Mods",
  github: "GitHub",
  modio: "mod.io",
  gamebanana: "GameBanana",
};

/** What to call a source, like "Nexus Mods" for `nexus`. */
export const sourceName = (s) => SOURCE_NAMES[s] ?? s.charAt(0).toUpperCase() + s.slice(1);

export const gameInfo = (id) => state.overview.games.find((g) => g.id === id);
export const profilesOf = (game) => state.overview.profiles.filter((p) => p.game === game);
