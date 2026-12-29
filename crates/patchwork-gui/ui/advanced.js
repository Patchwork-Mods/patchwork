// Advanced: a Patchwork setting (Settings → Patchwork → Advanced, kept in
// gui.toml) that shows the settings that can change a lot about how a game
// runs, like how files are put in its folder. It's only about settings:
// what's on the main screens is the same either way (marks that only matter
// once something's set, like a mod's priority, go by data-in-use-only; see
// inUseOnly() in mods.js).
//
// While it's on, <html> has data-advanced, so CSS can go by
// :root[data-advanced]. Mark what only shows with it on, in HTML or made in
// script, with the data-advanced-only attribute: default.css hides those
// while it's off, with display: none (never opacity or visibility; see
// "GUI performance" in CLAUDE.md). One that's in use anyway (a setting
// changed from its default, or a field a blocker's fix opens Settings on)
// gets data-in-use too, which keeps it showing: nothing should be set
// where the user can't see it. Settings sections that are only for it are
// marked in their part's `sections` (see settingspage.js).
//
// What script builds differently goes by `advanced()`, and draws itself
// again on the "pw-advanced" event, sent on window when it's changed.
//
// Like i18n.js, it reads the setting at the top level, so anything
// importing it can go by it straight away.

let on = false;
try {
  on = await window.__TAURI__.core.invoke("advanced");
} catch {
  // gui.toml unreadable: the everyday look, as with no setting
}

/** Puts the setting on <html>. */
function apply() {
  document.documentElement.toggleAttribute("data-advanced", on);
}
apply();

/** Whether Advanced is on. */
export const advanced = () => on;

/**
 * Turns Advanced on or off, and saves it. Resolves once it's saved, then
 * shows it everywhere.
 */
export async function setAdvanced(value) {
  await window.__TAURI__.core.invoke("set_advanced", { on: value });
  on = value;
  apply();
  window.dispatchEvent(new Event("pw-advanced"));
}

/** Runs `redraw` each time Advanced is turned on or off. */
export function onAdvanced(redraw) {
  window.addEventListener("pw-advanced", () => redraw());
}

/** Marks `el` Advanced-only (see above), in use when `inUse` is true, and gives it back. */
export function advancedOnly(el, inUse = false) {
  if (!el) return el;
  el.setAttribute("data-advanced-only", "");
  el.toggleAttribute("data-in-use", !!inUse);
  return el;
}
