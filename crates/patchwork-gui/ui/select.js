// Selecting several of the open profile's mods, to act on them all at once
// from a right-click menu or #mods-selection's Actions button (see
// bulkMenu() in mods.js). Like a file manager:
//
// - a click selects only that mod, and in the list opens its row too
//   (closing the row it opened before); clicking it again lets go and
//   closes it
// - Ctrl+click (⌘ on macOS) adds a mod to the selection or takes it out
// - Shift+click selects every mod from the last one clicked to this one
// - dragging from empty space in the Mods tab draws a box, selecting the
//   mods it touches (with Ctrl or Shift held, adding them to the selection)
// - ↑/↓ move to the mod above or below, as a click on it would (with
//   Shift, from the last one clicked, as Shift+click would)
// - Ctrl+A selects every mod shown, Delete removes the selected mods (after
//   asking), and Esc or a click on empty space clears it
// - Space turns the selected mods on, or off if they all are already
// - ↓ in the Mods tab's search box selects the first mod shown, and ↑ on
//   the first mod goes back to the box
//
// Selected mods get the class `selected`; the box is `.selection-box`.

import { $, h } from "./dom.js";
import { state } from "./state.js";
import { closeMenus, popupMenu } from "./menu.js";
import { t } from "./i18n.js";

/** The selected mods' names. */
const selected = new Set();
/** The profile they're from. */
let selectedProfile = null;
/** The mod last Ctrl+clicked or clicked alone, which Shift+click goes from. */
let anchor = null;
/** The mod the arrow keys go from. */
let cursor = null;
/**
 * The mod whose list row a click opened, which closes again once it's no
 * longer the only one selected.
 */
let opened = null;
/** Makes the menu of what to do with the selected mods; see setBulkMenu(). */
let bulkMenu = () => [];
/** Opens or closes a mod's list row; see setRowOpener(). */
let openRow = () => {};
/** Removes the selected mods, after asking; see setRemover(). */
let removeSelected = () => {};
/** Turns the selected mods on or off; see setToggler(). */
let toggleSelected = () => {};

const ITEMS = "#mods .mod-row, #mods .mod-card, #hidden-mods-list .mod-row, #hidden-mods-list .mod-card";
/** What a click on doesn't select its mod, since it does something itself. */
const CONTROLS = "a, button, input, select, textarea, label, summary, [contenteditable]";

/** The empty space around and between the mods that a box can be drawn from. */
const EMPTY = "#tab-mods, #mods, #hidden-mods, #hidden-mods-list, .folder-mods, .mod-folder, #mods-empty";

const tab = $("#tab-mods");

/** The mods on screen, in order, leaving out ones in a closed folder or section. */
const shownItems = () => [...document.querySelectorAll(ITEMS)].filter((li) => li.offsetParent !== null);

/** Says what's done with the selected mods; `menu()` makes its items. */
export function setBulkMenu(menu) {
  bulkMenu = menu;
}

/** Says how to open or close a mod's list row: `open(name, open)`. */
export function setRowOpener(open) {
  openRow = open;
}

/** Says how to remove the selected mods, for the Delete key. */
export function setRemover(remove) {
  removeSelected = remove;
}

/** Says how to turn the selected mods on or off, for Space. */
export function setToggler(toggle) {
  toggleSelected = toggle;
}

/** The selected mods, in the order they're in the profile. */
export function selectedMods() {
  return (state.profile?.mods ?? []).filter((m) => selected.has(m.name));
}

/** Whether more than one mod is selected, and `name` is one of them. */
export const inSelection = (name) => selected.size > 1 && selected.has(name);

/** Whether `name` is selected, alone or with others. */
export const isSelected = (name) => selected.has(name);

export function clearSelection() {
  if (!selected.size) return;
  selected.clear();
  showSelection();
}

/** Selects every mod shown. */
export function selectAll() {
  for (const li of shownItems()) selected.add(li.dataset.name);
  showSelection();
}

/**
 * Marks the selected mods on screen, after they're drawn again, and lets go
 * of ones that are gone, or all of them for another profile.
 */
export function showSelection() {
  const names = new Set(state.profile?.mods.map((m) => m.name));
  if (state.profile?.id !== selectedProfile) {
    selected.clear();
    anchor = cursor = opened = null;
    selectedProfile = state.profile?.id ?? null;
  }
  for (const name of selected) if (!names.has(name)) selected.delete(name);
  if (opened && !(selected.size === 1 && selected.has(opened))) {
    openRow(opened, false);
    opened = null;
  }
  for (const li of document.querySelectorAll(ITEMS)) li.classList.toggle("selected", selected.has(li.dataset.name));
  const bar = $("#mods-selection");
  bar.hidden = selected.size < 2;
  $("#mods-selection-count").textContent = t("mods-selection-count", { count: selected.size });
}

