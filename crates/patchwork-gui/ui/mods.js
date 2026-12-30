// The open profile's mods, as cards or list rows.

import {
  activity,
  errorText,
  gameInfo,
  invoke,
  run,
  sourceName,
  state,
  status,
  WaitingForDownloads,
} from "./state.js";
import {
  $,
  ago,
  bellIcon,
  chevronIcon,
  compact,
  copyString,
  downloadIcon,
  externalIcon,
  folderOpenIcon,
  gamepadIcon,
  h,
  historyIcon,
  initials,
  link,
  linkIcon,
  moreIcon,
  openExternal,
  pencilIcon,
  tagIcon,
  trashIcon,
} from "./dom.js";
import { openProfile, refresh, showProfile } from "./profile.js";
import { isHidden, modQuery, modTags, renderTagFilterCount } from "./toolbar.js";
import { markUpdates, updateMod, updateModNow, updateMods } from "./deploy.js";
import { renderEntries, showChangelog } from "./changelog.js";
import { dragHandle, dragging } from "./reorder.js";
import {
  arrange,
  drawLater,
  intoFolder,
  folderButton,
  folderItems,
  folderItemsForAll,
  folderOf,
  folderSection,
  isCollapsed,
  modBundle,
  refreshFolder,
  saveTop,
} from "./folders.js";
import { conflictMark } from "./conflicts.js";
import { describeVersions, gameVersionsOf, showGameVersions } from "./gameversions.js";
import { notNeededOf, notNeededRows, requirementsList, requirementsMark } from "./requirements.js";
import { settingsButton, settingsChips, settingsOf } from "./config.js";
import { sendMine } from "./send.js";
import { onContext, popupMenu } from "./menu.js";
import {
  clearSelection,
  dependencyInSelection,
  dependencyIsSelected,
  inSelection,
  isSelected,
  selectAll,
  selectedDependencies,
  selectedMods,
  setBulkMenu,
  setDependencyHandlers,
  setRemover,
  setRowOpener,
  setToggler,
  showSelection,
} from "./select.js";
import { showEditMod } from "./editmod.js";
import { ADD_TAB, selectTab } from "./browse.js";
import { MODS_TAB, modsOnTab, shownKindTab, tabOf } from "./kinds.js";
import { go } from "./nav.js";
import { onPref, pref, setPref } from "./prefs.js";
import { moving } from "./snap.js";
import { RESTYLED } from "./theme.js";
import { andList, andListParts, lang, t, translate } from "./i18n.js";
import { bringsIn, forMods, neededByOf, needsOf, standsInFor, stillNeeding } from "./ties.js";

// The Mods tab shows mods either as cards, like a source's search results,
// or as a denser list of rows that each expand to show the rest.

/** "cards" or "list"; the "mods.view" pref. */
export let modsView = pref("mods.view");

export function setModsView(view) {
  setPref("mods.view", view).catch((e) => status(errorText(e), true));
}

/** Marks the view switch's button for `modsView`. */
function markModsView() {
  for (const button of document.querySelectorAll("#mods-view button")) {
    button.setAttribute("aria-pressed", String(button.dataset.view === modsView));
  }
}
markModsView();

onPref("mods.view", (view) => {
  modsView = view;
  markModsView();
  if (state.profile) renderMods(state.profile.mods);
});

for (const button of document.querySelectorAll("#mods-view button")) {
  button.addEventListener("click", () => setModsView(button.dataset.view));
}

/**
 * "arranged" (the profile's own order, which the user rearranges) or "load"
 * (the order mods deploy in, with priorities applied); remembered between
 * runs. The two only differ once a mod has a priority.
 */
let modsOrder = pref("mods.order");

function setModsOrder(order) {
  setPref("mods.order", order).catch((e) => status(errorText(e), true));
}

onPref("mods.order", (order) => {
  modsOrder = order;
  if (state.profile) renderMods(state.profile.mods);
});

for (const button of document.querySelectorAll("#mods-order button")) {
  button.addEventListener("click", () => setModsOrder(button.dataset.order));
}

/** Whether the load order is showing: picked, and different from the arrangement. */
function showingLoadOrder(mods) {
  const differs = mods.some((m) => m.priority);
  $("#mods-order").hidden = !differs;
  const load = differs && modsOrder === "load";
  for (const button of document.querySelectorAll("#mods-order button")) {
    button.setAttribute("aria-pressed", String((button.dataset.order === "load") === load));
  }
  return load;
}

/** The mods whose list rows are expanded, by key, so re-renders keep them open. */
const expandedRows = new Set();
/** Opens or closes each list row on screen, by mod name; for select.js. */
const rowOpeners = new Map();
setRowOpener((name, open) => rowOpeners.get(name)?.(open));

// An added mod's list row: a handle to drag it by, its picture, name and
// author (a link to their mods), a bell to follow it, an on/off switch and
// its version, and an arrow that expands it to show its description, when
// it was updated, its source id (a link to its page), and icon buttons to
// edit it, see its changelog and the like, and remove it.
/** A warning sign on a mod with issues (see Patchwork::issues), saying what
 * they are when hovered, which opens Activity at them when clicked. */
function issueMark(m) {
  const issues = (state.profile?.issues ?? []).filter((i) => i.mods.includes(m.name));
  if (!issues.length) return null;
  const messages = issues.map((i) => i.message).join("\n");
  return h(
    "button",
    {
      type: "button",
      class: "mod-issue",
      title: t("mods-issue-title", { messages }),
      "aria-label": messages,
      onclick: (e) => {
        // it sits on a list row's head, which expands the row when clicked
        e.stopPropagation();
        activity.open({ mod: m.name });
      },
    },
    "⚠",
  );
}

/** A download arrow on a locked mod whose file isn't here yet (one a sync
 * brought in that has to be downloaded from the browser, say), which
 * downloads what the profile is missing when clicked: what has to come
 * from the browser opens Activity's Download from the browser. Deploying
 * does the same first, so it's a quiet mark rather than a warning. */
function downloadMark(m) {
  if (!m.notDownloaded) return null;
  const label = t("mods-not-downloaded", { mod: m.name });
  return h(
    "button",
    {
      type: "button",
      class: "mod-not-downloaded",
      title: t("mods-not-downloaded-title"),
      "aria-label": label,
      onclick: async (e) => {
        // it sits on a list row's head, which expands the row when clicked
        e.stopPropagation();
        const id = state.profile.id;
        status(t("mods-downloading-missing"));
        try {
          await run("download_missing", { id });
          status(t("mods-downloaded-missing"));
        } catch (err) {
          if (!(err instanceof WaitingForDownloads)) throw err;
        } finally {
          await openProfile(id);
        }
      },
    },
    downloadIcon(),
  );
}

/**
 * Brings mod `name` of the open profile into view, on its kind tab, and
 * marks it for a moment: for Activity's links to the mods a problem is
 * about. Does nothing for one the list isn't showing (hidden by a search,
 * say).
 */
export function revealMod(name) {
  if (!state.profile) return;
  const m = state.profile.mods.find((m) => m.name === name);
  // a dependency isn't one of the mods, and its row is on the first tab
  const tab = m ? tabOf(m) : MODS_TAB;
  if (state.tab !== tab) selectTab(tab);
  // one of those an opening profile left for later
  drawRest?.();
  const rows = [...document.querySelectorAll("#tab-mods .mod-row, #tab-mods .mod-card")].filter(
    (el) => el.dataset.name === name,
  );
  // shown, or in a section that's only closed, like Dependencies
  const el = rows.find((el) => el.offsetParent) ?? rows.find((el) => el.closest("details:not([open])"));
  if (!el) return;
  const closed = el.closest("details:not([open])");
  if (closed) closed.open = true;
  el.scrollIntoView({ block: "center" });
  el.classList.remove("revealed");
  // read, so taking the class off and on again starts it over
  void el.offsetWidth;
  el.classList.add("revealed");
}


/**
 * A bell that follows the mod when clicked, so the daemon's update check
 * sends a desktop notification when a new version is out, or stops
 * following it. Mods are followed by source and id, so in every profile
 * that has them. Only shown while followed (see inUseOnly()): the mod's
 * menu has Follow.
 */
function followToggle(m) {
  if (!m.versioned && !m.followed) return null;
  const button = h("button", { type: "button", class: "follow-toggle" }, bellIcon());
  const show = () => {
    inUseOnly(button, m.followed);
    button.setAttribute("aria-pressed", String(!!m.followed));
    button.title = m.followed ? t("mods-followed-title") : t("mods-follow-title");
    button.setAttribute("aria-label", t("mods-follow-label", { mod: m.name }));
  };
  show();
  button.addEventListener("click", async (e) => {
    // it sits on a list row, which expands when clicked
    e.stopPropagation();
    button.disabled = true;
    try {
      await setFollowed(m, !m.followed);
      show();
    } finally {
      button.disabled = false;
    }
  });
  return button;
}

/** Has a pinned mod's updates pointed out, or never again; see openUpdate(). */
async function setIgnoreUpdates(m, ignore) {
  const profile = await run("set_ignore_updates", { id: state.profile.id, name: m.name, ignore });
  showProfile(profile);
  status(
    ignore ? t("mods-update-ignored", { mod: m.name, followed: "no" }) : t("mods-update-told", { mod: m.name }),
  );
}

/** Follows a mod, or stops following it; see followToggle(). */
async function setFollowed(m, follow) {
  const { unheard } = await run("set_followed", { source: m.source, id: m.id, follow });
  m.followed = follow;
  if (!follow) status(t("mods-unfollowed", { mod: m.name }));
  else if (unheard) status(t("mods-followed-unheard", { mod: m.name, reason: unheard }));
  else status(t("mods-followed", { mod: m.name }));
}

/**
 * Marks `el` as only shown while it's in use (`inUse`, or its data-in-use
 * set later): the follow bell and the priority chip, which the mod's menu
 * has either way. See [data-in-use-only] in default.css.
 */
function inUseOnly(el, inUse = el.hasAttribute("data-in-use")) {
  el.setAttribute("data-in-use-only", "");
  el.toggleAttribute("data-in-use", !!inUse);
  return el;
}

/** A small icon button with its name as a hidden label (which themes may
 * show instead of the icon) and as its tooltip, unless `title` says more. */
function iconAction(icon, label, attrs = {}) {
  return h(
    "button",
    { type: "button", title: label, ...attrs, class: `icon-action ${attrs.class ?? ""}`.trim() },
    icon,
    h("span", { class: "action-label" }, label),
  );
}

/** A mod's id at its source, as a link to its page there when it has one. */
function sourceLink(m, item) {
  const text = `${m.source}:${m.shownId}`;
  if (!item.url) return h("span", {}, text);
  const a = link(item.url, text);
  a.classList.add("quiet-link");
  a.title = t("mods-open-page", { url: item.url });
  return a;
}

/** How many authors to name before the rest are left to the tooltip. */
const AUTHORS_SHOWN = 3;

/**
 * A mod's author(s), shortened to the first few when there are many (sources
 * join several with ", "), with the full list in the tooltip. A link to
 * their other mods when there's a page for them; `quiet` for the mod list.
 */
function authorLink(item, quiet = true) {
  const names = item.author.split(", ");
  const shortened = names.length > AUTHORS_SHOWN;
  const text = shortened ? t("mods-authors-shortened", { names: names.slice(0, AUTHORS_SHOWN).join(", ") }) : item.author;
  const a = link(item.author_url, text);
  if (typeof a === "string") return shortened ? h("span", { title: item.author }, text) : text;
  if (quiet) a.classList.add("quiet-link");
  const page = t("mods-author-page", { url: item.author_url });
  a.title = shortened ? `${item.author}\n${page}` : page;
  return a;
}

/** A priority with its sign, like "+2" or "−1". */
const signed = (n) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : "0");

/** Reads a typed priority, allowing a "−" for a minus; null if it isn't a whole number. */
function parsePriority(text) {
  const typed = text.trim().replace("−", "-");
  return /^[-+]?\d{1,9}$/.test(typed) ? Number(typed) : null;
}

/** Fills each priority chip on screen in again, from its mod. */
const chipFills = new WeakMap();
function refreshChips() {
  for (const chip of document.querySelectorAll(".mod-priority")) chipFills.get(chip)?.();
}

/**
 * Saves a mod's priority. It stays where it is, unless the load order is
 * showing, when the mods are drawn again (keeping the focus on its chip).
 */
async function savePriority(m, priority) {
  if ((m.priority ?? 0) === priority) return;
  const { id } = state.profile;
  let profile;
  try {
    profile = await run("set_priority", { id, name: m.name, priority });
  } catch {
    refreshChips();
    return;
  }
  if (state.profile?.id !== id) return;
  status(priority ? t("priority-set", { mod: m.name, priority: signed(priority) }) : t("priority-reset", { mod: m.name }));
  const mods = state.profile.mods;
  const same =
    profile.mods.length === mods.length && profile.mods.every((n, i) => n.key === mods[i].key);
  if (!same || modsOrder === "load") {
    const focused = document.activeElement?.classList.contains("mod-priority");
    showProfile(profile);
    if (focused) {
      document
        .querySelector(`#mods [data-name="${CSS.escape(m.name)}"] .mod-priority`)
        ?.focus({ preventScroll: true });
    }
    return;
  }
  // the cards and rows on screen were made from these, so keep them up to date
  // (a priority of 0 isn't sent at all, so it's cleared first)
  profile.mods = profile.mods.map((n, i) => Object.assign(mods[i], { priority: 0 }, n));
  showProfile(profile, { keepMods: true });
  showingLoadOrder(profile.mods);
  refreshChips();
}

