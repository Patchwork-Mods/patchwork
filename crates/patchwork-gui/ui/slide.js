// Back and Forward, sliding: every step nav.js takes slides into place,
// whether it's asked for with a button (Alt+←/→, the mouse's back and
// forward buttons) or a sideways swipe, which moves it along under the
// fingers and goes through once it's gone far or fast enough. The swipe
// that shows what's to the left is Back. How each step slides:
//
//   - Back over a dialog or page slides that off, showing what's under it.
//   - Between the game picker and the game page left last, which the
//     sidebar and main area still hold, the two slide past each other, if
//     there's no picture of where it's going (below), which shows it in its
//     own theme and doesn't hold the slide up as it starts.
//     While sliding, the page not shown is shown beside the other (see
//     default.css) and only the pages' transforms change. It's hidden the
//     rest of the time, as keeping it ready costs everything else more
//     than the moment it takes to show it when a slide starts.
//   - Forward to a dialog or page Back closed slides it back in: closed, it
//     still holds what it showed, so it's shown as it was (but can't be
//     used) until it's in place, and only then opened again. A page fills
//     itself in afresh behind what's already showing; a dialog may show
//     "Loading…" first, so a copy of what it held covers it until it's
//     filled in, then fades away.
//   - Anywhere there's a picture of, as it was left (snap.js), that slides
//     in, over what's shown and all but the status bar. Back instead lays
//     it there still, under a picture of what's shown, which slides off to
//     the right (a picture, so the page itself doesn't move, which would
//     hold the slide up as it starts). Once it's in place the step is
//     taken under it, and it fades away, the place drawn.
//     Another profile or tab isn't drawn anywhere else. Until then it can
//     be swiped away again like the place itself: the next picture slides
//     in over it, and the step left loading gives way (see nav.js).
//   - Without a picture (none taken yet, or the window's changed size
//     since), a swipe pulls an arrow in from the edge instead; once it's
//     let go the step is taken and slides in as a button's would, the
//     window as it was sliding out (a view transition).
//
// Also here: the All games button slides to the games, and dragging up and
// down with the middle button picks a game's profile. Reduce motion moves
// at once instead.

import { $, h } from "./dom.js";
import { profilesOf, state } from "./state.js";
import { switchProfile } from "./profile.js";
import { overviewShown } from "./overview.js";
import { t } from "./i18n.js";
import { backAction, forwardAction, go, here, navigating, navigation, overtaken, runAction } from "./nav.js";
import { keep, loadKept, pauseWhile, scrollAsShot, shotOf } from "./snap.js";
import { lastGamePage, showGames } from "./games.js";
import { needsCrossfade, swipeReversed } from "./theme.js";

const body = document.body;
const picker = $("#games-screen");
const gamePage = [$("#sidebar"), $("#main")];
const arrow = h("div", { id: "swipe-arrow", "aria-hidden": "true", hidden: "" }, h("span", {}));
/** Stands in for the backdrop of a modal dialog sliding back in, which
 *  has none until it's open. */
const backdrop = h("div", { id: "swipe-backdrop", "aria-hidden": "true", hidden: "" });
body.append(arrow, backdrop);
/** A box for the picture of a place sliding in (see snap.js), over any
 *  standing in for places still loading. */
const shotBox = () => {
  const box = h("div", { class: "swipe-shot", "aria-hidden": "true" });
  body.append(box);
  return box;
};
/** The pictures that slid in standing in for places still loading. */
const standing = new Set();

/** A swipe's touchpad movement to the page's: a full swipe across the
 *  touchpad is about 2000 px of wheel delta. */
const WHEEL_SCALE = 0.5;
/** How far (of the window's width) a slow drag has to go to go through. */
const COMMIT = 0.3;
/** How fast (px/ms on screen) a drag has to be going as it ends to be a
 *  flick, which goes through however short it was. */
const FLICK = 0.8;
/** A wheel gesture has no end event: it's over after this long without
 *  one (ms) if it ended fast, which is how a flick ends... */
