// Sliding between the game picker and a game, and picking a game's profile
// by dragging up and down. The two sit side by side, the
// picker on the left, and slide past each other: under the fingers with a
// two-finger sideways swipe, under the pointer while dragging with the
// middle mouse button, and on their own for Back and Forward (Alt+←/→, the
// mouse's back and forward buttons) when those go between them.
//
// While sliding, the page not shown is shown beside the other (see
// default.css) and only the pages' transforms change. It's hidden the rest of
// the time, as keeping it ready costs everything else more than the moment
// it takes to show it when a slide starts. The game page it shows is the
// one left last, which the sidebar and main area still hold. The navigation
// itself, through nav.js, runs once the slide's done, and with it any change
// of theme, crossfaded. Reduce motion moves at once instead.

import { $, h } from "./dom.js";
import { profilesOf, state } from "./state.js";
import { switchProfile } from "./profile.js";
import { overviewShown } from "./overview.js";
import { t } from "./i18n.js";
import { back, exists, forward, go, goTo, peekBack, peekForward } from "./nav.js";
import { lastGamePage, showGames } from "./games.js";
import { needsCrossfade, swipeReversed } from "./theme.js";

const body = document.body;
const picker = $("#games-screen");
const gamePage = [$("#sidebar"), $("#main")];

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

const onPicker = () => body.dataset.screen === "games";
const reduced = () => document.documentElement.dataset.motion === "reduced";
const width = () => body.clientWidth;

/**
 * Where a slide from here can go: the game page or the picker, and how to
 * get there. Null when there's nowhere (no game's been opened yet, or
 * something's open over the page).
 */
function destination() {
  if (onPicker()) {
    const page = lastGamePage();
    if (!page || !exists(page)) return null;
    const next = peekForward();
    const same = next && !next.dialog && next.game === page.game && next.profile === page.profile;
    return { toPicker: false, navigate: same ? forward : () => goTo(page) };
  }
  if (!state.game) return null;
  const prev = peekBack();
  return { toPicker: true, navigate: prev && !prev.game ? back : () => go(showGames) };
}

/** Whether something's in the way of sliding: a dialog or page, a mod
 *  being dragged. */
const blocked = () =>
  !!document.querySelector("dialog[open]") || body.classList.contains("dragging-mod");

// The slide: `pos` is how far along the strip [picker | game] the window
// is, 0 showing the picker and the window's width the game.

/** The slide going on, if any. */
let slide = null;
/** Set while a finished slide's navigation runs. */
let busy = false;
let frameAsked = false;

function begin(dest) {
  const w = width();
  const from = onPicker() ? 0 : w;
  slide = { dest, w, from, pos: from, shown: from, samples: [] };
  body.dataset.slide = "";
  place(from);
}

/** Where the pages are drawn for `pos`, which resists going anywhere it
 *  can't: past either end, or anywhere at all with nowhere to go. */
function shownAt(pos) {
  const { dest, w, from } = slide;
  const lo = dest ? 0 : from;
  const hi = dest ? w : from;
  const give = (d) => 70 * (1 - Math.exp(-d / 200));
  if (pos < lo) return lo - give(lo - pos);
  if (pos > hi) return hi + give(pos - hi);
  return pos;
}

function place(x) {
  slide.shown = x;
  picker.style.transform = `translate3d(${-x}px, 0, 0)`;
  const game = `translate3d(${slide.w - x}px, 0, 0)`;
  for (const el of gamePage) el.style.transform = game;
}

/** Moves the slide to `pos` at the next frame. */
function moveTo(pos, at) {
  slide.pos = pos;
  slide.samples.push({ at, pos });
  while (slide.samples.length > 2 && at - slide.samples[0].at > 80) slide.samples.shift();
  if (frameAsked) return;
  frameAsked = true;
  requestAnimationFrame(() => {
    frameAsked = false;
    if (slide && !slide.settling) place(shownAt(slide.pos));
  });
}

/** How fast the slide's been going lately, px/ms toward the game. */
function speed() {
  const s = slide.samples;
  if (s.length < 2) return 0;
  const dt = s.at(-1).at - s[0].at;
  return dt > 0 ? (s.at(-1).pos - s[0].pos) / dt : 0;
}

/** Animates the pages to `x` over `ms`. */
function animate(x, ms) {
  return new Promise((done) => {
    const els = [picker, ...gamePage];
    for (const el of els) el.style.transition = `transform ${ms}ms cubic-bezier(0.2, 0.7, 0.3, 1)`;
    // the transition starts from where the pages are now
    picker.getBoundingClientRect();
    place(x);
    setTimeout(() => {
      for (const el of els) el.style.transition = "";
      done();
    }, ms + 20);
  });
}

