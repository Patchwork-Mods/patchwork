// Folders: groups of the open profile's mods (see `folders` in profile.rs).
// In the Mods tab's own order a folder is a section among the mods, dragged
// as one, with its mods inside it; the load order and search results stay
// flat. A folder's mods are always next to each other in the profile, so it
// has one place in the load order.
//
// A folder can be used in more of the game's profiles than one, from Add
// folder's From another profile. It's then a shared set (see set.rs), shown
// in each as a linked folder: what's in it is the set's, so adding,
// removing or moving its mods changes every profile that has it, while
// turning them on or off is each profile's own. Once only one profile has
// it, it's that one's own folder again.
//
// A synced profile's personal mods (see personal.rs) show as a linked
// folder too, Personal, whose mods stay on this person's computers rather than going
// to everyone. It's there while it has mods, so it has no menu.
//
// In a synced profile, a linked folder goes to everyone it's shared with as
// an ordinary folder, unless it was added just for this person. What they
// change in it stays in this profile until the person picks, from the
// warning that says so, whether it's used in every profile.
//
// A synced profile's own folder can be made optional: everyone it's shared
// with gets its mods, but off, and each person turns them on for
// themselves. Its switch is then this person's alone.
//
// Mods can be dragged into a folder: by their handles, onto an open
// folder's mods (or, from another folder, anywhere on it), taking the rest
// of the selection with them; or as files from outside the window, which
// are added and put in the folder they're dropped on (see addfile.js).

import { $, chevronIcon, folderIcon, folderMoveIcon, h } from "./dom.js";
import { errorText, invoke, run, state, status } from "./state.js";
import { showProfile } from "./profile.js";
import { dragHandle, saveOrder } from "./reorder.js";
import { inSelection, selectedMods } from "./select.js";
import { change } from "./undo.js";
import { onContext, popupMenu } from "./menu.js";
import { andList, t } from "./i18n.js";

/** The folders shown closed, by id; the viewer's own, kept between runs. */
const collapsed = new Set();
try {
  for (const id of JSON.parse(localStorage.getItem("collapsedFolders") ?? "[]")) collapsed.add(id);
} catch {}

function setCollapsed(id, closed) {
  if (closed) collapsed.add(id);
  else collapsed.delete(id);
  try {
    localStorage.setItem("collapsedFolders", JSON.stringify([...collapsed]));
  } catch {}
}

/** What a folder's section is called in the list's `data-name`s. */
const TOKEN = "folder:";

/** The folder `m` is shown in, if it's in one the profile has. */
export const folderOf = (m) => state.profile.folders.find((f) => f.id === m.folder);

/**
 * Who else a change to a linked folder reaches, as arguments for its
 * messages: the other profiles that have it (`count`, named in `profiles`),
 * and everyone the synced ones that have it for everyone are shared with
 * (`synced`, named in `people`).
 */
const elsewhere = (folder) => ({
  folder: folder.name,
  count: folder.alsoIn.length,
  profiles: andList(folder.alsoIn),
  synced: folder.syncedIn?.length ?? 0,
  people: andList(folder.syncedIn ?? []),
});

/** "yes" if the profile's personal mods go to all the person's linked computers, for messages. */
const devices = () => (state.profile.devicesLinked ? "yes" : "no");

/**
 * `mods` (in the profile's order) as the Mods tab shows them: each mod not
 * in a folder on its own, and each folder with its mods, where its first
 * one is. Empty folders go last. Mods `isHidden` leaves out are only
 * counted.
 */
export function arrange(mods, isHidden) {
  const folders = new Map(state.profile.folders.map((f) => [f.id, f]));
  const blocks = [];
  const byId = new Map();
  for (const m of mods) {
    const folder = folders.get(m.folder);
    if (!folder) {
      if (!isHidden(m)) blocks.push({ mod: m });
      continue;
    }
    let block = byId.get(folder.id);
    if (!block) {
      block = { folder, mods: [], all: [] };
      byId.set(folder.id, block);
      blocks.push(block);
    }
    block.all.push(m);
    if (!isHidden(m)) block.mods.push(m);
  }
  for (const folder of folders.values()) {
    if (!byId.has(folder.id)) blocks.push({ folder, mods: [], all: [] });
  }
  return blocks;
}