const FLICK_SILENCE = 100;
/** ...and after this long otherwise, since fingers held still now and then
 *  send a stray event. */
const SLOW_SILENCE = 250;
/** Wheel events smaller than this (px) are those strays. */
const STRAY = 1.5;
/** How long a step taken with a button slides (ms). */
const STEP_MS = 240;
/** How far the arrow comes in from the edge (px). */
const ARROW_TRAVEL = 72;
/** How long a dialog opened again may take filling in, with what it held
 *  still showing, before it's shown as it is (ms). */
const FILL_WAIT = 5000;

const onPicker = () => body.dataset.screen === "games";
const reduced = () => document.documentElement.dataset.motion === "reduced";
const width = () => body.clientWidth;
const modal = (dialog) => !dialog.classList.contains("page");

/** Whether `place` is the game page the sidebar and main area still hold. */
function sameAsShown(place) {
  const page = lastGamePage();
  return !!page && page.game === place.game && page.profile === place.profile;
}

/**
 * What going `dir` ("back" or "forward") from here would do, as nav.js says,
 * and how it slides (`look`): "dialog", "peek" (a dialog or page opened
 * again), "strip" (the picker and the game page), "shot" (anywhere else
 * there's a picture of, which is `shot`), or "jump" (anywhere else). Null
 * if there's nothing to do.
 */
function plan(dir, target) {
  const action = dir === "back" ? backAction(target) : forwardAction(target);
  if (!action) return null;
  if (action.kind === "dialog") return { action, look: "dialog" };
  if (action.kind === "reopen") return { action, look: "peek" };
  if (action.kind === "place") {
    const shot = shotOf(action.place);
    if (shot) return { action, look: "shot", shot };
    const strip = onPicker() ? sameAsShown(action.place) : !action.place.game;
    if (strip) return { action, look: "strip" };
  }
  return { action, look: "jump" };
}

/** Takes the step `action` describes: a nav.js action, or `{ run }`. A
 *  step to another place takes away the pictures standing in for places
 *  still loading once it's there, as it's left them. */
async function act(action) {
  loadKept();
  const left = action.run || action.kind === "place" ? [...standing] : [];
  try {
    return await (action.run ? action.run() : runAction(action));
  } finally {
    for (const box of left) unstand(box);
  }
}

function unstand(box) {
  standing.delete(box);
  box.remove();
}

// The slide: `p` is how far along it is, from 0 (nothing's moved) to the
// window's width (the step's taken). Back moves what's shown to the right,
// Forward to the left.

/** The slide going on, if any. */
let slide = null;
/** Set while a finished slide's step runs. */
let busy = false;
let frameAsked = false;

// no pictures while things are moving, they'd be caught halfway, or while
// a place is loading, as it isn't drawn yet
pauseWhile(() => !!slide || busy || standing.size > 0 || navigating());

/** Whether `look` leaves the place shown (rather than a dialog over it). */
const leaves = (look) => look === "strip" || look === "shot" || look === "jump";

/** Starts sliding `dir`'s way, as `step` (from `plan`, or null for nowhere
 *  to go) says. */
