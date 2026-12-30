// Moving the open profile's mods (or, on a list's tab, what's in the list)
// around by hand, by dragging them by their handles or pressing the arrow
// keys on one. The ones around the one being moved slide out of its way, and
// it's saved once it's let go.

import { h } from "./dom.js";
import { run, state, status } from "./state.js";
import { openProfile, showProfile } from "./profile.js";
import { t } from "./i18n.js";

/** The drag going on, if any. */
let drag = null;
/** Whether a new order is being saved, during which nothing else can move. */
let saving = false;

export const dragging = () => drag != null;

/** How close to the top or bottom of the Mods tab dragging starts scrolling it, and how fast. */
const SCROLL_EDGE = 48;
const SCROLL_SPEED = 16;

/**
 * The handle that moves a mod's card or row, or with `save`, some other
 * item in a list. `save(after, before, name)` is given the list's
 * `data-name`s once `name` has moved, and what they were before.
 *
 * `into` is where else it can be dropped than among the rest (into a folder
 * of mods, or out of one; see folders.js): `into.find(item, x, y)` gives
 * where the pointer has it, if anywhere, as `{ el, mark }` and whatever
 * else `into.drop(item, target)` needs to put it there once it's let go.
 * Items `into.holds(item, el)` aren't moved past while the pointer's on
 * them, only once it's beyond them.
 * `el` gets the class `mark` meanwhile, and with `gap: { list, before }`
 * a space opens in `list` before `before` (at its end for null) to show
 * where it'll land.
 *
 * `bundle(item)` gives what else is dragged with it, if anything (the rest
 * of a selection): `names`, every one's `data-name` in order, this one's
 * too, and `others`, the items for them on screen. Once it's moving, those
 * fly into it and leave their places, and it's drawn as a pile; let go
 * among the rest, they come out next to it and `drop(item, names)` saves
 * them there. Let go somewhere `into` has, `into.drop` takes them all.
 */
export function dragHandle(
  m,
  {
    save = saveMods,
    title = t("drag-title"),
    into = null,
    bundle = null,
  } = {},
) {
  return h(
    "button",
    {
      type: "button",
      class: "drag-handle",
      title,
      "aria-label": t("drag-label", { mod: m.name }),
      onpointerdown: (e) => startDrag(e, save, into, bundle),
      onkeydown: (e) => moveByKey(e, save),
    },
    gripIcon(),
  );
}

function gripIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const x of [9, 15]) {
    for (const y of [6, 12, 18]) {
      const dot = document.createElementNS(ns, "circle");
      dot.setAttribute("cx", x);
      dot.setAttribute("cy", y);
      dot.setAttribute("r", 1.6);
      svg.append(dot);
    }
  }
  return svg;
}

const names = (list) => [...list.children].map((el) => el.dataset.name).filter((n) => n != null);

/** How far the pointer has to move before a bundle gathers, so a click on a handle doesn't. */
const BUNDLE_AFTER = 4;
/** The most of a bundle's others drawn flying into it. */
const MAX_GHOSTS = 8;

// The card or row being dragged stays where it is in the page and is only
// drawn wherever the pointer has it, so the gap it leaves shows where it'll
// land. Hovering it over another mod moves it there in the page.

/** What scrolls `el`: its nearest ancestor that scrolls, or the page. */
function scrollerOf(el) {
  for (let at = el.parentElement; at; at = at.parentElement) {
    const { overflowY } = getComputedStyle(at);
    if ((overflowY === "auto" || overflowY === "scroll") && at.scrollHeight > at.clientHeight) return at;
  }
  return document.scrollingElement;
}