/**
 * Saves the Mods tab's top level rearranged: mods and whole folders. Like
 * saving a list of mods, the ones it doesn't show (hidden by tag) keep
 * their places between the rest.
 */
export async function saveTop(after, _before, moved) {
  const p = state.profile;
  const known = new Set(p.folders.map((f) => f.id));
  const token = (m) => (known.has(m.folder) ? TOKEN + m.folder : m.name);
  // a folder's mods are next to each other, so each block is once, in order
  const blocks = [...new Set(p.mods.map(token))];
  const inBlocks = new Set(blocks);
  // empty folders are shown, but have no place to keep
  const shown = after.filter((t) => inBlocks.has(t));
  const isShown = new Set(shown);
  let next = 0;
  const order = blocks
    .map((t) => (isShown.has(t) ? shown[next++] : t))
    .flatMap((t) => (t.startsWith(TOKEN) ? p.mods.filter((m) => token(m) === t).map((m) => m.name) : [t]));
  const name = moved.startsWith(TOKEN) ? p.folders.find((f) => TOKEN + f.id === moved)?.name : moved;
  await saveOrder(p.id, order, name);
}

/**
 * A folder's section: a header with a handle to drag it by, an arrow to
 * open or close it, its name, how many mods it has, a switch for all of
 * them and a menu; then its mods, made by `item`, in a list laid out like
 * the rest (`layout`).
 */
export function folderSection({ folder, mods, all, later = 0 }, { item, layout, movable }) {
  const open = !collapsed.has(folder.id);
  const list = h("ul", { class: `${layout} folder-mods` }, ...mods.map(item));
  const empty = h(
    "p",
    { class: "folder-empty muted" },
    t("folder-empty"),
  );
  const toggle = h("input", {
    type: "checkbox",
    role: "switch",
    "aria-label": t(folder.optional ? "folder-switch-optional" : "folder-switch", { folder: folder.name }),
    onchange: (e) => setEnabled(folder, e.target),
  });
  const arrow = h(
    "button",
    { type: "button", class: "expand", "aria-label": t("folder-expand", { folder: folder.name }) },
    chevronIcon(),
  );
  const section = h("li", {
    class: folder.linked ? "mod-folder linked" : "mod-folder",
    "data-name": TOKEN + folder.id,
  });
  const setOpen = (open) => {
    section.classList.toggle("collapsed", !open);
    arrow.setAttribute("aria-expanded", String(open));
    list.hidden = !open || !mods.length;
    empty.hidden = !open || all.length > 0;
  };
  const flip = () => {
    const opening = section.classList.contains("collapsed");
    setCollapsed(folder.id, !opening);
    setOpen(opening);
  };
  arrow.addEventListener("click", flip);
  const items = folder.personal
    ? []
    : folder.linked
    ? [
        { label: t("folder-rename"), run: () => renameFolder(folder) },
        "-",
        {
          label: t(folder.personalSet ? "folder-unlink-personal" : "folder-unlink-keep"),
          run: () => unlink(folder, true),
        },
        { label: t("folder-unlink-remove"), danger: true, run: () => unlink(folder, false) },
      ]
    : [
        { label: t("folder-rename"), run: () => renameFolder(folder) },
        // only whoever shares it picks; one can be made required anywhere
        !state.profile.following &&
          (folder.optional
            ? { label: t("folder-make-required"), run: () => setOptional(folder, false) }
            : state.profile.synced && { label: t("folder-make-optional"), run: () => setOptional(folder, true) }),
        "-",
        { label: t("folder-remove"), danger: true, run: () => removeFolder(folder) },
      ];
  const menu = items.length > 0 && h(
    "button",
    {
      type: "button",
      class: "folder-menu",
      title: t(
        folder.linked
          ? "folder-menu-linked"
          : state.profile.synced && !state.profile.following
          ? "folder-menu-synced"
          : "folder-menu",
      ),
      "aria-label": t("folder-menu-label", { folder: folder.name }),
      "aria-haspopup": "menu",
      onclick: (e) => popupMenu(e.currentTarget, items),
    },
    "⋯",
  );
  // Small badges for who has the folder: 💻 only here (or on the user's
  // computers), 👥 everyone gets it but turns it on themselves, 🔗 the same
  // folder in other profiles. Their tooltips say the rest.
  const onlyHere = (title) =>
    h("span", { class: "badge folder-shared", title }, t("folder-only-here", { devices: devices() }));
  const shared = folder.personal
    ? onlyHere(t("folder-personal-title", { devices: devices() }))
    : folder.optional
    ? h(
        "span",
        { class: "badge folder-shared", title: t("folder-optional-badge-title") },
        t("folder-optional-badge"),
      )
    : folder.linked && [
      h(
        "span",
        { class: "badge folder-shared", title: t("folder-linked-badge-title", elsewhere(folder)) },
        t("folder-linked-badge", { count: folder.alsoIn.length }),
      ),
      folder.personalSet && onlyHere(t("folder-personal-set-title")),
    ];
  const head = h(
    "div",
    { class: "folder-head" },
    // an empty folder has no place in the order to move
    movable && all.length > 0 && dragHandle(
      { name: folder.name },
      { save: saveTop, title: t("folder-drag") },
    ),
    arrow,
    h(
      "span",
      { class: "folder-title", onclick: flip },
      folderIcon(),
      h("span", { class: "folder-name" }, folder.name),
      shared,
      h("span", { class: "folder-count muted" }),
    ),
    h(
      "label",
      {
        class: "switch",
        title: t(folder.optional ? "folder-switch-title-optional" : "folder-switch-title"),
      },
      toggle,
    ),
    menu,
  );
  onContext(head, () => [
    {
      label: t(section.classList.contains("collapsed") ? "folder-show-mods" : "folder-hide-mods"),
      run: flip,
    },
    {
      label: t(toggle.checked ? "folder-mods-off" : "folder-mods-on"),
      run: () => toggle.click(),
    },
    "-",
    ...items,
  ]);
  section.append(head, list, empty);
  setOpen(open);
  if (later) toCome.set(section, later);
  refreshFolder(section);
  return section;
}