function begin(dir, step) {
  const w = width();
  const look = step?.look;
  // Back to a picture: what's shown slides off it, as a picture too
  const reveal = look === "shot" && dir === "back";
  // what's shown may be a picture already, of a place still loading: that
  // slides off as it is
  // (one fading out, its place drawn under it, goes now instead)
  for (const box of standing) if (box.dataset.drawn !== undefined) unstand(box);
  const held = reveal ? [...standing].at(-1) : null;
  // a picture of the place being left, before anything moves, loaded once
  // the step's taken (`act`), as that holds the page up anyway; or now, to
  // slide off
  let kept = leaves(look) && !held ? keep(here(), { later: !reveal }) : Promise.resolve();
  if (reveal && !held) kept = kept.then(async (own) => (await own?.decoded, own?.ready ? own : null));
  const s = (slide = { dir, step, w, p: 0, shown: 0, samples: [], cur: [], dest: [], kept, ready: false });
  s.kept = kept.then((own) => {
    if (reveal && !held && slide === s) slideOff(s, own);
    s.ready = true;
    if (slide === s && !s.settling) draw(shownAt(s.p));
  });
  if (look === "strip") {
    body.dataset.slide = "";
    slide.cur = onPicker() ? [picker] : gamePage;
    slide.dest = onPicker() ? gamePage : [picker];
  } else if (look === "dialog") {
    slide.dialog = step.action.dialog;
    slide.dialog.dataset.sliding = "";
    slide.cur = [slide.dialog];
  } else if (look === "peek") {
    slide.page = step.action.dialog;
    slide.page.dataset.peek = "";
    slide.page.inert = true;
    slide.dest = [slide.page];
    if (modal(slide.page)) {
      lookLikeBackdrop(slide.page);
      backdrop.hidden = false;
      slide.backdrop = backdrop;
    }
  } else if (look === "shot") {
    // over what's shown, which stays put: moving it too would put it in a
    // layer of its own, drawing it all again as the slide starts
    const box = (slide.box = shotBox());
    slide.dest = [box];
    const { img, width: shotWidth } = step.shot;
    img.style.width = `${shotWidth}px`;
    box.replaceChildren(img);
    box.style.height = `${$("#statusbar").getBoundingClientRect().top}px`;
    if (held) {
      // under it
      held.before(box);
      slide.over = held;
      slide.held = true;
      slide.cur = [held];
    } else if (reveal) {
      // shown once the picture to slide off it is ready
      slide.dest = [];
      box.style.visibility = "hidden";
    }
  } else if (look === "jump") {
    arrow.dataset.side = dir;
    arrow.hidden = false;
  } else if (!document.querySelector("dialog[open]")) {
    // nowhere to go: what's shown gives a little and comes back
    slide.cur = onPicker() ? [picker] : gamePage;
  }
  draw(0);
}

/** Lays a Back "shot" slide's picture still, under `own` (the picture of
 *  what's shown), which slides off it; or, without that, slides it in. */
function slideOff(s, own) {
  s.box.style.visibility = "";
  if (!own) {
    s.dest = [s.box];
    return;
  }
  const over = (s.over = shotBox());
  own.img.style.width = `${own.width}px`;
  over.replaceChildren(own.img);
  over.style.height = s.box.style.height;
  s.cur = [over];
}

/** Where the slide is drawn for `p`, which resists going past either end,
 *  or anywhere at all with nowhere to go. */
function shownAt(p) {
  const hi = slide.step ? slide.w : 0;
  const give = (d) => 70 * (1 - Math.exp(-d / 200));
  if (p < 0) return -give(-p);
  if (p > hi) return hi + give(p - hi);
  return p;
}

function draw(x) {
  slide.shown = x;
  const s = slide.dir === "back" ? 1 : -1;
  for (const el of slide.cur) el.style.transform = `translate3d(${s * x}px, 0, 0)`;
  for (const el of slide.dest) el.style.transform = `translate3d(${s * (x - slide.w)}px, 0, 0)`;
  const d = slide.dialog;
  if (d && modal(d)) {
    const fade = Math.max(0, 1 - x / (slide.w * 0.6));
    d.style.opacity = fade;
    d.style.setProperty("--pw-slide-fade", fade);
  }
  if (slide.backdrop) slide.backdrop.style.opacity = Math.max(0, Math.min(1, x / slide.w));
  if (!arrow.hidden) {
    const k = Math.max(0, Math.min(1, x / (slide.w * COMMIT)));
    arrow.style.transform = `translate3d(${s * (k * ARROW_TRAVEL)}px, -50%, 0)`;
    arrow.style.opacity = k;
    arrow.toggleAttribute("data-ready", k >= 1);
  }
}