/** The priority that puts a mod after every other one, or before them. */
function extremePriority(m, last) {
  const others = (state.profile?.mods ?? []).filter((o) => o !== m).map((o) => o.priority ?? 0);
  const own = m.priority ?? 0;
  if (last) {
    const top = Math.max(0, ...others);
    return own > top ? own : top + 1;
  }
  const bottom = Math.min(0, ...others);
  return own < bottom ? own : bottom - 1;
}

/** The open priority popover, if any, and what closes it. */
let priorityPopover = null;

function closePriority({ save }) {
  const open = priorityPopover;
  if (!open) return;
  priorityPopover = null;
  open.el.remove();
  open.chip.classList.remove("open");
  open.chip.setAttribute("aria-expanded", "false");
  open.chip.toggleAttribute("data-in-use", (open.m.priority ?? 0) !== 0);
  if (save) {
    const n = parsePriority(open.field.value);
    if (n != null) savePriority(open.m, n);
  }
}

/**
 * Opens the popover for changing a mod's priority under its chip: a field
 * with − and + either side, and buttons that load it last, first, or
 * reset it. It's put on the page itself, so a card's edges don't cut it off.
 * `typed` starts the field off with what was typed on the chip.
 */
function openPriority(chip, m, typed) {
  closePriority({ save: true });
  closeUpdate();
  const field = h("input", {
    type: "text",
    inputmode: "numeric",
    class: "priority-field",
    value: typed ?? String(m.priority ?? 0),
    "aria-label": t("priority-of", { mod: m.name }),
  });
  const step = (by) => {
    field.value = String((parsePriority(field.value) ?? m.priority ?? 0) + by);
    field.focus();
  };
  const choose = (n) => {
    field.value = String(n);
    closePriority({ save: true });
    chip.focus();
  };
  const button = (text, attrs, onclick) => h("button", { type: "button", ...attrs, onclick }, text);
  const el = h(
    "div",
    { class: "priority-popover", role: "dialog", "aria-label": t("priority-of", { mod: m.name }) },
    h(
      "div",
      { class: "priority-stepper" },
      button("−", { title: t("priority-lower-title"), "aria-label": t("priority-lower") }, () => step(-1)),
      field,
      button("+", { title: t("priority-higher-title"), "aria-label": t("priority-higher") }, () => step(1)),
    ),
    h("p", { class: "muted" }, t("priority-note")),
    h(
      "div",
      { class: "priority-actions" },
      button(t("priority-last"), { title: t("priority-last-title") }, () => choose(extremePriority(m, true))),
      button(t("priority-first"), { title: t("priority-first-title") }, () => choose(extremePriority(m, false))),
      button(t("priority-reset-button"), { title: t("priority-reset-title") }, () => choose(0)),
    ),
  );
  field.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      closePriority({ save: true });
      chip.focus();
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      step(e.key === "ArrowUp" ? 1 : -1);
    }
  });
  el.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      closePriority({ save: false });
      chip.focus();
    }
  });
  // a click anywhere else saves it, as does leaving it by tabbing
  el.addEventListener("focusout", (e) => {
    if (priorityPopover?.el === el && e.relatedTarget && !el.contains(e.relatedTarget)) {
      closePriority({ save: true });
    }
  });
  priorityPopover = { el, chip, m, field };
  chip.classList.add("open");
  chip.setAttribute("aria-expanded", "true");
  // shown while it's open, for the menu's Priority with Advanced off
  chip.setAttribute("data-in-use", "");
  placePopover(el, chip);
  field.focus();
  if (typed == null) field.select();
  else field.setSelectionRange(typed.length, typed.length);
}

/**
 * Puts popover `el` on the page below `anchor`, lined up with its right
 * edge, or above it if there isn't room, kept on screen.
 */
function placePopover(el, anchor) {
  document.body.append(el);
  const at = anchor.getBoundingClientRect();
  const { offsetWidth: w, offsetHeight: ht } = el;
  const left = Math.max(4, Math.min(at.right - w, innerWidth - w - 4));
  const top = at.bottom + 4 + ht > innerHeight ? Math.max(4, at.top - 4 - ht) : at.bottom + 4;
  el.style.left = `${left}px`;
  el.style.top = `${top}px`;
}

/** The chip whose popover a press on it just closed, so the click that
 * follows doesn't open it again. */
let closedByChip = null;

document.addEventListener("mousedown", (e) => {
  closedByChip = null;
  if (priorityPopover && !priorityPopover.el.contains(e.target)) {
    if (priorityPopover.chip.contains(e.target)) closedByChip = priorityPopover.chip;
    closePriority({ save: true });
  }
  if (updatePopover && !updatePopover.el.contains(e.target)) {
    if (updatePopover.mark.contains(e.target)) closedByChip = updatePopover.mark;
    closeUpdate();
  }
});
// they'd be left behind on scrolling
document.addEventListener(
  "scroll",
  (e) => {
    if (priorityPopover && !priorityPopover.el.contains(e.target)) closePriority({ save: true });
    if (updatePopover && !updatePopover.el.contains(e.target)) closeUpdate();
  },
  true,
);

/** Two arrows, one up and one down, for a priority that's still 0. */
function priorityIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "M8 4v16M4 8l4-4 4 4M16 20V4M12 16l4 4 4-4");
  svg.append(path);
  return svg;
}

/**
 * A mod's priority, as a small chip: only shown once it's set (see
 * inUseOnly(); the mod's menu sets it), as a pill saying "+2" or "−1", or
 * while its popover is open. Clicking it opens a popover to change it; the arrow
 * keys change it directly (Page Up and Down by 10), Delete resets it, and
 * typing a number opens the popover with it.
 */
function priorityInput(m) {
  const chip = h("span", {
    class: "mod-priority",
    role: "spinbutton",
    tabindex: 0,
    title: t("priority-title"),
    "aria-label": t("priority-of", { mod: m.name }),
    "aria-haspopup": "dialog",
    "aria-expanded": "false",
  });
  // what the arrow keys have it at, saved once they stop for a moment
  let pending = null;
  let timer = null;
  inUseOnly(chip);
  const show = (n) => {
    chip.classList.toggle("set", n !== 0);
    chip.toggleAttribute("data-in-use", n !== 0 || chip.classList.contains("open"));
    chip.replaceChildren(n ? signed(n) : priorityIcon());
    chip.setAttribute("aria-valuenow", String(n));
    chip.setAttribute(
      "aria-valuetext",
      t("priority-value", { priority: signed(n), direction: n > 0 ? "later" : n < 0 ? "earlier" : "none" }),
    );
  };
  const fill = () => {
    if (pending == null) show(m.priority ?? 0);
  };
  const flush = () => {
    clearTimeout(timer);
    if (pending == null) return;
    const n = pending;
    pending = null;
    savePriority(m, n);
  };
  chipFills.set(chip, fill);
  fill();
  chip.addEventListener("click", (e) => {
    // it sits on a list row, which expands when clicked
    e.stopPropagation();
    if (closedByChip === chip) {
      closedByChip = null;
      return;
    }
    flush();
    openPriority(chip, m);
  });
  chip.addEventListener("keydown", (e) => {
    const steps = { ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10 };
    if (e.key in steps) {
      e.preventDefault();
      pending = (pending ?? m.priority ?? 0) + steps[e.key];
      show(pending);
      clearTimeout(timer);
      timer = setTimeout(flush, 600);
    } else if (e.key === "Delete" || e.key === "Backspace" || e.key === "Home") {
      e.preventDefault();
      pending = 0;
      show(0);
      flush();
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      flush();
      openPriority(chip, m);
    } else if (/^[-−\d]$/.test(e.key)) {
      e.preventDefault();
      flush();
      openPriority(chip, m, e.key);
    }
  });
  chip.addEventListener("blur", flush);
  return chip;
}

function modRow(m, { movable, onToggle, onRemove, onVersion }) {
  const { key } = m;
  const update = h("div", { class: "card-update" });
  fillUpdate(update, m, onVersion);
  const details = h("div", { class: "row-details" });
  // Most rows stay closed, so what they show when opened is only made then.
  details.hidden = true;
  const head = h("div", { class: "row-head" });
  let item;
  // unlike h(), replaceChildren() would show false and undefined as text
  const fillDetails = () =>
    details.replaceChildren(...rowDetails(m, item, onRemove, menuButton(m, row, { onRemove, onVersion })).filter(Boolean));
  const fill = () => {
    item = cardItem(m);
    head.replaceChildren(
      modIcon(item),
      h(
        "div",
        { class: "row-title" },
        h(
          "span",
          { class: "mod-name" },
          modTitle(m, item),
          issueMark(m),
          downloadMark(m),
          conflictMark(m),
          requirementsMark(m),
          followToggle(m),
        ),
        // who made it, then its settings that are changed here or warn
        // about something, each named (all of them while the row's open);
        // see settingsChips()
        h(
          "span",
          { class: "row-sub" },
          item.author && h("span", { class: "author" }, authorLink(item)),
          settingsChips(m),
        ),
      ),
    );
    if (!details.hidden) fillDetails();
  };
  fill();
  summaryViews.set(key, fill);
  updateNotes.set(key, { el: update, onVersion });

  const row = h("li", { class: m.enabled ? "mod-row" : "mod-row disabled", "data-name": m.name });
  onContext(row, () => contextMenu(m, row, { onRemove, onVersion }));
  const arrow = h(
    "button",
    {
      class: "expand",
      title: t("mods-expand-title"),
      "aria-label": t("mods-expand-label", { mod: m.name }),
      onclick: () => setExpanded(!expandedRows.has(key)),
    },
    chevronIcon(),
  );
  const setExpanded = (open) => {
    if (open) expandedRows.add(key);
    else expandedRows.delete(key);
    row.classList.toggle("expanded", open);
    arrow.setAttribute("aria-expanded", String(open));
    if (open && details.hidden) fillDetails();
    details.hidden = !open;
  };
  // clicking the row opens it too, and selects it; see select.js
  rowOpeners.set(m.name, setExpanded);
  setExpanded(expandedRows.has(key));

  // unlike h(), append() would show `false` as text
  if (movable) row.append(modHandle(m, movable));
  row.append(
    head,
    // a bubble of its own, so it's easy to find; the chips under the name
    // say which settings are changed or warn about something
    settingsButton(m, { row: true }),
    update,
    priorityInput(m),
    h(
      "label",
      { class: "switch", title: t("mods-switch-title") },
      h("input", {
        type: "checkbox",
        role: "switch",
        checked: m.enabled,
        "aria-label": t("mods-enable-label", { mod: m.name }),
        onchange: onToggle,
      }),
    ),
    m.versioned
      ? versionSelect(m, onVersion)
      : h(
          "span",
          { class: "mod-version muted", title: m.version ?? m.locked ?? "" },
          shownVersion(m, m.version ?? m.locked) ?? t("mods-no-versions"),
        ),
    arrow,
    details,
  );
  return row;
}

/** What an expanded list row shows below its first line. */
function rowDetails(m, item, onRemove, menu) {
  const summary = m.summary?.summary?.trim();
  const count = (n, id) =>
    n != null && h("span", { title: n.toLocaleString(lang) }, t(id, { count: n, shown: compact(n) }));
  const facts = [
    item.updated &&
      h(
        "span",
        { title: new Date(item.updated).toLocaleString(lang) },
        t("mods-updated-ago", { ago: ago(item.updated) }),
      ),
    count(item.downloads, "mods-downloads"),
    count(item.rating, "mods-likes"),
    // plain, to select and copy; the menu has Copy ID
    h("span", { class: "source-id" }, `${m.source}:${m.shownId}`),
    worksWith(m),
  ].filter(Boolean);
  return [
    summary && h("p", {}, summary),
    h(
      "div",
      { class: "facts muted" },
      tagsMark(m),
      facts.flatMap((f, i) => (i ? [" · ", f] : [f])),
    ),
    modTies(m),
    (m.softDependencies?.length > 0 || notNeededOf(m).length > 0) &&
      h("h4", { class: "requirements-title" }, t("mods-also-lists")),
    requirementsList(m),
    h(
      "div",
      { class: "row-actions" },
      item.url &&
        h(
          "button",
          {
            type: "button",
            class: "page-button",
            title: t("mods-open-page", { url: item.url }),
            onclick: () => openExternal(item.url),
          },
          externalIcon(),
          t("mods-menu-view-on", { source: sourceName(m.source) }),
        ),
      editButton(m),
      showFilesButton(m),
      folderButton(m, iconAction),
      changelogButton(m),
      gameVersionsButton(m),
      // everything else, as right-clicking it shows
      menu,
      iconAction(trashIcon(), t("mods-remove"), {
        class: "danger",
        title: t("mods-remove-title", { mod: m.name }),
        onclick: onRemove,
      }),
    ),
  ];
}