/** How many of a section's mods are still to be drawn (made with `later`),
 *  so its counts don't take them for hidden meanwhile. */
const toCome = new WeakMap();

/** Is a folder's section shown closed? */
export const isCollapsed = (folder) => collapsed.has(folder.id);

/** Adds the rows of a section's mods drawn after it (`later`, see
 *  folderSection()) to it. */
export function drawLater(section, rows) {
  section.querySelector(".folder-mods").append(...rows);
  toCome.delete(section);
  refreshFolder(section);
}

/**
 * Brings a folder's section's switch and counts up to date with its mods,
 * as one of them is turned on or off.
 */
export function refreshFolder(section) {
  const id = section.dataset.name.slice(TOKEN.length);
  const all = state.profile.mods.filter((m) => m.folder === id);
  const on = all.filter((m) => m.enabled).length;
  const off = all.length - on;
  const hidden = all.length - section.querySelector(".folder-mods").childElementCount - (toCome.get(section) ?? 0);
  const toggle = section.querySelector(".folder-head input");
  toggle.checked = all.length > 0 && off === 0;
  toggle.disabled = !all.length;
  // some on and some off
  toggle.indeterminate = on > 0 && off > 0;
  if (toggle.indeterminate) toggle.setAttribute("aria-checked", "mixed");
  else toggle.removeAttribute("aria-checked");
  section.classList.toggle("disabled", all.length > 0 && on === 0);
  section.querySelector(".folder-count").textContent = [
    t("folder-count", { count: all.length }),
    on > 0 && off > 0 && t("folder-count-off", { count: off }),
    hidden > 0 && t("folder-count-hidden", { count: hidden }),
  ]
    .filter(Boolean)
    .join(" · ");
}

async function setEnabled(folder, input) {
  const enabled = input.checked;
  try {
    const profile = await run("set_folder_enabled", {
      id: state.profile.id,
      folder: folder.id,
      enabled,
    });
    showProfile(profile);
    status(
      t("folder-turned", {
        enabled: enabled ? "yes" : "no",
        optional: folder.optional ? "yes" : "no",
        folder: folder.name,
      }),
    );
  } catch {
    input.checked = !enabled;
  }
}

/** The folder whose section `el` is, if it's one mods can be put in. */
export function sectionFolder(el) {
  const folder = state.profile?.folders.find((f) => TOKEN + f.id === el.dataset.name);
  return folder?.personal ? null : folder;
}