/** Moves the slide to `p` at the next frame. */
function moveTo(p, at) {
  slide.p = p;
  slide.samples.push({ at, p });
  while (slide.samples.length > 2 && at - slide.samples[0].at > 80) slide.samples.shift();
  if (frameAsked) return;
  frameAsked = true;
  requestAnimationFrame(() => {
    frameAsked = false;
    if (slide?.ready && !slide.settling) draw(shownAt(slide.p));
  });
}

/** How fast the slide's been going lately, px/ms toward taking the step. */
function speed() {
  const s = slide.samples;
  if (s.length < 2) return 0;
  const dt = s.at(-1).at - s[0].at;
  return dt > 0 ? (s.at(-1).p - s[0].p) / dt : 0;
}

/** How long to take over `distance` px when it was last going `v`. */
const duration = (distance, v) => Math.round(Math.min(280, Math.max(120, Math.abs(distance) / Math.max(Math.abs(v), 2.5))));

/** Animates the slide to `x` over `ms`. */
function animate(x, ms) {
  if (reduced()) {
    draw(x);
    return Promise.resolve();
  }
  return new Promise((done) => {
    const els = [...slide.cur, ...slide.dest, arrow, backdrop];
    const curve = `${ms}ms cubic-bezier(0.2, 0.7, 0.3, 1)`;
    for (const el of els) el.style.transition = `transform ${curve}, opacity ${curve}`;
    // the transition starts from where things are now
    body.getBoundingClientRect();
    draw(x);
    setTimeout(() => {
      for (const el of els) el.style.transition = "";
      done();
    }, ms + 20);
  });
}

/** Puts everything back as it is without a slide. */
function clear() {
  const s = slide;
  if (!s) return;
  for (const el of [...s.cur, ...s.dest, arrow, backdrop]) {
    el.style.transform = "";
    el.style.opacity = "";
  }
  // a picture that slid all the way in stays until the place is drawn
  if (!s.landing) s.box?.remove();
  // one standing in for a place still loading stays if the slide went back,
  // unless the place was drawn meanwhile
  if (s.over && (!s.held || s.landing || s.over.dataset.drawn !== undefined)) unstand(s.over);
  if (s.page) {
    delete s.page.dataset.peek;
    s.page.inert = false;
  }
  if (s.dialog) {
    delete s.dialog.dataset.sliding;
    s.dialog.style.removeProperty("--pw-slide-fade");
  }
  arrow.hidden = true;
  backdrop.hidden = true;
  delete body.dataset.slide;
  slide = null;
}

/** Ends a swipe, taking the step if it went far or fast enough. */
async function settle(v = speed()) {
  const s = slide;
  if (!s || s.settling) return;
  s.settling = true;
  // with what's to slide in place
  await s.kept;
  const through = !!s.step && s.p > 0 && (v > FLICK ? s.p > 10 : v > -FLICK && s.p > s.w * COMMIT);
  if (!through) {
    await animate(0, duration(s.shown, v));
    return clear();
  }
  if (s.step.look === "jump") {
    clear();
    return run(() => jump(s.step.action));
  }
  await finish(duration(s.w - s.shown, v));
}

/** Slides the rest of the way, over `ms`, and takes the step. */
async function finish(ms) {
  const s = slide;
  await animate(s.w, ms);
  if (s.step.look === "dialog") {
    act(s.step.action);
    // still open (busy, or asking first): it comes back
    if (s.dialog.open) await animate(0, 200);
    return clear();
  }
  if (s.step.look === "peek") return run(() => reopenPeeked(s));
  // more steps can be taken while it's landing
  if (s.step.look === "shot") return land(s);
  await run(() => arrive(s.step.action));
}

/** Runs `task`, ignoring more steps until it's done. */
async function run(task) {
  busy = true;
  try {
    await task();
  } finally {
    busy = false;
  }
}

/** Takes a strip slide's step, crossfading any change of theme, then
 *  leaves the pages where they are without the slide. */
async function arrive(action) {
  const game = onPicker() ? lastGamePage()?.game : state.game;
  const step = async () => {
    try {
      await act(action);
    } finally {
      clear();
    }
  };
  if (!reduced() && document.startViewTransition && needsCrossfade(game)) {
    await document.startViewTransition(step).finished.catch(() => {});
  } else {
    await step();
  }
}

