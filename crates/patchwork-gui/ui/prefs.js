// Preferences: the GUI's own settings, each declared once in prefs.rs (its
// id is its dotted path in gui.toml, like "mods.view"), read and changed
// here. See docs/design/ui-settings.md.
//
// pref(id) is the value now (the default if none was picked), setPref(id,
// value) saves one (null for back to the default) and onPref(id, fn) runs
// fn with each new value, wherever it was changed: here, in another window,
// or by a loadout. Like advanced.js, it reads them at the top level, so
// anything importing it can go by them straight away.
//
// What's only where the user left things (folders collapsed, a section
// open) isn't a pref: that stays in localStorage.

const tauri = window.__TAURI__;

/** Each pref's spec, by id: `{ id, kind, choices?, default, group, shown? }`. */
const specs = new Map();
/** The values picked, by id; a pref not here is at its default. */
const values = new Map();
/** What onPref asked to run, by id. */
const handlers = new Map();

try {
  const loaded = await tauri.core.invoke("prefs");
  for (const spec of loaded.specs) specs.set(spec.id, spec);
  for (const [id, value] of Object.entries(loaded.values)) values.set(id, value);
} catch (e) {
  // gui.toml unreadable: everything at its default
  console.error("prefs", e);
}

/** Pref `id`'s value now. */
export function pref(id) {
  if (!specs.has(id) && specs.size) console.error(`no pref ${id}`);
  return values.has(id) ? values.get(id) : specs.get(id)?.default;
}

/** The spec of pref `id`, as prefs.rs has it. */
export const prefSpec = (id) => specs.get(id);

/** A parts pref's part as written in its value: `-part` if hidden. */
const partName = (p) => p.replace(/^-/, "");

/**
 * What parts pref `value` (pref `id`'s now if not given) says, in full:
 * every part, in order, as `{ part, shown }`. A part it doesn't list (one
 * added since it was picked) goes where it is in the default, after the
 * one before it there, shown or hidden as it is there.
 */
export function prefParts(id, value = pref(id)) {
  const spec = specs.get(id);
  if (!spec) return [];
  const known = new Set(spec.parts);
  const out = [];
  for (const p of Array.isArray(value) ? value : []) {
    const name = partName(p);
    if (known.has(name) && !out.some((q) => partName(q) === name)) out.push(p);
  }
  spec.default.forEach((d, i) => {
    const name = partName(d);
    if (out.some((q) => partName(q) === name)) return;
    let at = 0;
    for (let j = i - 1; j >= 0; j--) {
      const k = out.findIndex((q) => partName(q) === partName(spec.default[j]));
      if (k >= 0) {
        at = k + 1;
        break;
      }
    }
    out.splice(at, 0, d);
  });
  return out.map((p) => ({ part: partName(p), shown: !p.startsWith("-") }));
}

/** The value of a parts pref for `parts` (as prefParts gives them). */
export const partsValue = (parts) => parts.map(({ part, shown }) => (shown ? part : `-${part}`));

/** Every pref's spec, in prefs.rs' order. */
export const prefSpecs = () => [...specs.values()];

/** Whether two prefs' values are the same (a parts pref's are lists). */
export const samePref = (a, b) => a === b || (Array.isArray(a) && Array.isArray(b) && a.join("\n") === b.join("\n"));

/** Takes `value` in as pref `id`'s, and tells whoever asked to know. */
function changed(id, value) {
  if (samePref(values.has(id) ? values.get(id) : specs.get(id)?.default, value)) return;
  values.set(id, value);
  for (const fn of handlers.get(id) ?? []) fn(value);
}

/**
 * Saves `value` as pref `id`'s, or puts it back to its default for null.
 * Resolves to the value it has now, once saved.
 */
export async function setPref(id, value) {
  const now = await tauri.core.invoke("set_pref", { id, value });
  changed(id, now);
  return now;
}

/** Runs `fn(value)` each time pref `id` changes. */
export function onPref(id, fn) {
  if (!handlers.has(id)) handlers.set(id, []);
  handlers.get(id).push(fn);
}

// changes made elsewhere: another window, or a loadout applied
tauri.event.listen("patchwork://prefs", ({ payload }) => changed(payload.id, payload.value)).catch(() => {});

// Where these were kept before they were prefs (2026-12-30), and how to
// read them. Each moves over once, unless the pref was already picked.
const FROM_STORAGE = {
  modsView: ["mods.view", (s) => s],
  modsOrder: ["mods.order", (s) => s],
  gameSort: ["games.sort", (s) => s],
  showHiddenMods: ["browse.show_hidden", (s) => s === "true"],
};
for (const [key, [id, read]] of Object.entries(FROM_STORAGE)) {
  let saved = null;
  try {
    saved = localStorage.getItem(key);
  } catch {
    break; // storage is off: nothing to move
  }
  if (saved === null) continue;
  const value = read(saved);
  const spec = specs.get(id);
  const takes = spec && (spec.kind !== "choice" || spec.choices.includes(value));
  try {
    if (takes && !values.has(id)) await setPref(id, value);
    localStorage.removeItem(key);
  } catch (e) {
    // left where it is, to try again next time
    console.error("prefs: moving", key, e);
  }
}
