// Settings: Patchwork's own part of the Settings page (see settingspage.js),
// in sections, for games' accounts (accounts.js),
// sources' settings (a Nexus API key, say), which program opens nxm:// links (links.js), linking computers (sync.js), background sync (daemon.js), patchwork's own folders (locations.js) and
// who the user plays as (setup.js), the app's look (theme.js) and the
// GUI's other prefs (prefsform.js), each
// saved as it's changed and undone with the buttons by the title
// (autosave.js);
// and the fields any setting gets, which game settings use for deployers
// too. Sources and deployers describe their own settings (see settings.rs in
// core), so nothing here knows about any one of them.

import { invoke, run, status, windowFixes } from "./state.js";
import { $, h, link, pickFolder } from "./dom.js";
import { renderComputers } from "./sync.js";
import { renderDaemon } from "./daemon.js";
import { renderExtensions } from "./extensions.js";
import { renderFolders } from "./locations.js";
import { renderLinks } from "./links.js";
import { renderAppearance } from "./theme.js";
import { renderAccounts } from "./accounts.js";
import { autosave } from "./autosave.js";
import { defineScope, openSettingsPage } from "./settingspage.js";
import { lang, t } from "./i18n.js";
import { advanced, setAdvanced } from "./advanced.js";
import "./prefsform.js";

/** What to say under a field about where its value came from. */
function originNote(setting) {
  switch (setting.origin?.from) {
    case "env":
      return t("setting-from-env", { var: setting.origin.var });
    case "keychain":
      return t("setting-from-keychain");
    default:
      return null;
  }
}

/** How to show `setting`'s `value`, for "Default (…)", say. */
export function describe(setting, value) {
  if (setting.kind === "choice") {
    return setting.choices.find((c) => c.value === value)?.label ?? value;
  }
  if (setting.kind === "bool") return t(value ? "setting-on" : "setting-off");
  return String(value);
}

/**
 * A labelled field for `setting`, with an input named after its key. Leaving
 * it empty (or on "Default") means it isn't set. `onClear` is for removing a
 * saved secret, which can't otherwise be emptied.
 */
export function settingField(setting, { idPrefix, onClear } = {}) {
  const id = `${idPrefix}-${setting.key}`;
  const fromEnv = setting.origin?.from === "env";
  const isSet = !!setting.origin;
  const value = setting.value;
  let input;
  if (setting.kind === "choice" || setting.kind === "bool") {
    const choices =
      setting.kind === "bool"
        ? [
            { value: "true", label: t("setting-on") },
            { value: "false", label: t("setting-off") },
          ]
        : setting.choices;
    const fallback =
      setting.default != null
        ? t("setting-default-value", { value: describe(setting, setting.default) })
        : t("setting-default");
    input = h(
      "select",
      { id, name: setting.key, disabled: fromEnv },
      h("option", { value: "" }, fallback),
      ...choices.map((c) => h("option", { value: c.value, selected: String(value) === c.value }, c.label)),
    );
  } else {
    input = h("input", {
      id,
      name: setting.key,
      type: setting.kind === "secret" ? "password" : "text",
      autocomplete: "off",
      spellcheck: "false",
      disabled: fromEnv,
      // secrets are never sent back, so all there is to show is that one's saved
      placeholder: fromEnv
        ? ""
        : setting.kind === "secret" && isSet
          ? t("setting-secret-saved")
          : (setting.default ?? ""),
    });
    // defaultValue is what's saved, so value differs from it while there's
    // an edit that isn't saved yet
    if (value != null) input.defaultValue = value;
  }

  const controls = [input];
  if (setting.kind === "path") {
    controls.push(h("button", { type: "button", onclick: () => pickFolder(input) }, t("browse")));
  }
  if (setting.kind === "secret" && isSet && !fromEnv && onClear) {
    controls.push(h("button", { type: "button", onclick: () => onClear(setting) }, t("setting-remove")));
  }
  let field = controls.length > 1 ? h("div", { class: "row" }, ...controls) : input;
  let labelFor = id;
  if ((setting.suggestions?.length || setting.automatic) && setting.kind !== "choice" && setting.kind !== "bool") {
    // the suggestions in a dropdown, with the field only for "Another…"
    labelFor = `${id}-pick`;
    field = suggestionPicker(setting, input, field, labelFor, fromEnv);
  }

  const notes = [setting.help, originNote(setting)].filter(Boolean).join(" ");
  return h(
    "div",
    { class: "field" },
    h("label", { for: labelFor }, setting.label),
    field,
    notes || setting.link
      ? h("small", { class: "muted" }, notes, notes && setting.link ? " " : null, setting.link ? link(setting.link, t("learn-more")) : null)
      : null,
  );
}

/** The dropdown's value for "Another…", which no setting's value can be. */
const ANOTHER = "\u0000another";

/**
 * A dropdown of `setting`'s suggestions (the Javas found on this computer,
 * say) over `field`, which holds `input`, the setting's own text field, and
 * is only shown for "Another…". Picking from the dropdown fills the input
 * in and saves it, so the input is still what's read and saved.
 */