/** Takes a "shot" slide's step under the picture that slid in, then fades
 *  the picture away, the place drawn under it. */
async function land(s) {
  const { box } = s;
  s.landing = true;
  // what slid out goes back, under the picture
  clear();
  const done = act(s.step.action);
  // the step just started, which a later one overtakes
  const n = navigation();
  standing.add(box);
  try {
    await done;
    if (overtaken(n)) return;
    scrollAsShot(s.step.shot);
    // drawn before the picture goes
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    // being slid off, it goes once that's over (clear)
    box.dataset.drawn = "";
    if (slide?.over === box) return;
    if (overtaken(n) || reduced()) return;
    box.style.transition = "opacity 140ms ease-out";
    box.getBoundingClientRect();
    box.style.opacity = "0";
    await wait(150);
  } finally {
    // overtaken, it goes at once: what overtook it is over it, or there
    if (slide?.over !== box) unstand(box);
  }
}

/** Takes a step that can't slide under the fingers, sliding in as it's
 *  taken: the window as it was slides out, or the dialog in. */
async function jump(action) {
  if (reduced() || !document.startViewTransition) return act(action);
  const root = document.documentElement;
  root.dataset.navSlide = action.dir;
  try {
    await document.startViewTransition(() => act(action)).finished.catch(() => {});
  } finally {
    delete root.dataset.navSlide;
  }
}

/** Opens the dialog or page `s` (a finished "peek" slide) shows again, it
 *  showing as it was until it's open, and a dialog until it's filled in. */
async function reopenPeeked(s) {
  const dialog = s.page;
  // a dialog may empty itself to "Loading…" while it loads again, so a
  // copy of it as it was covers it until it's done
  let cover = null;
  if (modal(dialog)) {
    // in place already; a transform would place the copy against it
    dialog.style.transform = "";
    cover = coverWith(dialog);
  }
  const done = Promise.resolve(act(s.step.action));
  await whenOpen(dialog, done);
  clear();
  if (!cover) return;
  if (!dialog.open) return uncover(dialog, cover);
  // more steps can be taken meanwhile
  Promise.race([done, wait(FILL_WAIT)]).then(() => uncover(dialog, cover));
}

/** Covers `dialog` with a copy of itself as it is now, which can't be used.
 *  The copy is a dialog in it, placed as a closed dialog sliding in is
 *  (default.css), which is where it opens. Ids stay, for the look, and the
 *  dialog's own come first, so they're what's found by id. */
function coverWith(dialog) {
  const cover = dialog.cloneNode(true);
  cover.removeAttribute("open");
  cover.dataset.cover = "";
  cover.dataset.peek = "";
  cover.inert = true;
  cover.setAttribute("aria-hidden", "true");
  for (const el of cover.querySelectorAll("[name], [autofocus]")) {
    // a radio button's name would join the dialog's own
    el.removeAttribute("name");
    el.removeAttribute("autofocus");
  }
  dialog.append(cover);
  // where each was scrolled to
  const from = [dialog, ...dialog.querySelectorAll("*")];
  const to = [cover, ...cover.querySelectorAll("*")];
  for (let i = 0; i < to.length; i++) {
    if (from[i].scrollTop || from[i].scrollLeft) {
      to[i].scrollTop = from[i].scrollTop;
      to[i].scrollLeft = from[i].scrollLeft;
    }
  }
  dialog.dataset.covered = "";
  // closed while it's loading: gone at once
  dialog.addEventListener("close", () => uncover(dialog, cover), { once: true });
  return cover;
}

/** Takes `cover` off `dialog`, fading it out. */
async function uncover(dialog, cover) {
  if (!cover.isConnected) return;
  delete dialog.dataset.covered;
  if (dialog.open && !reduced()) {
    cover.style.transition = "opacity 140ms ease-out";
    cover.getBoundingClientRect();
    cover.style.opacity = "0";
    await wait(150);
  }
  cover.remove();
}

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** Resolves once `dialog` opens, or `done` settles (it may not open), or
 *  after a while. */
