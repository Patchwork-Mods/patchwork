// The profile overview: the game's home page, a card for each of its
// profiles with what it runs with, its mods' pictures, what's in it, whether
// it's ready to play, when it was last played, and Play; then a card to
// start a new one. Games whose profiles have folders of their own (heavy
// profiles, like Minecraft's; GameInfo::own_folders) open on it; for every
// game, the game's name in the sidebar opens it. See docs/design/ux.md.
//
// While it shows, no profile is open (state.profile is null), as for a game
// with no profiles, and the sidebar, #profile-header and the tabs are hidden
// (body[data-view="overview"]): the cards are the list of profiles, so the
// overview has its own way back to the games and to the game's settings.
//
// The profiles are in the order picked with Sort (name, last played, or
// the user's own, which dragging a card puts them in), as in the sidebar:
// main.rs sorts them (sort_profiles) and keeps the pick in gui.toml.
//
// What a card shows, and in what order, is the user's pick (prefs
// overview.card.parts and .size, Settings → Layout, where a card drawn here
// shows how they look); a part with nothing to show is left out either way.
//
// The cards draw at once from the overview's ProfileInfo, and fill in what
// profile_cards in main.rs reads (pictures, deploy state, problems) when it
// comes; what it last said for each profile is kept, so they don't flicker
// when drawn again.

import { activity, errorText, gameInfo, invoke, profilesOf, state, status } from "./state.js";
import { $, ago, h } from "./dom.js";
import { checkDeployed, openProfileMenu, renderSidebar, switchProfile } from "./profile.js";
import { popupMenu } from "./menu.js";
import { tabCounts } from "./kinds.js";
import { go } from "./nav.js";
import { gameArt, showGames } from "./games.js";
import { openNewProfile } from "./profilestart.js";
import { lang, t } from "./i18n.js";
import { moveTo } from "./reorder.js";
import { undoable } from "./undo.js";
import { onPref, pref, prefParts } from "./prefs.js";

const page = $("#profile-overview");

/** Where the overview is, for nav.js, in place of a tab. */
export const OVERVIEW = "overview";

/** Whether the overview is showing. */
export const overviewShown = () => !page.hidden;

/** Whether `game` opens on the overview: its profiles have folders of their own. */
export const opensOnOverview = (game) => !!gameInfo(game)?.ownFolders && profilesOf(game).length > 0;

/** Shows the open game's overview in place of its profile. */
export function showOverview() {
  state.profile = null;
  // problems are the open profile's
  activity.changed();
  page.hidden = false;
  document.body.dataset.view = OVERVIEW;
  $("#profile-header").hidden = true;
  for (const tab of document.querySelectorAll("#main > .tab")) tab.hidden = true;
  renderOverview();
}

/** Hides the overview, for a profile (or a game's lack of one) to show. */
export function leaveOverview() {
  if (page.hidden) return;
  page.hidden = true;
  delete document.body.dataset.view;
  $("#profile-header").hidden = false;
}

$("#overview-back").addEventListener("click", () => go(showGames));

/** "Played 3 days ago", from Unix seconds, or that it hasn't been. */
const playedText = (at) =>
  at ? t("overview-played", { ago: ago(new Date(at * 1000).toISOString()) }) : t("overview-not-played");

/** Opens profile `p`, then starts it as Play in its header would. */
async function playProfile(p) {
  await switchProfile(p.id);
  // somewhere else was asked for meanwhile
  if (state.profile?.id !== p.id) return;
  const play = $("#play");
  if (!$("#play-split").hidden && !play.disabled) play.click();
}

/** What profile_cards last said, by profile id. */
const details = new Map();
let fetches = 0;

/** The mods' pictures, with "+N" for the enabled mods not pictured. */
function iconStrip(d) {
  if (!d) return h("div", { class: "profile-card-icons" });
  const more = d.enabled - d.icons.length;
  return h(
    "div",
    { class: "profile-card-icons", "aria-hidden": "true" },
    ...d.icons.map((src) => h("img", { src, alt: "", loading: "lazy", onerror: (e) => e.target.remove() })),
    more > 0 && h("span", { class: "profile-card-more" }, `+${more}`),
  );
}

/**
 * Whether the profile is ready to play, as `[state, text, title]`: problems
 * first, since Play deploys what isn't deployed anyway.
 */
