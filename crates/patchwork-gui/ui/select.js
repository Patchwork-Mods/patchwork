// Selecting several of the open profile's mods, to act on them all at once
// from a right-click menu or #mods-selection's Actions button (see
// bulkMenu() in mods.js). Like a file manager:
//
// - a click selects only that mod, and in the list opens its row too
//   (closing the row it opened before); clicking it again lets go and
//   closes it
// - Ctrl+click (⌘ on macOS) adds a mod to the selection or takes it out
// - Shift+click selects every mod from the last one clicked to this one
// - dragging from empty space in the Mods tab, or from any part of a mod
//   that isn't text or a button, draws a box, selecting the mods it touches
//   (with Ctrl or Shift held, adding them to the selection)
// - ↑/↓ move to the mod above or below, as a click on it would (with
//   Shift, from the last one clicked, as Shift+click would)
// - Ctrl+A selects every mod shown, Delete removes the selected mods (after
//   asking), and Esc or a click on empty space clears it
// - Space turns the selected mods on, or off if they all are already
// - ↓ in the Mods tab's search box selects the first mod shown, and ↑ on
//   the first mod goes back to the box
//
// The Dependencies section's rows can be selected the same way (by click,
// Ctrl+click, Shift+click, the arrow keys and a box, but not Ctrl+A from
// the mods), to turn them on or off together: flipping the switch of one
// that's selected, Space, or the right-click menu does all of them. A
// selection is of mods or of dependencies, never both: picking one of the
// other kind starts a new one. A box selects what's in the section it was
// started in, or, started outside them, the kind it touches first.
//
// Selected mods get the class `selected`; the box is `.selection-box`.
// What goes with the selection (what the selected mods need, or what needs
// the selected dependencies; see relatedTo() in ties.js) gets `related`.

import { $, h } from "./dom.js";
import { state } from "./state.js";
import { relatedTo } from "./ties.js";
import { closeMenus, popupMenu } from "./menu.js";
import { t } from "./i18n.js";

/** The selected mods' names, or dependencies' keys; see `kind`. */
const selected = new Set();
/** What's selected: "mods" or "dependencies". */
let kind = "mods";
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
/** What's done with selected dependencies; see setDependencyHandlers(). */
let dependencyHandlers = { menu: () => [], toggle: () => {} };
/** Opens or closes a mod's list row; see setRowOpener(). */
let openRow = () => {};
/** Removes the selected mods, after asking; see setRemover(). */
let removeSelected = () => {};
/** Turns the selected mods on or off; see setToggler(). */
let toggleSelected = () => {};

const ITEMS = "#mods .mod-row, #mods .mod-card, #hidden-mods-list .mod-row, #hidden-mods-list .mod-card";
const DEPENDENCIES = "#dependencies-list .dependency-row";
/** What a click on doesn't select its mod, since it does something itself. */
const CONTROLS = "a, button, input, select, textarea, label, summary, [contenteditable]";

/**
 * Where a box can be drawn from (besides the tab's own empty space): any of
 * it that isn't text, a control or an open row's details; see boxCanStart().
 */
const AREA = "#mods, #hidden-mods, #dependencies, #mods-empty";
/** Parts of AREA that keep their own pointer: pressing there never draws a box. */
const NOT_BOX = `${CONTROLS}, .row-details, .menu-items, [role="menu"]`;

const tab = $("#tab-mods");
/** The part of it that scrolls, under the search box. */
const pane = $("#mods-scroll");

/**
 * The mods (or dependencies) on screen, in order, leaving out ones in a
 * closed folder or section.
 */
const shownItems = (of = kind) =>
  [...document.querySelectorAll(of === "dependencies" ? DEPENDENCIES : ITEMS)].filter((li) => li.offsetParent !== null);

const kindOf = (li) => (li.matches(DEPENDENCIES) ? "dependencies" : "mods");
/** What the selection holds for `li`: a mod's name or a dependency's key. */
const idOf = (li) => (li.matches(DEPENDENCIES) ? li.dataset.key : li.dataset.name);

/** Makes the selection one of `of`, letting go of anything of the other kind. */
function selectKind(of) {
  if (kind === of) return;
  selected.clear();
  anchor = cursor = null;
  kind = of;
}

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

/**
 * Says what's done with selected dependencies: `menu()` makes the menu's
 * items, and `toggle()` turns them on or off, for Space.
 */
export function setDependencyHandlers(handlers) {
  dependencyHandlers = handlers;
}

/** The selected mods, in the order they're in the profile. */
export function selectedMods() {
  if (kind !== "mods") return [];
  return (state.profile?.mods ?? []).filter((m) => selected.has(m.name));
}

