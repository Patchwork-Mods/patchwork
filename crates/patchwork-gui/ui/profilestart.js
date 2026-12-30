// Starting a profile. The New profile dialog (#new-profile-dialog), from
// the sidebar and the game's overview, makes an empty one, imports one from
// an r2modman code, a list of mod links or a file, or joins one shared with
// a sync ticket. An empty one picks the game's version and mod loader, say,
// as it's made (see newenv.js). Pasting a code, links or a ticket anywhere in it picks the
// right one. A single link may be to a pack (a Minecraft modpack, say)
// rather than a mod: Import asks first, and if it is, opens a dialog to pick
// which of its versions to import (see packpick.js). Links to mods pick
// the game's version and mod loader, say, as an empty one does, since
// their mods are looked up for it; a link to a pack doesn't, as the pack
// says (it's looked at as it's pasted, to know which it is).
//
// Where only a name is wanted (the Mods tab of a game with no profiles yet,
// and adding a mod before there's a profile to add it to), there's a box
// for one in place (profileStarter()). Pasting a code, links or a ticket
// into the Mods tab's one opens the dialog with it.

import {
  Cancelled,
  errorText,
  gameInfo,
  invoke,
  invokeResolving,
  profilesOf,
  run,
  state,
  status,
  windowFixes,
} from "./state.js";
import { $, h } from "./dom.js";
import { pickPackVersion } from "./packpick.js";
import { openProfile, renderSidebar } from "./profile.js";
import { joinTicket, showJoined } from "./sync.js";
import { go } from "./nav.js";
import { t } from "./i18n.js";
import { envPicker } from "./newenv.js";

/** The longest a profile name can be; core's `MAX_NAME`. */
const MAX_NAME = 64;
/** An iroh-docs ticket: "doc" then base32, as `Share…` makes them. */
const TICKET = /^doc[a-zA-Z2-7]{40,}$/;
/** Thunderstore's r2modman codes are UUIDs. */
const CODE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** The links in `text`, if it's nothing but web links, as urls.rs reads them. */
function linksIn(text) {
  const parts = text.split(/[\s,]+/).filter(Boolean);
  return parts.length && parts.every((p) => /^https?:\/\/\S+$/i.test(p)) ? parts : null;
}

/** Why `name` can't be a profile name (see core's `profile_name`), or null. */
export function nameProblem(name) {
  const tidy = name.trim().replace(/\s+/g, " ");
  if (!tidy) return t("profile-name-empty");
  if (tidy.includes("/")) return t("profile-name-slash");
  if ([...tidy].length > MAX_NAME) return t("profile-name-long", { max: MAX_NAME });
  return null;
}

/**
 * What's in `text`, if it's something to start a profile from other than a
 * name: `{ kind, hint }` with `kind` "ticket", "code" or "links", or
 * `{ error }` if it looks like one but isn't a whole one. Null otherwise.
 */