/**
 * What right-clicking a mod offers: what can be done with all the selected
 * mods, if it's one of them, or otherwise only with it.
 */
function contextMenu(m, el, actions) {
  if (inSelection(m.name)) return bulkMenu();
  if (!isSelected(m.name)) clearSelection();
  return modMenu(m, el, actions);
}

// Copying mods into another profile of the same game: Ctrl+C (or Copy in
// a mod's menu) keeps which mods, and Ctrl+V (or Paste) in the other
// profile adds them there as they are, with their versions, options,
// edits and folders (copy_mods in main.rs).

/** The mods copied, as `{ game, from, label, names }`, or null. */
let copied = null;

function copyMods(mods) {
  if (!mods.length) return;
  copied = { game: state.profile.game, from: state.profile.id, label: state.profile.label, names: mods.map((m) => m.name) };
  status(t("mods-copied", { count: mods.length, mod: mods[0].name }));
}

/** What pasting would add here, for a menu item, or null if nothing. */
function pasteLabel() {
  if (!copied || !state.profile || copied.game !== state.profile.game || copied.from === state.profile.id) return null;
  return t("mods-paste", { count: copied.names.length, mod: copied.names[0] });
}

async function pasteMods() {
  if (!copied || !state.profile) return;
  if (copied.game !== state.profile.game) {
    status(t("mods-paste-other-game"), true);
    return;
  }
  if (copied.from === state.profile.id) {
    status(t("mods-paste-same-profile"), true);
    return;
  }
  const { added, already } = await run("copy_mods", { id: state.profile.id, from: copied.from, names: copied.names });
  if (added.length) {
    status(
      t("mods-pasted", {
        count: added.length,
        mod: added[0],
        profile: copied.label,
        already: already.length,
        alreadyMod: already[0] ?? "",
      }),
    );
  } else status(t("mods-paste-nothing", { count: copied.names.length }));
  if (added.length) await refresh();
}

document.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.defaultPrevented) return;
  const key = e.key.toLowerCase();
  if (key !== "c" && key !== "v") return;
  const tab = $("#tab-mods");
  if (tab.hidden || !tab.offsetParent || document.querySelector("dialog[open]")) return;
  if (e.target.closest?.("input, textarea, select, [contenteditable]")) return;
  if (key === "c") {
    // copying text that's selected wins
    if (getSelection()?.toString()) return;
    const mods = selectedMods();
    if (!mods.length) return;
    e.preventDefault();
    copyMods(mods);
  } else if (copied) {
    e.preventDefault();
    pasteMods().catch(() => {}); // run() showed what went wrong
  }
});

/** Turns the selected mods on or off, all at once. */
async function enableSelected(enabled) {
  const names = selectedMods().map((m) => m.name);
  const count = names.length;
  const profile = await run("set_mods_enabled", { id: state.profile.id, names, enabled });
  showProfile(profile);
  status(enabled ? t("mods-bulk-enabled", { count }) : t("mods-bulk-disabled", { count }));
}

/**
 * Space on the selected mods: turns them on, or off if they all are. One
 * mod goes through its switch, as a click would.
 */
async function toggleSelected() {
  const mods = selectedMods();
  if (!mods.length) return;
  if (mods.length === 1) {
    const li = [...document.querySelectorAll(":is(#mods, #hidden-mods-list) :is(.mod-row, .mod-card)")].find(
      (el) => el.dataset.name === mods[0].name,
    );
    const toggle = li?.querySelector('input[role="switch"]');
    if (toggle && !toggle.disabled) return toggle.click();
  }
  await enableSelected(!mods.every((m) => m.enabled));
}

/** What can be done with all the selected mods at once; see select.js. */
function bulkMenu() {
  const mods = selectedMods();
  const count = mods.length;
  const enable = enableSelected;
  const updatable = mods.filter((m) => m.update && !m.version);
  const followable = mods.filter((m) => m.versioned || m.followed);
  const follow = async (on) => {
    const changing = followable.filter((m) => !!m.followed !== on);
    for (const m of changing) await setFollowed(m, on);
    if (changing.length > 1) {
      status(on ? t("mods-bulk-followed", { count: changing.length }) : t("mods-bulk-unfollowed", { count: changing.length }));
    }
    for (const m of changing) summaryViews.get(m.key)?.();
  };
  return [
    { label: t("mods-bulk-selected", { count }), disabled: true },
    "-",
    mods.some((m) => !m.enabled) && { label: t("mods-bulk-enable"), run: () => enable(true) },
    mods.some((m) => m.enabled) && { label: t("mods-bulk-disable"), run: () => enable(false) },
    updatable.length > 0 && {
      label: t("mods-bulk-update", { count: updatable.length, mod: updatable[0].name }),
      run: () => updateMods(updatable),
    },
    mods.some((m) => m.version || (m.versioned && m.locked)) && { label: t("mods-menu-version"), items: pinItems(mods) },
    "-",
    { label: t("mods-menu-folder"), items: folderItemsForAll(mods) },
    followable.some((m) => !m.followed) && { label: t("mods-bulk-follow"), run: () => follow(true) },
    followable.some((m) => m.followed) && { label: t("mods-bulk-unfollow"), run: () => follow(false) },
    { label: t("mods-menu-copy"), title: t("mods-menu-copy-title"), run: () => copyMods(mods) },
    {
      label: t("mods-bulk-copy-ids"),
      run: () => copyString(mods.map((m) => `${m.source}:${m.shownId}`).join("\n"), t("mods-bulk-copied-ids", { count })),
    },
    "-",
    { label: t("mods-bulk-select-all"), run: selectAll },
    { label: t("mods-bulk-clear"), run: clearSelection },
    "-",
    { label: t("mods-bulk-remove", { count }), danger: true, run: removeSelected },
  ];
}
setBulkMenu(bulkMenu);

/** Removes the selected mods, after asking. */
async function removeSelected() {
  const mods = selectedMods();
  if (!mods.length || !(await confirmRemoveAll(mods))) return;
  await run("remove_mods", { id: state.profile.id, names: mods.map((m) => m.name) });
  clearSelection();
  status(t("mods-removed", { count: mods.length, mod: mods[0].name }));
  await refresh();
}
setRemover(() => removeSelected().catch(() => {})); // run() showed what went wrong
setToggler(() => toggleSelected().catch(() => {})); // run() showed what went wrong

/**
 * A context menu's items for a mod's or dependency's `settings` (from
 * settingsOf()): the one there is, or a submenu of them.
 */
function settingsItems(settings) {
  const item = (s) => ({ label: t("mods-menu-opens", { label: s.label }), title: s.about, run: s.open });
  if (settings.length === 1) return [item(settings[0])];
  if (settings.length > 1) return [{ label: t("mods-menu-settings"), items: settings.map(item) }];
  return [];
}

/**
 * What right-clicking a mod's row or card (`el`) offers: everything its
 * switch, buttons and menus do, in one place.
 */
function modMenu(m, el, { onRemove, onVersion }) {
  const item = cardItem(m);
  const settings = settingsOf(m);
  const chip = el.querySelector(".mod-priority");
  const priority = m.priority ?? 0;
  const versions = m.versioned ? (m.versions ?? []) : [];
  return [
    {
      label: m.enabled ? t("mods-menu-disable") : t("mods-menu-enable"),
      run: () => el.querySelector('input[role="switch"]')?.click(),
    },
    m.update &&
      !m.version && { label: t("mods-menu-update-to", { version: shownVersion(m, m.update) }), run: () => updateMod(m) },
    m.update &&
      m.version && {
        label: t("mods-menu-pin-to", { version: shownVersion(m, m.update) }),
        run: () => onVersion?.(m.update),
      },
    m.version && {
      label: t("mods-menu-tell-updates"),
      checked: !m.ignore_updates,
      run: () => setIgnoreUpdates(m, !m.ignore_updates),
    },
    versions.length > 0 && {
      label: t("mods-menu-version"),
      items: [
        {
          label: m.locked ? t("mods-menu-latest-is", { version: shownVersion(m, m.locked) }) : t("mods-menu-latest"),
          checked: !m.version,
          run: () => onVersion?.(null),
        },
        "-",
        ...versions.map((v) => ({
          label: versionLabel(v),
          checked: v.number === m.version,
          run: () => onVersion?.(v.number),
        })),
      ],
    },
    "-",
    { label: t("mods-menu-edit"), run: () => showEditMod(m) },
    { label: t("mods-menu-show-files"), run: () => showFiles(m) },
    ...settingsItems(settings),
    settings.some((s) => s.path) && {
      label: t("mods-menu-send-mine"),
      title: t("mods-menu-send-mine-title"),
      run: () => sendMine(m),
    },
    { label: t("mods-menu-folder"), items: folderItems(m) },
    chip && {
      label: t("mods-menu-priority"),
      items: [
        { label: t("priority-last"), run: () => savePriority(m, extremePriority(m, true)) },
        { label: t("priority-first"), run: () => savePriority(m, extremePriority(m, false)) },
        priority !== 0 && { label: t("mods-menu-priority-reset"), run: () => savePriority(m, 0) },
        "-",
        { label: t("mods-menu-priority-set"), run: () => openPriority(chip, m) },
      ],
    },
    m.versioned && { label: t("mods-changelog"), run: () => showChangelog(m) },
    { label: t("mods-menu-game-versions"), run: () => showGameVersions(m) },
    (m.versioned || m.followed) && {
      label: m.followed ? t("mods-menu-unfollow") : t("mods-menu-follow"),
      title: m.followed ? t("mods-menu-unfollow-title") : t("mods-menu-follow-title"),
      run: async () => {
        await setFollowed(m, !m.followed);
        summaryViews.get(m.key)?.();
      },
    },
    "-",
    item.url && {
      label: t("mods-menu-view-on", { source: sourceName(m.source) }),
      title: item.url,
      run: () => openExternal(item.url),
    },
    item.author_url && {
      label: t("mods-menu-author"),
      title: item.author_url,
      run: () => openExternal(item.author_url),
    },
    { label: t("mods-menu-copy"), title: t("mods-menu-copy-title"), run: () => copyMods([m]) },
    pasteLabel() && { label: pasteLabel(), title: "Ctrl+V", run: pasteMods },
    {
      label: t("mods-menu-copy-id"),
      run: () => copyString(`${m.source}:${m.shownId}`, t("mods-copied-id", { id: `${m.source}:${m.shownId}` })),
    },
    "-",
    { label: t("mods-menu-remove"), danger: true, run: onRemove },
  ];
}

/**
 * The handle to drag a mod by: `movable` is true for one in a list of mods,
 * or how to save the list it's in, for the top level of one with folders.
 */
const modHandle = (m, movable) =>
  dragHandle(m, { ...(typeof movable === "function" && { save: movable }), into: intoFolder, bundle: modBundle });

/** The list popped up by hovering or focusing a mod's tags or ties icon, if one is up. */
let markPopup = null;
const hidePopup = () => {
  markPopup?.remove();
  markPopup = null;
};
// it's placed once, so it goes rather than float off when anything scrolls
document.addEventListener("scroll", hidePopup, true);
// nor does it outlive its icon, say when the mods are drawn again under the pointer
document.addEventListener("pointerover", (e) => {
  if (markPopup && !e.target.closest?.(".tags-mark, .ties-mark")) hidePopup();
});

/**
 * A small icon (with class `name`-mark) that pops up `content()` (in a
 * `name`-popup) while hovered or focused. The popup is put on the page
 * itself, since a card clips what spills out of it.
 */
function hoverMark(name, label, icon, content) {
  const show = () => {
    hidePopup();
    markPopup = h("div", { class: `${name}-popup`, role: "tooltip" }, content());
    document.body.append(markPopup);
    const at = mark.getBoundingClientRect();
    const pop = markPopup.getBoundingClientRect();
    const centred = at.left + at.width / 2 - pop.width / 2;
    const left = Math.min(Math.max(8, centred), innerWidth - pop.width - 8);
    const below = at.bottom + 6;
    const top = below + pop.height > innerHeight - 8 ? at.top - pop.height - 6 : below;
    markPopup.style.left = `${left}px`;
    markPopup.style.top = `${Math.max(8, top)}px`;
  };
  const mark = h(
    "span",
    {
      class: `${name}-mark`,
      tabindex: "0",
      "aria-label": label,
      onpointerenter: show,
      onpointerleave: hidePopup,
      onfocus: show,
      onblur: hidePopup,
    },
    icon,
  );
  return mark;
}

/** A small tag icon that shows a mod's tags while hovered or focused, or nothing when it hasn't any. */
function tagsMark(m) {
  const tags = modTags(m);
  if (tags.length === 0) return null;
  return hoverMark("tags", t("mods-tags-label", { tags: tags.join(", ") }), tagIcon(), () =>
    h("div", { class: "tags" }, tags.map((tag) => h("span", { class: "tag" }, tag))),
  );
}

