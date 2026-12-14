// Sending settings to someone, and taking settings someone sent (core's
// sent.rs and patchwork/config/send.rs).
//
// Sending: a row's or a group's ⋯ in the options dialog (form.js) adds its
// settings, as they're shown, to the send tray at the bottom of the dialog,
// which lasts while the user goes between files and mods of the same
// profile; a file's sends the whole file at once (sendNow). A mod's menu has Send my settings, which sends every
// setting of the mod's the user has changed (my_settings). Either opens
// #send-dialog, where each can be unticked, then Copy as code puts a
// `pw-settings:` code on the clipboard, written in the code style picked
// there (kept for next time; core's CodeStyle: plain, emoji or compact). On a synced profile they can also
// go over sync (patchwork_sync's sending.rs): to everyone on it, to one
// person who can change it, or, from a follower, to whoever shares it as a
// suggestion for everyone.
//
// Taking: pasting a code anywhere in the window, or the Mod config tab's
// Settings from a code, opens #take-dialog on the open profile, which shows
// each setting beside what the user has, ticked where it can be taken.
// Taking them is one change to undo (take_sent in undo.js), and makes them
// the user's own, as if they'd changed them themselves. Settings that came
// over sync are an issue on the profile (core's inbox.rs) whose Look opens
// the same dialog (the lookAtSent window fix), with Dismiss, and for a
// suggestion, Keep in sync for everyone.

import { $, copyString, h } from "./dom.js";
import { errorText, invoke, run, state, status, windowFixes } from "./state.js";
import { openProfile, showProfile } from "./profile.js";
import { shown } from "./form.js";
import { t } from "./i18n.js";
import { askMyName } from "./sync.js";

/** What every code starts with (`PREFIX` in core's sent.rs). */
const PREFIX = "pw-settings:";

/** Where the last code style picked is kept (core's `CodeStyle`). */
const STYLE_KEY = "patchwork.sendStyle";
const STYLES = new Set(["plain", "emoji", "compact"]);
{
  const saved = localStorage.getItem(STYLE_KEY);
  if (STYLES.has(saved)) $("#send-style").value = saved;
}
$("#send-style").addEventListener("change", (e) => localStorage.setItem(STYLE_KEY, e.target.value));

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

/** Opens #send-dialog on settings `settings` of the config file at
 * `path` straight away, for a whole file: there's nothing more of it to
 * collect in the tray first. The tray's left as it is. */