/** The selected dependencies, in the order the profile lists them. */
export function selectedDependencies() {
  if (kind !== "dependencies") return [];
  return (state.profile?.dependencies ?? []).filter((d) => selected.has(d.key));
}

/** Whether more than one mod is selected, and `name` is one of them. */
export const inSelection = (name) => kind === "mods" && selected.size > 1 && selected.has(name);

/** Whether `name` is selected, alone or with others. */
export const isSelected = (name) => kind === "mods" && selected.has(name);

/** Whether more than one dependency is selected, and `key` is one of them. */
export const dependencyInSelection = (key) => kind === "dependencies" && selected.size > 1 && selected.has(key);

/** Whether dependency `key` is selected, alone or with others. */
export const dependencyIsSelected = (key) => kind === "dependencies" && selected.has(key);

export function clearSelection() {
  const had = selected.size;
  selected.clear();
  kind = "mods";
  if (had) showSelection();
}

/** Selects every mod (or dependency, if those are selected) shown. */
export function selectAll() {
  for (const li of shownItems()) selected.add(idOf(li));
  showSelection();
}

/**
 * Marks the selected mods on screen, after they're drawn again, and lets go
 * of ones that are gone, or all of them for another profile.
 */
export function showSelection() {
  const ids = new Set(
    kind === "dependencies"
      ? (state.profile?.dependencies ?? []).map((d) => d.key)
      : (state.profile?.mods ?? []).map((m) => m.name),
  );
  if (state.profile?.id !== selectedProfile) {
    selected.clear();
    anchor = cursor = opened = null;
    selectedProfile = state.profile?.id ?? null;
  }
  for (const id of selected) if (!ids.has(id)) selected.delete(id);
  if (opened && !(kind === "mods" && selected.size === 1 && selected.has(opened))) {
    openRow(opened, false);
    opened = null;
  }
  for (const li of document.querySelectorAll(ITEMS)) {
    li.classList.toggle("selected", kind === "mods" && selected.has(li.dataset.name));
  }
  for (const li of document.querySelectorAll(DEPENDENCIES)) {
    li.classList.toggle("selected", kind === "dependencies" && selected.has(li.dataset.key));
  }
  const names =
    kind === "dependencies"
      ? (state.profile?.dependencies ?? []).filter((d) => selected.has(d.key)).map((d) => d.name)
      : [...selected];
  const related = names.length ? relatedTo(names) : new Set();
  for (const li of document.querySelectorAll(`${ITEMS}, ${DEPENDENCIES}`)) {
    li.classList.toggle("related", related.has(li.dataset.name) && !li.classList.contains("selected"));
  }
  const bar = $("#mods-selection");
  bar.hidden = selected.size < 2;
  $("#mods-selection-count").textContent = t("mods-selection-count", { count: selected.size });
}

$("#mods-selection-actions").addEventListener("click", (e) =>
  popupMenu(e.currentTarget, kind === "dependencies" ? dependencyHandlers.menu() : bulkMenu()),
);
$("#mods-selection-clear").addEventListener("click", clearSelection);

function pick(li, { toggle, range }) {
  selectKind(kindOf(li));
  const name = idOf(li);
  if (range && anchor) {
    const items = shownItems();
    const from = items.findIndex((i) => idOf(i) === anchor);
    const to = items.indexOf(li);
    if (from >= 0 && to >= 0) {
      if (!toggle) selected.clear();
      for (const i of items.slice(Math.min(from, to), Math.max(from, to) + 1)) selected.add(idOf(i));
      showSelection();
      return;
    }
  }
  if (selected.has(name)) selected.delete(name);
  else selected.add(name);
  anchor = cursor = name;
  showSelection();
}

/**
 * Selects only `li`'s mod, opening its row if it's in the list, or only
 * its dependency (which opens and closes itself).
 */
