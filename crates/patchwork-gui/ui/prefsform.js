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
//
// A parts pref (which parts of something show, and in what order: a profile
// card's, say) is a list, #<field id>, of a row per part (li[data-part])
// with a handle to drag it by and a checkbox. Whoever draws those parts can
// put something to try them on under it with setPreview. A pref with a
// heading starts a group (.pref-group) of its own with it.

import { $, h } from "./dom.js";
import { autosave } from "./autosave.js";
import { t } from "./i18n.js";
import { onPref, partsValue, pref, prefParts, prefSpecs, samePref, setPref } from "./prefs.js";
import { dragHandle } from "./reorder.js";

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

/** The rows of parts pref `spec`, in the order it has them now. */
function partRows(spec) {
  const { label, choices } = spec.shown;
  return prefParts(spec.id).map(({ part, shown }) => {
    const name = t(`${choices}-${part}`);
    return h(
      "li",
      { "data-part": part, "data-name": part },
      dragHandle({ name }, { title: t(`${label}-move`, { part: name }), save: (after) => saveParts(spec, after) }),
      h("label", { class: "row" }, h("input", { type: "checkbox", checked: shown, "data-part": part }), h("span", {}, name)),
    );
  });
}

/** The field for parts pref `spec`. */
function partsField(spec) {
  const { label, note } = spec.shown;
  const id = fieldId(spec.id);
  const reset = h(
    "button",
    { type: "button", class: "link", hidden: true, onclick: () => saveParts(spec, null) },
    t(`${label}-reset`),
  );
  return h(
    "div",
    { class: "field", "data-pref": spec.id },
    h("span", { id: `${id}-label` }, t(label)),
    h("ol", { id, class: "parts-editor", "aria-labelledby": `${id}-label` }),
    h("small", { id: `${id}-note`, class: "muted", hidden: !note }, note ? t(`${label}-note`) : null),
    h("div", { class: "row" }, reset),
  );
}

/** What parts pref `spec`'s list says, with `order` (the parts' names) if
 *  given, after it was dragged. */
function readParts(spec, order) {
  const list = document.getElementById(fieldId(spec.id));
  const shown = new Map([...list.querySelectorAll("input[data-part]")].map((c) => [c.dataset.part, c.checked]));
  const names = order ?? [...list.children].map((li) => li.dataset.part);
  return partsValue(names.map((part) => ({ part, shown: shown.get(part) })));
}

/** Saves parts pref `spec` as its list has it (with `order`, if it was
 *  dragged), or as it is by default for null. */
function saveParts(spec, order) {
  const value = order === null ? null : readParts(spec, order);
  const before = pref(spec.id);
  if (value !== null && samePref(value, before)) return null;
  return saving
    .change(
      t(`autosave-label-${spec.shown.label.replace(/^settings-/, "")}`),
      async () => {
        await setPref(spec.id, value);
        return { undo: () => setPref(spec.id, before), redo: () => setPref(spec.id, value) };
      },
      { tab: spec.shown.section },
    )
    // put back as it is, if saving it failed
    .finally(() => show(spec));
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
  if (spec.kind === "parts") {
    const focused = document.activeElement;
    const at = input.contains(focused) && [focused.closest("li")?.dataset.part, focused.matches("input")];
    input.replaceChildren(...partRows(spec));
    const reset = input.parentElement.querySelector(".row > .link");
    reset.hidden = samePref(value, spec.default);
    // back on what had focus, now drawn again
    if (at?.[0]) input.querySelector(`li[data-part="${at[0]}"] ${at[1] ? "input" : ".drag-handle"}`)?.focus();
    return;
  }
  if (spec.kind === "bool") input.checked = !!value;
  else if (isCheckbox(spec)) input.checked = value === "on";
  else input.value = value;
}

/** The specs drawn, by their field's id. */
const drawn = new Map();

/** Where each section's next field goes: the section, or the group the
 *  last heading in it started. */
const into = { ...SECTIONS };

for (const spec of prefSpecs()) {
  const section = spec.shown && SECTIONS[spec.shown.section];
  if (!section) continue;
  if (spec.shown.heading) {
    const group = h("div", { class: "pref-group stack" }, h("h3", {}, t(spec.shown.heading)));
    section.append(group);
    into[spec.shown.section] = group;
  }
  into[spec.shown.section].append(spec.kind === "parts" ? partsField(spec) : field(spec));
  drawn.set(fieldId(spec.id), spec);
  show(spec);
  // changed anywhere: here, undone, in another window, by the buttons
  // above the mods
  onPref(spec.id, () => show(spec));
}

for (const [tab, section] of Object.entries(SECTIONS)) {
  saving.watch(section, (input) => {
    // a part's checkbox
    if (input.dataset.part) {
      const spec = drawn.get(input.closest("ol").id);
      return spec ? saveParts(spec) : false;
    }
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

/**
 * Puts what `draw()` gives (a card drawn as pref `id` says, say) under pref
 * `id`'s field, as a preview, drawn again each time one of prefs `ids` (`id`
 * by default) changes. It can't be clicked: it's only to look at.
 */
export function setPreview(id, draw, ids = [id]) {
  const field = document.getElementById(fieldId(id))?.closest(".field");
  if (!field) return;
  const box = h("div", { class: "pref-preview", inert: true, "aria-label": t("settings-preview") });
  const redraw = () => box.replaceChildren(draw());
  field.after(h("div", { class: "field" }, h("span", { class: "muted" }, t("settings-preview")), box));
  redraw();
  for (const one of ids) onPref(one, redraw);
}