export function sendNow(path, settings) {
  return openSend([{ path, settings }], false);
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
  await fillSendTo(id);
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

/** Fills in who settings from profile `id` can go to over sync, if it's
 * synced: everyone on it and each person who can change it, or for a
 * follower, whoever shares it. Anyone else gets a code. */
async function fillSendTo(id) {
  const synced = await invoke("sync_status", { id }).catch(() => null);
  const select = $("#send-to");
  const profile = state.profile?.label ?? "";
  const options = [];
  if (synced?.writable) {
    options.push(h("option", { value: "everyone" }, t("send-to-everyone", { profile })));
    const people = await invoke("sync_people", { id }).catch(() => []);
    for (const p of people) {
      const name = p.name ?? t("send-to-someone", { count: p.machines.length });
      options.push(h("option", { value: `person:${p.person}` }, name));
    }
  } else if (synced) {
    options.push(h("option", { value: "owners" }, t("send-to-owners", { profile })));
  }
  if (options.length) options.push(h("option", { value: "code" }, t("send-to-code")));
  select.replaceChildren(...options);
  $("#send-over-sync").hidden = !options.length;
  renderSend();
}

/** Who #send-to picks, as patchwork_sync's `To`, or null for a code. */
function sendTo() {
  const value = $("#send-over-sync").hidden ? "code" : $("#send-to").value;
  if (value === "everyone") return { kind: "everyone" };
  if (value === "owners") return { kind: "owners" };
  if (value.startsWith("person:")) return { kind: "person", person: value.slice("person:".length) };
  return null;
}

function renderSend() {
  const n = $("#send-files").querySelectorAll("input:checked").length;
  const overSync = sendTo() !== null;
  $("#send-copy").hidden = overSync;
  $("#send-style-field").hidden = overSync;
  $("#send-submit").hidden = !overSync;
  $("#send-copy").disabled = n === 0;
  $("#send-submit").disabled = n === 0;
  $("#send-count").textContent = t("send-count", { count: n });
}

$("#send-to").addEventListener("change", renderSend);

$("#send-submit").addEventListener("click", async () => {
  const cur = sending;
  const to = sendTo();
  if (!cur || !to) return;
  const files = ticked($("#send-files"), cur.view);
  const note = $("#send-note").value.trim() || null;
  if (!(await askMyName("send"))) return;
  $("#send-submit").disabled = true;
  try {
    await run("sync_send_settings", { id: cur.id, files, note, to });
  } catch {
    renderSend();
    return;
  }
  $("#send-dialog").close();
  if (cur.fromTray) clearTray();
  status(t("send-sent", { count: count(files) }));
});

$("#send-copy").addEventListener("click", async () => {
  const cur = sending;
  if (!cur) return;
  const files = ticked($("#send-files"), cur.view);
  const note = $("#send-note").value.trim() || null;
  let code;
  try {
    const style = $("#send-style").value;
    code = await run("settings_code", { id: cur.id, files, note, style });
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
  taking = { id: state.profile.id, label: state.profile.label, sent: null, view: null };
  $("#take-code").value = text;
  $("#take-paste").hidden = text.includes(PREFIX);
  showTaking(null);
  if (!$("#take-dialog").open) $("#take-dialog").showModal();
  if (text.includes(PREFIX)) await readCode(text);
  else $("#take-code").focus();
}

/** Opens #take-dialog on the settings received over sync as `received`
 * for profile `id`. */
async function openReceived(id, received) {
  const label = state.profile?.id === id ? state.profile.label : "";
  const r = await run("received_sent", { id, received });
  const view = await run("look_at_sent", { id, sent: r.sent });
  const synced = await invoke("sync_status", { id }).catch(() => null);
  taking = {
    id,
    label,
    sent: r.sent,
    view,
    received: r.id,
    suggestion: r.suggestion,
    // a suggestion, to someone who can change the profile
    everyone: r.suggestion && Boolean(synced?.writable),
  };
  $("#take-code").value = "";
  $("#take-paste").hidden = true;
  $("#take-everyone-box").checked = taking.everyone;
  showTaking(view);
  if (!$("#take-dialog").open) $("#take-dialog").showModal();
}

// An issue's Look, for settings that came over sync (see core's inbox.rs).
windowFixes.lookAtSent = async (fix, id) => {
  await openReceived(id, fix.id);
  return false;
};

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

/** Whether `s` (a SentSettingView) can be taken: one that's new, or, taken
 * for everyone, one that's synced with another value. */
function canTake(s) {
  if (s.state.type === "new") return true;
  return (
    s.state.type === "synced" &&
    Boolean(taking?.everyone && $("#take-everyone-box").checked) &&
    s.field != null &&
    JSON.stringify(s.field.value) !== JSON.stringify(s.value)
  );
}

/** The note on a setting that can't be taken, and why. */
function leftOut(s) {
  if (canTake(s)) return null;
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
  const profile = taking?.label ?? "";
  const from = view?.from;
  let fromText = "";
  if (view && taking?.suggestion) {
    fromText = from ? t("take-suggestion", { from, profile }) : t("take-suggestion-someone", { profile });
  } else if (from) {
    fromText = t("take-from", { from });
  } else if (view && taking?.received) {
    fromText = t("take-from-someone", { profile });
  }
  $("#take-from").hidden = !fromText;
  $("#take-from").textContent = fromText;
  $("#take-everyone").hidden = !view || !taking?.everyone;
  $("#take-dismiss").hidden = !view || !taking?.received;
  $("#take-note").hidden = !view?.note;
  $("#take-note").textContent = view?.note ?? "";
  $("#take-intro").hidden = !view;
  $("#take-intro").textContent = view ? t("take-intro", { profile }) : "";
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
          const can = canTake(s);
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
  const any = settings.some(canTake);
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
  const everyone = Boolean(cur.everyone && $("#take-everyone-box").checked);
  $("#take-submit").disabled = true;
  try {
    const taken = await run("take_sent", {
      id: cur.id,
      sent: { ...cur.sent, files },
      received: cur.received ?? null,
      everyone,
    });
    $("#take-dialog").close();
    if (state.profile?.id === cur.id) showProfile(taken.profile);
    status(t(everyone ? "take-done-everyone" : "take-done", { count: taken.count }));
  } catch {
    renderTake();
  }
});

// Taken for everyone, settings synced with another value can be taken too.
$("#take-everyone-box").addEventListener("change", () => {
  if (taking?.view) showTaking(taking.view);
});

$("#take-dismiss").addEventListener("click", async () => {
  const cur = taking;
  if (!cur?.received) return;
  try {
    await run("apply_fix", { id: cur.id, fix: { type: "dismissSent", id: cur.received } });
  } catch {
    return;
  }
  $("#take-dialog").close();
  if (state.profile?.id === cur.id) await openProfile(cur.id).catch(() => {});
  status(t("take-dismissed"));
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
