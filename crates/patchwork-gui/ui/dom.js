// Building the page, and small helpers for showing things in it.

import { status } from "./state.js";
import { lang, t } from "./i18n.js";

export const $ = (sel) => document.querySelector(sel);
export const nextFrame = () => new Promise((r) => requestAnimationFrame(() => r()));
export const ms = (t) => `${Math.round(t)}ms`;

/** Makes an element. `attrs` keys starting with "on" are event listeners.
 * Children that are null, undefined or false are left out, so
 * `cond && h(...)` adds one only if `cond`. */
export function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value == null || value === false) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else if (key === "class") el.className = value;
    else el.setAttribute(key, value === true ? "" : value);
  }
  el.append(...children.flat().filter((c) => c != null && c !== false));
  return el;
}

export function compact(n) {
  if (n < 1e3) return String(n);
  if (n < 1e6) return (n / 1e3).toFixed(1) + "k";
  return (n / 1e6).toFixed(1) + "M";
}

/** Copies a text field's contents to the clipboard. */
export async function copyText(field) {
  try {
    await navigator.clipboard.writeText(field.value);
  } catch {
    // Some webviews don't allow the clipboard API; it's selected, at least.
    field.select();
    document.execCommand("copy");
  }
  status(t("copied"));
}

/** Copies `text` to the clipboard, saying `done` once it has. */
export async function copyString(text, done = t("copied")) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // as copyText() does, from a field that's only there for it
    const field = h("textarea", { style: "position: fixed; opacity: 0" });
    field.value = text;
    document.body.append(field);
    field.select();
    document.execCommand("copy");
    field.remove();
  }
  status(done);
}

/** Cancels `dialog` as its Cancel (or Close) button would, or as Escape
 * does if it has none. A dialog that's busy, with its Cancel disabled or
 * hidden or turning Escape away, stays open. */
export function cancelDialog(dialog) {
  const cancel = [...dialog.querySelectorAll("button[value=cancel]")].find((b) => b.closest("dialog") === dialog);
  if (cancel) {
    if (!cancel.disabled && !cancel.hidden) cancel.click();
  } else if (dialog.dispatchEvent(new Event("cancel", { cancelable: true }))) {
    dialog.close();
  }
}

/** Opens a URL in the browser rather than the app. */
export function openExternal(url) {
  window.__TAURI__.opener.openUrl(url).catch((err) => status(String(err), true));
}

// Web links open in the browser however they're clicked: left, middle, or
// with Ctrl or Shift held, which the webview would otherwise open inside the
// app. (main.rs's `stay_in_app` refuses any that get past this.)
for (const type of ["click", "auxclick"]) {
  document.addEventListener(type, (e) => {
    if (e.button > 1) return; // back and forward (nav.js)
    const a = e.target.closest?.("a[href]");
    if (!a || !/^https?:/.test(a.href)) return;
    e.preventDefault();
    openExternal(a.href);
  }, { capture: true }); // before anything that stops it propagating
}

/** A link that opens in the browser rather than the app, or plain text when
 * there's no URL. */
export function link(url, text) {
  if (!url) return text;
  return h("a", { href: url, title: url }, text);
}

const relativeTime = new Intl.RelativeTimeFormat(lang, { numeric: "auto" });

/** "3 days ago" and the like, for an ISO timestamp. */
export function ago(timestamp) {
  let delta = (Date.parse(timestamp) - Date.now()) / 1000;
  for (const [unit, size] of [
    ["second", 60],
    ["minute", 60],
    ["hour", 24],
    ["day", 30],
    ["month", 12],
    ["year", Infinity],
  ]) {
    if (Math.abs(delta) < size) return relativeTime.format(Math.round(delta), unit);
    delta /= size;
  }
}

/** Up to two letters standing in for a game's picture. */
export function initials(name) {
  const words = name
    .split(/[\s\-_:]+/)
    .filter((w) => w && !/^(a|an|and|of|the)$/i.test(w));
  return words.slice(0, 2).map((w) => w[0].toUpperCase()).join("") || "?";
}

export function chevronIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "M6 9l6 6 6-6");
  svg.append(path);
  return svg;
}

/** A cog, for a mod's settings. */
export function gearIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "gear");
  const circle = document.createElementNS(ns, "circle");
  circle.setAttribute("cx", "12");
  circle.setAttribute("cy", "12");
  circle.setAttribute("r", "3");
  const path = document.createElementNS(ns, "path");
  path.setAttribute(
    "d",
    "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z",
  );
  svg.append(circle, path);
  return svg;
}