export function classify(text) {
  const trimmed = text.trim();
  if (TICKET.test(trimmed)) return { kind: "ticket", hint: t("new-profile-hint-ticket") };
  if (CODE.test(trimmed)) return { kind: "code", hint: t("new-profile-hint-code") };
  const links = linksIn(trimmed);
  if (links) return { kind: "links", hint: t("new-profile-hint-links", { count: links.length }) };
  // anything else is a name, unless it's a broken version of one of those
  if (/^doc[a-zA-Z2-7]{20,}$/.test(trimmed)) return { error: t("new-profile-part-ticket") };
  if (/:\/\//.test(trimmed)) return { error: t("new-profile-only-links") };
  return null;
}

/**
 * A free name for a new profile of `game`: `base` if no profile has it
 * (ignoring case, as core does), otherwise `base` numbered.
 */
export function freeName(game, base, numbered = (n) => `${base} ${n}`) {
  const taken = new Set(profilesOf(game).map((p) => p.name.toLowerCase()));
  if (!taken.has(base.toLowerCase())) return base;
  for (let n = 2; ; n++) if (!taken.has(numbered(n).toLowerCase())) return numbered(n);
}

/** What to call a game's next profile, to begin with. */
function suggestName(game) {
  const count = profilesOf(game).length;
  const numbered = (n) => t("profile-numbered", { number: count + n });
  return count ? freeName(game, numbered(1), numbered) : t("profile-default-name");
}

/** Opens a profile started here, the usual way. */
async function openStarted(id, from) {
  state.overview = await run("overview");
  await go(() => openProfile(id));
  renderSidebar();
  if (from === "import") status(t("new-profile-imported", { profile: state.profile.label }));
}

// The New profile dialog.

const form = $("#new-profile-form");
const nameInput = form.elements.name;
/** The game the dialog's making a profile of. */
let dialogGame = null;
/** The file chosen to import from, which wins over pasted text. */
let importFile = null;
/** The name suggested, so it can make way for the shared one on import. */
let suggested = "";
/** The name filled in from the file chosen, so another file can replace it. */
let fileName = "";
/** What an empty one picks for the game's [env] axes (see newenv.js). */
let dialogEnv = null;
/** The arguments of the import going on, for its fixes to change. */
let importing = null;
/**
 * What the one link pasted to import is: `{ text, found }`, `found` being
 * the pack (as find_pack gives it), null if it isn't one, or undefined
 * while it's being looked at or if that failed. Null if there's no one link.
 */
let packCheck = null;
/** Waits a moment after typing before looking at a link. */
let packTimer = 0;

const from = () => form.elements.from.value;

/** Whether the import picks the game's [env] axes: it's links to mods, not a file or a pack. */
function importPicksEnv() {
  const text = form.elements.text.value.trim();
  return !importFile && !!linksIn(text) && !(packCheck?.text === text && packCheck.found);
}

/** Shows the parts of the Import choice that depend on what's pasted. */
function showImportParts() {
  const way = from();
  $("#new-profile-env").hidden = !(way === "empty" || (way === "import" && importPicksEnv()));
  const found = way === "import" && !importFile && packCheck?.found;
  const note = $("#new-profile-pack");
  note.hidden = !found;
  if (found) note.textContent = t("new-profile-pack-found", { pack: found.name });
}

/** Looks at the text to import, once typing stops, to see whether it's a link to a pack. */
function checkPack() {
  clearTimeout(packTimer);
  const text = form.elements.text.value.trim();
  const links = linksIn(text);
  if (links?.length !== 1) packCheck = null;
  else if (packCheck?.text !== text) {
    packCheck = { text, found: undefined };
    const game = dialogGame;
    packTimer = setTimeout(async () => {
      // failing (no CurseForge key, say) is asked about on Import
      const found = await invoke("find_pack", { game, text }).catch(() => undefined);
      if (packCheck?.text !== text || dialogGame !== game) return;
      packCheck.found = found;
      showImportParts();
    }, 300);
  }
  showImportParts();
}

function showImportFile(path) {
  importFile = path;
  $("#new-profile-file-name").textContent = path ?? t("new-profile-file-none");
  if (!path) fillFileName("");
  showImportParts();
}

/** Puts `name` in the name box, unless the user's typed one of their own. */
function fillFileName(name) {
  const current = nameInput.value.trim();
  if (!current || current === fileName || current === suggested) nameInput.value = name;
  fileName = name;
  showTaken();
}

/** The game's profile already called `name` (ignoring case, as core does), if any. */
function profileNamed(name) {
  const wanted = name.trim().replace(/\s+/g, " ").toLowerCase();
  return wanted ? profilesOf(dialogGame).find((p) => p.name.toLowerCase() === wanted) : undefined;
}

/**
 * Warns under the name box when importing would land on a profile that's
 * already here. Importing then asks what to do (see import_clash in core).
 */
function showTaken() {
  const warning = $("#new-profile-taken");
  const existing = from() === "import" && profileNamed(nameInput.value);
  warning.hidden = !existing;
  if (existing) warning.textContent = t("new-profile-name-taken", { profile: existing.name });
}

nameInput.addEventListener("input", showTaken);

// What importing over a profile that's already here offers (core's
// import_clash): both change the import going on and try it again.
windowFixes.importReplacing = async () => {
  if (!importing) return false;
  importing.replace = true;
  return true;
};
windowFixes.importAs = async (fix) => {
  if (!importing) return false;
  importing.name = fix.name;
  nameInput.value = fix.name;
  showTaken();
  return true;
};

/** Fills in the name the file at `path` would be imported as. */
async function nameFromFile(path) {
  let name;
  try {
    name = await invoke("import_name", { path });
  } catch {
    return; // importing it says what's wrong
  }
  if (name && importFile === path) fillFileName(name);
}

/** Shows the parts of the dialog for how the profile's being started. */
function showFrom() {
  const way = from();
  $("#new-profile-import").hidden = way !== "import";
  $("#new-profile-join").hidden = way !== "join";
  // a joined profile keeps the name it was shared with
  $("#new-profile-name").hidden = way === "join";
  $("#new-profile-name-hint").hidden = way !== "import";
  // a joined profile brings its own, as an import does unless it's links
  showImportParts();
  if (way === "import" && nameInput.value === suggested) nameInput.value = "";
  if (way === "empty" && !nameInput.value.trim()) nameInput.value = suggested;
  nameInput.placeholder = way === "import" ? t("new-profile-name-shared") : "";
  $("#new-profile-submit").textContent = t(
    { empty: "new-profile-create", import: "new-profile-submit-import", join: "new-profile-submit-join" }[way],
  );
  $("#new-profile-error").hidden = true;
  showTaken();
}

/** Switches to importing or joining from `text`, as classify() read it. */
function startFrom(text, what) {
  if (what.kind === "ticket") {
    form.elements.from.value = "join";
    form.elements.ticket.value = text.trim();
  } else {
    form.elements.from.value = "import";
    form.elements.text.value = text.trim();
    showImportFile(null);
    checkPack();
  }
  showFrom();
}

/**
 * Opens the New profile dialog for `game`. `from` is how to start it
 * ("empty", "import" or "join"), unless `text` (a code, links or a ticket)
 * says.
 */
export function openNewProfile(game, { from: way = "empty", text = "" } = {}) {
  dialogGame = game;
  form.reset();
  packCheck = null;
  showImportFile(null);
  suggested = suggestName(game);
  nameInput.value = suggested;
  dialogEnv = envPicker(game);
  $("#new-profile-env").replaceChildren(dialogEnv.el);
  $("#new-profile-title").textContent = t("new-profile-title-game", { game: gameInfo(game).name });
  form.elements.from.value = way;
  const what = text && classify(text);
  if (what?.kind) startFrom(text, what);
  else showFrom();
  $("#new-profile-dialog").showModal();
  const focus = { empty: nameInput, import: form.elements.text, join: form.elements.ticket }[from()];
  focus.focus();
  if (focus === nameInput) nameInput.select();
}

for (const radio of form.elements.from) radio.addEventListener("change", showFrom);

// Pasting a code, links or a ticket where it doesn't go moves it to where
// it does. Typing is left alone: a name can be anything.
for (const [field, kinds] of [
  [nameInput, ["ticket", "code", "links"]],
  [form.elements.text, ["ticket"]],
  [form.elements.ticket, ["code", "links"]],
]) {
  field.addEventListener("paste", (e) => {
    const text = e.clipboardData?.getData("text/plain") ?? "";
    const what = classify(text);
    if (!what?.kind || !kinds.includes(what.kind)) return;
    e.preventDefault();
    startFrom(text, what);
    (what.kind === "ticket" ? form.elements.ticket : form.elements.text).focus();
  });
}

form.elements.text.addEventListener("input", () => {
  showImportFile(null);
  checkPack();
});

// A blocker asking for the profile's version, say, while importing links:
// it's picked here, there being no profile yet (see setup.js).
document.addEventListener("pw-import-pick-env", () => {
  if (!importPicksEnv()) return;
  showImportParts();
  const error = $("#new-profile-error");
  error.textContent = t("new-profile-import-pick-env");
  error.hidden = false;
  $("#new-profile-env select")?.focus();
});

$("#new-profile-file").addEventListener("click", async () => {
  try {
    const path = await window.__TAURI__.dialog.open({ directory: false, multiple: false });
    if (path) {
      showImportFile(path);
      form.elements.text.value = "";
      await nameFromFile(path);
    }
  } catch (err) {
    status(String(err), true);
  }
});

form.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#new-profile-dialog").close();
});