function selectOnly(li) {
  selectKind(kindOf(li));
  const name = idOf(li);
  selected.clear();
  selected.add(name);
  anchor = cursor = name;
  showSelection(); // closes the row opened before
  if (kind === "mods" && li.classList.contains("mod-row")) {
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
    const li = e.target.closest(`${ITEMS}, ${DEPENDENCIES}`);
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
    const name = idOf(li);
    const only = kindOf(li) === kind && selected.size === 1 && selected.has(name);
    if (kindOf(li) === "dependencies") {
      // its own click handler opens and closes it
      if (e.target.closest(".row-details")) return;
      if (only) clearSelection();
      else selectOnly(li);
    } else if (e.target.closest(".row-details")) {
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
  // and a mod's icon would be dragged as an image rather than draw a box
  if (e.button === 0 && e.target.matches("img") && e.target.closest(AREA) && !e.target.closest(NOT_BOX)) {
    e.preventDefault();
    return;
  }
  if (e.shiftKey && e.target.closest(`${ITEMS}, ${DEPENDENCIES}`) && !e.target.closest(CONTROLS)) e.preventDefault();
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
    const at = items.findIndex((li) => idOf(li) === cursor);
    const step = e.key === "ArrowDown" ? 1 : -1;
    // up from the first mod goes back to the search box it came from
    if (kind === "mods" && at === 0 && step < 0 && !e.shiftKey && searchBox()) {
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
      cursor = idOf(next);
    } else {
      selectOnly(next);
    }
    next.scrollIntoView({ block: "nearest" });
  } else if (e.key === "Delete" && kind === "mods") {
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
    if (kind === "dependencies") dependencyHandlers.toggle();
    else toggleSelected();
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
  const first = shownItems("mods")[0];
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

/** Whether the point is over one of `el`'s own lines of text. */
function overText(el, x, y) {
  for (const node of el.childNodes) {
    if (node.nodeType !== Node.TEXT_NODE || !node.data.trim()) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    for (const r of range.getClientRects()) {
      if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return true;
    }
  }
  return false;
}

/**
 * Whether pressing here can draw a box: anywhere in the mods, hidden mods
 * and dependencies (rows included) but on text, which drags to select it,
 * or a control.
 */
function boxCanStart(e) {
  const el = e.target;
  // the tab's own padding, but not its scroll bar
  if (el === tab || el === pane) return e.offsetX < el.clientWidth;
  if (!(el instanceof Element) || !el.closest(AREA) || el.closest(NOT_BOX)) return false;
  return !overText(el, e.clientX, e.clientY);
}

/** Which kind a box started at `el` selects, or null to go by what it touches first. */
const boxKindAt = (el) =>
  el.closest("#dependencies") ? "dependencies" : el.closest("#mods, #hidden-mods") ? "mods" : null;

tab.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || !boxCanStart(e)) return;
  if (!shownItems("mods").length && !shownItems("dependencies").length) return;
  const keep = e.ctrlKey || e.metaKey || e.shiftKey;
  // what to add to, with Ctrl or Shift, if the box is of the same kind
  const before = { kind, ids: keep ? new Set(selected) : new Set() };
  let boxKind = boxKindAt(e.target);
  // where it started, in the list's scrolled content, so scrolling grows it
  const top0 = pane.getBoundingClientRect().top;
  const start = { x: e.clientX, y: e.clientY - top0 + pane.scrollTop };
  let at = { x: e.clientX, y: e.clientY };
  let box = null;
  let scroller = 0;

  const draw = () => {
    const bounds = pane.getBoundingClientRect();
    const startY = start.y - pane.scrollTop + bounds.top;
    const left = Math.min(start.x, at.x);
    const right = Math.max(start.x, at.x);
    const top = Math.min(startY, at.y);
    const bottom = Math.max(startY, at.y);
    // only the part inside the list's pane shows
    Object.assign(box.style, {
      left: `${Math.max(left, bounds.left)}px`,
      top: `${Math.max(top, bounds.top)}px`,
      width: `${Math.max(0, Math.min(right, bounds.right) - Math.max(left, bounds.left))}px`,
      height: `${Math.max(0, Math.min(bottom, bounds.bottom) - Math.max(top, bounds.top))}px`,
    });
    const touched = (of) =>
      shownItems(of).filter((li) => {
        const r = li.getBoundingClientRect();
        return r.right >= left && r.left <= right && r.bottom >= top && r.top <= bottom;
      });
    let hits = [];
    if (boxKind) {
      hits = touched(boxKind);
    } else {
      for (const of of ["mods", "dependencies"]) {
        hits = touched(of);
        if (hits.length) {
          boxKind = of;
          break;
        }
      }
    }
    const of = boxKind ?? before.kind;
    selectKind(of);
    selected.clear();
    if (before.kind === of) for (const id of before.ids) selected.add(id);
    for (const li of hits) selected.add(idOf(li));
    showSelection();
  };
  const scroll = () => {
    const bounds = pane.getBoundingClientRect();
    const speed =
      at.y < bounds.top + SCROLL_EDGE ? -SCROLL_SPEED : at.y > bounds.bottom - SCROLL_EDGE ? SCROLL_SPEED : 0;
    if (speed) {
      pane.scrollTop += speed;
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