export function trashIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute(
    "d",
    "M4 7h16M10 11v6M14 11v6M5 7l1 12a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2l1-12M9 7V4h6v3",
  );
  svg.append(path);
  return svg;
}

/** A bell, for following a mod (see `followToggle` in mods.js). */
export function bellIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9M10.3 21a1.94 1.94 0 0 0 3.4 0");
  svg.append(path);
  return svg;
}

/**
 * Asks for a folder with the system's own picker and puts it in `input`,
 * as a change to it (so a settings dialog saves it). Leaves `input` alone
 * if the picker is cancelled.
 */
export async function pickFolder(input) {
  try {
    const path = await window.__TAURI__.dialog.open({
      directory: true,
      defaultPath: input.value || undefined,
    });
    if (path) {
      input.value = path;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    }
  } catch (err) {
    status(String(err), true);
  }
}

/**
 * Asks for a file with the system's own picker, starting at `start` (a
 * path) if `input` is empty, and puts it in `input` as a change to it,
 * like pickFolder.
 */
export async function pickFile(input, { title, start } = {}) {
  try {
    const path = await window.__TAURI__.dialog.open({
      directory: false,
      multiple: false,
      title,
      defaultPath: input.value || start || undefined,
    });
    if (path) {
      input.value = path;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    }
  } catch (err) {
    status(String(err), true);
  }
}