function startDrag(e, save, into, bundle) {
  if (e.button !== 0 || drag || saving) return;
  e.preventDefault();
  const handle = e.currentTarget;
  const item = handle.closest("li");
  const list = item.parentElement;
  handle.setPointerCapture(e.pointerId);
  const rect = item.getBoundingClientRect();
  drag = {
    item,
    list,
    save,
    into,
    // what scrolls when it's dragged near an edge: the Mods tab's list
    // (#mods-scroll), or the tab; elsewhere, whatever scrolls it
    scroller: item.closest("#mods-scroll, .tab") ?? scrollerOf(list),
    before: names(list),
    // rows only move up and down; cards follow the pointer anywhere
    vertical: getComputedStyle(list).display !== "grid",
    x: e.clientX,
    y: e.clientY,
    startX: e.clientX,
    startY: e.clientY,
    /** Gives what's dragged with it, until it's asked; then `bundle` is the answer. */
    bundleOf: bundle,
    bundle: null,
    /** The bundle's count, drawn by its top right corner. */
    badge: null,
    // where on the card or row it was picked up, so that stays under the pointer
    grabX: e.clientX - rect.left,
    grabY: e.clientY - rect.top,
    /** The mod it was last moved past, ignored until the pointer leaves it. */
    passed: null,
    /** Where it would be dropped if let go now; see `into`. */
    target: null,
    slots: null,
    frame: requestAnimationFrame(frame),
  };
  measure();
  // it may still be gliding in from the last time it was let go
  slides.delete(item);
  item.classList.add("dragging");
  document.body.classList.add("dragging-mod");
  // on the window rather than the handle, so a lost capture can't leave the
  // drag going without anything to end it
  addEventListener("pointermove", onMove);
  addEventListener("pointerup", endDrag);
  addEventListener("pointercancel", endDrag);
}

/**
 * Notes where each mod in the list is, in the list. offsetLeft and offsetTop
 * leave out transforms, so the mods sliding out of the way don't count.
 * They only change when the mods are rearranged, so they're only read then
 * rather than every frame.
 */
function measure() {
  const [x, y] = origin(drag.list);
  drag.slots = [...drag.list.children]
    // a bundle's others are hidden meanwhile, and its ghosts are on their way out
    .filter((el) => el.offsetParent !== null && !el.classList.contains("drag-ghost"))
    .map((el) => ({
      el,
      left: el.offsetLeft - x,
      top: el.offsetTop - y,
      right: el.offsetLeft - x + el.offsetWidth,
      bottom: el.offsetTop - y + el.offsetHeight,
    }));
  drag.home = drag.slots.find((s) => s.el === drag.item);
}

/**
 * Where the inside of `list` is from where its items' offsetLeft and
 * offsetTop are measured. That's the list itself only if it's positioned;
 * a folder's isn't, so its mods are measured from the Mods tab's list.
 */
function origin(list) {
  const parent = list.firstElementChild?.offsetParent;
  let x = 0;
  let y = 0;
  for (let el = list; el && el !== parent; el = el.offsetParent) {
    x += el.offsetLeft + el.clientLeft;
    y += el.offsetTop + el.clientTop;
  }
  return [x, y];
}

function onMove(e) {
  drag.x = e.clientX;
  drag.y = e.clientY;
}

/** Follows the pointer each frame, scrolling the tab when it's near an edge. */
function frame() {
  if (drag.bundleOf && Math.hypot(drag.x - drag.startX, drag.y - drag.startY) > BUNDLE_AFTER) collapse();
  const tab = drag.scroller;
  const edges = tab.getBoundingClientRect();
  const speed = (into) => Math.min(1, Math.max(0, 1 - into / SCROLL_EDGE)) * SCROLL_SPEED;
  const scroll = speed(edges.bottom - drag.y) - speed(drag.y - edges.top);
  if (scroll) tab.scrollTop += scroll;

  const { item, list, vertical } = drag;
  // the pointer within the list, where the slots are
  const box = list.getBoundingClientRect();
  const x = drag.x - box.left - list.clientLeft;
  const y = drag.y - box.top - list.clientTop;
  const target = drag.into?.find(item, drag.x, drag.y) ?? null;
  if (target?.el !== drag.target?.el || target?.mark !== drag.target?.mark) {
    unmark(drag.target);
    target?.el.classList.add(target.mark);
  }
  if (target?.gap?.list !== drag.target?.gap?.list || target?.gap?.before !== drag.target?.gap?.before) {
    openGap(item, target?.gap);
    // the gap can move it, and the rest of the list, in the page
    measure();
  }
  drag.target = target;
  // over something it'd go into, it stays where it is among the rest; one
  // that `into.holds` is only passed once the pointer's past it (beyond the
  // list's end, if it's at one)
  const holds = (s) => s && s.el !== item && drag.into?.holds?.(item, s.el);
  const [first, last] = [drag.slots[0], drag.slots.at(-1)];
  const over = target
    ? null
    : drag.slots.find(
        (s) =>
          s.el !== item &&
          !holds(s) &&
          (vertical || (x >= s.left && x < s.right)) &&
          y >= s.top &&
          y < s.bottom,
      )?.el ??
      (holds(last) && y >= last.bottom ? last.el : holds(first) && y < first.top ? first.el : null);
  // Moving past a bigger mod can leave the pointer still over it, which
  // would move it straight back, so it has to leave first.
  if (over !== drag.passed) {
    drag.passed = over;
    if (over) {
      moveTo(item, over);
      measure();
    }
  }
  drag.dx = vertical ? 0 : x - drag.grabX - drag.home.left;
  drag.dy = y - drag.grabY - drag.home.top;
  item.style.transform = `translate(${drag.dx}px, ${drag.dy}px)`;
  if (drag.badge) {
    const left = box.left + list.clientLeft + drag.home.left + drag.dx + item.offsetWidth;
    const top = box.top + list.clientTop + drag.home.top + drag.dy;
    drag.badge.style.transform = `translate(${left - drag.badgeWidth - 6}px, ${top + 6}px)`;
  }
  drag.frame = requestAnimationFrame(frame);
}

