// Sending settings to someone, and taking settings someone sent (core's
// sent.rs and patchwork/config/send.rs).
//
// Sending: a row's, a group's or a file's ⋯ in the options dialog (form.js)
// adds its settings, as they're shown, to the send tray at the bottom of
// the dialog, which lasts while the user goes between files and mods of the
// same profile. A mod's menu has Send my settings, which sends every
// setting of the mod's the user has changed (my_settings). Either opens
// #send-dialog, where each can be unticked, then Copy as code puts a
// `pw-settings:` code on the clipboard.
//
// Taking: pasting a code anywhere in the window, or the Config tab's
// Settings from a code, opens #take-dialog on the open profile, which shows
// each setting beside what the user has, ticked where it can be taken.
// Taking them is one change to undo (take_sent in undo.js), and makes them
// the user's own, as if they'd changed them themselves.

import { $, copyString, h } from "./dom.js";
import { errorText, invoke, run, state, status } from "./state.js";
import { showProfile } from "./profile.js";
import { shown } from "./form.js";
import { t } from "./i18n.js";

/** What every code starts with (`PREFIX` in core's sent.rs). */
const PREFIX = "pw-settings:";

// The tray. Settings are kept by file, as core takes them: `{ path,
// settings }`, with `settings` each group's values by id.

const tray = { id: null, files: [] };

/** The tray's files, emptied once another profile is open. */
function trayFiles() {
  if (tray.id !== state.profile?.id) {
    tray.id = state.profile?.id ?? null;
    tray.files = [];
  }
  return tray.files;
}

/** How many settings `files` has. */
const count = (files) =>
  files.reduce((n, f) => n + Object.values(f.settings).reduce((m, g) => m + Object.keys(g).length, 0), 0);

/** Adds settings `settings` (each group's values by id) of the config file
 * at `path` to the tray. */
export function addToSend(path, settings) {
  const files = trayFiles();
  let file = files.find((f) => f.path === path);
  if (!file) files.push((file = { path, settings: {} }));
  for (const [group, values] of Object.entries(settings)) {
    file.settings[group] = { ...file.settings[group], ...values };
  }
  renderTray();
  status(t("send-added", { count: count(files) }));
}

/** Shows the tray in the options dialog while it has something, and
 * `here` (the dialog's on a config file, not a mod's choices). */
let trayHere = false;
export function renderTray(here = trayHere) {
  trayHere = here;
  const n = count(trayFiles());
  $("#options-tray").hidden = n === 0 || !here;
  $("#options-tray-count").textContent = t("send-tray", { count: n });
}

function clearTray() {
  trayFiles().length = 0;
  renderTray();
}

$("#options-tray-send").addEventListener("click", () => openSend(structuredClone(trayFiles()), true));
$("#options-tray-clear").addEventListener("click", clearTray);

/** A sent setting's name: its title, under its group's where that says
 * more. */
function settingName(s) {
  const title = s.field?.title ?? s.setting;
  const group = s.groupTitle ?? (s.field ? null : s.group);
  return group && group !== title ? t("sent-setting-in", { group, setting: title }) : title;
}

/** `value` as setting `s` shows it. */
const valueText = (s, value) => (s.field ? shown(s.field, value) : String(value));

/** A file's heading: its title, and the mod and version it's from. */
function fileHeading(file, version) {
  return h(
    "h3",
    { class: "sent-file-title" },
    file.title,
    " ",
    h("small", { class: "muted" }, file.path),
    version && h("small", { class: "muted sent-version" }, version),
  );
}

/** The files of `view` (a SentView) with only the settings ticked in
 * `list`, each the rest of `sent`'s file where it's from settings sent
 * (look_at_sent keeps their order), or else just its path. */
