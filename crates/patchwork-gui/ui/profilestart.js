// Starting a profile. The New profile dialog (#new-profile-dialog), from
// the sidebar and the game's overview, makes an empty one, imports one from
// an r2modman code, a list of mod links or a file, or joins one shared with
// a sync ticket. Pasting a code, links or a ticket anywhere in it picks the
// right one. A single link may be to a pack (a Minecraft modpack, say)
// rather than a mod: Import asks first, and if it is, opens a dialog to pick
// which of its versions to import (see packpick.js).
//
// Where only a name is wanted (the Mods tab of a game with no profiles yet,
// and adding a mod before there's a profile to add it to), there's a box
// for one in place (profileStarter()). Pasting a code, links or a ticket
// into the Mods tab's one opens the dialog with it.

import { errorText, gameInfo, invokeResolving, profilesOf, run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { pickPackVersion } from "./packpick.js";
import { openProfile, renderSidebar } from "./profile.js";
import { joinTicket, showJoined } from "./sync.js";
import { go } from "./nav.js";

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
  const t = name.trim().replace(/\s+/g, " ");
  if (!t) return "A profile needs a name";
  if (t.includes("/")) return "Names can't have a /";
  if ([...t].length > MAX_NAME) return `Names can't be longer than ${MAX_NAME} characters`;
  return null;
}

/**
 * What's in `text`, if it's something to start a profile from other than a
 * name: `{ kind, hint }` with `kind` "ticket", "code" or "links", or
 * `{ error }` if it looks like one but isn't a whole one. Null otherwise.
 */
export function classify(text) {
  const t = text.trim();
  if (TICKET.test(t)) return { kind: "ticket", hint: "Joins the profile shared with this ticket" };
  if (CODE.test(t)) return { kind: "code", hint: "Imports the r2modman profile with this code" };
  const links = linksIn(t);
  if (links) {
    const n = links.length;
    return { kind: "links", hint: `Imports a profile with ${n === 1 ? "this mod" : `these ${n} mods`}` };
  }
  // anything else is a name, unless it's a broken version of one of those
  if (/^doc[a-zA-Z2-7]{20,}$/.test(t)) return { error: "That looks like part of a sync ticket" };
  if (/:\/\//.test(t)) return { error: "Paste only links, separated by spaces or commas" };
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
  return count ? freeName(game, `Profile ${count + 1}`, (n) => `Profile ${count + n}`) : "Default";
}

/** Opens a profile started here, the usual way. */
async function openStarted(id, from) {
  state.overview = await run("overview");
  await go(() => openProfile(id));
  renderSidebar();
  if (from === "import") status(`Imported ${state.profile.label}; deploy it to install its mods`);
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

const from = () => form.elements.from.value;

function showImportFile(path) {
  importFile = path;
  $("#new-profile-file-name").textContent = path ?? "or a profile exported to a file";
}

/** Shows the parts of the dialog for how the profile's being started. */
function showFrom() {
  const way = from();
  $("#new-profile-import").hidden = way !== "import";
  $("#new-profile-join").hidden = way !== "join";
  $("#new-profile-replace").hidden = way !== "import";
  // a joined profile keeps the name it was shared with
  $("#new-profile-name").hidden = way === "join";
  $("#new-profile-name-hint").hidden = way !== "import";
  if (way === "import" && nameInput.value === suggested) nameInput.value = "";
  if (way === "empty" && !nameInput.value.trim()) nameInput.value = suggested;
  nameInput.placeholder = way === "import" ? "The name it was shared with" : "";
  $("#new-profile-submit").textContent = { empty: "Create", import: "Import", join: "Join" }[way];
  $("#new-profile-error").hidden = true;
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
  showImportFile(null);
  suggested = suggestName(game);
  nameInput.value = suggested;
  $("#new-profile-title").textContent = `New ${gameInfo(game).name} profile`;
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

form.elements.text.addEventListener("input", () => showImportFile(null));

$("#new-profile-file").addEventListener("click", async () => {
  try {
    const path = await window.__TAURI__.dialog.open({ directory: false, multiple: false });
    if (path) {
      showImportFile(path);
      form.elements.text.value = "";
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
      return invokeResolving("create_profile", { game, name });
    }
    case "import": {
      const text = form.elements.text.value.trim();
      if (!importFile && !text) throw new Error("Paste a code or links, or choose a file");
      if (name && nameProblem(name)) throw new Error(nameProblem(name));
      // a link to a pack asks which of its versions to import
      const packVersion = importFile ? null : await askPackVersion(game, text);
      if (packVersion === false) return false;
      status("Importing…");
      return invokeResolving("import_profile", {
        input: importFile ? { path: importFile } : { text },
        game,
        name: name || null,
        replace: form.elements.replace.checked,
        packVersion,
      });
    }
    case "join": {
      const ticket = form.elements.ticket.value.trim();
      if (!ticket) throw new Error("Paste the ticket you were sent");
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
  let started;
  try {
    started = await startFromDialog(dialogGame);
  } catch (err) {
    error.textContent = errorText(err);
    error.hidden = false;
    if (way === "import") status("Couldn't import the profile", true);
    return;
  } finally {
    submit.disabled = false;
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
    placeholder: more ? "Name, or paste a code, links or ticket" : "Name",
    autocomplete: "off",
    spellcheck: "false",
    maxlength: String(MAX_NAME),
    "aria-label": "Profile name",
  });
  input.value = value;
  const submit = h("button", { type: "submit", class: "primary" }, "Create");
  const hint = h("small", { class: "muted profile-start-hint" });
  const error = h("p", { class: "error", hidden: true });
  const form = h(
    "form",
    { class: "profile-start stack", id },
    h("div", { class: "row" }, input, submit),
    hint,
    error,
  );

  /** What submitting would do: `{ hint, kind? }`, `{ error }` or null. */
  function read() {
    const t = input.value.trim();
    if (!t) return null;
    const what = more ? classify(t) : null;
    if (what) return what;
    const problem = nameProblem(t);
    return problem ? { error: problem } : { hint: `Creates an empty profile called ${t}` };
  }

  function render() {
    const what = read();
    submit.textContent = what?.kind ? (what.kind === "ticket" ? "Join…" : "Import…") : "Create";
    submit.disabled = !what || !!what.error;
    hint.textContent = what ? (what.error ?? what.hint) : "";
    hint.classList.toggle("error", !!what?.error);
    hint.hidden = !what;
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
      started = await invokeResolving("create_profile", { game, name: input.value.trim() });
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
export async function askPackVersion(game, text) {
  if (/[\s,]/.test(text.trim())) return null;
  status("Looking at the link…");
  const found = await invokeResolving("find_pack", { game, text });
  status("");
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
export function askForProfile(container, { after = false, text = "Make a profile to add mods to" } = {}) {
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
        h("button", { type: "button", class: "link", onclick: () => done(null) }, "Cancel"),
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