/** Which versions of the game a mod works with, if anything says. */
function worksWith(m) {
  const known = gameVersionsOf(m);
  if (!known) return null;
  const title = known.set ? t("mods-works-with-set") : t("mods-works-with-source");
  return h("span", { title }, t("mods-works-with", { versions: describeVersions(known.versions) }));
}

/**
 * A small link icon that lists what a profile's mod needs, what needs it and
 * what it stands in for (from the lockfile) while hovered or focused, or
 * nothing when it has no ties.
 */
function tiesMark(m) {
  const groups = [
    ["needs", needsOf(m.name)],
    ["needed-by", neededByOf(m.name)],
    ["stands-in-for", standsInFor(m.name)],
  ].filter(([, names]) => names.length > 0);
  if (groups.length === 0) return null;
  const label = groups.map(([tie, names]) => t("mods-ties", { tie, mods: names.join(", ") })).join("; ");
  return hoverMark("ties", label, linkIcon(), () =>
    groups.flatMap(([tie, names]) => [
      h("h4", {}, t("mods-ties-heading", { tie, count: names.length })),
      h("ul", {}, [...names].sort((a, b) => a.localeCompare(b, lang)).map((n) => h("li", {}, n))),
    ]),
  );
}

/**
 * The shape of the space for mods' pictures among mods from `sources` (one
 * per mod, repeats and all): "wide" (16:9) when most of those that have
 * pictures come from sources whose pictures are wide, like Nexus's or
 * mod.io's, else "square". Set as `data-covers` on what lists them, so a
 * list's covers are all one shape.
 */
export function coverShape(sources, game = state.game) {
  const info = gameInfo(game);
  const wide = new Set(info?.wideImageSources ?? []);
  const pictured = sources.filter((s) => info?.searchSources.includes(s));
  return pictured.filter((s) => wide.has(s)).length * 2 > pictured.length ? "wide" : "square";
}

/** Each picture's shape once it's loaded, by URL, so a card drawn again
 *  shows it fitted straight away. */
const imageShapes = new Map();

/** "square", "wide" (16:9 or near it) or "other", for `img` once loaded. */
function shapeOf(img) {
  const ratio = img.naturalWidth / img.naturalHeight;
  if (ratio > 0.85 && ratio < 1.18) return "square";
  if (ratio > 1.55 && ratio < 2.05) return "wide";
  return "other";
}

/**
 * A mod's picture, or its initials when it hasn't got one. Pictures fill
 * their space only when they're about its shape (see `data-covers`); any
 * other is fitted whole inside it, so a wide one in a square isn't cut.
 */
function modIcon(item) {
  const url = item.icon_url;
  if (!url) return h("div", { class: "no-icon", "aria-hidden": "true" }, initials(item.name));
  const img = h("img", {
    alt: "",
    loading: "lazy",
    decoding: "async",
    "data-shape": imageShapes.get(url),
    onload: () => {
      const shape = shapeOf(img);
      imageShapes.set(url, shape);
      img.dataset.shape = shape;
    },
  });
  img.src = url;
  return img;
}

/** A mod's name, author, summary and counts, from a search result (a ModSummary). */
function cardBody(item) {
  // Hovering a count shows it in full.
  const count = (n, id) =>
    n != null &&
    h("span", { title: t(id, { count: n, shown: n.toLocaleString(lang) }) }, t(id, { count: n, shown: compact(n) }));
  const stats = [count(item.downloads, "mods-downloads"), count(item.rating, "mods-likes")].filter(Boolean);
  const summary = item.summary?.trim();
  return h(
    "div",
    { class: "result-body" },
    h("h3", {}, link(item.url, item.name), fileMark(item)),
    item.author && h("div", { class: "author" }, authorLink(item, false)),
    summary && h("p", { class: "muted", title: summary }, summary),
    h(
      "div",
      { class: "facts muted" },
      stats.length > 0 ? h("div", {}, stats.flatMap((s, i) => (i ? [" · ", s] : [s]))) : null,
      item.updated &&
        h("div", { title: new Date(item.updated).toLocaleString(lang) }, t("mods-updated-ago", { ago: ago(item.updated) })),
    ),
  );
}

/** A mod's picture and details, from a search result (a ModSummary). */
export function cardMain(item) {
  return h("div", { class: "card-main" }, modIcon(item), cardBody(item));
}

/** Says which of its mod's files a mod is for, when it's one of several. */
function fileMark(item) {
  return (
    item.file &&
    h("span", { class: "mod-file", title: t("mods-file-title", { file: item.file, mod: item.name }) }, item.file)
  );
}

/** A list row's name, which shows in full on hover and when the row is
 * opened, and which file of the mod it's for. Two mods showing the same
 * name with nothing to tell them apart (say their summaries were fetched
 * before they said which file) show their names in the profile instead,
 * which are never the same, unless they've been given names of their own. */
function modTitle(m, item) {
  // a name the user gave it is what they want to see, whatever else is called that
  const shared =
    !m.edits?.name &&
    !item.file &&
    m.summary &&
    (state.profile?.mods ?? []).some(
      (o) => o !== m && o.summary?.name === item.name && !o.summary.file,
    );
  const name = shared ? m.name : item.name;
  const full = item.file ? `${name} (${item.file})` : name;
  return [h("span", { class: "mod-title", title: full }, name), fileMark(item)];
}

/** What a profile's mod shows on its card: its summary, once that's been fetched. */
const cardItem = (m) => m.summary ?? { name: m.name, summary: `${m.source}:${m.shownId}` };

/** How much of a card's picture still shows while its sheet is raised, in pixels. */
function cardPeek(card) {
  const peek = parseFloat(getComputedStyle(card).getPropertyValue("--pw-card-peek"));
  return Number.isFinite(peek) ? peek : 40;
}

// An added mod's card: its picture, with a sheet under it holding its
// details, the on/off switch, priority and version. Hovering the card (or
// tabbing into it) raises the top of the sheet over the picture, leaving a
// strip of it showing, to open up room above the footer: icon buttons to
// edit it, for its settings, changelog and the like, and its source id (a
// link to its page). The footer itself stays put, so the switch doesn't move
// out from under the pointer. The bell to follow it sits by its tags in the footer. The "…" button
// (its menu, Remove and all) and the handle to drag it by sit on the strip
// that still shows.
function modCard(m, { movable, onToggle, onRemove, onVersion }) {
  const cover = h("div", { class: "card-cover" });
  const body = h("div", { class: "card-body" });
  const more = h("div", { class: "card-more" });
  // made along with the rest of what's below the sheet: config.js only
  // keeps buttons that are on the page up to date
  let settings = null;
  // the tags come with the summary, so this fills in along with it
  const tags = h("span", { class: "card-tags" });
  let item;
  // Only made once the sheet is first raised (see measure below), since
  // most cards never are.
  let raised = false;
  const fillMore = () => {
    if (!settings) {
      settings = settingsButton(m);
      settings.classList.add("icon-action");
    }
    more.replaceChildren(...cardMore(m, item, settings).filter(Boolean));
  };
  const fill = () => {
    item = cardItem(m);
    tags.replaceChildren(...[tagsMark(m), tiesMark(m), followToggle(m)].filter(Boolean));
    cover.replaceChildren(modIcon(item));
    body.replaceChildren(cardBody(item));
    if (raised) fillMore();
  };
  fill();
  summaryViews.set(m.key, fill);
  const update = h("div", { class: "card-update" });
  updateNotes.set(m.key, { el: update, onVersion });
  fillUpdate(update, m, onVersion);
  // The sheet and the footer share .card-slot, the sheet behind the footer,
  // so only the sheet moves: a footer inside it, moved back down as it
  // rose, was drawn out of step with it for a frame as they stopped.
  const sheet = h(
    "div",
    { class: "card-sheet" },
    h(
      "div",
      { class: "card-top" },
      body,
      h(
        "div",
        { class: "card-marks" },
        issueMark(m),
        downloadMark(m),
        conflictMark(m),
        requirementsMark(m),
      ),
      update,
      h("div", { class: "card-more-room" }, more),
    ),
  );
  const footer = h(
    "div",
    { class: "card-footer" },
    h(
      "label",
      { class: "switch", title: t("mods-switch-title") },
      h("input", {
        type: "checkbox",
        role: "switch",
        checked: m.enabled,
        "aria-label": t("mods-enable-label", { mod: m.name }),
        onchange: onToggle,
      }),
      h("span", { "aria-hidden": "true" }, m.enabled ? t("mods-on") : t("mods-off")),
    ),
    h("div", { class: "card-footer-end" }, tags, priorityInput(m)),
    m.versioned
      ? versionSelect(m, onVersion)
      : h(
          "span",
          { class: "mod-version muted", title: m.version ?? m.locked ?? "" },
          shownVersion(m, m.version ?? m.locked) ?? t("mods-no-versions"),
        ),
  );
  const card = h(
    "li",
    { class: m.enabled ? "result mod-card" : "result mod-card disabled", "data-name": m.name },
    cover,
    h("div", { class: "card-slot" }, sheet, footer),
    movable && modHandle(m, movable),
  );
  card.append(menuButton(m, card, { onRemove, onVersion }));
  onContext(card, () => contextMenu(m, card, { onRemove, onVersion }));
  // The sheet rises as far as the room above its footer needs, up to the
  // strip of picture left showing; CSS raises it while hovered or focused.
  const measure = () => {
    if (!raised) {
      raised = true;
      fillMore();
    }
    const room = Math.max(0, cover.offsetHeight - cardPeek(card));
    more.style.maxHeight = `${room}px`;
    card.style.setProperty("--raise", `${Math.min(more.scrollHeight, room)}px`);
  };
  card.addEventListener("pointerenter", measure);
  card.addEventListener("focusin", measure);
  return card;
}

/** Opens the Edit dialog, to change how the mod is shown. */
function editButton(m) {
  return iconAction(pencilIcon(), t("mods-edit"), {
    class: "edit-mod",
    title: t("mods-edit-title"),
    onclick: () => showEditMod(m),
  });
}

/** Opens the folder a mod's files are in, in the game; see show_mod_files. */
function showFiles(m) {
  invoke("show_mod_files", { profile: state.profile.id, name: m.name }).catch((e) => status(errorText(e), true));
}

/** Shows what changed in each of its versions, for a mod that has them. */
function changelogButton(m) {
  return m.versioned && iconAction(historyIcon(), t("mods-changelog"), { onclick: () => showChangelog(m) });
}

/** Shows a mod's files in the file manager. */
function showFilesButton(m) {
  return iconAction(folderOpenIcon(), t("mods-show-files"), {
    title: t("mods-show-files-title"),
    onclick: () => showFiles(m),
  });
}

/** Says which versions of the game it works with. */
function gameVersionsButton(m) {
  return iconAction(gamepadIcon(), t("mods-game-versions"), {
    title: t("mods-game-versions-title"),
    onclick: () => showGameVersions(m),
  });
}

/**
 * The "…" button on an open row (`el`) and a card's corner: the mod's menu,
 * the same as right-clicking it, for what doesn't have a button of its own.
 */
function menuButton(m, el, actions) {
  return iconAction(moreIcon(), t("mods-more"), {
    class: "mod-menu-button",
    "aria-label": t("mods-more-label", { mod: m.name }),
    "aria-haspopup": "menu",
    onclick: (e) => {
      // it sits on a list row, which expands when clicked
      e.stopPropagation();
      popupMenu(e.currentTarget, contextMenu(m, el, actions));
    },
  });
}

/** What hangs below a card's sheet, brought up by raising it. */
function cardMore(m, item, settings) {
  const facts = [sourceLink(m, item), worksWith(m)].filter(Boolean);
  return [
    // the rest are in its menu, from the "…" in its corner
    h("div", { class: "card-actions" }, editButton(m), settings),
    h("div", { class: "facts muted" }, facts.map((f) => h("div", {}, f))),
    modTies(m),
  ];
}

/**
 * The note on a mod's row or card that a newer version is out: a small
 * arrow, so it doesn't crowd the row. Clicking it opens a popover (see
 * openUpdate()) saying which version it's at and which is out, with what
 * can be done about it. A mod that follows the latest version is updated
 * from there, as Update would. A pinned mod is pinned for a reason, so its
 * arrow is quieter, and its popover pins it to the new version, ignores
 * that version until an even newer one is out (the backend leaves out
 * versions the user has seen; see `seen` in profile.rs), or ignores its
 * updates for good (`ignore_updates`; the mod's menu turns them back on).
 * Any other mod's can ignore the version too, which the Update button then
 * doesn't count.
 */