/** The items under the Mods tab's list that slide when a bundle gathers or spreads. */
const modItems = () => [...document.querySelectorAll("#mods li:not(.drag-ghost)")];

/**
 * Gathers what's dragged with the item into it: the others leave their
 * places, which close up, and those in view fly to it as they go.
 */
function collapse() {
  const b = drag.bundleOf(drag.item);
  drag.bundleOf = null;
  if (!b) return;
  drag.bundle = b;
  const { item, list, vertical } = drag;
  const others = new Set(b.others);
  // where it'll be drawn this frame
  const at = item.getBoundingClientRect();
  const to = { left: vertical ? at.left : drag.x - drag.grabX, top: drag.y - drag.grabY };
  const view = drag.scroller.getBoundingClientRect();
  const flying = b.others
    .map((el) => [el, el.getBoundingClientRect()])
    .filter(([, r]) => r.height > 0 && r.bottom > view.top && r.top < view.bottom)
    .slice(0, MAX_GHOSTS);
  flip(
    // nor the folder it's in: it's drawn where the pointer is, wherever that goes
    modItems().filter((el) => !el.contains(item) && !others.has(el)),
    () => {
      for (const el of b.others) {
        slides.delete(el);
        el.style.transform = "";
        el.classList.add("carried");
      }
    },
  );
  measure();
  for (const [el, from] of flying) {
    const ghost = el.cloneNode(true);
    delete ghost.dataset.name;
    ghost.classList.remove("carried", "dragging");
    ghost.classList.add("drag-ghost");
    ghost.setAttribute("aria-hidden", "true");
    ghost.inert = true;
    Object.assign(ghost.style, {
      left: `${item.offsetLeft}px`,
      top: `${item.offsetTop}px`,
      width: `${from.width}px`,
      height: `${from.height}px`,
      transform: "",
    });
    list.insertBefore(ghost, item);
    const g = ghost.getBoundingClientRect();
    ghost.style.left = `${item.offsetLeft + to.left - g.left}px`;
    ghost.style.top = `${item.offsetTop + to.top - g.top}px`;
    slide(ghost, from.left - to.left, from.top - to.top, () => ghost.remove());
  }
  item.classList.add("bundle");
  drag.badge = h("span", { class: "drag-count", "aria-hidden": "true" }, String(b.names.length));
  document.body.append(drag.badge);
  drag.badgeWidth = drag.badge.offsetWidth;
}

/**
 * Lets a bundle go where its item is: the others come out of it, next to
 * it in their order, and everything they move aside slides.
 */