/** Two chain links, for what a mod needs and what needs it. */
export function linkIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const d of [
    "M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71",
    "M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71",
  ]) {
    const path = document.createElementNS(ns, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

/** A 24×24 line icon drawn from path data, stroked in the current colour. */
function strokeIcon(...paths) {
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

/** An eye, for showing what's hidden. */
export const eyeIcon = () =>
  strokeIcon("M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z", "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z");

/** A struck-out eye, for hiding something. */
export const eyeOffIcon = () =>
  strokeIcon(
    "M9.88 9.88a3 3 0 1 0 4.24 4.24",
    "M10.73 5.08A10.4 10.4 0 0 1 12 5c6.5 0 10 7 10 7a13.2 13.2 0 0 1-1.67 2.68",
    "M6.61 6.61A13.5 13.5 0 0 0 2 12s3.5 7 10 7a9.7 9.7 0 0 0 5.39-1.61",
    "M2 2l20 20",
  );

/** An arrow down onto a tray, for downloading. */
export const downloadIcon = () =>
  strokeIcon("M12 3v12", "M7 10l5 5 5-5", "M5 21h14");

/** A folder, for groups of mods. */
export const folderIcon = () =>
  strokeIcon("M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z");

/** An open folder, for showing a mod's files in the file manager. */
export const folderOpenIcon = () =>
  strokeIcon(
    "m6 14 1.45-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.55 6a2 2 0 0 1-1.94 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.93a2 2 0 0 1 1.66.9l.82 1.2a2 2 0 0 0 1.66.9H18a2 2 0 0 1 2 2v2",
  );

/** A folder with an arrow going into it, for moving a mod into one of the
 * profile's folders (so it isn't taken for opening a folder on disk). */
export const folderMoveIcon = () =>
  strokeIcon(
    "M2 9V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-1",
    "M2 13h10",
    "m9 16 3-3-3-3",
  );

/** A box with an arrow leaving it, for opening a page in the browser. */
export const externalIcon = () =>
  strokeIcon("M15 3h6v6", "M10 14 21 3", "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6");

/** Three dots, for a menu of everything else that can be done. */
export const moreIcon = () => strokeIcon("M5 12h.01", "M12 12h.01", "M19 12h.01");

/** A pencil, for editing how a mod is shown. */
export const pencilIcon = () =>
  strokeIcon("M17 3a2.85 2.85 0 0 1 4 4L7.5 20.5 2 22l1.5-5.5z", "M15 5l4 4");

/** A clock turning back, for a mod's changelog. */
export const historyIcon = () =>
  strokeIcon("M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8", "M3 3v5h5", "M12 7v5l4 2");

/** A gamepad, for which versions of the game a mod works with. */
export const gamepadIcon = () =>
  strokeIcon(
    "M6 11h4M8 9v4M15 12h.01M18 10h.01",
    "M17.32 5H6.68a4 4 0 0 0-3.98 3.59l-.7 6.92A3 3 0 0 0 5 19c1 0 1.5-.5 2-1l1.41-1.41A2 2 0 0 1 9.83 16h4.34a2 2 0 0 1 1.42.59L17 18c.5.5 1 1 2 1a3 3 0 0 0 3-3.49l-.7-6.92A4 4 0 0 0 17.32 5z",
  );

/** A luggage tag, for a mod's tags. */
export function tagIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "M20.6 13.4l-7.2 7.2a2 2 0 0 1-2.8 0L3 13V3h10l7.6 7.6a2 2 0 0 1 0 2.8z");
  const hole = document.createElementNS(ns, "circle");
  hole.setAttribute("cx", "7.5");
  hole.setAttribute("cy", "7.5");
  hole.setAttribute("r", "1.5");
  svg.append(path, hole);
  return svg;
}

// "Learn more" buttons: `<span class="learn-more"><button aria-expanded>`
// then a `.learn-more-panel`. Hovering or focusing the button shows the
// panel (see default.css); clicking it, or Enter or Space, keeps it open
// until it's clicked again, Escape is pressed or something else is clicked.
document.addEventListener("click", (e) => {
  const button = e.target.closest?.(".learn-more > button");
  for (const other of document.querySelectorAll('.learn-more > button[aria-expanded="true"]')) {
    if (other !== button && !other.parentElement.contains(e.target)) other.setAttribute("aria-expanded", "false");
  }
  if (button) button.setAttribute("aria-expanded", String(button.getAttribute("aria-expanded") !== "true"));
});

document.addEventListener(
  "keydown",
  (e) => {
    if (e.key !== "Escape") return;
    const button = e.target.closest?.(".learn-more > button");
    if (button?.getAttribute("aria-expanded") === "true" || button?.matches(":focus-visible")) {
      button.setAttribute("aria-expanded", "false");
      // just this, not the dialog it's in
      e.preventDefault();
      e.stopPropagation();
      button.parentElement.classList.add("learn-more-dismissed");
      button.addEventListener("blur", () => button.parentElement.classList.remove("learn-more-dismissed"), {
        once: true,
      });
    }
  },
  true,
);

// Tabs (`[role=tablist]` of `[role=tab]` buttons, the one showing marked
// aria-selected="true"): only the one showing is a Tab stop, and the arrow
// keys, Home and End move between them, showing each as they go. A tablist
// marked data-manual (the profile's tabs, where Add mods starts a search)
// only moves focus, and Enter or Space shows the tab, as for any button.
// Whoever shows a tab only has to set aria-selected; the Tab stops follow.

/** The tabs of `list` that can be picked: shown and enabled. */
const pickableTabs = (list) =>
  [...list.querySelectorAll("[role=tab]")].filter((tab) => !tab.disabled && tab.getClientRects().length);

/** Makes the tab showing in `list` its only Tab stop (or the first, if none is). */
function rove(list) {
  const tabs = [...list.querySelectorAll("[role=tab]")];
  const stop = tabs.find((tab) => tab.getAttribute("aria-selected") === "true") ?? tabs[0];
  for (const tab of tabs) tab.tabIndex = tab === stop ? 0 : -1;
}

for (const list of document.querySelectorAll("[role=tablist]")) rove(list);
new MutationObserver((changes) => {
  const lists = new Set(changes.map((c) => c.target.closest?.("[role=tablist]")).filter(Boolean));
  for (const list of lists) rove(list);
}).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["aria-selected"] });

document.addEventListener("keydown", (e) => {
  if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const tab = e.target.closest?.("[role=tab]");
  const list = tab?.closest("[role=tablist]");
  if (!list) return;
  const tabs = pickableTabs(list);
  const at = tabs.indexOf(tab);
  if (at < 0) return;
  const rtl = getComputedStyle(list).direction === "rtl";
  const step = { ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1 }[e.key];
  const to =
    e.key === "Home" ? 0 : e.key === "End" ? tabs.length - 1 : step ? (at + step + tabs.length) % tabs.length : null;
  if (to == null) return;
  e.preventDefault();
  const next = tabs[to];
  // the one focused is the Tab stop until another's shown
  for (const other of tabs) other.tabIndex = other === next ? 0 : -1;
  next.focus();
  if (!("manual" in list.dataset)) next.click();
});