function readiness(d) {
  if (!d) return ["", "", ""];
  if (d.errors) return ["error", t("overview-problems", { count: d.errors }), t("overview-problems-title")];
  const warnings = { warnings: d.warnings ?? 0 };
  // an unchecked one is being checked, and most likely is
  const deployed = d.deployStatus === "deployed" || d.deployStatus === "unchecked";
  if (deployed && !d.hasChanges) {
    return ["ready", t("overview-ready", warnings), t("overview-ready-title")];
  }
  if (deployed || d.deployStatus === "stale") {
    return ["stale", t("overview-stale", warnings), t("overview-stale-title")];
  }
  // mods only while playing: Play puts them in
  if (d.playOnly && d.deployStatus === "notDeployed") {
    return ["ready", t("overview-ready", warnings), t("overview-play-only-title")];
  }
  return ["", t("overview-not-deployed", warnings), t("overview-not-deployed-title")];
}

/** Each part of a card for profile `p`, with `d` from profile_cards. */
const PARTS = {
  pictures: (p, d) => iconStrip(d),
  runs_with: (p) => p.summary && h("p", { class: "profile-card-summary" }, p.summary),
  contents: (p) => {
    const counts = tabCounts(p.kinds);
    return h(
      "p",
      { class: "profile-card-counts muted" },
      counts.length
        ? counts.map(({ n, single, plural }) => t("overview-kind-count", { count: n, single, plural })).join(" · ")
        : t("overview-no-mods"),
    );
  },
  ready: (p, d) => {
    const [ready, readyText, readyTitle] = readiness(d);
    return h("p", { class: "profile-card-status", "data-ready": ready, title: readyTitle }, readyText);
  },
  played: (p) =>
    h(
      "span",
      { class: "profile-card-played muted", title: p.played ? new Date(p.played * 1000).toLocaleString(lang) : "" },
      playedText(p.played),
    ),
  play: (p) =>
    h(
      "button",
      {
        type: "button",
        class: "profile-card-play primary",
        title: t("overview-play-title", { profile: p.name }),
        disabled: !!state.job,
        onclick: () => go(() => playProfile(p)).catch(() => {}),
      },
      t("profile-play"),
    ),
};

/** The parts that go on one row at the foot of a card, when next to each other. */
const FOOT = new Set(["played", "play"]);

/** The parts of a card for `p` that show, in order: last played and Play
 *  share a row, .profile-card-foot, when they're next to each other. */
function parts(p, d) {
  const out = [];
  let foot = null;
  for (const { part, shown } of prefParts("overview.card.parts")) {
    if (!shown) continue;
    const el = PARTS[part](p, d);
    if (!el) continue;
    if (!FOOT.has(part)) {
      foot = null;
      out.push(el);
    } else if (foot) {
      foot.append(el);
      foot = null;
    } else {
      foot = h("div", { class: "profile-card-foot" }, el);
      out.push(foot);
    }
  }
  return out;
}

/** The card for profile `p`, with `d`, what profile_cards said for it. */
function card(p, d = details.get(p.id)) {
  const open = () => go(() => switchProfile(p.id));
  return h(
    "li",
    {
      class: "profile-card",
      "data-profile": p.id,
      oncontextmenu: (e) => openProfileMenu(e, p, { card: true }),
      onclick: (e) => {
        if (!e.target.closest("button")) open();
      },
      onpointerdown: (e) => pressProfile(e, p),
    },
    h(
      "div",
      { class: "profile-card-head" },
      h("button", { type: "button", class: "profile-card-name", onclick: open, title: t("overview-open", { profile: p.name }) }, p.name),
      p.updates > 0 &&
        h(
          "span",
          { class: "badge", title: t("overview-updates-title") },
          t("overview-updates", { count: p.updates }),
        ),
    ),
    ...parts(p, d),
  );
}

/** The card for starting a profile, which opens the New profile dialog. */
const newProfileCard = (game) =>
  h(
    "li",
    { class: "profile-card add" },
    h(
      "button",
      { type: "button", class: "new-profile-card", onclick: () => openNewProfile(game.id) },
      h("span", { class: "new-profile-plus", "aria-hidden": "true" }, "+"),
      h("b", {}, t("overview-new")),
      h("small", { class: "muted" }, t("overview-new-note")),
    ),
  );

/** Draws the cards, unless one's being dragged: they're drawn once it's let go. */
const drawCards = (game) => {
  if (drag?.moving) return;
  $("#overview-cards").dataset.size = pref("overview.card.size");
  $("#overview-cards").replaceChildren(...profilesOf(game.id).map((p) => card(p)), newProfileCard(game));
};

