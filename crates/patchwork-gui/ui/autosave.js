// Settings that save each change as it's made, with no Save button, and
// undo and redo to take changes back. Settings is one page (see
// settingspage.js) with a part for each place settings apply to:
// Patchwork's own (settings.js), a game's (games.js) and a profile's
// (setup.js). Each part, a .settings-scope, gets all of this from
// `autosave(scope)`, going by what's in it:
//
//   <dialog class="settings page">              the page (see page.js)
//     … <section class="settings-scope">        what autosave() is given
//       <form class="stack">
//         <header class="settings-header">          stays at the top
//           <div class="row settings-title">         undo buttons go at its end
//             <h2>…</h2>
//             <small class="muted settings-saved"></small>   flashes "Saved ✓" on each save
//         </header>
//         <div data-panel="general">…</div>          shown with its section
//         <p class="error settings-error" hidden></p>
//         (fields' labels say what changed, or data-label="message-id" where they don't read well)
//
// A dialog can be given in place of a part, with tabs of its own (buttons
// with role="tab" data-tab="general") and a value=cancel Close button.
// The page's nav picks a part's section with `selectTab()`, and hears of
// it picking one itself (to show what's undone) by a "tab" event.
//
// Whoever saves a setting does it through `change()`, which runs saves (and
// undoing them) one at a time, in order, shows what goes wrong under the
// form, and records how to undo it. It's recorded in the history the main
// window's Ctrl+Z goes by too (see changes.js): the open profile's, or for
// a profile's part, that profile's. The Undo and Redo buttons, or Ctrl+Z
// and Ctrl+Shift+Z (or Ctrl+Y), step through those made in the part
// showing, about what it's showing: a part about one of several things (a
// game, a profile) says which with `use(key)`. The main window's Ctrl+Z
// takes them back, in turn with the mods' changes, with replay().

import { h } from "./dom.js";
import { errorText, status } from "./state.js";
import { t } from "./i18n.js";
import { here, latest, onHistory, put, quietly, record, take } from "./changes.js";

const controllers = new WeakMap();

/** The autosave controller for `root` (a part of Settings, or a dialog),
 *  the same one each time. Its changes are recorded in the history
 *  `history(key)` names (key as use() gives it), or else where the user is
 *  (see changes.js). */
export function autosave(root, { history = null } = {}) {
  let controller = controllers.get(root);
  if (!controller) {
    controller = new Autosave(root, history);
    controllers.set(root, controller);
  }
  return controller;
}