export function fillUpdate(el, m, onVersion) {
  const newest = shownVersion(m, m.update);
  el.classList.toggle("pinned", !!m.version);
  if (updatePopover?.m === m) closeUpdate();
  // the version it's queued for: the one it's pinned to, or the newest
  const target = shownVersion(m, m.version ?? m.update);
  const queued = !!target && !!state.profile?.waitingUpdates.includes(m.key);
  el.classList.toggle("queued", queued);
  if (queued) {
    el.replaceChildren(queuedMark(m, target));
    return;
  }
  if (!newest) {
    el.replaceChildren();
    return;
  }
  const mark = h(
    "button",
    {
      type: "button",
      class: "update-mark",
      title: m.version
        ? t("mods-update-pinned-mark-title", { version: newest })
        : t("mods-update-mark-title", { version: newest }),
      "aria-label": t("mods-update-mark-label", { mod: m.name, version: newest }),
      "aria-haspopup": "dialog",
      "aria-expanded": "false",
    },
    updateIcon(),
  );
  mark.addEventListener("click", (e) => {
    // it sits on a list row, which expands when clicked
    e.stopPropagation();
    if (closedByChip === mark) {
      closedByChip = null;
      return;
    }
    openUpdate(mark, el, m, onVersion);
  });
  el.replaceChildren(mark);
}

/**
 * Where an update arrow goes while mod `m`'s update to
 * `target` is queued, waiting on a file the user has to download from the
 * browser, which deploying asks for (see downloads.js). Clicking it says
 * so, and offers to call it off.
 */
function queuedMark(m, target) {
  const mark = h(
    "button",
    {
      type: "button",
      class: "queued-mark",
      title: t("mods-update-queued-title", { version: target }),
      "aria-label": t("mods-update-queued-label", { mod: m.name, version: target }),
      "aria-haspopup": "dialog",
      "aria-expanded": "false",
    },
    t("mods-update-queued"),
  );
  mark.addEventListener("click", (e) => {
    // it sits on a list row, which expands when clicked
    e.stopPropagation();
    if (closedByChip === mark) {
      closedByChip = null;
      return;
    }
    openQueued(mark, m, target);
  });
  return mark;
}

/**
 * Opens the popover for queued mark `mark` of mod `m`, whose update to
 * `target` waits on a download from the browser: the version it's at, the
 * one it's waiting for, and a button to stop waiting.
 */
function openQueued(mark, m, target) {
  closePriority({ save: true });
  closeUpdate();
  const id = state.profile.id;
  const cancel = h(
    "button",
    { type: "button", title: t("mods-update-unqueue-title", { version: target }) },
    t("mods-update-unqueue"),
  );
  cancel.addEventListener("click", async () => {
    cancel.disabled = true;
    try {
      const profile = await run("unqueue_update", { id, name: m.name });
      closeUpdate();
      status(t("mods-update-unqueued", { mod: m.name }));
      showProfile(profile);
    } catch {
      cancel.disabled = false;
      cancel.focus();
    }
  });
  const el = h(
    "div",
    {
      class: "update-popover",
      role: "dialog",
      "aria-label": t("mods-update-popover-label", { mod: m.name }),
    },
    h(
      "dl",
      { class: "update-versions" },
      h("dt", {}, t("mods-update-installed")),
      h("dd", { title: m.locked ?? "" }, shownVersion(m, m.locked) ?? "?"),
      h("dt", {}, t("mods-update-queued-for")),
      h("dd", { class: "newest" }, target),
    ),
    h("p", { class: "hint" }, t("mods-update-queued-hint")),
    h("div", { class: "update-actions" }, cancel),
  );
  el.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      closeUpdate();
      mark.focus();
    }
  });
  el.addEventListener("focusout", (e) => {
    if (updatePopover?.el === el && e.relatedTarget && !el.contains(e.relatedTarget)) closeUpdate();
  });
  updatePopover = { el, mark, m };
  mark.classList.add("open");
  mark.setAttribute("aria-expanded", "true");
  placePopover(el, mark);
  cancel.focus();
}

/** An arrow pointing up out of a circle. */
function updateIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const circle = document.createElementNS(ns, "circle");
  circle.setAttribute("cx", "12");
  circle.setAttribute("cy", "12");
  circle.setAttribute("r", "10");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "M12 17V7M8 11l4-4 4 4");
  svg.append(circle, path);
  return svg;
}

/** The open update popover, if any. */
let updatePopover = null;

function closeUpdate() {
  const open = updatePopover;
  if (!open) return;
  updatePopover = null;
  open.el.remove();
  open.mark.classList.remove("open");
  open.mark.setAttribute("aria-expanded", "false");
}

/**
 * Opens the popover for update mark `mark` (in note `note`) of mod `m`:
 * the version it's at and the one that's out, and buttons to update to it
 * or, for a pinned mod, to ignore it or every update. It stays open until
 * one's picked, Escape, or a click elsewhere, so the pointer can wander.
 */
function openUpdate(mark, note, m, onVersion) {
  closePriority({ save: true });
  closeUpdate();
  const newest = shownVersion(m, m.update);
  const current = shownVersion(m, m.version ?? m.locked);
  const pinned = !!m.version;
  // the popover goes first, so focus isn't left on a button that's gone
  const act = async (button, work) => {
    for (const b of el.querySelectorAll("button")) b.disabled = true;
    try {
      await work();
      closeUpdate();
      if (mark.isConnected) mark.focus();
    } catch (e) {
      // its row says it's waiting now
      if (e instanceof WaitingForDownloads) return closeUpdate();
      for (const b of el.querySelectorAll("button")) b.disabled = false;
      button.focus();
    }
  };
  // the profile a command sends back, put into the mod as it's shown
  const take = (profile) => {
    Object.assign(m, profile.mods.find((n) => n.key === m.key));
    fillUpdate(note, m, onVersion);
  };
  const button = (text, title, work, attrs = {}) => {
    const b = h("button", { type: "button", title, ...attrs }, text);
    b.addEventListener("click", () => act(b, work));
    return b;
  };
  const id = state.profile.id;
  const actions = pinned
    ? [
        button(t("mods-update-pin"), t("mods-update-pin-title", { current, version: newest }), () => onVersion?.(m.update), {
          class: "primary",
        }),
        button(t("mods-update-dismiss"), t("mods-update-dismiss-title", { version: newest }), async () =>
          take(await run("dismiss_update", { id, name: m.name, version: m.update })),
        ),
        button(t("mods-update-ignore"), t("mods-update-ignore-title"), async () => {
          const followed = m.followed;
          take(await run("set_ignore_updates", { id, name: m.name, ignore: true }));
          // being told about it some other way wouldn't make sense
          if (followed) {
            await setFollowed(m, false);
            summaryViews.get(m.key)?.();
          }
          status(t("mods-update-ignored", { mod: m.name, followed: followed ? "yes" : "no" }));
        }),
      ]
    : [
        button(t("mods-update-now"), t("mods-update-title", { version: newest }), () => updateModNow(m), {
          class: "primary",
        }),
        button(t("mods-update-dismiss"), t("mods-update-skip-title", { version: newest }), async () => {
          take(await run("dismiss_update", { id, name: m.name, version: m.update }));
          // it's no longer counted on the Update button
          markUpdates();
          status(t("mods-update-skipped", { mod: m.name, version: newest }));
        }),
      ];
  const changes = h("div", { class: "update-changes" });
  const el = h(
    "div",
    {
      class: "update-popover",
      role: "dialog",
      "aria-label": t("mods-update-popover-label", { mod: m.name }),
    },
    h(
      "dl",
      { class: "update-versions" },
      h("dt", {}, pinned ? t("mods-update-pinned-to") : t("mods-update-installed")),
      h("dd", { title: m.version ?? m.locked ?? "" }, current ?? "?"),
      h("dt", {}, t("mods-update-newest")),
      h("dd", { class: "newest", title: m.update }, newest),
    ),
    changes,
    h("div", { class: "update-actions" }, ...actions),
  );
  loadChanges(changes, m, () => updatePopover?.el === el && placePopover(el, mark));
  el.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      closeUpdate();
      mark.focus();
    }
  });
  el.addEventListener("focusout", (e) => {
    if (updatePopover?.el === el && e.relatedTarget && !el.contains(e.relatedTarget)) closeUpdate();
  });
  updatePopover = { el, mark, m };
  mark.classList.add("open");
  mark.setAttribute("aria-expanded", "true");
  placePopover(el, mark);
  actions[0].focus();
}

/** Counts loadChanges calls, so a slow one doesn't fill a popover opened since. */
let changesAsked = 0;

/**
 * Fills `box` in mod `m`'s update popover with what its update brings in:
 * the changelog entries after the version it's at up to the newest, and a
 * button for the whole changelog. Calls `placed` once it's filled, as the
 * popover has changed size.
 */
async function loadChanges(box, m, placed) {
  const asked = ++changesAsked;
  const heading = h("h3", {}, t("mods-update-whats-new"));
  const whole = h(
    "button",
    { type: "button", class: "link", onclick: () => (closeUpdate(), showChangelog(m)) },
    t("mods-update-whole-changelog"),
  );
  const fill = (...body) => {
    box.replaceChildren(heading, h("div", { class: "update-notes changelog" }, ...body), whole);
  };
  fill(h("p", { class: "muted" }, t("changelog-loading")));
  let entries;
  try {
    entries = await invoke("mod_changes", {
      id: state.profile.id,
      key: m.key,
      from: m.version ?? m.locked ?? null,
      to: m.update,
    });
  } catch (e) {
    if (asked === changesAsked) {
      fill(h("p", { class: "muted" }, t("update-changelog-failed", { error: errorText(e) })));
      placed();
    }
    return;
  }
  if (asked !== changesAsked) return;
  const url = m.summary?.url;
  fill(
    ...(entries.length
      ? renderEntries(entries)
      : [h("p", { class: "muted" }, t("update-no-changelog"), url && [" ", link(url, t("update-mod-page"))])]),
  );
  placed();
}

/**
 * Says under the remove dialog's question which of `mods` (as they're
 * leaving together) other mods still need, so stay installed as
 * dependencies, or hides the note if none do. Returns how many do.
 */
function noteKept(mods) {
  const leaving = mods.map((m) => m.name);
  const kept = mods
    .map((m) => ({ name: m.name, by: stillNeeding(m.name, leaving) }))
    .filter((k) => k.by.length);
  const note = $("#remove-note");
  note.hidden = !kept.length;
  if (mods.length === 1) {
    const by = kept[0]?.by ?? [];
    note.textContent = t("remove-kept", { mod: mods[0].name, mods: andList(by), count: by.length });
  } else {
    const names = kept.map((k) => k.name);
    note.textContent = t("remove-kept-many", { mods: andList(names), count: names.length });
  }
  return kept.length;
}

/** Asks before taking a mod out of the profile, unless the
 *  "mods.confirm_remove" pref is off and it's only this profile's;
 *  resolves to whether to go ahead. */
function confirmRemove(m) {
  const dialog = $("#remove-dialog");
  const folder = folderOf(m);
  if (!pref("mods.confirm_remove") && !(folder?.linked && !folder.personal)) return Promise.resolve(true);
  const kept = noteKept([m]) > 0;
  dialog.querySelector("h2").textContent = t("remove-title");
  $("#remove-summary").textContent =
    folder?.linked && !folder.personal
      ? t("remove-summary-shared", {
          mod: m.name,
          folder: folder.name,
          profiles: new Intl.ListFormat(lang).format([state.profile.label, ...folder.alsoIn]),
          synced: folder.syncedIn?.length ?? 0,
          people: new Intl.ListFormat(lang).format(folder.syncedIn ?? []),
        })
      : kept
        ? t("remove-summary-kept", { mod: m.name, profile: state.profile.label })
        : t("remove-summary", { mod: m.name, profile: state.profile.label });
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "remove"), {
      once: true,
    }),
  );
}

/** Asks before taking several mods out of the profile, as confirmRemove;
 *  resolves to whether to go ahead. */
function confirmRemoveAll(mods) {
  const dialog = $("#remove-dialog");
  const shared = mods.filter((m) => folderOf(m)?.linked && !folderOf(m).personal);
  if (!pref("mods.confirm_remove") && !shared.length) return Promise.resolve(true);
  noteKept(mods);
  dialog.querySelector("h2").textContent = t("remove-title-many", { count: mods.length });
  $("#remove-summary").textContent = t("remove-summary-many", {
    count: mods.length,
    mod: mods[0].name,
    profile: state.profile.label,
    // named when there are only a few
    named: mods.length <= 6 ? "yes" : "no",
    mods: mods.map((m) => m.name).join(", "),
    shared: shared.length,
  });
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "remove"), { once: true }),
  );
}

// Each mod on screen, by its key (`<source>:<id>`), so what details.js
// gets for it can be put straight in.

/** The version dropdown of each mod on screen. */
export const versionSelects = new Map();
/** Redraws the picture and details of each mod on screen from its summary. */
export const summaryViews = new Map();
/** The newer-version note of each mod on screen. */
export const updateNotes = new Map();

/**
 * Picks a mod's version: "Auto" follows the latest one, anything else
 * freezes the mod at it.
 */