/** What `game`'s profiles are ordered by: "name", "played" or "manual". */
const sortOf = (game) => state.overview.profileSorts?.[game] ?? "name";

const SORTS = ["name", "played", "manual"];

/** The overview fetched again, after the profiles' order changed. */
async function reordered() {
  state.overview = await invoke("overview");
  // which draws the overview again too
  if (state.game) renderSidebar();
}

/** Orders the open game's profiles by `sort`. */
async function pickSort(sort) {
  const game = state.game;
  if (!game || sort === sortOf(game)) return;
  try {
    await invoke("set_profile_sort", { game, sort });
    await reordered();
  } catch (err) {
    status(errorText(err), true);
  }
}

const sortButton = $("#overview-sort");
sortButton.title = t("overview-sort-button-title");
sortButton.addEventListener("click", () => {
  const sort = sortOf(state.game);
  popupMenu(
    sortButton,
    SORTS.map((key) => ({
      label: t(`overview-sort-${key}`),
      checked: key === sort,
      title: key === "manual" ? t("overview-sort-manual-title") : null,
      run: () => pickSort(key),
    })),
  );
});

// Dragging a card (or a profile in the sidebar, which goes up and down
// only) to another place: it follows the pointer, and once it's over
// another one it takes that one's place, the others sliding along. Let
// go, the profiles are in the user's own order from then on.

/** How far the pointer has to move before a press is a drag. */
const DRAG_FROM = 6;

/** The drag going on, from pressing a card to letting go. */
let drag = null;
/** Set once a drag ends, so the click that ends it doesn't open the card. */
let dragged = false;

/** Whether a profile's being dragged, so its list isn't drawn again meanwhile. */
export const draggingProfile = () => !!drag?.moving;

const cardsOf = (grid) => [...grid.querySelectorAll(":scope > [data-profile]")];

/** The sidebar's list, where profiles only move up and down. */
const upDown = (list) => list.id === "profiles";

/** Pressing a profile's card, or its button in the sidebar (`e.currentTarget`). */
export function pressProfile(e, p) {
  const el = e.currentTarget;
  const button = e.target.closest("button");
  if (e.button !== 0 || drag || (button && button !== el) || profilesOf(p.game).length < 2) return;
  drag = { el, p, id: e.pointerId, x0: e.clientX, y0: e.clientY, moving: false, tx: 0, ty: 0 };
}

/** Each card's place on screen without any slide it's in the middle of. */
function places(grid) {
  const at = new Map();
  for (const c of cardsOf(grid)) {
    const r = c.getBoundingClientRect();
    const m = new DOMMatrixReadOnly(getComputedStyle(c).transform);
    at.set(c, { x: r.left - m.m41, y: r.top - m.m42, w: r.width, h: r.height });
  }
  return at;
}

/** Moves the dragged card in the grid to where the pointer is, if that's
 *  over another card, and slides the rest from where they were. */
function follow(e) {
  const { el } = drag;
  const grid = el.parentElement;
  const before = places(grid);
  const vertical = upDown(grid);
  const over = cardsOf(grid).find((c) => {
    if (c === el) return false;
    const r = before.get(c);
    const across = vertical || (e.clientX >= r.x && e.clientX < r.x + r.w);
    return across && e.clientY >= r.y && e.clientY < r.y + r.h;
  });
  // the cards between slide over, by hand rather than with transitions
  // (see reorder.js), so they don't jump or flicker in WebKitGTK
  if (over) moveTo(el, over);
  // under the pointer, wherever its place is now
  const home = places(grid).get(el);
  drag.tx = vertical ? 0 : e.clientX - drag.x0 - (home.x - drag.home.x);
  drag.ty = e.clientY - drag.y0 - (home.y - drag.home.y);
  el.style.transform = `translate(${drag.tx}px, ${drag.ty}px)`;
}

document.addEventListener("pointermove", (e) => {
  if (!drag || e.pointerId !== drag.id) return;
  if (!drag.moving) {
    if (Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < DRAG_FROM) return;
    drag.moving = true;
    drag.order = cardsOf(drag.el.parentElement).map((c) => c.dataset.profile);
    drag.home = places(drag.el.parentElement).get(drag.el);
    drag.el.classList.add("dragging");
    drag.el.parentElement.classList.add("dragging");
    drag.el.setPointerCapture?.(e.pointerId);
  }
  e.preventDefault();
  follow(e);
});