function ticked(list, view, sent = null) {
  return view.files
    .map((file, i) => {
      const settings = {};
      for (const box of list.querySelectorAll(`input[data-file="${i}"]:checked:not(:disabled)`)) {
        const s = file.settings[Number(box.dataset.setting)];
        (settings[s.group] ??= {})[s.setting] = s.value;
      }
      return { ...(sent?.files[i] ?? { path: file.path }), settings };
    })
    .filter((f) => Object.keys(f.settings).length);
}

// Sending.

/** What's being sent: the profile, whether it's the tray's, and how core
 * showed it. */
let sending = null;

/** Sends every setting of mod `m`'s the user's changed. */
export async function sendMine(m) {
  const id = state.profile.id;
  let files;
  try {
    files = await run("my_settings", { id, name: m.name });
  } catch {
    return; // run() said why
  }
  if (!count(files)) status(t("send-mine-none", { mod: m.name }));
  else await openSend(files, false);
}

/** Opens #send-dialog on `files`' settings (the tray's, if `fromTray`). */
async function openSend(files, fromTray) {
  const id = state.profile?.id;
  if (!id || !count(files)) return;
  let view;
  try {
    view = await run("send_view", { id, files });
  } catch {
    return;
  }
  sending = { id, fromTray, view };
  $("#send-note").value = "";
  $("#send-clear").hidden = !fromTray;
  $("#send-files").replaceChildren(
    ...view.files.map((file, i) =>
      h(
        "section",
        { class: "sent-file" },
        fileHeading(file, file.mod && (file.version ? `${file.mod} ${file.version}` : file.mod)),
        ...file.settings.map((s, j) =>
          h(
            "label",
            { class: "sent-setting" },
            h("input", { type: "checkbox", checked: true, "data-file": i, "data-setting": j, onchange: renderSend }),
            h("span", { class: "sent-name" }, settingName(s)),
            h("span", { class: "sent-value" }, valueText(s, s.value)),
          ),
        ),
      ),
    ),
  );
  renderSend();
  $("#send-dialog").showModal();
}

function renderSend() {
  const n = $("#send-files").querySelectorAll("input:checked").length;
  $("#send-copy").disabled = n === 0;
  $("#send-count").textContent = t("send-count", { count: n });
}

$("#send-copy").addEventListener("click", async () => {
  const cur = sending;
  if (!cur) return;
  const files = ticked($("#send-files"), cur.view);
  const note = $("#send-note").value.trim() || null;
  let code;
  try {
    code = await run("settings_code", { id: cur.id, files, note });
  } catch {
    return;
  }
  $("#send-dialog").close();
  if (cur.fromTray) clearTray();
  await copyString(code, t("send-copied", { count: count(files) }));
});

$("#send-clear").addEventListener("click", () => {
  clearTray();
  $("#send-dialog").close();
});

$("#send-dialog").addEventListener("close", () => {
  sending = null;
});

// Taking.

/** What's being taken: the profile, what was sent, and how core showed
 * it. */
let taking = null;

/** Opens #take-dialog on the open profile, with the code in `text` if
 * there's one, or a box to paste one into. */
export async function openTake(text = "") {
  if (!state.profile) {
    status(t("take-no-profile"), true);
    return;
  }
  taking = { id: state.profile.id, sent: null, view: null };
  $("#take-code").value = text;
  $("#take-paste").hidden = text.includes(PREFIX);
  showTaking(null);
  if (!$("#take-dialog").open) $("#take-dialog").showModal();
  if (text.includes(PREFIX)) await readCode(text);
  else $("#take-code").focus();
}

/** Reads the code in `text` and shows what it'd change. */
async function readCode(text) {
  const cur = taking;
  let sent;
  let view;
  try {
    sent = await invoke("read_settings_code", { text });
    view = await invoke("look_at_sent", { id: cur.id, sent });
  } catch (e) {
    if (cur !== taking) return;
    $("#take-paste").hidden = false;
    showTaking(null, errorText(e));
    return;
  }
  if (cur !== taking) return;
  cur.sent = sent;
  cur.view = view;
  showTaking(view);
}