/** The section of a folder files dropped at `x`, `y` in the window would go in, if any. */
export function folderAt(x, y) {
  const section = document.elementFromPoint(x, y)?.closest("#mods > .mod-folder");
  return section && sectionFolder(section) ? section : null;
}

/**
 * Puts the mods named `names` in the folder `section` is: at its end, or
 * given `next`, before that mod of it (null for the end again), as one
 * change.
 */
export async function putInFolder(section, names, next) {
  const folder = sectionFolder(section);
  if (!folder || !names.length) return;
  const id = state.profile.id;
  const profile = next === undefined
    ? await run("set_mods_folder", { id, names, folder: folder.id })
    : await change(
        names.length === 1
          ? t("undo-change-move-mod", { mod: names[0] })
          : t("undo-change-move-mods", { count: names.length }),
        id,
        async () => {
          // which puts them at its end
          let profile = await run("set_mods_folder", { id, names, folder: folder.id });
          const moving = new Set(names);
          const rest = profile.mods.map((m) => m.name).filter((n) => !moving.has(n));
          const i = next == null ? -1 : rest.indexOf(next);
          if (i >= 0 && !moving.has(next)) {
            const order = [...rest.slice(0, i), ...profile.mods.map((m) => m.name).filter((n) => moving.has(n)), ...rest.slice(i)];
            if (order.some((n, k) => n !== profile.mods[k].name)) {
              await run("reorder_mods", { id, names: order });
              profile = await run("profile", { id });
            }
          }
          return profile;
        },
      );
  if (state.profile?.id !== id) return;
  setCollapsed(folder.id, false);
  showProfile(profile);
  status(
    names.length === 1
      ? t("folder-moved", { mod: names[0], folder: folder.name })
      : t("folder-moved-many", { count: names.length, folder: folder.name }),
  );
}

const inside = (el, x, y) => {
  if (!el || el.hidden) return false;
  const r = el.getBoundingClientRect();
  return x >= r.left && x < r.right && y >= r.top && y < r.bottom;
};

/** The mods a dragged mod's handle carries: the whole selection, if it's in it. */
const carried = (name) => (inSelection(name) ? selectedMods().map((m) => m.name) : [name]);

/**
 * The folders of the mods a dragged mod's handle carries, if they can be
 * moved by dragging: `own`, the dragged one's (null at the top level), and
 * `owns`, each carried mod's.
 */
function folders(item) {
  if (item.parentElement?.closest("#mods") == null || item.classList.contains("mod-folder")) return null;
  const mods = state.profile?.mods ?? [];
  const names = new Set(carried(item.dataset.name));
  const owns = mods.filter((m) => names.has(m.name)).map(folderOf);
  if (!owns.length || owns.some((f) => f?.personal)) return null;
  return { own: folderOf(mods.find((m) => m.name === item.dataset.name) ?? {}) ?? null, owns };
}

/** How far `x`, `y` is from `el`'s box, 0 inside it. */
const distance = (el, x, y) => {
  const r = el.getBoundingClientRect();
  return Math.hypot(Math.max(r.left - x, 0, x - r.right), Math.max(r.top - y, 0, y - r.bottom));
};

/**
 * Where a mod's handle can drop it, for dragHandle()'s `into`: in a folder
 * (marked `drop-target`), or out of its own, before or after one of the
 * mods or folders at the top level (marked `drop-before` or `drop-after`).
 */