function endDrag(e, cancelled = false) {
  if (!drag || e.pointerId !== drag.id) return;
  const { el, moving, order, p } = drag;
  drag = null;
  if (!moving) return;
  dragged = true;
  setTimeout(() => (dragged = false));
  const grid = el.parentElement;
  grid?.classList.remove("dragging");
  el.classList.remove("dragging");
  el.style.transform = "";
  if (!grid) return;
  const ids = cardsOf(grid).map((c) => c.dataset.profile);
  if (cancelled || ids.join("\n") === order.join("\n")) {
    if (cancelled) renderSidebar();
    return;
  }
  const game = p.game;
  const was = sortOf(game);
  invoke("set_profile_order", { game, ids })
    .then(reordered)
    .then(() => {
      undoable(t("undo-change-profile-order"), {
        // as they were: in the order they showed, sorted as they were
        undo: async () => {
          await invoke("set_profile_order", { game, ids: order });
          if (was !== "manual") await invoke("set_profile_sort", { game, sort: was });
          await reordered();
        },
        redo: async () => {
          await invoke("set_profile_order", { game, ids });
          await reordered();
        },
      });
      status(was !== "manual" ? t("overview-sorted-manual") : t("overview-reordered", { profile: p.name }));
    })
    .catch((err) => {
      status(errorText(err), true);
      renderSidebar();
    });
}

document.addEventListener("pointerup", (e) => endDrag(e));
document.addEventListener("pointercancel", (e) => endDrag(e, true));
// the click a drag ends with isn't one on the card
document.addEventListener(
  "click",
  (e) => {
    if (!dragged) return;
    dragged = false;
    e.stopPropagation();
    e.preventDefault();
  },
  true,
);
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || !drag?.moving) return;
  e.preventDefault();
  endDrag({ pointerId: drag.id }, true);
});

/** Fills the overview in for the open game, if it's showing. */
export function renderOverview() {
  if (page.hidden || !state.game) return;
  const game = gameInfo(state.game);
  $("#overview-title").textContent = game.name;
  sortButton.textContent = t("overview-sort-button", { sort: t(`overview-sort-${sortOf(game.id)}`) });
  sortButton.hidden = profilesOf(game.id).length < 2;
  $("#overview-art").replaceWith(gameArt(game, "overview-art"));
  const count = profilesOf(game.id).length;
  $("#overview-meta").textContent = t("overview-profiles", { count });
  drawCards(game);
  const fetch = ++fetches;
  invoke("profile_cards", { game: game.id })
    .then((cards) => {
      if (fetch !== fetches || page.hidden || state.game !== game.id) return;
      for (const c of cards) details.set(c.id, c);
      drawCards(game);
      // those deployed before patchwork or the registry changed, which
      // likely still are
      const unchecked = cards.filter((c) => c.deployStatus === "unchecked").map((c) => c.id);
      if (unchecked.length) {
        checkDeployed(unchecked).then((checked) => {
          if (checked?.some((c) => c.deployStatus !== "unchecked")) renderOverview();
        });
      }
    })
    .catch((e) => console.warn("couldn't read the profiles' cards:", e));
}

// picked in Settings (here or in another window)
for (const id of ["overview.card.parts", "overview.card.size"]) onPref(id, () => renderOverview());

/** A picture standing in for a mod's, for the preview. */
const samplePicture = (hue) =>
  `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28"><rect width="28" height="28" fill="hsl(${hue} 45% 55%)"/><circle cx="14" cy="14" r="6" fill="hsl(${hue} 60% 85%)"/></svg>`,
  )}`;

/** A made-up profile's card as Settings → Layout's picks have it, to try them on. */
function previewCard() {
  const p = {
    id: "",
    game: "",
    name: t("settings-card-preview-name"),
    summary: t("settings-card-preview-runs"),
    kinds: { "": 24 },
    updates: 2,
    played: Math.floor(Date.now() / 1000) - 3 * 24 * 3600,
  };
  const d = {
    icons: [210, 140, 30, 280, 0].map(samplePicture),
    enabled: 24,
    deployStatus: "deployed",
    hasChanges: false,
    warnings: 0,
    errors: 0,
  };
  return h("ul", { class: "profile-grid", "data-size": pref("overview.card.size") }, card(p, d));
}

// once Settings' fields are drawn, not as one of this module's imports,
// which would draw them in the middle of loading the modules they need
import("./prefsform.js")
  .then(({ setPreview }) => setPreview("overview.card.parts", previewCard, ["overview.card.parts", "overview.card.size"]))
  .catch((e) => console.error("card preview", e));