/** The note on a setting that can't be taken, and why. */
function leftOut(s) {
  switch (s.state.type) {
    case "same":
      return t("take-same");
    case "synced":
      return t("take-synced");
    case "missing":
      return t("take-missing");
    case "unfit":
      return t("take-unfit", { problem: s.state.problem });
    default:
      return null;
  }
}

/** Shows `view` (a SentView), or nothing yet, with `error` if there's
 * one. */
function showTaking(view, error = null) {
  $("#take-error").hidden = !error;
  $("#take-error").textContent = error ?? "";
  $("#take-from").hidden = !view?.from;
  $("#take-from").textContent = view?.from ? t("take-from", { from: view.from }) : "";
  $("#take-note").hidden = !view?.note;
  $("#take-note").textContent = view?.note ?? "";
  $("#take-intro").hidden = !view;
  $("#take-intro").textContent = view
    ? t("take-intro", { profile: state.profile?.label ?? "" })
    : "";
  $("#take-files").replaceChildren(
    ...(view?.files ?? []).map((file, i) => {
      const version =
        file.version && file.versionHere && file.version !== file.versionHere
          ? t("take-version", { mod: file.mod ?? "", theirs: file.version, here: file.versionHere })
          : null;
      return h(
        "section",
        { class: "sent-file" },
        fileHeading(file, version),
        file.missing && h("p", { class: "muted" }, t("take-missing-file")),
        ...file.settings.map((s, j) => {
          const can = s.state.type === "new";
          const note = leftOut(s);
          return h(
            "label",
            { class: can ? "sent-setting" : "sent-setting disabled" },
            h("input", {
              type: "checkbox",
              // One the user has already shows ticked, so the row doesn't
              // read as left out.
              checked: can || s.state.type === "same",
              disabled: !can,
              "data-file": i,
              "data-setting": j,
              onchange: renderTake,
            }),
            h("span", { class: "sent-name" }, settingName(s), note && h("small", { class: "muted" }, note)),
            h(
              "span",
              { class: "sent-value" },
              can ? t("take-change", { yours: valueText(s, s.field.value), theirs: valueText(s, s.value) }) : valueText(s, s.value),
            ),
          );
        }),
      );
    }),
  );
  renderTake();
}

function renderTake() {
  const n = $("#take-files").querySelectorAll("input:checked:not(:disabled)").length;
  const settings = taking?.view?.files.flatMap((f) => f.settings) ?? [];
  const any = settings.some((s) => s.state.type === "new");
  $("#take-submit").disabled = n === 0;
  $("#take-submit").textContent = t("take-submit", { count: n });
  $("#take-nothing").hidden = !taking?.view || any;
  $("#take-nothing").textContent =
    settings.length > 0 && settings.every((s) => s.state.type === "same") ? t("take-nothing-same") : t("take-nothing");
}

$("#take-code").addEventListener("input", (e) => {
  if (e.target.value.includes(PREFIX)) readCode(e.target.value);
});

$("#take-submit").addEventListener("click", async () => {
  const cur = taking;
  if (!cur?.view) return;
  const files = ticked($("#take-files"), cur.view, cur.sent);
  $("#take-submit").disabled = true;
  try {
    const taken = await run("take_sent", { id: cur.id, sent: { ...cur.sent, files } });
    $("#take-dialog").close();
    if (state.profile?.id === cur.id) showProfile(taken.profile);
    status(t("take-done", { count: taken.count }));
  } catch {
    renderTake();
  }
});

$("#take-dialog").addEventListener("close", () => {
  taking = null;
});

// A code pasted anywhere opens it, but in the dialogs' own boxes.
document.addEventListener(
  "paste",
  (e) => {
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (!text.includes(PREFIX) || !state.profile) return;
    if (e.target.closest?.("#take-dialog, #send-dialog")) return;
    e.preventDefault();
    openTake(text);
  },
  true,
);
