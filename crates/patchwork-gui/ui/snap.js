// Pictures of the places left (the game picker, or a game's profile and
// tab), so Back and Forward can slide the place they go to in under the
// fingers before it's drawn (see slide.js), in the look it had: a game's
// theme is the whole window's, so the real page can't show in it beside
// another. As a place is left, the frame the window last
// showed is kept (snapshots.rs: a few milliseconds, the page isn't held
// up), then loaded as an image while the next place draws, which holds the
// page up anyway. Only a few are kept, and only while the window stays the
// same size and look; a place that's changed since shows as it was until
// the real one, drawn under it, takes over.

import { $ } from "./dom.js";

const core = window.__TAURI__.core;

/** How many pictures are kept. */
const MAX = 4;
/** How long a picture is kept (ms). */
const MAX_AGE = 10 * 60_000;
/** How long to wait for a picture before going on without it (ms). */
const KEEP_WAIT = 60;

/** The pictures, by place, oldest first. */
const shots = new Map();
let count = 0;
/** False once the window has said it can't take pictures. */
let can = true;
/** Says when pictures mustn't be taken: while what's shown is moving. */
let busy = () => false;

const key = (place) => `${place.game}|${place.profile}|${place.tab}`;

/** Sets what says when pictures mustn't be taken. */
export function pauseWhile(test) {
  busy = test;
}

/**
 * Keeps a picture of `place`, which is what's shown now, about to be left.
 * Resolves once it's taken (or isn't), so it's taken before anything moves.
 * Loading it holds the page up for a few frames, so with `later` that waits
 * for `loadKept()`, to happen when the page is held up anyway.
 */
export async function keep(place, { later = false } = {}) {
  // a dialog over the place would show in it
  if (!can || busy() || document.querySelector("dialog[open]")) return;
  const name = `s${++count}`;
  const taking = core.invoke("snapshot_keep", { name }).catch(() => null);
  const taken = await Promise.race([taking, wait(KEEP_WAIT)]);
  if (taken === false) can = false;
  if (!taken) {
    // too late: by the time it's taken, it may show the next place
    taking.then((late) => late && drop([name]));
    return;
  }
  const img = new Image();
  img.alt = "";
  img.draggable = false;
  img.decoding = "async";
  const shot = {
    name,
    img,
    ready: false,
    at: Date.now(),
    size: size(),
    width: innerWidth,
    scroll: scrolled(),
  };
  const k = key(place);
  const old = shots.get(k);
  if (old) forget(k, old);
  shots.set(k, shot);
  for (const [k2, s] of shots) {
    if (shots.size <= MAX) break;
    forget(k2, s);
  }
  shot.load = () => {
    shot.load = null;
    img.src = core.convertFileSrc(name, "pw-snap");
    img.decode().then(
      () => (shot.ready = true),
      () => shots.get(k) === shot && forget(k, shot),
    );
  };
  if (!later) shot.load();
}

/** Loads the pictures `keep` was told to load later. */
export function loadKept() {
  for (const shot of shots.values()) shot.load?.();
}

/** The picture of `place`, if there's one ready to show as it is. */
export function shotOf(place) {
  const shot = shots.get(key(place));
  if (!shot?.ready) return null;
  if (shot.size !== size() || Date.now() - shot.at > MAX_AGE) {
    forget(key(place), shot);
    return null;
  }
  return shot;
}

/** Scrolls what was scrolled when `shot` was taken back to where it was. */
export function scrollAsShot(shot) {
  for (const [id, top] of shot.scroll) {
    const el = document.getElementById(id);
    if (el) el.scrollTop = top;
  }
}

/** The page's scrolled parts, by id, and how far down. */
function scrolled() {
  const out = [];
  for (const root of [$("#games-screen"), $("#sidebar"), $("#main")]) {
    if (root.hidden) continue;
    for (const el of [root, ...root.querySelectorAll("[id]")]) {
      if (el.id && el.scrollTop > 0) out.push([el.id, el.scrollTop]);
    }
  }
  return out;
}

const size = () => `${innerWidth}x${innerHeight}@${devicePixelRatio}`;
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

function forget(k, shot) {
  if (shots.get(k) === shot) shots.delete(k);
  drop([shot.name]);
}

function drop(names) {
  core.invoke("snapshot_drop", { names }).catch(() => {});
}

/** Forgets every picture: they don't look like the window any more. */
export function forgetAll() {
  const names = [...shots.values()].map((s) => s.name);
  shots.clear();
  if (names.length) drop(names);
}

addEventListener("resize", forgetAll);
const { listen } = window.__TAURI__.event;
listen("patchwork://themes-changed", forgetAll);
listen("patchwork://system-dark", forgetAll);