/**
 * Starts the profile as the dialog says: resolves to its id, null if a
 * ticket linked computers instead, or false if the user backed out. Throws
 * what's wrong, for the dialog to show.
 */
async function startFromDialog(game) {
  const name = nameInput.value.trim();
  switch (from()) {
    case "empty": {
      const problem = nameProblem(name);
      if (problem) throw new Error(problem);
      return invokeResolving("create_profile", { game, name, env: dialogEnv.picks() });
    }
    case "import": {
      const text = form.elements.text.value.trim();
      if (!importFile && !text) throw new Error(t("new-profile-import-nothing"));
      if (name && nameProblem(name)) throw new Error(nameProblem(name));
      // a link to a pack asks which of its versions to import
      const packVersion = importFile ? null : await askPackVersion(game, text);
      if (packVersion === false) return false;
      // links to mods are looked up for what's picked; a pack says
      const env = !importFile && packVersion === null && linksIn(text) ? dialogEnv.picks() : null;
      status(t("new-profile-importing"));
      // a name that's taken asks whether to update that profile or use
      // another name, which changes these (see windowFixes above)
      importing = {
        input: importFile ? { path: importFile } : { text },
        game,
        name: name || null,
        replace: false,
        packVersion,
        env,
      };
      try {
        return await invokeResolving("import_profile", importing);
      } finally {
        importing = null;
      }
    }
    case "join": {
      const ticket = form.elements.ticket.value.trim();
      if (!ticket) throw new Error(t("new-profile-join-nothing"));
      return joinTicket(ticket);
    }
  }
}

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  const submit = $("#new-profile-submit");
  const error = $("#new-profile-error");
  const way = from();
  submit.disabled = true;
  error.hidden = true;
  // reaching the other computer can take a while; its mods come after
  if (way === "join") submit.textContent = t("new-profile-joining");
  let started;
  try {
    started = await startFromDialog(dialogGame);
  } catch (err) {
    // backing out of a blocker leaves the dialog as it was
    if (err instanceof Cancelled) {
      status(errorText(err));
      return;
    }
    error.textContent = errorText(err);
    error.hidden = false;
    if (way === "import") status(t("new-profile-import-failed"), true);
    return;
  } finally {
    submit.disabled = false;
    if (way === "join") submit.textContent = t("new-profile-submit-join");
  }
  if (started === false) return;
  $("#new-profile-dialog").close();
  // Joining opens the profile wherever it belongs, which may be another game.
  if (way === "join") await showJoined(started);
  else await openStarted(started, way);
});