/** A 24×24 line icon, stroked in the current colour. */
function icon(...paths) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const d of paths) {
    const path = document.createElementNS(ns, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

/** Whether `el` is a box text is typed into. */
const isText = (el) =>
  el.matches("textarea") ||
  (el.matches("input") && !/^(checkbox|radio|range|color|button|submit|file|hidden)$/.test(el.type));

/** Whether `el` holds typing that isn't saved: its value isn't the saved
 *  one, which is kept as its defaultValue. */
const unsaved = (el) => isText(el) && el.value !== el.defaultValue;

class Autosave {
  constructor(root, history) {
    this.root = root;
    this.historyOf = history;
    /** The dialog it's in (or is), whose closing saves any typing left. */
    this.dialog = root.closest("dialog") ?? root;
    this.form = root.querySelector("form");
    this.error = root.querySelector(".settings-error");
    this.saved = root.querySelector(".settings-saved");
    this.saved?.setAttribute("aria-live", "polite");
    this.savedTimer = null;
    /** What's shown, for a part about one of several things (see use()). */
    this.key = null;
    /** The section showing (see selectTab()). */
    this.tab = null;
    /** The save or undo running now, which the next waits for. */
    this.running = Promise.resolve();

    this.undoButton = h(
      "button",
      { type: "button", class: "icon-action", "aria-label": t("autosave-undo"), onclick: () => this.step(false) },
      icon("M9 14L4 9l5-5", "M4 9h10.5a5.5 5.5 0 0 1 0 11H11"),
    );
    this.redoButton = h(
      "button",
      { type: "button", class: "icon-action", "aria-label": t("autosave-redo"), onclick: () => this.step(true) },
      icon("M15 14l5-5-5-5", "M20 9H9.5a5.5 5.5 0 0 0 0 11H13"),
    );
    root
      .querySelector(".settings-title")
      ?.append(h("div", { class: "row settings-undo" }, this.undoButton, this.redoButton));
    this.showButtons();
    onHistory(() => this.showButtons());

    this.tabs = [...root.querySelectorAll("[role=tab][data-tab]")];
    for (const tab of this.tabs) tab.addEventListener("click", () => this.selectTab(tab.dataset.tab));
    const first = this.tabs.find((t) => t.getAttribute("aria-selected") === "true") ?? this.tabs[0];
    if (first) this.selectTab(first.dataset.tab);

    this.form.querySelector("[value=cancel]")?.addEventListener("click", () => this.dialog.close());
    // nothing's submitted; each part saves as it changes
    this.form.addEventListener("submit", (e) => e.preventDefault());

    // Ctrl+Z and Ctrl+Shift+Z (or Ctrl+Y), except in a box with typing in it
    // that isn't saved yet, where they undo the typing instead.
    // A page's on the document, as focus may be on the body (see Escape in
    // page.js), for whichever part of it is showing.
    const page = this.dialog.classList.contains("page");
    const keys = page ? document : this.dialog;
    keys.addEventListener("keydown", (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || !this.dialog.open || root.closest("[hidden]")) return;
      if (page && document.querySelector("dialog[open]:not(.page)")) return;
      const key = e.key.toLowerCase();
      const redo = (key === "z" && e.shiftKey) || (key === "y" && !e.shiftKey);
      if (!redo && !(key === "z" && !e.shiftKey)) return;
      if (unsaved(e.target)) return;
      e.preventDefault();
      this.step(redo);
    });
  }

  /** The history its changes go in now (see changes.js). */
  historyId() {
    return (this.historyOf && this.key != null && this.historyOf(this.key)) || here();
  }

  /** Whether change `c` was made here, about what's shown. */
  mine(c) {
    return c.part === this && c.key === this.key;
  }

  /** Shows the history for `key` (a game's id, say) from now on. */
  use(key) {
    this.key = key;
    this.showButtons();
  }

  /** Shows section (or tab) `key`: the parts marked data-panel="<key>",
   *  telling the page's nav with a "tab" event. */
  selectTab(key) {
    this.tab = key;
    // where the user is may have changed since it was last shown
    this.showButtons();
    for (const tab of this.tabs) tab.setAttribute("aria-selected", String(tab.dataset.tab === key));
    for (const panel of this.form.querySelectorAll("[data-panel]")) {
      // a class rather than hidden, so parts with nothing to show stay hidden
      panel.classList.toggle("other-tab", panel.dataset.panel !== key);
    }
    this.root.dispatchEvent(new CustomEvent("tab", { detail: key }));
  }

  /** The section (or tab) showing, if any. */
  shownTab() {
    return this.tab;
  }

  showError(err) {
    if (!this.error) return;
    this.error.textContent = errorText(err);
    this.error.hidden = false;
  }

  hideError() {
    if (this.error) this.error.hidden = true;
  }

  /** Resolves once every save or undo started so far is finished, failed
   *  or not. */
  settled() {
    return this.running;
  }

  /** Runs `work` once any save or undo before it is finished. */
  queue(work) {
    const next = this.running.then(work);
    this.running = next.catch(() => {});
    return next;
  }

  /**
   * Saves a change to `label` (what's changed, as a sentence has it, like
   * "install folder"; see labelOf()) by
   * running `work` in turn. `work` resolves to null if there was nothing
   * to save, or else to how to take it back, `{ undo, redo }`, without
   * which it can't be undone; it can say what to show with `message` too,
   * and give `afterwards`, something to do once it's said it's saved (like
   * deploying again, which says how that went itself).
   * Resolves to whether something was saved. `tab` is where it's shown,
   * to go back to when it's undone.
   */
  async change(label, work, { tab = this.shownTab() } = {}) {
    const [id, key] = [this.historyId(), this.key];
    this.hideError();
    let saved;
    try {
      // what it runs is part of this change, not changes of their own
      saved = await this.queue(() => quietly(work));
    } catch (err) {
      this.showError(err);
      status(t("autosave-save-failed", { label }), true);
      return false;
    }
    if (!saved) return false;
    if (saved.undo) this.record({ label, tab, undo: saved.undo, redo: saved.redo }, { id, key });
    else this.flashSaved();
    status(saved.message ?? t("autosave-saved", { label }));
    // its own errors are in the status bar already
    if (saved.afterwards) await this.queue(saved.afterwards).catch(() => {});
    return true;
  }

  /**
   * Notes a change that's been saved some other way, to be undone: `label`
   * says what was changed, `undo()` and `redo()` save it as it was and as
   * it is, and `tab` is where it's shown. Anything undone can't be redone
   * after.
   */
  record(change, { id = this.historyId(), key = this.key } = {}) {
    this.flashSaved();
    record(id, { tab: this.shownTab(), ...change, part: this, key });
  }

  /** Undoes (or with `redo`, redoes) the latest change made here, about
   *  what's shown, saying so. */
  step(redo) {
    const id = this.historyId();
    return this.queue(async () => {
      const change = take(id, redo, (c) => this.mine(c));
      if (change) await this.undo(id, change, redo);
    });
  }

  /** Undoes (or with `redo`, redoes) change `c` made here, taken out of
   *  history `id` by the main window's Ctrl+Z (undo.js). */
  replay(id, c, redo) {
    return this.queue(() => this.undo(id, c, redo));
  }

  /** Undoes (or with `redo`, redoes) change `c`, taken out of history
   *  `id`, putting it back there if that fails. */
  async undo(id, c, redo) {
    this.hideError();
    // shows what's being undone, if it's on another tab
    if (this.dialog.open && c.tab && c.tab !== this.shownTab()) this.selectTab(c.tab);
    try {
      await quietly(() => (redo ? c.redo() : c.undo()));
    } catch (err) {
      put(id, redo, c, true);
      this.showError(err);
      status(t(redo ? "autosave-redo-failed" : "autosave-undo-failed"), true);
      return;
    }
    put(id, redo, c);
    status(t(redo ? "autosave-redid" : "autosave-undid", { label: c.label }));
  }

  /** Shows "Saved ✓" by the Close button for a moment. */
  flashSaved() {
    if (!this.saved) return;
    clearTimeout(this.savedTimer);
    this.saved.textContent = t("autosave-flash");
    this.saved.classList.remove("flash");
    // restarts the fade for a save straight after another
    void this.saved.offsetWidth;
    this.saved.classList.add("flash");
    this.savedTimer = setTimeout(() => {
      this.saved.classList.remove("flash");
      this.saved.textContent = "";
    }, 1600);
  }

  showButtons() {
    const id = this.historyId();
    const next = { undo: latest(id, false, (c) => this.mine(c)), redo: latest(id, true, (c) => this.mine(c)) };
    this.undoButton.disabled = !next.undo;
    this.redoButton.disabled = !next.redo;
    this.undoButton.title = next.undo
      ? t("autosave-undo-title", { label: next.undo.label })
      : t("autosave-nothing-to-undo");
    this.redoButton.title = next.redo
      ? t("autosave-redo-title", { label: next.redo.label })
      : t("autosave-nothing-to-redo");
  }

  /**
   * Saves the fields in `container` as they change, with `save(field)`:
   * drop-downs, checkboxes and the like straight away, a box of text once
   * it's left or Enter is pressed, and any typing not saved yet when the
   * dialog closes. Once `save` resolves to anything but false, a box's
   * text counts as saved. Fields marked data-autosave="off" are left out.
   */
  watch(container, save) {
    const saveField = async (field) => {
      if (field.closest("[data-autosave=off]")) return;
      const typed = field.value;
      const saved = await save(field);
      if (saved !== false && isText(field) && field.value === typed) field.defaultValue = typed;
    };
    container.addEventListener("change", (e) => {
      if (e.target.matches("input, select, textarea")) saveField(e.target);
    });
    container.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.target.matches("input") && isText(e.target)) {
        e.preventDefault();
        saveField(e.target);
      }
    });
    this.dialog.addEventListener("close", () => {
      for (const field of container.querySelectorAll("input, textarea")) {
        if (unsaved(field)) saveField(field);
      }
    });
  }

  /**
   * Runs `fill`, which fills the form in again, keeping focus where it was
   * and typing that isn't saved yet, matching fields by id or name.
   */
  async refill(fill) {
    const name = (el) => el.id || el.name;
    const focused = this.root.contains(document.activeElement) ? name(document.activeElement) : null;
    const typed = [...this.form.querySelectorAll("input, textarea")].filter(unsaved).map((el) => [name(el), el.value]);
    await fill();
    const find = (key) =>
      key && (document.getElementById(key) ?? this.form.querySelector(`[name="${CSS.escape(key)}"]`));
    for (const [key, value] of typed) {
      const el = find(key);
      if (el && this.form.contains(el) && !el.disabled) el.value = value;
    }
    const el = find(focused);
    if (el && this.form.contains(el)) el.focus({ focusVisible: false });
  }

  /** What `field` is called, for saying what changed: its data-label (a
   *  message's id), or else its label, as a sentence has it (see
   *  autosave-field). */
  labelOf(field) {
    if (field.dataset.label) return t(field.dataset.label);
    const label =
      (field.id && this.form.querySelector(`label[for="${CSS.escape(field.id)}"]`)) || field.closest("label");
    // the label's own words, not its notes or the field itself
    const words = (el) =>
      [...el.childNodes]
        .filter((n) => n.nodeType === Node.TEXT_NODE || !n.matches("small, input, select, textarea, button"))
        .map((n) => n.textContent)
        .join("");
    const text = (label && words(label).trim()) || field.getAttribute("aria-label");
    if (!text) return t("autosave-setting");
    return t("autosave-field", { label: text.trim().replace(/\s+/g, " ") });
  }
}