function versionSelect(m, onVersion) {
  const select = h("select", {
    class: "mod-version",
    "aria-label": t("mods-version-label", { mod: m.name }),
    title: t("mods-version-title"),
    onchange: async () => {
      select.disabled = true;
      try {
        await onVersion?.(select.value || null);
      } finally {
        select.disabled = false;
      }
    },
  });
  // Until it's used it only has the version showing: every version of
  // every mod was most of the elements on the page.
  const fillAll = () => {
    if (filledSelects.has(select)) return;
    filledSelects.add(select);
    fillVersions(select, m);
  };
  select.addEventListener("focus", fillAll);
  select.addEventListener("pointerdown", fillAll);
  // back to just the version showing, as "1.2.3" rather than "Auto (1.2.3)"
  // (see fillVersions()), once it's left; not while a save's under way
  select.addEventListener("blur", () => {
    if (!filledSelects.has(select) || select.disabled) return;
    filledSelects.delete(select);
    fillVersions(select, m);
  });
  fillVersions(select, m);
  versionSelects.set(m.key, select);
  // a dependency's (see dependencyPick()) has its own menu, on its row
  if (state.profile?.mods.includes(m)) onContext(select, () => versionMenu(m), { alone: true });
  return select;
}

/**
 * The menu on a mod's version dropdown: lock it at the version it's on, or
 * set it back to Auto. On one of several selected mods, it's for all of
 * them (pinning each to its own version).
 */
function versionMenu(m) {
  const mods = inSelection(m.name) ? selectedMods() : [m];
  if (!inSelection(m.name) && !isSelected(m.name)) clearSelection();
  return pinItems(mods);
}

/** "Lock to current version" and "Set to Auto" for those of `mods` they'd change. */
function pinItems(mods) {
  const lockable = mods.filter((m) => m.versioned && !m.version && m.locked);
  const pinned = mods.filter((m) => m.version);
  const one = mods.length === 1;
  return [
    {
      label: one && lockable.length
        ? t("mods-lock-current-one", { version: shownVersion(lockable[0], lockable[0].locked) })
        : t("mods-lock-current", { count: lockable.length }),
      title: t("mods-lock-current-title"),
      disabled: !lockable.length,
      run: () => setVersions(lockable.map((m) => [m, m.locked])),
    },
    {
      label: t("mods-set-auto", { count: one ? 1 : pinned.length }),
      title: t("mods-set-auto-title"),
      disabled: !pinned.length,
      run: () => setVersions(pinned.map((m) => [m, null])),
    },
  ];
}

/** Pins each of `picks` (`[mod, version]`, null for Auto) at once. */
async function setVersions(picks) {
  if (!picks.length) return;
  const count = picks.length;
  const [first, version] = picks[0];
  if (count === 1) {
    status(version ? t("mods-pinning", { mod: first.name, version }) : t("mods-unpinning", { mod: first.name }));
  }
  const auto = version == null;
  const profile = await run("set_versions", {
    id: state.profile.id,
    versions: picks.map(([m, v]) => [m.name, v]),
  });
  showProfile(profile);
  if (count === 1) {
    status(version ? t("mods-pinned", { mod: first.name, version }) : t("mods-unpinned", { mod: first.name }));
  } else status(auto ? t("mods-bulk-set-auto", { count }) : t("mods-bulk-locked", { count }));
}

/**
 * Sizes the version column of the list rows under each of `lists` to the
 * widest version they show, up to the usual 150px: so where versions are
 * short (Thunderstore's 1.2.3) the switches and buttons sit further right,
 * leaving more room for the names, rather than a gap after the version.
 */
function fitVersions(...lists) {
  const fields = lists.flatMap((list) => [...list.querySelectorAll(".mod-row > .mod-version")]);
  let widest = 0;
  for (const el of fields) {
    let look = looks.get(el.tagName);
    if (!look) {
      // has WebKit restyle the whole page there and then, which a profile
      // being drawn paid for again in its first frame (~30-70 ms)
      const s = getComputedStyle(el);
      const sides = ["paddingLeft", "paddingRight", "borderLeftWidth", "borderRightWidth"];
      look = {
        font: `${s.fontStyle} ${s.fontWeight} ${s.fontSize} ${s.fontFamily}`,
        around: sides.reduce((sum, side) => sum + (parseFloat(s[side]) || 0), 0),
      };
      looks.set(el.tagName, look);
    }
    const text =
      el.tagName === "SELECT" ? (el.dataset.closed ?? el.selectedOptions[0]?.textContent ?? "") : el.textContent;
    widest = Math.max(widest, Math.ceil(textWidth(text, look.font) + look.around) + 2);
  }
  for (const list of lists) {
    if (widest) list.style.setProperty("--pw-version-width", `${Math.min(widest, 150)}px`);
    else list.style.removeProperty("--pw-version-width");
  }
}

const measurer = document.createElement("canvas").getContext("2d");

/**
 * How much a version field adds around its text, and its font, by kind of
 * field (tag), as fitVersions() last found them: kept until the theme or
 * the window's size changes, since asking means a restyle.
 */
const looks = new Map();
/** How wide each text is in each font, as measured by textWidth(). */
const widths = new Map();
document.addEventListener(RESTYLED, () => {
  looks.clear();
  fitVersionsSoon();
});
addEventListener("resize", () => looks.clear());
// a theme's font measures differently once it's loaded
document.fonts?.addEventListener("loadingdone", () => widths.clear());

/**
 * How wide `text` is in `font`. Setting the canvas's font has WebKit
 * restyle the page first, as asking for a computed style does, so it's
 * only set for a font it hasn't got, and widths are kept.
 */
function textWidth(text, font) {
  const key = `${font}\n${text}`;
  let width = widths.get(key);
  if (width === undefined) {
    if (measurerFont !== font) measurer.font = measurerFont = font;
    width = measurer.measureText(text).width;
    if (widths.size > 5000) widths.clear();
    widths.set(key, width);
  }
  return width;
}
let measurerFont = null;

/** Fits every list's version column; see fitVersions(). */
function fitAllVersions() {
  fitVersions($("#mods"), $("#hidden-mods-list"));
  fitVersions($("#dependencies-list"));
}

let fitQueued = false;
/** Fits the version columns again before the next frame, once however
 *  many versions change. */
function fitVersionsSoon() {
  if (fitQueued) return;
  fitQueued = true;
  requestAnimationFrame(() => {
    fitQueued = false;
    fitAllVersions();
  });
}

// a theme's font measures differently once it's loaded
document.fonts?.addEventListener("loadingdone", fitVersionsSoon);

/** Version dropdowns with every version in; see versionSelect(). */
const filledSelects = new WeakSet();

/**
 * A version as lists show it: the mod's own version (`short`, without the game
 * version or loader the profile has anyway), then what else it says it's for
 * and whether it's a beta or alpha.
 */
export function versionLabel(v) {
  const extra = [...(v.notes ?? []), v.channel].filter(Boolean);
  const shown = v.short ?? v.number;
  return extra.length ? `${shown} (${extra.join(", ")})` : shown;
}

/** Version `number` of mod `m` as it's shown, shortened if its list says how. */
export function shownVersion(m, number) {
  if (number == null) return number;
  return m.versions?.find((v) => v.number === number)?.short ?? number;
}

/**
 * Fills a version dropdown: only the version showing until it's used (see
 * versionSelect()), every version once it is. Closed, Auto shows just the
 * version it's at, as a pinned one does, and the dropdown's .auto says
 * which it is (drawn quieter; see default.css); open, Auto says so.
 */
export function fillVersions(select, m) {
  // keep whatever's showing, which may be a choice that's still being saved
  const current = select.options.length ? select.value : (m.version ?? "");
  const versions = m.versions ?? [];
  const open = filledSelects.has(select);
  const at = !m.version && m.locked ? shownVersion(m, m.locked) : null;
  const auto = at ? (open ? t("mods-version-auto-is", { version: at }) : at) : t("mods-version-auto");
  select.classList.toggle("auto", !current);
  // what fitVersions() sizes the column by: the closed look, so opening one
  // doesn't move the rest of the row
  if (current) delete select.dataset.closed;
  else select.dataset.closed = at ?? t("mods-version-auto");
  const listed = open ? versions : versions.filter((v) => v.number === current);
  const options = [
    h("option", { value: "" }, auto),
    ...listed.map((v) => h("option", { value: v.number, title: v.short ? v.number : null }, versionLabel(v))),
  ];
  // a pinned version that's since been taken down still shows
  if (current && !versions.some((v) => v.number === current)) {
    options.push(
      h("option", { value: current }, m.versions ? t("mods-version-unavailable", { version: current }) : current),
    );
  }
  select.replaceChildren(...options);
  select.value = current;
  // what it shows may be longer or shorter now
  if (select.isConnected) fitVersionsSoon();
}

/** The mods in the Hidden section, as last rendered. */
let hiddenMods = [];
/** Makes a row or card for one of `hiddenMods`, as renderMods last did. */
let hiddenItem = null;

/**
 * Fills the Hidden section's rows, only while it's open: it's closed most of
 * the time, and building its rows cost as much as the list's own (31 hidden
 * mods on a Risk of Rain 2 profile: ~40-75 ms of every open).
 */
function fillHidden() {
  const list = $("#hidden-mods-list");
  const open = $("#hidden-mods").open && hiddenItem;
  list.replaceChildren(...(open ? hiddenMods.map((m) => hiddenItem(m)) : []));
}

$("#hidden-mods").addEventListener("toggle", () => {
  fillHidden();
  fitAllVersions();
  showSelection();
});

function renderHiddenCount() {
  const off = hiddenMods.filter((m) => !m.enabled).length;
  $("#hidden-mods > summary").textContent = t("mods-hidden-summary", { count: hiddenMods.length, off });
}

/**
 * Turns a mod on or off from its switch. Only its card or row changes, so the
 * rest aren't rebuilt (which makes their pictures blink), and the page is
 * scrolled to keep the switch where it was, as a problem can show up above.
 */
async function toggleMod(m, input) {
  const { id } = state.profile;
  const enabled = input.checked;
  const item = input.closest("li");
  const top = item.getBoundingClientRect().top;
  let profile;
  try {
    profile = await run("set_enabled", { id, name: m.name, enabled });
  } catch {
    input.checked = !enabled;
    return;
  }
  if (state.profile?.id !== id) return;
  const mods = state.profile.mods;
  const same =
    profile.mods.length === mods.length && profile.mods.every((n, i) => n.key === mods[i].key);
  if (!same) {
    showProfile(profile);
    return;
  }
  // the cards and rows on screen were made from these, so keep them up to date
  // (a priority of 0 isn't sent at all, so it's cleared first)
  profile.mods = profile.mods.map((n, i) => Object.assign(mods[i], { priority: 0 }, n));
  item.classList.toggle("disabled", !enabled);
  const onOff = input.parentElement.querySelector("span");
  if (onOff) onOff.textContent = enabled ? t("mods-on") : t("mods-off");
  showProfile(profile, { keepMods: true });
  renderHiddenCount();
  const folder = item.parentElement?.closest(".mod-folder");
  if (folder) refreshFolder(folder);
  // dependencies only disabled mods need show as disabled too
  renderDependencies(modQuery());
  if (item.isConnected) $("#mods-scroll").scrollTop += item.getBoundingClientRect().top - top;
}

/** Counts renderMods() calls, so one still waiting on a search gives way to a later one. */
let renders = 0;

/**
 * Shows those of `mods` on the kind tab shown (see kinds.js), which is all
 * of them for a game that lists them together.
 */