$("#mods-selection-actions").addEventListener("click", (e) => popupMenu(e.currentTarget, bulkMenu()));
$("#mods-selection-clear").addEventListener("click", clearSelection);

function pick(li, { toggle, range }) {
  const name = li.dataset.name;
  if (range && anchor) {
    const items = shownItems();
    const from = items.findIndex((i) => i.dataset.name === anchor);
    const to = items.indexOf(li);
    if (from >= 0 && to >= 0) {
      if (!toggle) selected.clear();
      for (const i of items.slice(Math.min(from, to), Math.max(from, to) + 1)) selected.add(i.dataset.name);
      showSelection();
      return;
    }
  }
  if (selected.has(name)) selected.delete(name);
  else selected.add(name);
  anchor = cursor = name;
  showSelection();
}

/** Selects only `li`'s mod, opening its row if it's in the list. */
function selectOnly(li) {
  const name = li.dataset.name;
  selected.clear();
  selected.add(name);
  anchor = cursor = name;
  showSelection(); // closes the row opened before
  if (li.classList.contains("mod-row")) {
    openRow(name, true);
    opened = name;
  }
}

/** Set right after a box is drawn, so the click its pointerup makes doesn't clear it. */
let justBoxed = false;

// in the capture phase, so a list row doesn't also expand
tab.addEventListener(
  "click",
  (e) => {
    if (justBoxed) {
      justBoxed = false;
      e.stopPropagation();
      return;
    }
    if (e.target.closest("#mods-selection")) return;
    const li = e.target.closest(ITEMS);
    const toggle = e.ctrlKey || e.metaKey;
    if (li && (toggle || e.shiftKey) && !e.target.closest(CONTROLS)) {
      e.preventDefault();
      e.stopPropagation();
      pick(li, { toggle, range: e.shiftKey });
      return;
    }
    if (toggle || e.shiftKey) return;
    if (!li) {
      clearSelection();
      return;
    }
    // the mod's own buttons and links, and the end of selecting its text,
    // leave the selection be
    if (e.target.closest(CONTROLS) || !(getSelection()?.isCollapsed ?? true)) return;
    const name = li.dataset.name;
    const only = selected.size === 1 && selected.has(name);
    if (e.target.closest(".row-details")) {
      // inside an open row: it's selected, but stays open
      if (!only) selectOnly(li);
    } else if (only && (li.classList.contains("mod-card") || li.classList.contains("expanded"))) {
      openRow(name, false);
      clearSelection();
    } else {
      selectOnly(li);
    }
  },
  true,
);

// Shift+clicking selects text otherwise
tab.addEventListener("mousedown", (e) => {
  if (e.shiftKey && e.target.closest(ITEMS) && !e.target.closest(CONTROLS)) e.preventDefault();
});

document.addEventListener("keydown", (e) => {
  if (tab.hidden || !tab.offsetParent || e.target.closest?.("input, textarea, select, [contenteditable], dialog")) return;
  // a settings page over the list (see autosave.js), with nothing in it focused
  if (document.querySelector("dialog.page[open]")) return;
  if (e.key === "Escape" && selected.size && !document.querySelector(".context-menu:not([hidden])")) {
    clearSelection();
  } else if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "a" && shownItems().length) {
    e.preventDefault();
    selectAll();
  } else if (e.ctrlKey || e.metaKey || e.altKey || !selected.size || document.querySelector(".context-menu:not([hidden])")) {
    return;
  } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    const items = shownItems();
    const at = items.findIndex((li) => li.dataset.name === cursor);
    const step = e.key === "ArrowDown" ? 1 : -1;
    // up from the first mod goes back to the search box it came from
    if (at === 0 && step < 0 && !e.shiftKey && searchBox()) {
      e.preventDefault();
      clearSelection();
      searchBox().focus();
      return;
    }
    const next = items[at < 0 ? 0 : Math.max(0, Math.min(items.length - 1, at + step))];
    if (!next) return;
    e.preventDefault();
    if (e.shiftKey && anchor) {
      pick(next, { range: true });
      cursor = next.dataset.name;
    } else {
      selectOnly(next);
    }
    next.scrollIntoView({ block: "nearest" });
  } else if (e.key === "Delete") {
    e.preventDefault();
    removeSelected();
  }
});