// Starting one from a name, in place.

/**
 * A form to start a profile of `game` from a name. Options:
 *
 * - `value`: what's in the box to begin with.
 * - `id`: the form's id, for themes.
 * - `more`: whether a code, links or a ticket pasted in it opens the New
 *   profile dialog with it, rather than being taken as a name.
 * - `onStarted(id)`: called once it's made, in place of opening it.
 */
export function profileStarter(game, options = {}) {
  const { value = "", id = null, more = false, onStarted = (id) => openStarted(id, "empty") } = options;
  const input = h("input", {
    name: "name",
    placeholder: t(more ? "new-profile-name-placeholder" : "new-profile-name"),
    autocomplete: "off",
    spellcheck: "false",
    // a ticket or a list of links is far longer than a name: nameProblem
    // says when a name is too long instead
    maxlength: more ? null : String(MAX_NAME),
    "aria-label": t("new-profile-name-label"),
  });
  input.value = value;
  const submit = h("button", { type: "submit", class: "primary" }, t("new-profile-create"));
  const hint = h("small", { class: "muted profile-start-hint" });
  const error = h("p", { class: "error", hidden: true });
  const env = envPicker(game);
  // hidden for a code, links or a ticket, which bring their own
  const envSlot = h("div", {}, env.el);
  const form = h(
    "form",
    { class: "profile-start stack", id },
    h("div", { class: "row" }, input, submit),
    envSlot,
    hint,
    error,
  );

  /** What submitting would do: `{ hint, kind? }`, `{ error }` or null. */
  function read() {
    const name = input.value.trim();
    if (!name) return null;
    const what = more ? classify(name) : null;
    if (what) return what;
    const problem = nameProblem(name);
    return problem ? { error: problem } : { hint: t("new-profile-hint-empty", { name }) };
  }

  function render() {
    const what = read();
    submit.textContent = t(
      what?.kind ? (what.kind === "ticket" ? "new-profile-join-go" : "new-profile-import-go") : "new-profile-create",
    );
    submit.disabled = !what || !!what.error;
    hint.textContent = what ? (what.error ?? what.hint) : "";
    hint.classList.toggle("error", !!what?.error);
    hint.hidden = !what;
    envSlot.hidden = !!what?.kind;
  }

  input.addEventListener("input", () => {
    error.hidden = true;
    render();
  });

  // A list of links pasted one per line would have its line breaks dropped
  // by some webviews, running the links together, so they become spaces.
  input.addEventListener("paste", (e) => {
    const text = e.clipboardData?.getData("text/plain");
    if (!text || !/[\r\n]/.test(text)) return;
    e.preventDefault();
    input.setRangeText(text.trim().replace(/\s*[\r\n]+\s*/g, " "), input.selectionStart, input.selectionEnd, "end");
    input.dispatchEvent(new Event("input"));
  });

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    // it may be in a card or next to another form, which shouldn't see it
    e.stopPropagation();
    const what = read();
    if (!what || what.error) return;
    if (what.kind) {
      // the dialog has the rest: a name for an import, the file option...
      openNewProfile(game, { text: input.value });
      input.value = "";
      render();
      return;
    }
    submit.disabled = true;
    input.disabled = true;
    error.hidden = true;
    let started;
    try {
      started = await invokeResolving("create_profile", { game, name: input.value.trim(), env: env.picks() });
    } catch (err) {
      error.textContent = errorText(err);
      error.hidden = false;
      return;
    } finally {
      submit.disabled = false;
      input.disabled = false;
    }
    input.value = "";
    render();
    await onStarted(started);
  });

  render();
  return form;
}