export async function renderMods(all) {
  const id = state.profile.id;
  const render = ++renders;
  const mods = modsOnTab(all);
  const tab = shownKindTab();
  const query = modQuery();
  const loadOrder = showingLoadOrder(mods);
  const shown = query
    ? await findMods(id, mods, query).catch(() => null)
    : loadOrder
      ? [...mods].sort((a, b) => a.loadIndex - b.loadIndex)
      : mods;
  if (!shown || render !== renders) return;
  versionSelects.clear();
  summaryViews.clear();
  updateNotes.clear();
  const view = modsView === "cards" ? modCard : modRow;
  // the dependencies' rows, on the same tab, go by the profile's mods too
  $("#tab-mods").dataset.covers = coverShape(mods.map((m) => m.source));
  // search results come best match first, and the load order isn't what's
  // rearranged; nor is it with folders shown in it
  const arranged = !query && !loadOrder;
  const folders = arranged && state.profile.folders.length > 0;
  const item = (m, movable = arranged) =>
    view(m, {
      movable,
      onToggle: (e) => toggleMod(m, e.target),
      onRemove: async () => {
        if (!(await confirmRemove(m))) return;
        const kept = stillNeeding(m.name, [m.name]).length > 0;
        await run("remove_mod", { id, name: m.name });
        status(kept ? t("mods-moved-to-deps", { mod: m.name }) : t("mods-removed", { count: 1, mod: m.name }));
        await refresh();
      },
      onVersion: async (version) => {
        status(version ? t("mods-pinning", { mod: m.name, version }) : t("mods-unpinning", { mod: m.name }));
        let profile;
        try {
          profile = await run("set_version", { id, name: m.name, version });
          status(version ? t("mods-pinned", { mod: m.name, version }) : t("mods-unpinned", { mod: m.name }));
        } finally {
          // put the dropdown back if it couldn't be saved
          if (profile) showProfile(profile);
          else await openProfile(id);
        }
      },
    });
  hiddenMods = shown.filter(isHidden);
  const layout = modsView === "cards" ? "result-grid" : "mod-list";
  const blocks = folders ? arrange(shown, isHidden) : shown.filter((m) => !isHidden(m)).map((mod) => ({ mod }));
  const make = (block) =>
    !folders
      ? item(block.mod)
      : block.mod
        ? item(block.mod, saveTop)
        : folderSection(block, { item: (m) => item(m), layout, movable: true });
  // A profile being opened shows a screenful of its mods straight away and
  // the rest (Dependencies too) once the page is up: drawing every row held
  // the page up.
  const opening = drawnProfile !== id || document.body.dataset.screen !== "game";
  drawnProfile = id;
  const { now, rows, cut } = opening
    ? firstScreen(blocks, firstBlocks[modsView] ?? FIRST_BLOCKS)
    : { now: blocks, rows: 0, cut: null };
  $("#mods").className = layout;
  $("#mods").replaceChildren(...now.map(make));
  drawRest = null;
  const deps = opening && (state.profile.dependencies ?? []).some((d) => !d.inProfile);
  if (now.length < blocks.length || cut || deps) {
    drawRest = () => {
      drawRest = null;
      if (now.length < blocks.length || cut) measureFirst(rows);
      if (cut) drawLater($("#mods").children[now.length - 1], cut.map((m) => item(m)));
      $("#mods").append(...blocks.slice(now.length).map(make));
      $("#hidden-mods").hidden = !hiddenMods.length;
      renderDependencies(query);
      showSelection();
    };
    drawRestSoon(render);
  }
  $("#hidden-mods-list").className = layout;
  hiddenItem = (m) => item(m);
  fillHidden();
  $("#hidden-mods").hidden = !hiddenMods.length;
  renderHiddenCount();
  $("#mods-empty").hidden = shown.length > 0;
  $("#mods-empty").replaceChildren(
    ...(mods.length
      ? [t("mods-no-match", { kind: tab.label, query })]
      : [
          t("mods-none-yet", { kind: tab.label }),
          " ",
          h("button", { type: "button", class: "link", onclick: () => go(() => selectTab(ADD_TAB)) }, t("mods-add-some")),
        ]),
  );
  renderTagFilterCount();
  if (drawRest) {
    // after the mods, so not before the rest of them; and Dependencies
    // would be the last profile's until then
    $("#hidden-mods").hidden = true;
    $("#dependencies").hidden = true;
    fitAllVersions();
  } else {
    renderDependencies(query);
  }
  showSelection();
}

/**
 * The first of `blocks` (renderMods()'s mods and folders), up to about
 * `count` rows of them: a folder is its head's row and, open, its mods'.
 * A folder cut short holds its first mods (`later` counts the rest), and
 * `cut` is the rest; `rows` is how many rows that makes.
 */
function firstScreen(blocks, count) {
  const now = [];
  let rows = 0;
  for (const block of blocks) {
    if (rows >= count) break;
    rows += 1;
    if (block.mod || isCollapsed(block.folder)) {
      now.push(block);
      continue;
    }
    const room = Math.max(count - rows, 1);
    if (block.mods.length <= room) {
      rows += block.mods.length;
      now.push(block);
      continue;
    }
    rows += room;
    now.push({ ...block, mods: block.mods.slice(0, room), later: block.mods.length - room });
    return { now, rows, cut: block.mods.slice(room) };
  }
  return { now, rows, cut: null };
}

/** The profile whose mods were last drawn, so another one's are drawn as
 *  it opens (see renderMods()). */
let drawnProfile = null;
/** How many rows (mods and folders) an opening profile draws straight
 *  away until it's known how many fill the tab (`firstBlocks`, by view). */
const FIRST_BLOCKS = 20;
const firstBlocks = {};

/**
 * Works out how many rows (mods and folders) fill the tab in the view
 * shown, from the `count` drawn first, laid out by now: a few more than
 * that are drawn first the next time.
 */
function measureFirst(count) {
  const tab = $("#mods-scroll").clientHeight;
  const drawn = $("#mods").offsetHeight;
  if (!tab || !drawn) return;
  const fill = Math.ceil((count * tab) / drawn);
  firstBlocks[modsView] = Math.min(Math.max(fill + 4, 8), 80);
}

/** Draws the mods an opening profile left for later, and the Dependencies
 *  section after them, if there are any still to draw. */
let drawRest = null;
/** How long the rest waits at most for the page to show and for a slide
 *  or a loading place to be over (ms), so a step that never ends can't
 *  keep them away. */
const REST_WAIT = 1000;

/**
 * Draws the rest of renderMods() call `render`'s mods (`drawRest`) after
 * a frame has been painted with the game's page showing what's drawn
 * already, and once nothing's sliding or loading, as it would hold that up.
 */
function drawRestSoon(render) {
  const since = performance.now();
  const later = () =>
    requestAnimationFrame(() => {
      // as this frame starts: it's painted with the page as it is now
      const ready = !moving() && document.body.dataset.screen === "game";
      // a timer set as a frame starts runs once it's been painted
      setTimeout(() => {
        if (render !== renders || !drawRest) return;
        if (ready || performance.now() - since >= REST_WAIT) drawRest();
        else later();
      });
    });
  later();
}

// The Dependencies section: mods the profile's mods brought in, which are
// only in the lockfile, and the ones replaced by a mod in the list.

try {
  $("#dependencies").open = localStorage.getItem("dependenciesOpen") === "true";
} catch {}
$("#dependencies").addEventListener("toggle", () => {
  try {
    localStorage.setItem("dependenciesOpen", String($("#dependencies").open));
  } catch {}
});

/**
 * Lists the dependencies, the ones whose names match `query` if there is
 * one, counting only those; with none matching, the section is hidden.
 */
function renderDependencies(query) {
  // on the first kind tab only, for games with several
  const all =
    shownKindTab().key === MODS_TAB ? (state.profile.dependencies ?? []).filter((d) => !d.inProfile) : [];
  const words = (query ?? "").toLowerCase();
  const shown = words ? all.filter((d) => d.name.toLowerCase().includes(words)) : all;
  const replaced = shown.filter((d) => d.replacedBy).length;
  $("#dependencies").hidden = !shown.length;
  $("#dependencies > summary").textContent = t("deps-summary", { count: shown.length - replaced, replaced });
  $("#dependencies-list").replaceChildren(...shown.map(dependencyRow));
  fitAllVersions();
}

function dependencyRow(d) {
  const head = h("div", { class: "row-head" });
  const fill = () => {
    const item = d.summary ?? { name: d.name };
    head.replaceChildren(
      modIcon(item),
      h(
        "div",
        { class: "row-title" },
        h(
          "span",
          { class: "mod-name", title: `${item.name} (${d.key})` },
          h("span", { class: "mod-title" }, item.name),
          // turned off itself, or only mods that are off need it, so it isn't deployed
          d.disabled
            ? h("span", { class: "dependency-off" }, t("deps-turned-off"))
            : d.neededBy.length > 0 && !d.inUse
              ? h("span", { class: "dependency-off" }, t("deps-disabled"))
              : null,
          // its sources don't list it; the mods' own files said they need it
          d.addedTo?.length > 0 &&
            h(
              "span",
              { class: "dependency-found", title: t("deps-found-title", { mods: andList(d.addedTo), count: d.addedTo.length }) },
              t("deps-found"),
            ),
          issueMark(d),
        ),
        dependencyFor(d, { capped: true }),
      ),
    );
  };
  fill();
  summaryViews.set(d.key, fill);
  // Clicking the row (or its arrow) opens it, to list what needs it in full.
  const details = h("div", { class: "row-details dependency-details" });
  const arrow = h(
    "button",
    {
      type: "button",
      class: "expand",
      title: t("mods-expand-title"),
      "aria-label": t("mods-expand-label", { mod: d.name }),
      onclick: () => setExpanded(!expandedDependencies.has(d.key)),
    },
    chevronIcon(),
  );
  const setExpanded = (open) => {
    if (open) expandedDependencies.add(d.key);
    else expandedDependencies.delete(d.key);
    row.classList.toggle("expanded", open);
    arrow.setAttribute("aria-expanded", String(open));
    details.replaceChildren(...(open ? [...neededByDetails(d), dependencyActions(d, row)] : []));
    details.hidden = !open;
  };
  head.addEventListener("click", () => setExpanded(!expandedDependencies.has(d.key)));
  const settings = !d.replacedBy && settingsButton(d);
  settings?.classList.add("icon-action");
  // Adding it to the list and replacing it are on the open row and in its
  // menu; closed, it shows only its switch and version, as a mod's row does.
  const actions = d.replacedBy
    ? [
        h("span", { class: "muted" }, t("deps-replaced-by", { mod: d.replacedBy })),
        h(
          "button",
          {
            type: "button",
            title: t("deps-stop-replacing-title", { mod: d.name }),
            onclick: (e) => stopReplacing(d, e.target),
          },
          t("deps-stop-replacing"),
        ),
      ]
    : [
        // its settings, as a mod's card has (see config.js); hidden while
        // it has none
        settings,
        h(
          "label",
          { class: "switch", title: t("deps-switch-title") },
          h("input", {
            type: "checkbox",
            role: "switch",
            checked: !d.disabled,
            "aria-label": t("mods-enable-label", { mod: d.name }),
            onchange: (e) => toggleDependency(d, e.target),
          }),
        ),
        d.versioned
          ? versionSelect(dependencyPick(d), (version) => setDependencyVersion(d, version))
          : h("span", { class: "mod-version muted", title: d.version ?? "" }, d.version ?? ""),
      ];
  actions.push(arrow, details);
  const row = h(
    "li",
    {
      class: ["mod-row dependency-row", d.replacedBy && "replaced", !d.inUse && "disabled"].filter(Boolean).join(" "),
      "data-key": d.key,
      "data-name": d.name,
    },
    head,
    ...actions,
  );
  setExpanded(expandedDependencies.has(d.key));
  onContext(row, () => dependencyContextMenu(d, row));
  return row;
}

/**
 * What right-clicking dependency `d`'s `row` offers: what can be done with
 * all the selected dependencies, if it's one of them, or otherwise only
 * with it (see dependencyMenu()).
 */
function dependencyContextMenu(d, row) {
  if (dependencyInSelection(d.key)) return dependencyBulkMenu();
  if (!dependencyIsSelected(d.key)) clearSelection();
  return dependencyMenu(d, row);
}

/** What can be done with dependency `d`, whose row is `row`. */
function dependencyMenu(d, row) {
  const url = d.summary?.url;
  return [
    d.replacedBy
      ? { label: t("deps-stop-replacing"), run: () => stopReplacing(d) }
      : { label: t("deps-add"), title: t("deps-add-title"), run: () => addDependency(d) },
    !d.replacedBy &&
      state.profile.mods.length > 0 && {
        label: t("deps-replace"),
        title: t("deps-replace-title"),
        items: state.profile.mods.map((m) => ({ label: m.name, run: () => replaceWith(d, m) })),
      },
    !d.replacedBy && {
      label: d.disabled ? t("mods-menu-enable") : t("mods-menu-disable"),
      run: () => {
        const input = row.querySelector(".switch input");
        input.checked = !input.checked;
        toggleDependency(d, input);
      },
    },
    d.versioned &&
      d.versions?.length > 0 && {
        label: t("mods-menu-version"),
        items: [
          {
            label: d.version && !d.pinned ? t("mods-menu-latest-is", { version: shownVersion(d, d.version) }) : t("mods-menu-latest"),
            checked: !d.pinned,
            run: () => setDependencyVersion(d, null),
          },
          "-",
          ...d.versions.map((v) => ({
            label: versionLabel(v),
            checked: v.number === d.pinned,
            run: () => setDependencyVersion(d, v.number),
          })),
        ],
      },
    ...(d.replacedBy ? [] : settingsItems(settingsOf(d))),
    "-",
    url && { label: t("mods-menu-view-on", { source: sourceName(d.source) }), title: url, run: () => openExternal(url) },
    { label: t("mods-menu-copy-id"), run: () => copyString(d.key, t("mods-copied-id", { id: d.key })) },
    !d.replacedBy && d.neededBy.length > 0 && "-",
    !d.replacedBy &&
      d.neededBy.length > 0 && { label: t("mods-menu-remove"), danger: true, run: () => removeDependency(d) },
  ];
}

/**
 * The buttons at the bottom of dependency `d`'s open row: its page, Add to
 * list, "…" for the rest of its menu, and Remove, as an open mod row has.
 */
function dependencyActions(d, row) {
  const url = d.summary?.url;
  const more = iconAction(moreIcon(), t("mods-more"), {
    class: "mod-menu-button",
    "aria-label": t("mods-more-label", { mod: d.name }),
    "aria-haspopup": "menu",
    onclick: (e) => {
      e.stopPropagation();
      popupMenu(e.currentTarget, dependencyContextMenu(d, row));
    },
  });
  return h(
    "div",
    { class: "row-actions" },
    url &&
      h(
        "button",
        {
          type: "button",
          class: "page-button",
          title: t("mods-open-page", { url }),
          onclick: () => openExternal(url),
        },
        externalIcon(),
        t("mods-menu-view-on", { source: sourceName(d.source) }),
      ),
    !d.replacedBy &&
      h(
        "button",
        {
          type: "button",
          class: "page-button",
          title: t("deps-add-title"),
          onclick: (e) => addDependency(d, e.currentTarget),
        },
        t("deps-add"),
      ),
    more,
    !d.replacedBy &&
      d.neededBy.length > 0 &&
      iconAction(trashIcon(), t("mods-remove"), {
        class: "danger",
        title: t("mods-remove-title", { mod: d.name }),
        onclick: () => removeDependency(d),
      }),
  );
}