function whenOpen(dialog, done) {
  if (dialog.open) return Promise.resolve();
  return new Promise((resolve) => {
    const watch = new MutationObserver(() => {
      if (dialog.open) end();
    });
    const end = () => {
      watch.disconnect();
      resolve();
    };
    watch.observe(dialog, { attributes: true, attributeFilter: ["open"] });
    done.then(end, end);
    setTimeout(end, 5000);
  });
}

/** Gives #swipe-backdrop the look `dialog`'s backdrop will have, themes
 *  styling that. */
function lookLikeBackdrop(dialog) {
  const own = getComputedStyle(dialog, "::backdrop");
  const none = (v) => !v || v === "none" || v === "rgba(0, 0, 0, 0)" || v === "transparent";
  backdrop.style.background = none(own.backgroundColor) && none(own.backgroundImage) ? "" : own.background || own.backgroundColor;
  const filter = own.backdropFilter || own.webkitBackdropFilter;
  backdrop.style.backdropFilter = none(filter) ? "" : filter;
  backdrop.style.webkitBackdropFilter = backdrop.style.backdropFilter;
}

/** Slides through `step` on its own, as a button does. */
function slideThrough(dir, step) {
  if (reduced()) return run(() => act(step.action));
  if (step.look === "jump") {
    // taken before run(), during which no pictures are
    const kept = keep(here(), { later: true });
    return run(async () => {
      await kept;
      await jump(step.action);
    });
  }
  begin(dir, step);
  const s = slide;
  s.settling = true;
  if (step.look === "dialog") return finish(STEP_MS - 40);
  // once the picture's taken, and the page shown beside is drawn, which
  // takes a moment
  s.kept.then(() => requestAnimationFrame(() => requestAnimationFrame(() => finish(STEP_MS))));
}

/**
 * Back or Forward (`dir`) from a button: the keyboard's or the mouse's
 * (nav.js), with the pointer or focus in `target`.
 */
export function navigate(dir, target) {
  if (slide || busy) return;
  const step = plan(dir, target);
  if (step) slideThrough(dir, step);
}

/** The All games button: to the games, as a new step, sliding as Back. */
export function toGames() {
  if (slide || busy) return;
  const action = { dir: "back", run: () => go(showGames) };
  if (!state.game) return act(action);
  const shot = shotOf({ game: null, profile: null, tab: null });
  slideThrough("back", shot ? { action, look: "shot", shot } : { action, look: "strip" });
}

// Two-finger swipes: wheel events with deltaX, each purely sideways or up
// and down. Only sideways ones are looked at, and never stopped: vertical
// scrolling is left alone. "Like scrolling" treats them as scrolling what's
// earlier into view from the left; the setting flips that.

/** Until when (event time) the wheel gesture going on is someone else's. */
let ignoreUntil = 0;
/** Which way (deltaX's sign) the gesture went that's being slid or let
 *  run out: one going the other way is a new one, a swipe straight back. */
let tailSign = 0;
/** How far a swipe straight back went while the step before it was still
 *  sliding into place, for it to start from once that's done. */
let carry = 0;
let wheelTimer = 0;

/** Whether something under the pointer scrolls sideways itself `dx`'s way. */
function scrollsSideways(target, dx) {
  for (let el = target; el && el !== body; el = el.parentElement) {
    if (el.scrollWidth <= el.clientWidth) continue;
    if (!/auto|scroll/.test(getComputedStyle(el).overflowX)) continue;
    if (dx < 0 ? el.scrollLeft > 0 : el.scrollLeft < el.scrollWidth - el.clientWidth - 1) return true;
  }
  return false;
}

/** Whether a mod's being dragged, which a slide would get in the way of. */
const dragging = () => body.classList.contains("dragging-mod");

/** Whether something's open over the page, which picking a profile waits
 *  for. */
const blocked = () => !!document.querySelector("dialog[open]") || dragging();