export const intoFolder = {
  // A mod dragged among the rest goes into an open folder over its mods (its
  // header still moves past it); one in a folder already, anywhere over
  // another, or out of it anywhere else in the tab. Personal mods are moved
  // from their own menus.
  find(item, x, y) {
    const from = folders(item);
    if (!from) return null;
    const { own, owns } = from;
    const top = [...$("#mods").children];
    for (const section of top) {
      const folder = section.classList.contains("mod-folder") && sectionFolder(section);
      if (!folder || (folder === own && owns.every((f) => f === folder))) continue;
      const hit = own
        ? inside(section, x, y)
        : inside(section.querySelector(".folder-mods"), x, y) || inside(section.querySelector(".folder-empty"), x, y);
      if (hit) return { el: section, mark: "drop-target", folder, ...spotIn(section, item, x, y) };
    }
    if (!own) return null;
    // out of its folder, next to whatever's nearest at the top level
    const ownSection = top.find((el) => sectionFolder(el) === own);
    if (inside(ownSection, x, y) || !inside(item.closest(".tab"), x, y)) return null;
    let near = null;
    let best = Infinity;
    for (const el of top) {
      const d = distance(el, x, y);
      if (d < best) [near, best] = [el, d];
    }
    if (!near) return null;
    const r = near.getBoundingClientRect();
    // rows and folders go above and below each other, cards side by side
    const across = $("#mods").classList.contains("result-grid") && !near.classList.contains("mod-folder");
    const before = across ? x < (r.left + r.right) / 2 : y < (r.top + r.bottom) / 2;
    return { el: near, mark: before ? "drop-before" : "drop-after", before };
  },
  // A mod among the rest doesn't move past an open folder it can go into
  // while the pointer's on its header or padding, only once it's past the
  // folder: otherwise the folder would jump a row just as the pointer
  // reached it.
  holds(item, el) {
    if (!el.classList.contains("mod-folder") || !sectionFolder(el)) return false;
    if (folders(item)?.own !== null) return false;
    return [".folder-mods", ".folder-empty"].some((s) => {
      const part = el.querySelector(s);
      return part && !part.hidden;
    });
  },
  drop: (item, target) =>
    target.folder
      ? putInFolder(target.el, carried(item.dataset.name), target.next ?? null)
      : takeOut(carried(item.dataset.name), target.el.dataset.name, target.before),
};

/**
 * The rest of the selection a selected mod's handle drags with it, for
 * dragHandle()'s `bundle`: they gather into it, and let go among the mods
 * (or a folder's), they all go there, next to each other in their order.
 * Not with personal mods, which are moved from their own menus.
 */
export function modBundle(item) {
  if (!inSelection(item.dataset.name) || !folders(item)) return null;
  const names = carried(item.dataset.name);
  const named = new Set(names);
  const others = [...document.querySelectorAll("#mods li[data-name]:not(.mod-folder)")].filter(
    (li) => li !== item && named.has(li.dataset.name),
  );
  return { names, others, drop: dropBundle };
}

/**
 * Saves a bundle let go where `item` is now: in its folder, if it's in one,
 * before whatever comes after it that isn't one of `names`.
 */
function dropBundle(item, names) {
  const named = new Set(names);
  let next = item.nextElementSibling;
  while (next && (named.has(next.dataset.name) || next.dataset.name == null)) next = next.nextElementSibling;
  const section = item.parentElement.closest(".mod-folder");
  return gather(names, section ? sectionFolder(section)?.id ?? null : null, next?.dataset.name ?? null);
}

/**
 * Puts the mods named `names` next to each other in their order, in
 * `folder` (its id; null for none) before `next`: a mod's name or, at the
 * top level, a folder's `data-name`; null for the end of the folder, or of
 * the mods. One change.
 */
async function gather(names, folder, next) {
  const id = state.profile.id;
  const profile = await change(t("undo-change-reorder"), id, async () => {
    let profile = await run("set_mods_folder", { id, names, folder });
    const moving = new Set(names);
    const all = profile.mods.map((m) => m.name);
    const rest = profile.mods.filter((m) => !moving.has(m.name));
    // the mods `next` stands for: a folder's, or the one mod
    const at = next == null
      ? -1
      : next.startsWith(TOKEN)
      ? rest.findIndex((m) => TOKEN + m.folder === next)
      : rest.findIndex((m) => m.name === next);
    const i = at >= 0
      ? at
      : folder
      ? rest.findLastIndex((m) => m.folder === folder) + 1 || -1
      : rest.length;
    if (i >= 0) {
      const names = rest.map((m) => m.name);
      const order = [...names.slice(0, i), ...all.filter((n) => moving.has(n)), ...names.slice(i)];
      if (order.some((n, k) => n !== all[k])) {
        await run("reorder_mods", { id, names: order });
        profile = await run("profile", { id });
      }
    }
    return profile;
  });
  if (state.profile?.id !== id) return;
  if (folder) setCollapsed(folder, false);
  showProfile(profile);
  status(t("drag-moved-many", { count: names.length }));
}

/** The last spot `spotIn` found, kept while the pointer's over the gap it opened. */
let lastSpot = null;