/** The dependency rows that are open, by key, kept as the list is redrawn. */
const expandedDependencies = new Set();

/**
 * What needs dependency `d`, in groups: the profile's own mods, then other
 * dependencies (which need it in turn for a mod of the profile's).
 */
function neededByGroups(d) {
  const own = new Set(state.profile.mods.map((m) => m.name));
  return [
    { id: "deps-needed-by-mods", names: d.neededBy.filter((n) => own.has(n)) },
    { id: "deps-needed-by-dependencies", names: d.neededBy.filter((n) => !own.has(n)) },
  ].filter((g) => g.names.length);
}

/**
 * What an open dependency row shows under it: which of the profile's mods
 * it's for and through what, then each group of what needs it (see
 * neededByGroups()), every name a link that brings it into view.
 */
function neededByDetails(d) {
  if (!d.neededBy.length) return [h("p", { class: "muted" }, t("deps-unneeded"))];
  const groups = neededByGroups(d).map(({ id, names }) => tieLine("p", "needed-by-group", id, { mods: names }));
  if (d.addedTo?.length) groups.push(tieLine("p", "needed-by-group", "deps-found-for", { mods: d.addedTo }));
  // what its own files say it needs that the user said it doesn't
  if (notNeededOf(d).length) groups.push(h("ul", { class: "requirements" }, notNeededRows(d)));
  // which of the profile's mods it's there for in the end, if that isn't
  // just what needs it
  return forMods(d.name).through.length ? [dependencyFor(d), ...groups] : groups;
}

/** How many names a line of ties shows before "and N more". */
const TIES_SHOWN = 3;

/**
 * Message `id` in a `tag` of class `cls`, with each list of names in
 * `lists` (by the name of its placeable, like `mods`) as links that bring
 * that mod or dependency into view. The message marks each list with a
 * `<span data-l10n-name="…">`, and gets the list joined and its `count`.
 * With `capped`, a list longer than TIES_SHOWN shows its first few and an
 * "N more" link that shows the rest in its place.
 */
function tieLine(tag, cls, id, lists, { capped = false } = {}) {
  const spans = Object.fromEntries(Object.keys(lists).map((name) => [name, h("span", { "data-l10n-name": name })]));
  // "and 1 more" says no less than the name itself
  const cut = (names) => (capped && names.length > TIES_SHOWN + 1 ? names.slice(0, TIES_SHOWN) : names);
  const items = (names) => {
    const shown = cut(names);
    return shown.length < names.length ? [...shown, t("ties-more", { count: names.length - shown.length })] : shown;
  };
  const args = Object.fromEntries(Object.entries(lists).map(([name, names]) => [name, andList(items(names))]));
  args.count = Object.values(lists)[0].length;
  const line = h(
    tag,
    { class: cls, "data-l10n-id": id, "data-l10n-args": JSON.stringify(args) },
    ...Object.values(spans),
  );
  translate(line);
  for (const [name, names] of Object.entries(lists)) {
    const shown = cut(names);
    let i = 0;
    spans[name].replaceChildren(
      ...andListParts(items(names)).map((part) => {
        if (part.type !== "element") return part.value;
        const mod = shown[i++];
        if (mod === undefined) {
          // the "N more" at the end: the whole line again, uncapped
          return h(
            "button",
            {
              type: "button",
              class: "link ties-more",
              title: t("ties-more-title"),
              onclick: (e) => {
                e.stopPropagation();
                line.replaceWith(tieLine(tag, cls, id, lists));
              },
            },
            part.value,
          );
        }
        return h(
          "button",
          {
            type: "button",
            class: "link needed-by-mod",
            title: t("deps-show-mod-title", { mod }),
            onclick: (e) => {
              // it may sit on a row's head, which opens the row when clicked
              e.stopPropagation();
              revealMod(mod);
            },
          },
          part.value,
        );
      }),
    );
  }
  return line;
}

/**
 * The line under a dependency's name: which of the profile's own mods it's
 * there for, the first few with `capped`. The dependencies it's needed
 * through are only said in full, on the open row.
 */
function dependencyFor(d, { capped = false } = {}) {
  const { mods, through } = forMods(d.name);
  if (!mods.length) return h("span", { class: "needed-by" }, t("deps-unneeded"));
  return through.length && !capped
    ? tieLine("p", "needed-by-group", "deps-for-through", { mods, via: through })
    : tieLine(capped ? "span" : "p", capped ? "needed-by" : "needed-by-group", "deps-for", { mods }, { capped });
}

/**
 * "Through them, also brings in N more dependencies", for what mod `name`
 * brings in through what it needs (see bringsIn()): the count is a link
 * that lists them in its place.
 */
function bringsInLine(names) {
  const more = h(
    "button",
    {
      type: "button",
      class: "link ties-more",
      "data-l10n-name": "more",
      title: t("ties-more-title"),
      onclick: (e) => {
        e.stopPropagation();
        line.replaceWith(tieLine("p", "tie-line", "mods-ties-brings-in", { mods: names }));
      },
    },
  );
  const line = h(
    "p",
    {
      class: "tie-line",
      "data-l10n-id": "mods-ties-brings-in-count",
      "data-l10n-args": JSON.stringify({ count: names.length }),
    },
    more,
  );
  translate(line);
  return line;
}

/**
 * What a profile's mod is tied to, for its expanded row and its card: what
 * it needs, what that brings in, what needs it and what it stands in for,
 * each name a link to its row. Null when it has no ties.
 */
function modTies(m) {
  const line = (id, names) => names.length && tieLine("p", "tie-line", id, { mods: names }, { capped: true });
  const brought = bringsIn(m.name);
  const lines = [
    line("mods-ties-needs", needsOf(m.name)),
    brought.length && bringsInLine(brought),
    line("mods-ties-needed-by", neededByOf(m.name)),
    line("mods-ties-stands-in-for", standsInFor(m.name)),
  ].filter(Boolean);
  return lines.length ? h("div", { class: "mod-ties" }, lines) : null;
}

/**
 * Dependency `d` as versionSelect() and fillVersions() take a mod: its
 * pinned version as the one picked, and the one it's locked at as what
 * "Auto" gets. It reads `d` as it is, so versions fetched later show.
 */
export function dependencyPick(d) {
  return {
    name: d.name,
    key: d.key,
    get version() {
      return d.pinned ?? null;
    },
    locked: d.version,
    get versions() {
      return d.versions;
    },
  };
}

/**
 * Pins dependency `d` to `version`, or with null lets it follow the latest
 * again, and locks the profile so it's fetched straight away.
 */
async function setDependencyVersion(d, version) {
  const { id } = state.profile;
  status(version ? t("mods-pinning", { mod: d.name, version }) : t("mods-unpinning", { mod: d.name }));
  let profile;
  try {
    profile = await run("set_dependency_version", { id, key: d.key, name: d.name, version });
    status(version ? t("mods-pinned", { mod: d.name, version }) : t("mods-unpinned", { mod: d.name }));
  } finally {
    // put the dropdown back if it couldn't be saved
    if (state.profile?.id === id) {
      if (profile) showProfile(profile);
      else await openProfile(id);
    }
  }
}

/**
 * Turns dependency `d` on or off as its switch, `input`, now says, along
 * with the other selected dependencies if it's one of them.
 */
async function toggleDependency(d, input) {
  const { id } = state.profile;
  const enabled = input.checked;
  if (dependencyInSelection(d.key)) {
    try {
      await enableSelectedDependencies(enabled);
    } catch {
      input.checked = !enabled;
    }
    return;
  }
  try {
    const profile = await run("set_dependency_enabled", { id, key: d.key, name: d.name, enabled });
    if (state.profile?.id === id) showProfile(profile);
  } catch {
    input.checked = !enabled;
  }
}

/** The selected dependencies that can be turned on or off (not replaced ones). */
const switchableDependencies = () => selectedDependencies().filter((d) => !d.replacedBy);

/** Turns the selected dependencies on or off, all at once. */
async function enableSelectedDependencies(enabled) {
  const deps = switchableDependencies();
  if (!deps.length) return;
  const { id } = state.profile;
  const profile = await run("set_dependencies_enabled", { id, keys: deps.map((d) => d.key), enabled });
  if (state.profile?.id === id) showProfile(profile);
  status(t(enabled ? "deps-bulk-enabled" : "deps-bulk-disabled", { count: deps.length }));
}

/** What can be done with all the selected dependencies at once; see select.js. */
function dependencyBulkMenu() {
  const deps = switchableDependencies();
  return [
    { label: t("deps-bulk-selected", { count: selectedDependencies().length }), disabled: true },
    "-",
    deps.some((d) => d.disabled) && { label: t("mods-bulk-enable"), run: () => enableSelectedDependencies(true) },
    deps.some((d) => !d.disabled) && { label: t("mods-bulk-disable"), run: () => enableSelectedDependencies(false) },
    "-",
    { label: t("mods-bulk-select-all"), run: selectAll },
    { label: t("mods-bulk-clear"), run: clearSelection },
  ];
}

setDependencyHandlers({
  menu: dependencyBulkMenu,
  // Space: on, or off if they all are
  toggle: () =>
    enableSelectedDependencies(!switchableDependencies().every((d) => !d.disabled)).catch(() => {}), // run() showed what went wrong
});

/**
 * Takes dependency `d` out, once the user says so: the mods that need it
 * go without it, and list it with their soft dependencies to put back.
 */
async function removeDependency(d) {
  const dialog = $("#remove-dialog");
  $("#remove-note").hidden = true;
  dialog.querySelector("h2").textContent = t("deps-remove-title");
  // one only added for mods whose files need it isn't put back from their
  // soft dependencies: their files say so again
  const onlyAdded = d.addedTo?.length === d.neededBy.length;
  $("#remove-summary").textContent = t(onlyAdded ? "deps-remove-summary-added" : "deps-remove-summary", {
    mod: d.name,
    mods: andList(d.neededBy),
    count: d.neededBy.length,
  });
  dialog.returnValue = "";
  dialog.showModal();
  const sure = await new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "remove"), { once: true }),
  );
  if (!sure) return;
  const { id } = state.profile;
  status(t("deps-removing", { mod: d.name }));
  try {
    const profile = await run("remove_dependency", { id, key: d.key, name: d.name });
    status(t("deps-removed", { mod: d.name }));
    if (state.profile?.id === id) showProfile(profile);
  } catch {}
}

/** Sets what mod `m` stands in for, and shows the profile it's locked with. */
async function setReplaces(m, replaces, doing, done) {
  const { id } = state.profile;
  status(doing);
  const profile = await run("set_replaces", { id, name: m.name, replaces });
  status(done);
  if (state.profile?.id === id) showProfile(profile);
}

function replaceWith(d, m) {
  return setReplaces(
    m,
    [...(m.replaces ?? []), d.key],
    t("deps-replacing", { dependency: d.name, mod: m.name }),
    t("deps-replaced", { dependency: d.name, mod: m.name }),
  );
}

async function stopReplacing(d, button) {
  const m = state.profile.mods.find((m) => m.name === d.replacedBy);
  if (!m) return;
  if (button) button.disabled = true;
  try {
    await setReplaces(
      m,
      (m.replaces ?? []).filter((k) => k !== d.key),
      t("deps-restoring", { dependency: d.name }),
      t("deps-restored", { dependency: d.name }),
    );
  } catch {
    if (button) button.disabled = false;
  }
}

/** Adds a dependency to the profile's own mods. */
async function addDependency(d, button) {
  if (button) button.disabled = true;
  const { id } = state.profile;
  status(t("deps-adding", { mod: d.name }));
  try {
    // pinned, it stays at that version as one of the profile's own
    const added = await run("add_mod", { id, source: d.source, modId: d.id, version: d.pinned ?? null });
    status(t("deps-added", { mod: added.name }));
    if (state.profile?.id === id) showProfile(added.profile);
  } catch {
    if (button) button.disabled = false;
  }
}

/**
 * The mods matching `query`, best first, with ties kept in load order; see
 * matching.rs. A mod's author and description are only searched once its
 * summary is in.
 */
async function findMods(id, mods, query) {
  const keys = await run("find_mods", { id, query });
  const byKey = new Map(mods.map((m) => [m.key, m]));
  return keys.map((key) => byKey.get(key)).filter(Boolean);
}

/**
 * Renders the mods again on the next frame, once for any number of calls,
 * or once a mod being dragged has been let go.
 */
let rerender = null;
export function renderModsSoon() {
  rerender ??= requestAnimationFrame(() => {
    rerender = null;
    if (dragging()) renderModsSoon();
    else if (state.profile) renderMods(state.profile.mods);
  });
}
