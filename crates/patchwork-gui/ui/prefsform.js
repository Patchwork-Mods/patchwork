// Settings → Patchwork's Appearance, Layout and Behaviour sections: a field
// for each pref prefs.rs draws there (its `shown`), in the order prefs.rs
// lists them, saved as it's changed and undone with the rest of
// Patchwork's settings (see autosave.js). Nothing here knows about any one
// pref: what a pref does is up to whoever reads it (onPref in prefs.js), so
// a new one is a PrefSpec, its messages and the code that goes by it.
//
// A bool, or a choice of "on" and "off", is a checkbox; any other choice
// is a drop-down. Field ids are theme API (user.css can style them):
// a theme.* pref's is appearance-<name> (appearance-density, say), any
// other's pref-<id> with "-" for "." and "_" (pref-mods-view). Each has its
// note under it as <field id>-note, there even when empty and hidden, for
// script to say something in (theme.js does for the mode).

import { $, h } from "./dom.js";
import { autosave } from "./autosave.js";
import { t } from "./i18n.js";
import { onPref, pref, prefSpecs, setPref } from "./prefs.js";

/** Where each section's fields go. */
const SECTIONS = {
  appearance: $("#appearance-prefs"),
  layout: $("#layout-prefs"),
  behaviour: $("#behaviour-prefs"),
};

const saving = autosave($("#settings-app"));

const dash = (s) => s.replace(/[._]/g, "-");

/** The id of pref `id`'s field (see above). */
export const fieldId = (id) => (id.startsWith("theme.") ? `appearance-${dash(id.slice(6))}` : `pref-${dash(id)}`);

/** Whether `spec` is shown as a checkbox. */
const isCheckbox = (spec) =>
  spec.kind === "bool" ||
  (spec.kind === "choice" && spec.choices.length === 2 && spec.choices.includes("on") && spec.choices.includes("off"));

/** The field for `spec`, its input given its id, and called (for undo)
 *  by message autosave-label-<name> for label settings-<name>. */
function field(spec) {
  const { label, note, choices } = spec.shown;
  const id = fieldId(spec.id);
  const named = `autosave-label-${label.replace(/^settings-/, "")}`;
  const noteEl = h("small", { id: `${id}-note`, class: "muted", hidden: !note }, note ? t(`${label}-note`) : null);
  if (isCheckbox(spec)) {
    return h(
      "div",
      { class: "field", "data-pref": spec.id },
      h("label", { class: "row checkbox-after" }, h("span", {}, t(label)), h("input", { type: "checkbox", id, "data-label": named })),
      noteEl,
    );
  }
  return h(
    "div",
    { class: "field", "data-pref": spec.id },
    h("label", { for: id }, t(label)),
    h("select", { id, "data-label": named }, ...spec.choices.map((c) => h("option", { value: c }, t(`${choices}-${c}`)))),
    noteEl,
  );
}

/** What `input`, the field for `spec`, says the pref's value is. */
function read(spec, input) {
  if (spec.kind === "bool") return input.checked;
  if (isCheckbox(spec)) return input.checked ? "on" : "off";
  return input.value;
}

/** Shows pref `spec`'s value now in its field. */
function show(spec) {
  const input = document.getElementById(fieldId(spec.id));
  if (!input) return;
  const value = pref(spec.id);
  if (spec.kind === "bool") input.checked = !!value;
  else if (isCheckbox(spec)) input.checked = value === "on";
  else input.value = value;
}

/** The specs drawn, by their field's id. */
const drawn = new Map();

for (const spec of prefSpecs()) {
  const section = spec.shown && SECTIONS[spec.shown.section];
  if (!section) continue;
  section.append(field(spec));
  drawn.set(fieldId(spec.id), spec);
  show(spec);
  // changed anywhere: here, undone, in another window, by the buttons
  // above the mods
  onPref(spec.id, () => show(spec));
}

for (const [tab, section] of Object.entries(SECTIONS)) {
  saving.watch(section, (input) => {
    const spec = drawn.get(input.id);
    if (!spec) return false;
    const value = read(spec, input);
    const before = pref(spec.id);
    if (value === before) return null;
    return saving
      .change(
        saving.labelOf(input),
        async () => {
          await setPref(spec.id, value);
          return { undo: () => setPref(spec.id, before), redo: () => setPref(spec.id, value) };
        },
        { tab },
      )
      // put back as it is, if saving it failed
      .finally(() => show(spec));
  });
}