/**
 * Where among an open folder's mods one dragged at `x`, `y` lands: before
 * the one the pointer's on the first half of, after the one it's on the
 * second half of, or by the nearest. Gives the gap to open there (see
 * dragHandle()'s `into`) and `next`, the mod it goes before (null for the
 * folder's end).
 */
function spotIn(section, item, x, y) {
  const list = section.querySelector(".folder-mods");
  if (!list || list.hidden) return {};
  const gap = list.querySelector(":scope > .drop-gap");
  // over the gap, it's where it was: the mods it moved aside would move it on
  if (gap && inside(gap, x, y) && lastSpot?.gap.list === list) return lastSpot;
  const mods = [...list.children].filter((el) => el !== gap && el !== item);
  if (!mods.length) return {};
  let near = mods.find((el) => inside(el, x, y));
  if (!near) {
    let best = Infinity;
    for (const el of mods) {
      const d = distance(el, x, y);
      if (d < best) [near, best] = [el, d];
    }
  }
  const r = near.getBoundingClientRect();
  // rows go above and below each other, cards side by side
  const across = list.classList.contains("result-grid");
  const before = across ? x < (r.left + r.right) / 2 : y < (r.top + r.bottom) / 2;
  const at = before ? near : mods[mods.indexOf(near) + 1] ?? null;
  lastSpot = { gap: { list, before: at }, next: at?.dataset.name ?? null };
  return lastSpot;
}

/**
 * Takes the mods named `names` out of their folders, putting them before
 * (or after) `next`, the `data-name` of one of the Mods tab's top-level
 * mods or folders, as one change.
 */
async function takeOut(names, next, before) {
  const id = state.profile.id;
  const label = names.length === 1
    ? t("undo-change-move-mod", { mod: names[0] })
    : t("undo-change-move-mods", { count: names.length });
  const profile = await change(label, id, async () => {
    let profile = await run("set_mods_folder", { id, names, folder: null });
    const moving = new Set(names);
    const rest = profile.mods.map((m) => m.name).filter((n) => !moving.has(n));
    // the mods `next` stands for: a folder's, or the one mod
    const at = next.startsWith(TOKEN)
      ? profile.mods.filter((m) => TOKEN + m.folder === next).map((m) => m.name)
      : [next];
    const i = before ? rest.indexOf(at[0]) : rest.indexOf(at.at(-1)) + 1;
    // an empty folder has no place among them, and they're next to it already
    if (at.length && !moving.has(at[0]) && i >= 0 && rest.includes(at[0])) {
      const order = [...rest.slice(0, i), ...profile.mods.map((m) => m.name).filter((n) => moving.has(n)), ...rest.slice(i)];
      if (order.some((n, k) => n !== profile.mods[k].name)) {
        await run("reorder_mods", { id, names: order });
        profile = await run("profile", { id });
      }
    }
    return profile;
  });
  if (state.profile?.id !== id) return;
  showProfile(profile);
  status(names.length === 1 ? t("folder-took-out", { mod: names[0] }) : t("folder-took-out-many", { count: names.length }));
}

/**
 * A button that pops up where mod `m` can go: the profile's other folders,
 * out of its own, or a new one.
 */
export function folderButton(m, iconAction) {
  return iconAction(folderMoveIcon(), t("folder-button"), {
    class: "mod-folder-button",
    title: t("folder-button-title"),
    "aria-haspopup": "menu",
    onclick: (e) => popupMenu(e.currentTarget, folderItems(m)),
  });
}

/** What can be done with a mod's folder, for its folder button's menu and its right-click one. */
export function folderItems(m) {
  const own = folderOf(m);
  const others = state.profile.folders.filter((f) => f !== own && !f.personal);
  // a synced profile's mods can be kept to this person's own computers,
  // unless they're a shared set's; a followed one's added mods are
  // already, and the rest are whoever shares it's
  const personal = state.profile.following
    ? null
    : own?.personal
    ? { label: t("folder-share-everyone"), run: () => setPersonal(m, false) }
    : state.profile.synced &&
      !own?.linked && { label: t("folder-keep-personal", { devices: devices() }), run: () => setPersonal(m, true) };
  return [
    ...others.map((f) => ({ label: moveLabel(f), run: () => moveTo(m, f) })),
    own &&
      !own.personal && {
        label: t("folder-take-out", { linked: own.linked ? "yes" : "no", folder: own.name }),
        run: () => moveTo(m, null),
      },
    "-",
    { label: t("folder-new"), run: () => newFolder([m.name]) },
    "-",
    personal,
  ];
}