addEventListener(
  "wheel",
  (e) => {
    // pinch zooming, or selecting with a button held
    if (e.deltaX === 0 || e.ctrlKey || e.buttons) return;
    let dx = e.deltaMode === 0 ? e.deltaX : e.deltaX * 16;
    const back = Math.sign(dx) !== tailSign;
    if (slide?.wheel === undefined && (slide || busy)) {
      ignoreUntil = e.timeStamp + FLICK_SILENCE;
      return;
    }
    const flip = swipeReversed() ? -1 : 1;
    if (!slide) {
      if (Math.abs(dx) < 4) return;
      const ignore = (e.timeStamp < ignoreUntil && !back) || dragging() || scrollsSideways(e.target, dx);
      if (ignore) {
        ignoreUntil = e.timeStamp + FLICK_SILENCE;
        carry = 0;
        return;
      }
      if (Math.sign(carry) === Math.sign(dx)) dx += carry;
      carry = 0;
      tailSign = Math.sign(dx);
      const dir = dx * flip < 0 ? "back" : "forward";
      begin(dir, plan(dir, e.target));
      slide.wheel = true;
    }
    if (slide.settling) {
      if (back && Math.abs(dx) >= STRAY) {
        // a swipe straight back, taken up once this one's in place
        carry += dx;
        ignoreUntil = 0;
      } else if (!back) {
        ignoreUntil = e.timeStamp + FLICK_SILENCE;
      }
      return;
    }
    if (Math.abs(dx) < STRAY) return;
    tailSign = Math.sign(dx);
    const along = dx * flip * (slide.dir === "back" ? -1 : 1);
    moveTo(slide.p + along * WHEEL_SCALE, e.timeStamp);
    clearTimeout(wheelTimer);
    const fast = Math.abs(speed()) > FLICK;
    wheelTimer = setTimeout(() => {
      ignoreUntil = performance.now() + FLICK_SILENCE;
      settle(fast ? speed() : 0);
    }, fast ? FLICK_SILENCE : SLOW_SILENCE);
  },
  { passive: true },
);

// Dragging with the middle mouse button: sideways for Back and Forward,
// what's shown following the pointer. Its press is cancelled (except in a
// text field, where it pastes as usual), so GTK's middle-click paste
// doesn't land in whatever has focus.

/** The middle-button press being watched, until it's moved far enough to
 *  be a drag or let go. */
let press = null;
/** Set after a middle-drag, so the click its release makes is ignored. */
let dragged = false;

const editable = (el) => !!el?.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=false])");

addEventListener(
  "mousedown",
  (e) => {
    if (e.button !== 1 || editable(e.target)) return;
    e.preventDefault();
    dragged = false;
    if (slide || busy || dragging()) return;
    press = { x: e.clientX, y: e.clientY, target: e.target };
  },
  { capture: true },
);

addEventListener("mousemove", (e) => {
  if (!press && !slide?.mouse && !pick?.mouse) return;
  if (!(e.buttons & 4)) {
    // let go outside the window
    press = null;
    if (slide?.mouse) settle();
    if (pick?.mouse) endPick(true);
    return;
  }
  if (pick?.mouse) {
    // natural: dragging down brings the profiles above into view
    const steps = Math.round((e.clientY - pick.mouse.y) / PICK_STEP);
    return movePick(pick.from - steps * (swipeReversed() ? -1 : 1));
  }
  const flip = swipeReversed() ? -1 : 1;
  const dx = (e.clientX - (slide?.mouse ?? press).x) * flip;
  if (!slide) {
    if (Math.hypot(dx, e.clientY - press.y) < 8) return;
    const sideways = Math.abs(dx) > Math.abs(e.clientY - press.y);
    const start = press;
    press = null;
    dragged = true;
    if (!sideways) {
      if (startPick()) pick.mouse = start;
      return;
    }
    const dir = dx > 0 ? "back" : "forward";
    begin(dir, plan(dir, start.target));
    slide.mouse = start;
  }
  if (slide.settling) return;
  moveTo(slide.dir === "back" ? dx : -dx, e.timeStamp);
  window.getSelection()?.removeAllRanges();
});