/** Puts everything back as it is without a slide. */
function clear() {
  for (const el of [picker, ...gamePage]) el.style.transform = "";
  delete body.dataset.slide;
  slide = null;
}

/** Ends the slide, going through if it went far or fast enough. */
async function settle(velocity = speed()) {
  const s = slide;
  if (!s || s.settling) return;
  s.settling = true;
  const toward = s.from === 0 ? 1 : -1;
  const moved = (s.pos - s.from) * toward;
  const v = velocity * toward;
  const through =
    s.dest && moved > 0 && (v > FLICK ? moved > 10 : v > -FLICK && moved > s.w * COMMIT);
  const end = through ? s.w - s.from : s.from;
  const left = Math.abs(end - s.shown);
  if (reduced()) place(end);
  else await animate(end, Math.round(Math.min(280, Math.max(120, left / Math.max(Math.abs(v), 2.5)))));
  if (through) await arrive(s.dest);
  else clear();
}

/** Runs the navigation the slide went to, crossfading any change of theme,
 *  then leaves the pages where they are without the slide. */
async function arrive(dest) {
  busy = true;
  const game = dest.toPicker ? state.game : lastGamePage().game;
  const run = async () => {
    try {
      await dest.navigate();
    } finally {
      clear();
    }
  };
  try {
    if (!reduced() && document.startViewTransition && needsCrossfade(game)) {
      await document.startViewTransition(run).finished.catch(() => {});
    } else {
      await run();
    }
  } finally {
    busy = false;
  }
}

/**
 * Back or Forward from the keyboard or the mouse's buttons (nav.js): slides
 * there when it's between the picker and the game page that's ready to show.
 * Returns whether it took care of it.
 */
export function slideNav(direction) {
  if (slide || busy) return true;
  if (reduced()) return false;
  const target = direction === "back" ? peekBack() : peekForward();
  if (!target || target.dialog) return false;
  const dest = destination();
  if (!dest) return false;
  if (dest.toPicker ? target.game : !sameAsShown(target)) return false;
  const navigate = direction === "back" ? back : forward;
  begin({ ...dest, navigate });
  slide.settling = true;
  // once the page shown beside is drawn, which takes a moment
  requestAnimationFrame(() =>
    requestAnimationFrame(() => animate(slide.w - slide.from, 240).then(() => arrive(slide.dest))),
  );
  return true;
}

/** Whether `place` is the game page the sidebar and main area still hold. */
function sameAsShown(place) {
  const page = lastGamePage();
  return !!page && page.game === place.game && page.profile === place.profile;
}

// Two-finger swipes: wheel events with deltaX, each purely sideways or up
// and down. Only sideways ones are looked at, and never stopped: vertical
// scrolling is left alone.

/** Until when (event time) the wheel gesture going on is someone else's. */
let ignoreUntil = 0;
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

addEventListener(
  "wheel",
  (e) => {
    // pinch zooming, or selecting with a button held
    if (e.deltaX === 0 || e.ctrlKey || e.buttons) return;
    const dx = e.deltaMode === 0 ? e.deltaX : e.deltaX * 16;
    if (slide?.wheel === undefined && (slide || busy)) {
      ignoreUntil = e.timeStamp + FLICK_SILENCE;
      return;
    }
    if (!slide) {
      if (Math.abs(dx) < 4) return;
      const ignore = e.timeStamp < ignoreUntil || blocked() || scrollsSideways(e.target, dx);
      if (ignore) {
        ignoreUntil = e.timeStamp + FLICK_SILENCE;
        return;
      }
      begin(destination());
      slide.wheel = true;
    }
    if (slide.settling) {
      ignoreUntil = e.timeStamp + FLICK_SILENCE;
      return;
    }
    if (Math.abs(dx) < STRAY) return;
    moveTo(slide.pos + dx * WHEEL_SCALE * (swipeReversed() ? -1 : 1), e.timeStamp);
    clearTimeout(wheelTimer);
    const fast = Math.abs(speed()) > FLICK;
    wheelTimer = setTimeout(() => {
      ignoreUntil = performance.now() + FLICK_SILENCE;
      settle(fast ? speed() : 0);
    }, fast ? FLICK_SILENCE : SLOW_SILENCE);
  },
  { passive: true },
);

// Dragging with the middle mouse button: sideways between the picker and
// the game. Its press is cancelled (except in a text field, where it pastes
// as usual), so GTK's middle-click paste doesn't land in whatever has focus.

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
    if (slide || busy || blocked()) return;
    press = { x: e.clientX, y: e.clientY };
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
  const dx = e.clientX - (slide?.mouse ?? press).x;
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
    begin(destination());
    slide.mouse = start;
  }
  if (slide.settling) return;
  // natural: the pages follow the pointer
  moveTo(slide.from - dx * (swipeReversed() ? -1 : 1), e.timeStamp);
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