/** The menu item for moving mods to `folder`. */
const moveLabel = (folder) =>
  t("folder-move-to", {
    kind: folder.linked ? "shared" : folder.optional ? "optional" : "other",
    folder: folder.name,
  });

/** Where several mods can go at once: any folder not all of them are in, out of theirs, or a new one. */
export function folderItemsForAll(mods) {
  const names = mods.map((m) => m.name);
  const owns = mods.map(folderOf);
  // a personal or shared set's mods are moved from their own menus
  const movable = owns.every((f) => !f?.personal);
  const count = mods.length;
  const moveAll = async (folder) => {
    const profile = await run("set_mods_folder", { id: state.profile.id, names, folder: folder?.id ?? null });
    showProfile(profile);
    status(folder ? t("folder-moved-many", { count, folder: folder.name }) : t("folder-took-out-many", { count }));
  };
  return [
    ...state.profile.folders
      .filter((f) => !f.personal && movable && owns.some((own) => own !== f))
      .map((f) => ({ label: moveLabel(f), run: () => moveAll(f) })),
    movable && owns.some(Boolean) && { label: t("folder-take-out-all"), run: () => moveAll(null) },
    "-",
    { label: t("folder-new"), run: () => newFolder(names) },
  ];
}

async function moveTo(m, folder) {
  const profile = await run("set_mod_folder", {
    id: state.profile.id,
    name: m.name,
    folder: folder?.id ?? null,
  });
  showProfile(profile);
  status(folder ? t("folder-moved", { mod: m.name, folder: folder.name }) : t("folder-took-out", { mod: m.name }));
}

/** Moves `m` into the profile's personal mods, or with `personal` false out of them. */
async function setPersonal(m, personal) {
  const profile = await run("set_personal", { id: state.profile.id, names: [m.name], personal });
  showProfile(profile);
  status(
    personal ? t("folder-personal-on", { mod: m.name, devices: devices() }) : t("folder-personal-off", { mod: m.name }),
  );
}

/** Asks for a name and makes a folder with `mods` in it. */
export function newFolder(mods = []) {
  askFolderName(t("folder-new-title"), t("folder-create"), "", null, async (name) => {
    const id = state.profile.id;
    const profile = await invoke("add_folder", { id, name, mods });
    // it's shown open, even if one of that name was closed before
    const made = profile.folders.find((f) => f.name.toLowerCase() === name.toLowerCase());
    if (made) setCollapsed(made.id, false);
    showProfile(profile);
    status(t("folder-made", { folder: name }));
  });
}

function renameFolder(folder) {
  const note = folder.linked && t("folder-rename-note", elsewhere(folder));
  const title = t("folder-rename-title", { folder: folder.name });
  askFolderName(title, t("folder-rename-go"), folder.name, note, async (name) => {
    const profile = await invoke("rename_folder", { id: state.profile.id, folder: folder.id, name });
    showProfile(profile);
    status(t("folder-renamed", { old: folder.name, new: name }));
  });
}

/**
 * Stops the profile sharing a linked folder, its mods staying as an
 * ordinary folder of its own if `keep`. The other profiles keep it as it
 * is (one left on its own has it as its own folder).
 */
async function unlink(folder, keep) {
  const profile = await run("unlink_set", { id: state.profile.id, set: folder.id, keep });
  showProfile(profile);
  const id = keep ? (folder.personalSet ? "folder-unlinked-personal" : "folder-unlinked-keep") : "folder-unlinked-remove";
  status(t(id, { folder: folder.name }));
}

/**
 * Makes a folder optional, so each person the profile's shared with turns
 * its mods on for themselves, or with `optional` false required again.
 */
async function setOptional(folder, optional) {
  const profile = await run("set_folder_optional", { id: state.profile.id, folder: folder.id, optional });
  showProfile(profile);
  status(t(optional ? "folder-optional-on" : "folder-optional-off", { folder: folder.name }));
}

async function removeFolder(folder) {
  const profile = await run("remove_folder", { id: state.profile.id, folder: folder.id });
  setCollapsed(folder.id, false);
  showProfile(profile);
  status(t("folder-removed", { folder: folder.name }));
}

