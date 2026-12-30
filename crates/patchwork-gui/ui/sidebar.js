// Collapsing the sidebar: with it on, the sidebar shows a compact form (the
// game's picture, the start of each profile's name), and opens over the main
// area at its usual width (#sidebar[data-open]) while the pointer is over it
// or, moving by keyboard, while focus is in it. See body[data-sidebar] in
// default.css.

import { t } from "./i18n.js";
import { pref } from "./prefs.js";

const KEY = "sidebarCollapsed";
const button = document.querySelector("#sidebar-collapse");
const sidebar = document.querySelector("#sidebar");
const root = document.documentElement;

function set(collapsed) {
  if (collapsed) document.body.dataset.sidebar = "collapsed";
  else delete document.body.dataset.sidebar;
  button.setAttribute("aria-pressed", String(collapsed));
  const label = t(collapsed ? "sidebar-expand" : "sidebar-collapse");
  button.title = label;
  button.setAttribute("aria-label", label);
}

// How it starts is the "sidebar.start" pref: as it was left (kept here,
// as where the user left things isn't a pref), open or collapsed.
let saved = false;
try {
  saved = localStorage.getItem(KEY) === "true";
} catch {}
const start = pref("sidebar.start");
set(start === "last" ? saved : start === "collapsed");

button.addEventListener("click", () => {
  const collapsed = document.body.dataset.sidebar !== "collapsed";
  set(collapsed);
  try {
    localStorage.setItem(KEY, String(collapsed));
  } catch {}
});

// A moment's wait before opening, so passing over it on the way somewhere
// (like out of the window to its left) doesn't open it.
let timer;
// Whether the pointer's over it, kept from its own events: `:hover` can stay
// set after the pointer leaves the window.
let pointerIn = false;
const keyboardFocus = () => !root.hasAttribute("data-pointer") && sidebar.contains(document.activeElement);

function open(wait) {
  clearTimeout(timer);
  timer = setTimeout(() => {
    if (pointerIn || keyboardFocus()) sidebar.setAttribute("data-open", "");
  }, wait);
}

function close() {
  clearTimeout(timer);
  if (pointerIn || keyboardFocus()) return;
  sidebar.removeAttribute("data-open");
}

function pointerOut() {
  pointerIn = false;
  close();
}

sidebar.addEventListener("pointerenter", () => {
  pointerIn = true;
  open(120);
});
sidebar.addEventListener("pointerleave", pointerOut);
// Leaving the window doesn't always send the sidebar a pointerleave, but
// it's an `out` to nowhere, or the window losing focus to another one.
document.addEventListener("pointerout", (e) => {
  if (!e.relatedTarget) pointerOut();
});
document.addEventListener("mouseout", (e) => {
  if (!e.relatedTarget) pointerOut();
});
document.documentElement.addEventListener("mouseleave", pointerOut);
window.addEventListener("blur", pointerOut);
sidebar.addEventListener("focusin", () => {
  if (!root.hasAttribute("data-pointer")) open(0);
});
// after the focus has moved, so it's known whether it's still inside
sidebar.addEventListener("focusout", () => setTimeout(close));