addEventListener("mouseup", (e) => {
  if (e.button !== 1) return;
  press = null;
  if (pick?.mouse) endPick(true);
  if (slide?.mouse) {
    // still since the last move: no flick
    if (e.timeStamp - (slide.samples.at(-1)?.at ?? 0) > 60) slide.samples.length = 0;
    settle();
  }
});

addEventListener(
  "auxclick",
  (e) => {
    if (e.button !== 1 || !dragged) return;
    dragged = false;
    e.preventDefault();
    e.stopImmediatePropagation();
  },
  { capture: true },
);

// Profiles: dragging up or down with the middle button, or Alt+↑/↓ (let go
// of Alt to switch, like Alt+Tab), picks another of the game's profiles.
// Until then only a small preview shows where it'll land, with the sidebar
// marking it; the profile itself is opened once it's picked.

/** How far (px) to drag for each profile. */
const PICK_STEP = 48;

/** The profile being picked, if any: the profiles, where it started, which
 *  one's picked now. */
let pick = null;
const pickBox = h("div", { id: "profile-pick", role: "status", "aria-live": "polite", hidden: "" });
document.body.append(pickBox);

function startPick() {
  if (onPicker() || !state.game || overviewShown() || blocked() || slide || busy) return false;
  const profiles = profilesOf(state.game);
  const from = profiles.findIndex((p) => p.id === state.profile?.id);
  if (profiles.length < 2 || from < 0) return false;
  pick = { profiles, from, at: from };
  showPick();
  return true;
}

function movePick(at) {
  at = Math.max(0, Math.min(pick.profiles.length - 1, at));
  if (at === pick.at) return;
  pick.at = at;
  showPick();
}

function showPick() {
  const { profiles, at } = pick;
  const p = profiles[at];
  // the sidebar's button for it, as the preview's content
  const button = $(`#profiles button[data-profile="${CSS.escape(p.id)}"]`);
  for (const b of document.querySelectorAll("#profiles button[data-picking]")) delete b.dataset.picking;
  if (button) button.dataset.picking = "";
  const content = button
    ? [...button.childNodes].filter((n) => !n.classList?.contains("profile-short") && !n.classList?.contains("profile-short-version")).map((n) => n.cloneNode(true))
    : [h("span", { class: "profile-name" }, p.name)];
  pickBox.replaceChildren(
    h("span", { class: "profile-pick-arrow", "aria-hidden": "true" }, at > 0 ? "▲" : ""),
    h("span", { class: "profile-pick-profile" }, ...content),
    h("span", { class: "profile-pick-place muted" }, t("profile-pick-place", { at: at + 1, of: profiles.length })),
    h("span", { class: "profile-pick-arrow", "aria-hidden": "true" }, at < profiles.length - 1 ? "▼" : ""),
  );
  pickBox.hidden = false;
}

/** Ends picking, opening the profile picked if `open`. */
function endPick(open) {
  const p = pick;
  pick = null;
  pickBox.hidden = true;
  for (const b of document.querySelectorAll("#profiles button[data-picking]")) delete b.dataset.picking;
  if (!open || p.at === p.from) return;
  const id = p.profiles[p.at].id;
  go(() => switchProfile(id));
}

addEventListener("keydown", (e) => {
  if (pick && e.key === "Escape") {
    e.preventDefault();
    e.stopImmediatePropagation();
    return endPick(false);
  }
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const step = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
  if (!step || (!pick && editable(e.target))) return;
  if (!pick && !startPick()) return;
  e.preventDefault();
  if (!pick.mouse) movePick(pick.at + step);
}, { capture: true });

addEventListener("keyup", (e) => {
  if (pick && !pick.mouse && e.key === "Alt") endPick(true);
});

// switching windows with Alt held never sends its keyup here
addEventListener("blur", () => {
  if (pick && !pick.mouse) endPick(false);
});