// The name dialog. Errors (a name that's taken, say) show in it, so it
// stays open to fix them.

const nameForm = $("#folder-name-form");
let nameAction = null;

function askFolderName(title, submit, value, note, action) {
  nameForm.reset();
  nameAction = action;
  $("#folder-name-title").textContent = title;
  $("#folder-name-submit").textContent = submit;
  $("#folder-name-note").textContent = note || "";
  $("#folder-name-note").hidden = !note;
  $("#folder-name-error").hidden = true;
  nameForm.elements.name.value = value;
  $("#folder-name-dialog").showModal();
  nameForm.elements.name.select();
}

nameForm.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#folder-name-dialog").close();
});

nameForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const submit = $("#folder-name-submit");
  submit.disabled = true;
  try {
    await nameAction(nameForm.elements.name.value.trim());
  } catch (err) {
    $("#folder-name-error").textContent = errorText(err);
    $("#folder-name-error").hidden = false;
    return;
  } finally {
    submit.disabled = false;
  }
  $("#folder-name-dialog").close();
});

// Add folder: a new one, or one of the game's other profiles', used here
// as the same folder or copied in as this profile's own.

$("#new-folder").addEventListener("click", (e) => {
  const button = e.currentTarget;
  popupMenu(button, [
    { label: t("folder-new"), run: () => newFolder() },
    { label: t("folder-from-other"), run: () => showOtherFolders() },
  ]);
});

async function showOtherFolders() {
  const others = await run("other_folders", { id: state.profile.id });
  $("#other-folders-error").hidden = true;
  $("#other-folders-list").replaceChildren(
    ...(others.length
      ? others.map(otherRow)
      : [h("li", { class: "muted" }, t("folder-others-none"))]),
  );
  const dialog = $("#other-folders-dialog");
  if (!dialog.open) dialog.showModal();
}

/** Where a folder another profile has is from, for its row. */
const whose = (other) => t("folder-whose", { count: other.profiles.length, profiles: andList(other.profiles) });

function otherRow(other) {
  const count = t("folder-count", { count: other.mods.length });
  const act = (label, link, personal, attrs = {}) =>
    h(
      "button",
      { type: "button", ...attrs, onclick: () => useFolder(other, link, personal).catch(() => {}) },
      label,
    );
  const already = other.already.length ? t("folder-already", { profiles: andList(other.already) }) : null;
  // A synced profile asks who gets it, unless it's only followed here, when
  // it's just for this person whatever.
  const ask = state.profile.synced && !other.personal;
  return h(
    "li",
    {},
    h(
      "div",
      { class: "set-head" },
      h("b", {}, other.name),
      h("span", { class: "muted" }, count),
      h(
        "span",
        { class: "set-actions" },
        act(t("folder-copy"), false, false, { title: t("folder-copy-title") }),
        ask &&
          act(t("folder-share-me"), true, true, { title: t("folder-share-me-title", { devices: devices() }) }),
        act(t(ask ? "folder-share-everyone" : "folder-share"), true, false, {
          class: "primary",
          title: other.personal
            ? t("folder-share-followed-title", { devices: devices() })
            : t(ask ? "folder-share-everyone-title" : "folder-share-title"),
        }),
      ),
    ),
    h(
      "p",
      { class: "set-info muted" },
      other.mods.length ? other.mods.join(", ") : t("folder-others-empty"),
      h("br"),
      whose(other),
      already && [h("br"), already],
    ),
  );
}

/**
 * Uses `other` in the open profile, as the same folder if `link`, just for
 * this person if `personal`.
 */
async function useFolder(other, link, personal) {
  // closed first, so a blocker can show
  $("#other-folders-dialog").close();
  const { kind, set, profile, folder } = other;
  const profileDetail = await run("use_folder", {
    id: state.profile.id,
    source: { kind, set, profile, folder },
    link,
    personal,
  });
  showProfile(profileDetail);
  const only = other.personal || (personal && state.profile.synced);
  status(
    link
      ? t("folder-added", {
          folder: other.name,
          count: other.profiles.length,
          profiles: andList(other.profiles),
          only: only ? "yes" : "no",
          devices: devices(),
        })
      : t("folder-copied", { folder: other.name }),
  );
}