function suggestionPicker(setting, input, field, id, disabled) {
  const value = setting.value == null ? "" : String(setting.value);
  const suggestions = setting.suggestions ?? [];
  const known = value === "" || suggestions.some((s) => s.value === value);
  const fallback =
    setting.default != null
      ? t("setting-default-value", { value: describe(setting, setting.default) })
      : setting.automatic
        ? t("setting-automatic-value", { value: setting.automatic })
        : t("setting-automatic");
  const select = h(
    "select",
    { id, disabled },
    h("option", { value: "" }, fallback),
    ...suggestions.map((s) =>
      h("option", { value: s.value, title: s.value, selected: s.value === value }, t("setting-suggestion", { name: s.label, value: s.value })),
    ),
    h("option", { value: ANOTHER, selected: !known }, t("setting-another")),
  );
  field.hidden = known;
  select.addEventListener("change", () => {
    field.hidden = select.value !== ANOTHER;
    if (select.value === ANOTHER) {
      input.focus();
      return;
    }
    input.value = select.value;
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
  // the dropdown only fills the input in; it's the input that's saved
  return h("div", { class: "stack" }, h("div", { "data-autosave": "off" }, select), field);
}

/**
 * What `form`'s field for `setting` asks for: a value, `null` to clear it,
 * or `undefined` to leave it as it is. A secret's field is empty unless a
 * new one is typed in, so empty leaves it alone.
 */
export function readSetting(form, setting) {
  return readInput(form.elements[setting.key], setting);
}

/** What `input`, the field for `setting`, asks for; see readSetting. */
function readInput(input, setting) {
  if (!input || input.disabled) return undefined;
  const text = input.value.trim();
  if (setting.kind === "secret") return text ? text : undefined;
  if (!text) return null;
  if (setting.kind === "bool") return text === "true";
  return text;
}

// The settings dialog

const dialog = $("#settings-dialog");
const form = $("#settings-form");
/** Saving, undo and sections for Patchwork's settings. The other sections'
 * modules record their changes in it too, with autosave(#settings-app). */
const saving = autosave($("#settings-app"));
/** The sources as last shown, to tell what's been changed on saving. */
let shown = [];

/** Says a source's settings changed, so searches can take it in or leave it
 * out (see browse.js). */
const sourcesChanged = () => window.dispatchEvent(new Event("pw-sources-changed"));

/** Shows the sources' settings, keeping focus and any typing not saved. */
function render() {
  return saving.refill(async () => {
    shown = await run("source_settings");
    const sections = shown.map((source) => {
      const check = h("p", { class: "muted hint", "data-check": source.id });
      return h(
        "fieldset",
        { class: "stack" },
        h("legend", {}, source.name),
        ...source.settings.map((s) =>
          settingField(s, { idPrefix: `setting-${source.id}`, onClear: (s) => clear(source, s) }),
        ),
        check,
      );
    });
    $("#settings-sources").replaceChildren(...sections);
    for (const source of shown) {
      if (source.settings.some((s) => s.origin)) checkSource(source.id);
    }
  });
}

/** Asks a source what it makes of its settings, and says so under them. */
async function checkSource(id) {
  const line = form.querySelector(`[data-check="${id}"]`);
  if (!line) return;
  line.classList.remove("error");
  line.textContent = t("settings-checking");
  try {
    line.textContent = (await invoke("check_source_settings", { source: id })) ?? "";
  } catch (err) {
    line.textContent = String(err);
    line.classList.add("error");
  }
}

async function clear(source, setting) {
  try {
    await invoke("set_source_setting", { source: source.id, key: setting.key, value: null });
  } catch (err) {
    saving.showError(err);
    return;
  }
  sourcesChanged();
  status(
    t("settings-source-removed", {
      label: t("settings-source-setting-label", { source: source.name, label: setting.label }),
    }),
  );
  await render();
}

/** The source and setting `input` is the field for, if it's one. */
function settingOf(input) {
  for (const source of shown) {
    for (const setting of source.settings) {
      if (input.id === `setting-${source.id}-${setting.key}`) return { source, setting };
    }
  }
  return null;
}

/** Saves source `sourceId`'s setting `key` as `value`, and shows it. */
async function setSourceSetting(sourceId, key, value) {
  await invoke("set_source_setting", { source: sourceId, key, value });
  sourcesChanged();
  await render();
}

// Each source setting saves as it's changed. Secrets can't be undone, since
// what they were is never sent back to put back.
saving.watch($("#settings-sources"), (input) => {
  const found = settingOf(input);
  if (!found) return false;
  const { source, setting } = found;
  const name = t("settings-source-setting-label", { source: source.name, label: setting.label });
  return saving.change(
    name,
    async () => {
      const value = readInput(input, setting);
      const before = setting.value ?? null;
      if (value === undefined || value === before) return null;
      const origin = await invoke("set_source_setting", { source: source.id, key: setting.key, value });
      sourcesChanged();
      // saved, so render() doesn't keep it as typing not saved
      if (setting.kind === "secret") input.value = "";
      else input.defaultValue = input.value;
      await render();
      const message =
        setting.kind === "secret" && origin?.from === "file"
          ? t("settings-source-no-keychain", { label: name })
          : t("autosave-saved", { label: name });
      if (setting.kind === "secret") return { message };
      return {
        message,
        undo: () => setSourceSetting(source.id, setting.key, before),
        redo: () => setSourceSetting(source.id, setting.key, value),
      };
    },
    { tab: "accounts" },
  );
});

// The language, at the top of Appearance. Changing it reloads the window
// (see i18n.js), which opens Settings again where it was, so it isn't
// undone with the dialog's other changes.

const languageSelect = $("#app-language");

/** `tag`'s name, in `inLang`. */
function languageName(tag, inLang) {
  try {
    return new Intl.DisplayNames([inLang], { type: "language" }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}

/** Following the system (named in the language in use), then each
 *  language there's text for, by its own name. */
async function renderLanguage() {
  const { picked, system, available } = await invoke("languages");
  languageSelect.replaceChildren(
    h("option", { value: "", selected: !picked }, t("settings-language-system", { language: languageName(system, lang) })),
    ...available.map((tag) => h("option", { value: tag, selected: picked === tag }, languageName(tag, tag))),
  );
}

const REOPEN = "patchwork-reopen-settings";

languageSelect.addEventListener("change", () =>
  run("set_language", { language: languageSelect.value || null })
    .then(() => {
      sessionStorage.setItem(REOPEN, "appearance");
      location.reload();
    })
    .catch(() => {}),
);

// Advanced, which shows the controls and settings few people need; see
// advanced.js.

const advancedBox = $("#app-advanced");

/** Turns Advanced on or off, and shows the box saying so. */
async function showAdvanced(on) {
  await setAdvanced(on);
  advancedBox.checked = on;
}

advancedBox.addEventListener("change", () => {
  const on = advancedBox.checked;
  saving.change(
    t("autosave-label-advanced"),
    async () => {
      await setAdvanced(on);
      return { undo: () => showAdvanced(!on), redo: () => showAdvanced(on) };
    },
    { tab: "advanced" },
  )
    // put back as it is, if saving it failed
    .then(() => (advancedBox.checked = advanced()));
});

/** The sources' settings being filled in, since the page last opened. */
let sourcesShown = Promise.resolve();

/** Fills Patchwork's settings in. Its part shows straight away and each
 * section fills in as it loads, since some are slow (asking xdg-mime about
 * nxm:// links can take a second or more). */
function load() {
  sourcesShown = render();
  $("#links-state").textContent = t("settings-checking");
  $("#links-handle").hidden = true;
  saving.hideError();
  advancedBox.checked = advanced();
  const loads = [
    renderAccounts(),
    sourcesShown,
    renderComputers(),
    renderDaemon(),
    renderExtensions(),
    renderFolders(),
    renderLinks(),
    renderLanguage(),
    renderAppearance(),
  ];
  Promise.allSettled(loads).then((results) => {
    const failed = results.find((r) => r.status === "rejected");
    if (failed) saving.showError(failed.reason);
  });
}

defineScope("app", {
  title: () => t("settings-scope-app"),
  sections: () => [
    ["accounts", "settings-tab-accounts"],
    ["computers", "settings-tab-computers"],
    ["daemon", "settings-tab-daemon"],
    ["extensions", "settings-tab-extensions"],
    ["folders", "settings-tab-folders"],
    ["appearance", "settings-tab-appearance"],
    ["layout", "settings-tab-layout"],
    ["behaviour", "settings-tab-behaviour"],
    ["advanced", "settings-tab-advanced"],
  ],
  load,
});

/** Opens Settings on Patchwork's own, on `tab` if given ("accounts",
 * "computers", "daemon", "extensions", "folders", "appearance", "layout", "behaviour"
 * or "advanced"), otherwise where it
 * was last left. */
export function openSettings(tab) {
  return openSettingsPage({ scope: "app", tab });
}

// back where it was after the language changed
const reopen = sessionStorage.getItem(REOPEN);
if (reopen) {
  sessionStorage.removeItem(REOPEN);
  setTimeout(() => openSettings(reopen).catch(() => {}));
}

// A blocker's Open Settings (see state.js), for a source that needs
// something set, like a Nexus API key: opens Settings at that source's
// fields, and once it's closed and what was typed is saved, tries again.
windowFixes.sourceSettings = async (fix) => {
  // Registered after autosave's own close handler, so the saves that
  // closing starts are queued by the time this runs.
  const closed = new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(saving.settled()), { once: true }),
  );
  await openSettings("accounts");
  await sourcesShown.catch(() => {});
  const field = form.querySelector(`[id^="setting-${CSS.escape(fix.source)}-"]`);
  field?.scrollIntoView({ block: "center" });
  field?.focus();
  await closed;
  return true;
};