// Space, before toolbar.js would type it into the search box. Buttons and
// switches with focus keep it, to press themselves.
document.addEventListener(
  "keydown",
  (e) => {
    if (e.key !== " " || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || !selected.size) return;
    if (tab.hidden || !tab.offsetParent || e.target.closest?.(`${CONTROLS}, dialog, [role="menu"]`)) return;
    if (document.querySelector("dialog[open], .context-menu:not([hidden])")) return;
    e.preventDefault();
    toggleSelected();
  },
  true,
);

/** The Mods tab's search box, if it's showing. */
const searchBox = () => {
  const box = $("#mod-search");
  return box.offsetParent ? box : null;
};

// ↓ from the search box selects the first mod shown, leaving the box so the
// arrow keys and Space go to the mods.
$("#mod-search").addEventListener("keydown", (e) => {
  if (e.key !== "ArrowDown" || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
  const first = shownItems()[0];
  if (!first) return;
  e.preventDefault();
  e.target.blur();
  selectOnly(first);
  first.scrollIntoView({ block: "nearest" });
});

// The selection box, drawn from empty space in the tab.

/** How far the pointer goes before it's a box rather than a click. */
const BOX_SLOP = 4;
const SCROLL_EDGE = 40;
const SCROLL_SPEED = 14;

tab.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || !e.target.matches(EMPTY)) return;
  // the scroll bar
  if (e.target === tab && e.offsetX >= tab.clientWidth) return;
  if (!shownItems().length) return;
  const keep = e.ctrlKey || e.metaKey || e.shiftKey;
  const base = keep ? new Set(selected) : new Set();
  // where it started, in the tab's scrolled content, so scrolling grows it
  const top0 = tab.getBoundingClientRect().top;
  const start = { x: e.clientX, y: e.clientY - top0 + tab.scrollTop };
  let at = { x: e.clientX, y: e.clientY };
  let box = null;
  let scroller = 0;

  const draw = () => {
    const bounds = tab.getBoundingClientRect();
    const startY = start.y - tab.scrollTop + bounds.top;
    const left = Math.min(start.x, at.x);
    const right = Math.max(start.x, at.x);
    const top = Math.min(startY, at.y);
    const bottom = Math.max(startY, at.y);
    // only the part inside the tab shows
    Object.assign(box.style, {
      left: `${Math.max(left, bounds.left)}px`,
      top: `${Math.max(top, bounds.top)}px`,
      width: `${Math.max(0, Math.min(right, bounds.right) - Math.max(left, bounds.left))}px`,
      height: `${Math.max(0, Math.min(bottom, bounds.bottom) - Math.max(top, bounds.top))}px`,
    });
    selected.clear();
    for (const name of base) selected.add(name);
    for (const li of shownItems()) {
      const r = li.getBoundingClientRect();
      if (r.right >= left && r.left <= right && r.bottom >= top && r.top <= bottom) selected.add(li.dataset.name);
    }
    showSelection();
  };
  const scroll = () => {
    const bounds = tab.getBoundingClientRect();
    const speed =
      at.y < bounds.top + SCROLL_EDGE ? -SCROLL_SPEED : at.y > bounds.bottom - SCROLL_EDGE ? SCROLL_SPEED : 0;
    if (speed) {
      tab.scrollTop += speed;
      draw();
    }
    scroller = requestAnimationFrame(scroll);
  };
  const move = (ev) => {
    at = { x: ev.clientX, y: ev.clientY };
    if (!box) {
      if (Math.hypot(at.x - e.clientX, at.y - e.clientY) < BOX_SLOP) return;
      closeMenus();
      getSelection()?.removeAllRanges();
      box = h("div", { class: "selection-box", "aria-hidden": "true" });
      document.body.append(box);
      document.documentElement.classList.add("box-selecting");
      scroller = requestAnimationFrame(scroll);
    }
    ev.preventDefault();
    draw();
  };
  const end = () => {
    removeEventListener("pointermove", move);
    removeEventListener("pointerup", end);
    removeEventListener("pointercancel", end);
    if (!box) return;
    cancelAnimationFrame(scroller);
    box.remove();
    document.documentElement.classList.remove("box-selecting");
    // the click the pointerup makes may land on the tab or not at all
    justBoxed = true;
    setTimeout(() => (justBoxed = false), 0);
  };
  addEventListener("pointermove", move);
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
});