function spread(item, { names, others }) {
  const from = item.getBoundingClientRect();
  const byName = new Map(others.map((el) => [el.dataset.name, el]));
  const i = names.indexOf(item.dataset.name);
  const pick = (ns) => ns.map((n) => byName.get(n)).filter(Boolean);
  flip(
    modItems(),
    () => {
      item.before(...pick(names.slice(0, i)));
      item.after(...pick(names.slice(i + 1)));
      for (const el of others) el.classList.remove("carried");
    },
    (el) => (byName.get(el.dataset.name) === el ? from : el.getBoundingClientRect()),
  );
}

/**
 * Runs `change`, which rearranges `els` in the page, sliding each from
 * where it was drawn (or `start(el)`) to where it is now. One inside
 * another that's sliding too only slides the rest of the way itself.
 */
function flip(els, change, start = (el) => el.getBoundingClientRect()) {
  const was = new Map(els.map((el) => [el, start(el)]));
  change();
  for (const el of els) el.style.transform = "";
  const moved = new Map();
  const inOrder = els
    .filter((el) => el.isConnected)
    .sort((a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
  for (const el of inOrder) {
    const now = el.getBoundingClientRect();
    const w = was.get(el);
    const d = [w.left - now.left, w.top - now.top];
    moved.set(el, d);
    const up = moved.get(el.parentElement?.closest("li"));
    slide(el, d[0] - (up?.[0] ?? 0), d[1] - (up?.[1] ?? 0));
  }
}

/**
 * Moves `item` to where `over` is in the page, and slides the mods between
 * them from where they were to where they are now; the rest stay put.
 * The overview's profile cards move this way too (overview.js).
 *
 * It's those mods that move in the page, not `item`: taking out the one
 * being dragged, even to put it straight back, would end the pointer
 * capture that's dragging it.
 */
export function moveTo(item, over) {
  const kids = [...item.parentElement.children].filter((el) => !el.classList.contains("drag-ghost"));
  const from = kids.indexOf(item);
  const to = kids.indexOf(over);
  const passed = to > from ? kids.slice(from + 1, to + 1) : kids.slice(to, from);
  // where they're drawn, partway through sliding if they already were
  const was = passed.map((el) => el.getBoundingClientRect());
  if (to > from) item.before(...passed);
  else item.after(...passed);
  for (const el of passed) el.style.transform = "";
  passed.forEach((el, i) => {
    const now = el.getBoundingClientRect();
    slide(el, was[i].left - now.left, was[i].top - now.top);
  });
}

// Mods slide by having their transform set every frame here, rather than
// with CSS transitions or el.animate(). WebKitGTK runs those on its
// compositor, which can fall out of step with the page: a mod would finish
// sliding, jump back partway, and slide the rest of the way again.

const SLIDE_MS = 150;
const easeOut = (t) => 1 - (1 - t) ** 3;

/**
 * The mods sliding into place, each from `x` and `y` away, since `start`,
 * and what to do once it's there, if anything.
 */
const slides = new Map();
let ticking = null;

/** Slides `el` from `x` and `y` away to where it is, then runs `done`. */
function slide(el, x, y, done = null) {
  if (!x && !y) {
    slides.delete(el);
    el.style.transform = "";
    done?.();
    return;
  }
  slides.set(el, { x, y, start: performance.now(), done });
  el.style.transform = `translate(${x}px, ${y}px)`;
  ticking ??= requestAnimationFrame(tick);
}

function tick(now) {
  ticking = null;
  for (const [el, { x, y, start, done }] of slides) {
    const t = Math.min(1, Math.max(0, (now - start) / SLIDE_MS));
    const left = 1 - easeOut(t);
    el.style.transform = left ? `translate(${x * left}px, ${y * left}px)` : "";
    if (!left) {
      slides.delete(el);
      done?.();
    }
  }
  if (slides.size) ticking = requestAnimationFrame(tick);
}

function endDrag() {
  const { item, list, before, dx, dy, save, into, target, bundle, badge } = drag;
  cancelAnimationFrame(drag.frame);
  drag = null;
  removeEventListener("pointermove", onMove);
  removeEventListener("pointerup", endDrag);
  removeEventListener("pointercancel", endDrag);
  document.body.classList.remove("dragging-mod");
  badge?.remove();
  // glides into the gap it left
  item.classList.remove("dragging", "bundle");
  slide(item, dx ?? 0, dy ?? 0);
  if (target) {
    unmark(target);
    openGap(item, null);
    // the others stay hidden until the mods are shown again where they went
    dropped(into, item, target, bundle);
  } else if (bundle) {
    spread(item, bundle);
    dropped({ drop: () => bundle.drop(item, bundle.names) }, item, null, bundle);
  } else finish(save, list, before, item.dataset.name);
}

const unmark = (target) => target?.el.classList.remove(target.mark);

/** The space opened among a list's items where a dragged one would drop; see `openGap`. */
let gap = null;

/**
 * Opens a space the size of `item` in `at.list`, before `at.before` (or at
 * its end, for null), sliding the items it moves aside; or with no `at`,
 * closes it.
 */
function openGap(item, at) {
  const lists = [gap?.parentElement, at?.list].filter(Boolean);
  const kids = [...new Set(lists.flatMap((l) => [...l.children]))].filter((el) => el !== gap && el !== item);
  const was = kids.map((el) => el.getBoundingClientRect());
  if (at) {
    gap ??= h("li", { class: "drop-gap", "aria-hidden": "true" });
    gap.style.width = `${item.offsetWidth}px`;
    gap.style.height = `${item.offsetHeight}px`;
    at.list.insertBefore(gap, at.before);
  } else {
    gap?.remove();
    gap = null;
  }
  // from where they're drawn, partway through sliding if they already were
  for (const el of kids) el.style.transform = "";
  kids.forEach((el, i) => {
    const now = el.getBoundingClientRect();
    slide(el, was[i].left - now.left, was[i].top - now.top);
  });
}

/**
 * Puts `item` (and the rest of its `bundle`) into `target`, or if that
 * fails shows the profile as it was.
 */
async function dropped(into, item, target, bundle = null) {
  saving = true;
  try {
    await into.drop(item, target);
  } catch {
    // run() has said what went wrong; it may have been moved in the page
    if (state.profile) await openProfile(state.profile.id);
  } finally {
    saving = false;
    // any not shown again since
    for (const el of bundle?.others ?? []) el.classList.remove("carried");
  }
}

/** Arrow keys on a handle move its mod one place. */
function moveByKey(e, save) {
  if (drag || saving || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const back = e.key === "ArrowUp" || e.key === "ArrowLeft";
  if (!back && e.key !== "ArrowDown" && e.key !== "ArrowRight") return;
  e.preventDefault();
  const item = e.currentTarget.closest("li");
  const next = back ? item.previousElementSibling : item.nextElementSibling;
  if (!next) return;
  const list = item.parentElement;
  const before = names(list);
  moveTo(item, next);
  item.scrollIntoView({ block: "nearest" });
  finish(save, list, before, item.dataset.name);
}

/** Saves `list` with `save` if `name` moving changed its order from `before`. */
async function finish(save, list, before, name) {
  const after = names(list);
  if (after.every((n, i) => n === before[i])) return;
  saving = true;
  try {
    await save(after, before, name);
  } catch {
    // run() has said what went wrong
  } finally {
    saving = false;
  }
}

/**
 * Saves the order a list of mods has been rearranged into. A list only
 * shows some of the mods when others are hidden by tag, so the ones it
 * shows are put back in the places they had between the rest.
 */
async function saveMods(after, _before, name) {
  const p = state.profile;
  const shown = new Set(after);
  let next = 0;
  const order = p.mods.map((m) => (shown.has(m.name) ? after[next++] : m.name));
  await saveOrder(p.id, order, name);
}

/**
 * Saves profile `id`'s mods in the order of the names in `order`; `name`
 * is what moved, for the status bar.
 */
export async function saveOrder(id, order, name) {
  let profile;
  try {
    await run("reorder_mods", { id, names: order });
    profile = await run("profile", { id });
  } catch {
    if (state.profile?.id === id) await openProfile(id);
    return;
  }
  if (state.profile?.id !== id) return;
  // the cards and rows on screen were made from these, so keep them up to date
  const mods = new Map(state.profile.mods.map((m) => [m.key, m]));
  profile.mods = profile.mods.map((n) => Object.assign(mods.get(n.key) ?? n, n));
  showProfile(profile, { keepMods: true });
  status(t("drag-moved", { mod: name }));
}
