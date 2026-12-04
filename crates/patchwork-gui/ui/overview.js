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
// The cards draw at once from the overview's ProfileInfo, and fill in what
// profile_cards in main.rs reads (pictures, deploy state, problems) when it
// comes; what it last said for each profile is kept, so they don't flicker
// when drawn again.

import { activity, gameInfo, invoke, profilesOf, state } from "./state.js";
import { $, ago, h } from "./dom.js";
import { openProfileMenu, switchProfile } from "./profile.js";
import { tabCounts } from "./kinds.js";
import { go } from "./nav.js";
import { gameArt, showGames } from "./games.js";
import { profileStarter } from "./profilestart.js";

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
// the sidebar's, which is hidden meanwhile
$("#overview-settings").addEventListener("click", () => $("#game-settings").click());

/** "Played 3 days ago", from Unix seconds, or that it hasn't been. */
const playedText = (at) => (at ? `Played ${ago(new Date(at * 1000).toISOString())}` : "Not played from patchwork yet");

/** Opens profile `p`, then starts it as Play in its header would. */
async function playProfile(p) {
  await switchProfile(p.id);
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
  const n = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
  if (d.errors) return ["error", n(d.errors, "problem"), "Open the profile to see what's wrong"];
  const warn = d.warnings ? ` · ${n(d.warnings, "warning")}` : "";
  if (d.deployStatus === "deployed" && !d.hasChanges) return ["ready", `Ready to play${warn}`, "Deployed as it is now"];
  if (d.deployStatus === "deployed" || d.deployStatus === "stale")
    return ["stale", `Changed since deployed${warn}`, "Play deploys it again first"];
  return ["", `Not deployed${warn}`, "Play deploys it first"];
}

function card(p) {
  const open = () => go(() => switchProfile(p.id));
  const counts = tabCounts(p.kinds);
  const d = details.get(p.id);
  const [ready, readyText, readyTitle] = readiness(d);
  return h(
    "li",
    {
      class: "profile-card",
      "data-profile": p.id,
      oncontextmenu: (e) => openProfileMenu(e, p),
      onclick: (e) => {
        if (!e.target.closest("button")) open();
      },
    },
    h(
      "div",
      { class: "profile-card-head" },
      h("button", { type: "button", class: "profile-card-name", onclick: open, title: `Open ${p.name}` }, p.name),
      p.updates > 0 &&
        h(
          "span",
          { class: "badge", title: "Mods set to Auto with a newer version out" },
          `${p.updates} update${p.updates === 1 ? "" : "s"}`,
        ),
    ),
    p.summary && h("p", { class: "profile-card-summary" }, p.summary),
    iconStrip(d),
    h(
      "p",
      { class: "profile-card-counts muted" },
      counts.length ? counts.map(({ n, single, plural }) => `${n} ${n === 1 ? single : plural}`).join(" · ") : "No mods yet",
    ),
    h("p", { class: "profile-card-status", "data-ready": ready, title: readyTitle }, readyText),
    h(
      "div",
      { class: "profile-card-foot" },
      h("span", { class: "muted", title: p.played ? new Date(p.played * 1000).toLocaleString() : "" }, playedText(p.played)),
      h(
        "button",
        {
          type: "button",
          class: "primary",
          title: `Open ${p.name} and play it`,
          disabled: !!state.job,
          onclick: () => go(() => playProfile(p)).catch(() => {}),
        },
        "Play",
      ),
    ),
  );
}

/**
 * The card for starting a profile, kept from one render to the next for the
 * same game, so what's typed in it stays.
 */
let addCard = null;
function newProfileCard(game) {
  if (addCard?.dataset.game === game.id) return addCard;
  addCard = h(
    "li",
    { class: "profile-card add", "data-game": game.id },
    h("h3", {}, "New profile"),
    profileStarter(game.id),
    h(
      "div",
      { class: "row" },
      // the sidebar's, which are hidden meanwhile
      h("button", { type: "button", onclick: () => $("#import-profile").click() }, "Import…"),
      h(
        "button",
        {
          type: "button",
          title: "Join a profile someone shared with you, with their ticket",
          onclick: () => $("#join-profile").click(),
        },
        "Join…",
      ),
    ),
  );
  return addCard;
}

const drawCards = (game) =>
  $("#overview-cards").replaceChildren(...profilesOf(game.id).map(card), newProfileCard(game));

/** Fills the overview in for the open game, if it's showing. */
export function renderOverview() {
  if (page.hidden || !state.game) return;
  const game = gameInfo(state.game);
  $("#overview-title").textContent = game.name;
  $("#overview-art").replaceWith(gameArt(game, "overview-art"));
  const count = profilesOf(game.id).length;
  $("#overview-meta").textContent = `${count} profile${count === 1 ? "" : "s"}`;
  drawCards(game);
  const fetch = ++fetches;
  invoke("profile_cards", { game: game.id })
    .then((cards) => {
      if (fetch !== fetches || page.hidden || state.game !== game.id) return;
      for (const c of cards) details.set(c.id, c);
      drawCards(game);
    })
    .catch((e) => console.warn("couldn't read the profiles' cards:", e));
}
