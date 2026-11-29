// Collapsing the sidebar: with it on, the sidebar shows a compact form (the
// game's picture, the start of each profile's name), and opens over the main
// area at its usual width (#sidebar[data-open]) while the pointer is over it
// or, moving by keyboard, while focus is in it. See body[data-sidebar] in
// default.css.

const KEY = "sidebarCollapsed";
const button = document.querySelector("#sidebar-collapse");
const sidebar = document.querySelector("#sidebar");
const root = document.documentElement;

function set(collapsed) {
  if (collapsed) document.body.dataset.sidebar = "collapsed";
  else delete document.body.dataset.sidebar;
  button.setAttribute("aria-pressed", String(collapsed));
  const label = collapsed
    ? "Keep the sidebar open"
    : "Collapse the sidebar: show it in full only while the pointer is over it";
  button.title = label;
  button.setAttribute("aria-label", label);
}

let saved = false;
try {
  saved = localStorage.getItem(KEY) === "true";
} catch {}
set(saved);

button.addEventListener("click", () => {
  const collapsed = document.body.dataset.sidebar !== "collapsed";
  set(collapsed);
  try {
    localStorage.setItem(KEY, String(collapsed));
  } catch {}
});

// A moment's wait before opening, so passing over it on the way somewhere
// doesn't open it.
let timer;
const keyboardFocus = () => !root.hasAttribute("data-pointer") && sidebar.contains(document.activeElement);

function open(wait) {
  clearTimeout(timer);
  timer = setTimeout(() => sidebar.setAttribute("data-open", ""), wait);
}

function close() {
  clearTimeout(timer);
  if (sidebar.matches(":hover") || keyboardFocus()) return;
  sidebar.removeAttribute("data-open");
}

sidebar.addEventListener("pointerenter", () => open(120));
sidebar.addEventListener("pointerleave", close);
sidebar.addEventListener("focusin", () => {
  if (!root.hasAttribute("data-pointer")) open(0);
});
// after the focus has moved, so it's known whether it's still inside
sidebar.addEventListener("focusout", () => setTimeout(close));