/**
 * If `text` is one link to a pack, asks which of its versions to import:
 * resolves with its number, or false if the user cancels. Null if it isn't
 * a link to a pack, for importing as usual.
 */
async function askPackVersion(game, text) {
  if (/[\s,]/.test(text.trim())) return null;
  // looked at already as it was pasted
  let found = packCheck?.text === text.trim() ? packCheck.found : undefined;
  if (found === undefined) {
    status(t("new-profile-looking"));
    found = await invokeResolving("find_pack", { game, text });
    status("");
  }
  if (!found?.versions.length) return null;
  return (await pickPackVersion(found)) ?? false;
}

/**
 * Asks for a profile to add mods to, in a starter put at the end of
 * `container` (or just after it, with `after`, for a form it can't go
 * inside), and resolves with the profile once it's made, or null if the
 * user cancels. Only makes empty ones: anything else would replace the
 * mod being added.
 */
export function askForProfile(container, { after = false, text = t("new-profile-ask") } = {}) {
  // only one at a time: asking again elsewhere cancels the last one
  document.querySelector(".profile-ask")?.cancel();
  return new Promise((resolve) => {
    const done = (profile) => {
      ask.remove();
      resolve(profile);
    };
    const ask = h(
      "div",
      { class: "profile-ask stack" },
      h(
        "div",
        { class: "row" },
        h("small", {}, text),
        h("button", { type: "button", class: "link", onclick: () => done(null) }, t("cancel")),
      ),
      profileStarter(state.game, {
        value: suggestName(state.game),
        onStarted: async (id) => {
          state.overview = await run("overview");
          // The same as switching to it, but without forgetting the search.
          await openProfile(id, { keepSearch: true });
          renderSidebar();
          done(state.profile);
        },
      }),
    );
    ask.cancel = () => done(null);
    if (after) container.after(ask);
    else container.append(ask);
    const input = ask.querySelector("input");
    input.focus();
    input.select();
  });
}
