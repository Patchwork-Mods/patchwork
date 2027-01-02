// The game picker, adding a game, and a game's settings.

import {
  activity,
  applyFix,
  errorText,
  gameInfo,
  invoke,
  invokeResolving,
  offerKeepInBackground,
  profilesOf,
  run,
  state,
  status,
} from "./state.js";
import { $, copyString, h, initials, pickFile, pickFolder } from "./dom.js";
import { onContext, popupMenu } from "./menu.js";
import { refresh, renderProfile, renderSidebar, switchProfile } from "./profile.js";
import { selectTab } from "./browse.js";
import { go, here, navigation, overtaken } from "./nav.js";
import { toGames } from "./slide.js";
import { defineScope, openSettingsPage } from "./settingspage.js";
import { openSettings, readSetting, settingField } from "./settings.js";
import { applyTheme, renderGameTheme } from "./theme.js";
import { renderGameAppearance, saveGameAppearance, setGameAppearance } from "./editgame.js";
import { autosave } from "./autosave.js";
import { leaveOverview, opensOnOverview, showOverview } from "./overview.js";
import { lang, t } from "./i18n.js";
import { onPref, pref, setPref } from "./prefs.js";

function showScreen(screen) {
  if (screen !== "games" && document.body.dataset.screen === "games") trimOthers();
  document.body.dataset.screen = screen;
  $("#games-screen").hidden = screen !== "games";
  $("#sidebar").hidden = screen !== "game";
  $("#main").hidden = screen !== "game";
}

/** The game page last shown, as nav.js's `here()` gave it as it was left,
 *  which the sidebar and main area still hold while the games are shown. */
let left = null;
export const lastGamePage = () => left;

export async function showGames() {
  // a game still loading hasn't been drawn (see openGame): the page left
  // is the one that still shows
  if (state.game && document.body.dataset.game === state.game) left = here();
  const n = navigation();
  state.game = null;
  state.profile = null;
  // problems are the open profile's
  activity.changed();
  // Theme first, so the menu doesn't show for a frame in the game's look.
  // It's cached after the first time, so this doesn't wait on main.rs.
  await applyTheme(null);
  if (overtaken(n)) return;
  renderGames();
  showScreen("games");
  // Updates may have been found or made since the overview was fetched,
  // so the cards' update counts are brought up to date behind the scenes;
  // only cards whose game changed are rebuilt (see cardFor).
  invoke("overview")
    .then((overview) => {
      if (document.body.dataset.screen !== "games") return;
      state.overview = overview;
      renderGames();
      keepUpToDate();
    })
    .catch(() => {});
}

/** Fetches the overview again and redraws the cards that changed, if the games are shown. */
function refreshGames() {
  return invoke("overview")
    .then((overview) => {
      state.overview = overview;
      if (document.body.dataset.screen === "games") renderGames();
    })
    .catch(() => {});
}

/**
 * The profiles a pass keeping them up to date is running for, which their
 * cards show as checking.
 */
const keeping = new Set();

/**
 * Keeps `profiles` up to date (by default every one that's set to be), a
 * pass each, as the daemon does while the app's closed: it pauses while
 * the app's open. Resolves to the passes, or null if a deploy or another
 * pass was running, so none ran.
 */
async function keepUpToDate(profiles = null) {
  const kept = profiles ?? state.overview.profiles.filter((p) => p.keep !== "off");
  if (!kept.length) return [];
  if (keeping.size) return null;
  for (const p of kept) keeping.add(p.id);
  if (document.body.dataset.screen === "games") renderGames();
  try {
    return await invoke("keep_up_to_date_now", { ids: profiles && profiles.map((p) => p.id) });
  } finally {
    keeping.clear();
    await refreshGames();
  }
}

// While the games are shown, profiles are kept up to date now and then too
// (the daemon looks every 30 minutes).
setInterval(
  () => {
    if (document.body.dataset.screen === "games" && state.overview) keepUpToDate().catch(() => {});
  },
  15 * 60 * 1000,
);

// Setting up the daemon, or turning it or its tasks on or off, changes
// whether kept profiles' cards say they're only kept up to date while the
// app's open.
window.addEventListener("pw-daemon-changed", () => refreshGames());

// Signing in (or out) can move a game between installed and not (see
// renderGames), so the picker's brought up to date.
window.addEventListener("pw-accounts-changed", () => {
  invoke("overview")
    .then((overview) => {
      state.overview = overview;
      if (document.body.dataset.screen === "games") renderGames();
    })
    .catch(() => {});
});

const gameSearch = $("#game-search");
const gameQuery = () => gameSearch.value.trim();
let renders = 0;

/**
 * How the games are ordered within each section, chosen with #game-sort
 * and remembered on this computer. Each sort is one key, most first, with
 * ties left in name order (or, while searching, best match first), so
 * there's nothing to set up for tie-breaking.
 */
const SORTS = {
  name: null,
  mods: (profiles) => modCount(profiles),
  profiles: (profiles) => profiles.length,
  updates: (profiles) => opened(profiles)?.updates ?? 0,
};

/**
 * The profile opening a game shows, out of its `profiles`: the one used
 * last, or else the first. `profile`, if given, wins.
 */
function opened(profiles, profile = null) {
  const last = profiles.length && state.overview.lastProfiles[profiles[0].game];
  return profiles.find((p) => p.id === profile) ?? profiles.find((p) => p.id === last) ?? profiles[0];
}
const gameSortSelect = $("#game-sort");
let gameSort = pref("games.sort") in SORTS ? pref("games.sort") : "name";
gameSortSelect.value = gameSort;
gameSortSelect.addEventListener("change", () => {
  setPref("games.sort", gameSortSelect.value).catch((e) => status(errorText(e), true));
});
onPref("games.sort", (sort) => {
  gameSort = sort in SORTS ? sort : "name";
  gameSortSelect.value = gameSort;
  if (state.overview) renderGames();
});

/** The mods across a game's profiles, each profile's counted. */
const modCount = (profiles) => profiles.reduce((n, p) => n + p.mods, 0);

const byName = new Intl.Collator(lang, { numeric: true, sensitivity: "base" });

/**
 * `games` in the chosen order, ties by name; while `searching`, ties keep
 * the search's order instead (the sort is stable), and sorting by name
 * leaves them best match first.
 */
function sortGames(games, profiles, searching) {
  const key = SORTS[gameSort];
  if (!key) return searching ? games : [...games].sort((a, b) => byName.compare(a.name, b.name));
  const value = new Map(games.map((g) => [g.id, key(profiles.get(g.id) ?? [])]));
  return [...games].sort(
    (a, b) => value.get(b.id) - value.get(a.id) || (searching ? 0 : byName.compare(a.name, b.name)),
  );
}

/**
 * The cards built so far, by game id, with what each was built from, so a
 * render keeps the cards of games that haven't changed instead of building
 * hundreds of them again on every Back.
 */
const cards = new Map();

/**
 * How many "Not installed" cards are drawn. Most of the picker's cards are
 * games the user doesn't have, and WebKitGTK pays for every one each time
 * the picker is shown, so they're drawn a batch at a time as the user
 * scrolls towards them (see `more`), and dropped again on leaving.
 */
const OTHERS_FIRST = 24;
const OTHERS_BATCH = 48;
let othersShown = OTHERS_FIRST;
/** The games for "Not installed", all of them, from the last render. */
let othersAll = [];
/** How many games "Not installed" has with no search, for its "N of M". */
let othersTotal = 0;
let lastQuery = "";

/**
 * Whether "Not installed" is folded away, remembered on this computer.
 * It's open while searching all the same, so a match in it isn't hidden.
 * Folded, none of its cards are drawn.
 */
let othersCollapsed = false;
try {
  othersCollapsed = localStorage.getItem("othersCollapsed") === "1";
} catch {}
$("#other-games-toggle").addEventListener("click", () => {
  othersCollapsed = !othersCollapsed;
  try {
    localStorage.setItem("othersCollapsed", othersCollapsed ? "1" : "0");
  } catch {}
  if (lastCard) fillOthers(lastCard);
});
for (const b of document.querySelectorAll(".add-game")) b.addEventListener("click", () => openGameDialog());

/**
 * Lays out the games matching the search: the favorites, then the ones
 * with an install folder set (or signed in to, see GameInfo::signed_in),
 * then the rest, with adding a game at the very end, each section in
 * #game-sort's order (see sortGames).
 */
async function renderGames() {
  const render = ++renders;
  const { games } = state.overview;
  const query = gameQuery();
  const found = query ? await findGames(games, query).catch(() => null) : games;
  if (!found || render !== renders) return;
  if (query !== lastQuery) {
    lastQuery = query;
    othersShown = OTHERS_FIRST;
  }
  const favorites = new Set(state.overview.favorites);
  const profiles = new Map();
  for (const p of state.overview.profiles) {
    if (!profiles.has(p.game)) profiles.set(p.game, []);
    profiles.get(p.game).push(p);
  }
  const shown = sortGames(found, profiles, !!query);
  const card = (g) => cardFor(g, profiles.get(g.id) ?? [], favorites.has(g.id));
  const rest = shown.filter((g) => !favorites.has(g.id));
  // a game whose folder has gone shows as not installed, but keeps its
  // settings; one patchwork sets up itself (Minecraft) counts once signed in
  const has = (g) => (g.install && !g.missing) || g.signedIn;
  const installed = rest.filter(has);
  othersAll = rest.filter((g) => !has(g));
  // how many each section has with no search, for "3 of 23" while searching
  const totals = { favorites: 0, installed: 0, others: 0 };
  for (const g of games) totals[favorites.has(g.id) ? "favorites" : has(g) ? "installed" : "others"]++;
  othersTotal = totals.others;
  fillSection($("#favorite-games"), shown.filter((g) => favorites.has(g.id)).map(card), null, undefined, totals.favorites);
  fillSection($("#installed-games"), installed.map(card), null, undefined, totals.installed);
  fillOthers(card, query);
  // forget the cards of games that have gone
  const known = new Set(games.map((g) => g.id));
  for (const id of cards.keys()) if (!known.has(id)) cards.delete(id);
  $("#games-empty").hidden = shown.length > 0 || !query;
  $("#games-empty").replaceChildren(
    t("games-no-match", { query }),
    " ",
    h("button", { type: "button", class: "link", onclick: openGameDialog }, t("games-add")),
  );
}

/** How the last render built a card, for `more` to draw further ones the same way. */
let lastCard = null;

/**
 * Fills "Not installed" with its first `othersShown` cards, then a marker
 * that draws more when scrolled near, or, once they're all drawn, adding a
 * game (not while searching: then it's only offered when nothing matches).
 */
function fillOthers(card, query = lastQuery) {
  lastCard = card;
  const folded = othersCollapsed && !query;
  const section = $("#other-games");
  const toggle = $("#other-games-toggle");
  section.classList.toggle("collapsed", folded);
  toggle.setAttribute("aria-expanded", String(!folded));
  toggle.disabled = !!query;
  toggle.title = query ? "" : t(folded ? "games-section-show" : "games-section-hide");
  const drawn = folded ? [] : othersAll.slice(0, othersShown).map(card);
  const extra =
    folded ? null : drawn.length < othersAll.length ? moreMarker : query ? null : (addCard ??= addGameCard());
  fillSection(section, drawn, extra, othersAll.length, othersTotal);
  if (extra === moreMarker) {
    // observing again reports whether it's still in reach after this batch
    moreObserver.unobserve(moreMarker);
    moreObserver.observe(moreMarker);
  }
}

let addCard = null;
const moreMarker = h("li", { class: "games-more", "aria-hidden": "true" });
const moreObserver = new IntersectionObserver(
  (entries) => {
    if (!entries.some((e) => e.isIntersecting) || !lastCard) return;
    othersShown += OTHERS_BATCH;
    fillOthers(lastCard);
  },
  { root: $("#games-screen"), rootMargin: "800px 0px" },
);

/**
 * Drops the "Not installed" cards below what the user has scrolled to, as
 * the picker is left, so showing it again doesn't pay for them.
 */
function trimOthers() {
  if (!lastCard || othersShown <= OTHERS_FIRST) return;
  const screen = $("#games-screen");
  const reach = screen.getBoundingClientRect().bottom + screen.clientHeight;
  const grid = $("#other-games .game-grid");
  let keep = 0;
  for (const li of grid.children) {
    if (li === moreMarker || li.getBoundingClientRect().top > reach) break;
    keep++;
  }
  othersShown = Math.max(OTHERS_FIRST, keep);
  fillOthers(lastCard);
}

/**
 * Puts `items` in a section's grid, leaving it alone if they're already
 * there, and its count (`count` if not all of them are drawn), hiding it
 * when it'd be empty.
 */
function fillSection(section, items, extra = null, count = items.length, total = count) {
  const grid = section.querySelector(".game-grid");
  const want = extra ? [...items, extra] : items;
  const have = grid.children;
  if (have.length !== want.length || want.some((li, i) => have[i] !== li)) grid.replaceChildren(...want);
  section.querySelector(".count").textContent = count === total ? count : t("games-count-of", { count, total });
  section.hidden = !count && !extra;
}

/** A game's card: the one already built if nothing it shows has changed. */
function cardFor(g, profiles, favorite) {
  const key = JSON.stringify([
    g,
    favorite,
    gameSort,
    opened(profiles)?.id,
    profiles.map((p) => [p.id, p.name, p.mods, p.updates, p.keep, p.keepRecord, keeping.has(p.id)]),
    !!state.overview.background,
  ]);
  const built = cards.get(g.id);
  if (built?.key === key) return built.li;
  const li = gameCard(g, profiles, favorite);
  cards.set(g.id, { key, li });
  return li;
}

/**
 * The games matching `query`, best first; see matching.rs. Only names are
 * searched.
 */
async function findGames(games, query) {
  const ids = await run("find_games", { query });
  const byId = new Map(games.map((g) => [g.id, g]));
  return ids.map((id) => byId.get(id)).filter(Boolean);
}

function gameCard(g, profiles, favorite) {
  const card = h(
    "li",
    {},
    favoriteButton(g, favorite),
    editButton(g),
    h(
      "button",
      { class: "game-card", "data-game": g.id, onclick: () => go(() => openGame(g.id)) },
      gameArt(g),
      h("span", { class: "game-name" }, g.name, g.wip ? " " : null, wipBadge(g)),
      h(
        "span",
        { class: "game-meta" },
        gameMeta(profiles),
        opened(profiles)?.keep && opened(profiles).keep !== "off" ? keepChip(profiles) : updatesBadge(profiles),
      ),
      g.missing
        ? h("span", { class: "badge", title: t("games-missing-title", { path: g.install }) }, t("games-missing"))
        : null,
    ),
  );
  onContext(card, () => gameMenu(g));
  return card;
}

/**
 * What a game whose support is a work in progress (`wip` in its
 * definition) says so with; null for the rest.
 */
export function wipBadge(g) {
  if (!g.wip) return null;
  return h("span", { class: "badge wip", title: wipTitle(g) }, t("games-wip"));
}

/** Why a game is marked WIP, for tooltips; null if it isn't. */
export function wipTitle(g) {
  if (!g.wip) return null;
  return g.wipNote ? t("games-wip-note", { note: g.wipNote }) : t("games-wip-title");
}

/**
 * The line under a game's name: what the games are sorted by, so "N mods"
 * when sorted by mods, and otherwise how many profiles it has (updates
 * have a badge of their own beside it). Empty for a game with no profiles,
 * where "0 profiles" on most of the cards would only be noise.
 */
function gameMeta(profiles) {
  if (!profiles.length) return null;
  if (gameSort === "mods") {
    const title =
      profiles.length > 1
        ? profiles.map((p) => t("games-profile-mods", { profile: p.name, count: p.mods })).join("\n")
        : null;
    return h("span", { class: "muted", title }, t("games-mods", { count: modCount(profiles) }));
  }
  return h("span", { class: "muted" }, t("games-profiles", { count: profiles.length }));
}

/**
 * "N updates" in the profile opening the game shows, counted as its Update
 * button counts them, from the versions already fetched; nothing when
 * there are none. Other profiles' updates aren't counted, so updating the
 * one that's played clears it (the game's menu can update the rest).
 */
function updatesBadge(profiles) {
  const p = opened(profiles);
  const n = p?.updates ?? 0;
  if (!n) return null;
  const has = t("games-newer-versions", { count: n });
  const title = profiles.length > 1 ? t("games-for-profile", { profile: p.name, text: has }) : has;
  return h("span", { class: "game-updates", title }, t("games-updates", { count: n }));
}

/** How a profile can be kept up to date, as the profile's menu and settings offer it. */
const KEEP_LEVELS = [
  { level: "off", label: t("keep-off"), title: t("keep-off-title") },
  { level: "deploy", label: t("keep-deploy"), title: t("keep-deploy-title") },
  { level: "update", label: t("keep-update"), title: t("keep-update-title") },
];

const when = (at) => new Date(at).toLocaleString(lang, { dateStyle: "medium", timeStyle: "short" });

/**
 * In place of the updates badge, when the profile opening the game is kept
 * up to date: how that's going, from the last pass (see keep.rs). Something
 * the user has to deal with shows in the error colour; opening the game
 * shows it in the warnings, with what fixes it.
 */
function keepChip(profiles) {
  const p = opened(profiles);
  const r = p.keepRecord;
  const o = r?.outcome;
  let text;
  let problem = false;
  const lines = [KEEP_LEVELS.find((l) => l.level === p.keep)?.title ?? ""];
  if (keeping.has(p.id)) {
    text = t("keep-chip-checking");
  } else {
    switch (o?.state) {
      case undefined:
      case "off":
        text = t("keep-chip-kept");
        lines.push(t("keep-chip-not-checked"));
        break;
      case "upToDate":
      case "deployed":
        text = t("keep-chip-up-to-date");
        break;
      case "notDeployed":
        text = t("keep-chip-not-deployed");
        lines.push(t("keep-chip-not-deployed-title"));
        break;
      case "paused":
        text = t("keep-chip-paused");
        lines.push(o.deployed ? t("keep-chip-paused-title", { profile: o.deployed }) : t("keep-chip-paused-other-title"));
        break;
      case "waitingForGame":
        text = t("keep-chip-waiting", { count: o.updated.length });
        lines.push(t("keep-chip-waiting-title"));
        break;
      case "needsYou":
        text = t("keep-chip-needs-you");
        problem = true;
        lines.push(o.blocker.title, o.blocker.detail);
        break;
      case "failed":
        text = t("keep-chip-failed");
        problem = true;
        lines.push(o.error, t("keep-chip-failed-title"));
        break;
      default:
        text = t("keep-chip-kept");
    }
  }
  // what it says otherwise is still true while the app's open, but not
  // once it's closed
  const background = state.overview.background;
  const onlyWhileOpen = background && !problem && !keeping.has(p.id);
  if (onlyWhileOpen) {
    text = t("keep-chip-only-while-open");
    lines.splice(1, 0, background.detail, t("keep-chip-only-while-open-title"));
  }
  if (r?.skipped?.length) {
    lines.push(t("keep-chip-skipped", { mods: new Intl.ListFormat(lang).format(r.skipped.map((s) => s.name)) }));
  }
  if (p.keep === "deploy" && p.updates) lines.push(t("games-newer-versions", { count: p.updates }));
  if (r?.checked) lines.push(t("keep-chip-checked", { when: when(r.checked) }));
  if (r?.lastChange) lines.push(t("keep-chip-last-change", { when: when(r.lastChange) }));
  if (profiles.length > 1) lines.unshift(p.name);
  return h(
    "span",
    {
      class: `game-keep${problem ? " problem" : onlyWhileOpen ? " warning" : ""}`,
      title: lines.filter(Boolean).join("\n"),
    },
    h("span", { class: "game-keep-icon", "aria-hidden": "true" }, problem || onlyWhileOpen ? "⚠" : "↻"),
    text,
  );
}

/**
 * Sets how profile `p` of game `g` is kept up to date, then, if it's on,
 * runs a pass for it so its card says how it's going.
 */
async function setKeep(g, p, level) {
  try {
    await run("set_keep_up_to_date", { id: p.id, level });
  } catch {
    return;
  }
  const name = profilesOf(g.id).length > 1 ? t("games-game-profile", { game: g.name, profile: p.name }) : g.name;
  if (level === "off") {
    status(t("keep-turned-off", { name }));
    await refreshGames();
    return;
  }
  await offerKeepInBackground(p.id);
  status(t("keep-keeping", { name }));
  await checkNow(g, { ...p, keep: level }, name);
}

/**
 * Turns on keeping profiles up to date in the background (for profile `p`'s
 * card, though it's for all of them), then shows the cards without the
 * warning.
 */
async function turnOnBackground(p) {
  const fix = state.overview.background.fixes[0];
  status(fix.doing);
  try {
    await applyFix(fix, p.id);
  } catch (e) {
    status(errorText(e), true);
    return;
  }
  status(t("keep-background-on"));
  await refreshGames();
}

/** Runs a pass keeping profile `p` up to date now, and says what it came to. */
async function checkNow(g, p, name = g.name) {
  let passes;
  try {
    passes = await keepUpToDate([p]);
  } catch (err) {
    status(errorText(err), true);
    return;
  }
  if (passes === null) {
    status(t("keep-busy"), true);
    return;
  }
  const pass = passes.find((x) => x.id === p.id);
  if (pass?.error) status(t("keep-error", { name, error: pass.error }), true);
  else if (pass?.outcome) status(describeOutcome(name, pass.outcome), ["needsYou", "failed"].includes(pass.outcome.state));
}

/** What a pass for `name` came to, as core's KeepOutcome::describe says it. */
function describeOutcome(name, o) {
  const outcome = {
    upToDate: "up-to-date",
    notDeployed: "not-deployed",
    paused: o.deployed ? "paused" : "paused-other",
    waitingForGame: "waiting",
    deployed: "deployed",
    needsYou: "needs-you",
    failed: "failed",
  }[o.state];
  return t("keep-outcome", {
    name,
    outcome: outcome ?? "off",
    profile: o.deployed,
    count: o.updated?.length ?? 0,
    problem: o.blocker?.title ?? o.error ?? "",
  });
}

/** What right-clicking a game on the picker offers. */
function gameMenu(g) {
  const on = state.overview.favorites.includes(g.id);
  const profiles = profilesOf(g.id);
  // the profile the card shows, which opening the game opens
  const keep = profiles.length ? opened(profiles) : null;
  return [
    { label: t("games-menu-open"), run: () => go(() => openGame(g.id)) },
    profiles.length > 1 && {
      label: t("games-menu-open-profile"),
      items: profiles.map((p) => ({ label: p.name, run: () => go(() => openGame(g.id, p.id)) })),
    },
    keep && {
      label: profiles.length > 1 ? t("games-menu-keep-profile", { profile: keep.name }) : t("games-menu-keep"),
      items: [
        ...KEEP_LEVELS.map(({ level, label, title }) => ({
          label,
          title,
          checked: keep.keep === level,
          run: () => setKeep(g, keep, level),
        })),
        "-",
        {
          label: t("games-menu-check-now"),
          title: t("games-menu-check-now-title"),
          disabled: keep.keep === "off",
          run: () => checkNow(g, keep),
        },
        keep.keep !== "off" &&
          state.overview.background && {
            label: state.overview.background.fixes[0].label,
            title: state.overview.background.detail,
            run: () => turnOnBackground(keep),
          },
      ],
    },
    profiles.length > 1 && {
      label: t("games-menu-update-all"),
      title: t("games-menu-update-all-title"),
      run: () => updateAllProfiles(g, profiles),
    },
    "-",
    { label: on ? t("games-menu-unfavorite") : t("games-menu-favorite"), run: () => setFavorite(g, !on) },
    { label: t("games-menu-settings"), run: () => openGameSettings(g.id, "general") },
    { label: t("games-menu-appearance"), run: () => openGameSettings(g.id, "appearance") },
    g.install && "-",
    g.install && {
      label: t("games-menu-open-install"),
      title: g.install,
      disabled: g.missing,
      run: () =>
        invoke("open_game_folder", { game: g.id, folder: "install" }).catch((err) => status(String(err), true)),
    },
    g.install && {
      label: t("games-menu-copy-install"),
      title: g.install,
      run: () => copyString(g.install, t("copied-path")),
    },
  ];
}

/**
 * Updates every profile of `g`'s mods that follow the latest version, one
 * profile after another, as taking everything in each one's Update dialog
 * would. Versions are checked afresh, so this finds updates the cards
 * don't know of yet. Nothing changes in the game until each is deployed.
 */
async function updateAllProfiles(g, profiles) {
  let mods = 0;
  let touched = 0;
  let failed = 0;
  // profiles with updates that wait on downloads from the browser, which
  // deploying them does (see downloads.js)
  let waiting = 0;
  try {
    for (const p of profiles) {
      status(t("games-update-all-checking", { profile: p.name }));
      const { updates, failures } = await run("preview_updates", { id: p.id, keys: null });
      failed += failures.length;
      for (const f of failures) console.warn(f);
      if (!updates.length) continue;
      status(t("games-update-all-updating", { profile: p.name }));
      const { changes, queued } = await run("update_mods", { id: p.id, keys: updates.map((u) => u.key) });
      if (queued.length) waiting++;
      if (changes.length) touched++;
      mods += changes.length;
    }
  } catch {
    // run() has shown the error; the profiles done so far stay updated
    return;
  } finally {
    refreshGames();
  }
  if (mods) status(t("games-update-all-done", { mods, profiles: touched, game: g.name, failed, waiting }));
  else if (waiting) status(t("games-update-all-waiting", { waiting, game: g.name, failed }));
  else status(t("games-update-all-none", { game: g.name, failed }), failed > 0);
}

const starPath = "M12 2.5l2.9 6 6.6.8-4.9 4.6 1.3 6.5L12 17.2l-5.9 3.2 1.3-6.5-4.9-4.6 6.6-.8z";

/** The star in a card's corner, which pins the game to the top. */
function favoriteButton(g, on) {
  const label = on ? t("games-unfavorite-label", { game: g.name }) : t("games-favorite-label", { game: g.name });
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", starPath);
  svg.append(path);
  return h(
    "button",
    {
      type: "button",
      class: "favorite",
      title: on ? t("games-unfavorite-title") : t("games-favorite-title"),
      "aria-label": label,
      "aria-pressed": String(on),
      onclick: () => setFavorite(g, !on),
    },
    svg,
  );
}

/** The pencil in a card's other corner, which opens the game's settings on Appearance. */
function editButton(g) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const d of ["M12 20h9", "M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"]) {
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return h(
    "button",
    {
      type: "button",
      class: "edit-game",
      title: t("games-edit-title"),
      "aria-label": t("games-edit-label", { game: g.name }),
      onclick: () => openGameSettings(g.id, "appearance"),
    },
    svg,
  );
}

async function setFavorite(g, favorite) {
  try {
    await invoke("set_favorite", { game: g.id, favorite });
  } catch (err) {
    status(String(err), true);
    return;
  }
  const favorites = state.overview.favorites.filter((id) => id !== g.id);
  if (favorite) favorites.push(g.id);
  state.overview.favorites = favorites;
  await renderGames();
  // The card moved sections, so keep focus on its star for the keyboard.
  document.querySelector(`.game-card[data-game="${CSS.escape(g.id)}"]`)?.parentElement
    .querySelector(".favorite")
    ?.focus();
}

/**
 * The game's picture, or its initials if it has none or it won't load;
 * `id` and `tag` for the sidebar's.
 */
export function gameArt(g, id, tag = "div") {
  const art = h(tag, { id, class: "game-art", "aria-hidden": "true" }, initials(g.name));
  if (g.image) {
    const img = h("img", {
      src: g.image,
      alt: "",
      loading: "lazy",
      decoding: "async",
      onerror: () => img.remove(),
    });
    art.append(img);
  }
  return art;
}

function addGameCard() {
  return h(
    "li",
    {},
    h(
      "button",
      { class: "game-card add", onclick: openGameDialog },
      h("div", { class: "game-art", "aria-hidden": "true" }, "+"),
      h("span", { class: "game-name" }, t("games-add")),
      h("span", { class: "muted" }, t("games-add-note")),
    ),
  );
}

/**
 * Looks for every game (see detect_games in main.rs), setting up the ones
 * found and moving the ones whose folder has gone, then shows the result.
 * `quiet` says nothing unless something changed, for when it's done on its
 * own as Patchwork opens.
 */
export async function detectGames({ quiet = false } = {}) {
  const buttons = document.querySelectorAll(".detect-games");
  for (const b of buttons) {
    b.disabled = true;
    b.classList.add("busy");
  }
  if (!quiet) status(t("games-detecting"));
  let detected;
  try {
    detected = await invoke("detect_games");
  } catch (err) {
    if (!quiet) status(String(err), true);
    else console.warn(err);
    return;
  } finally {
    for (const b of buttons) {
      b.disabled = false;
      b.classList.remove("busy");
    }
  }
  for (const [game, err] of detected.failed) console.warn(`couldn't set up ${game}: ${err}`);
  const changed = detected.added.length + detected.moved.length;
  if (changed || !quiet) {
    state.overview = await run("overview");
    // only redraw the picker; an open game's page is left as it is
    if (!state.game) await renderGames();
  }
  if (changed || !quiet) status(detectedSummary(detected));
}

function detectedSummary({ added, moved, missing, ambiguous, failed }) {
  const names = (ids) => {
    const shown = ids.slice(0, 3).map((id) => gameInfo(id)?.name ?? id);
    return ids.length > 3
      ? t("games-names-and-more", { names: shown.join(", "), count: ids.length - 3 })
      : new Intl.ListFormat(lang).format(shown);
  };
  // each its own sentence, so none has to start lower case
  const parts = [];
  if (added.length) parts.push(t("games-detected-added", { count: added.length, names: names(added) }));
  if (moved.length) parts.push(t("games-detected-moved", { count: moved.length, names: names(moved) }));
  if (ambiguous.length) {
    parts.push(t("games-detected-ambiguous", { count: ambiguous.length, names: names(ambiguous) }));
  }
  if (missing.length) parts.push(t("games-detected-missing", { count: missing.length }));
  if (failed.length) {
    parts.push(t("games-detected-failed", { count: failed.length, names: names(failed.map(([id]) => id)) }));
  }
  if (!parts.length) return t("games-detected-none");
  return parts.join(" ");
}

for (const b of document.querySelectorAll(".detect-games")) b.addEventListener("click", () => detectGames());

/** The games being laid out for what's typed in the search. */
let searched = Promise.resolve();

gameSearch.addEventListener("input", () => {
  if (state.overview) searched = renderGames();
});

gameSearch.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && gameSearch.value) {
    e.stopPropagation();
    gameSearch.value = "";
    gameSearch.dispatchEvent(new Event("input"));
  }
  // Enter opens the first game the search shows (the "games.search_enter"
  // pref), once what was typed has been searched for
  if (e.key === "Enter" && gameSearch.value.trim() && pref("games.search_enter")) {
    e.preventDefault();
    const typed = gameSearch.value;
    searched.then(() => {
      if (gameSearch.value !== typed) return;
      const first = [...document.querySelectorAll("#games-screen .game-card")].find((card) => card.offsetParent);
      first?.click();
    });
  }
});

/**
 * Shows a game's profiles, opening `profile` if given. Otherwise a game
 * whose profiles have folders of their own opens on its profile overview,
 * and any other on the profile last used for it, or else its first one.
 */
export async function openGame(id, profile = null) {
  // another step taken while this loads wins: this then shows nothing
  const n = navigation();
  state.game = id;
  state.profile = null;
  // a profile opening forgets these too, but there may not be one
  state.search = null;
  state.filters = {};
  leaveOverview();
  selectTab("mods");
  const overview = !profile && opensOnOverview(id);
  const pick = opened(profilesOf(id), profile);
  // Load before showing the screen, so the last game's mods don't flash up
  // while this one's profile is fetched.
  try {
    if (overview) showOverview();
    else if (pick) await switchProfile(pick.id);
    else renderProfile();
  } finally {
    if (!overtaken(n)) {
      await applyTheme(id);
      if (!overtaken(n)) {
        renderSidebar();
        showScreen("game");
      }
    }
  }
}

$("#back").addEventListener("click", () => toGames());

// Adding a game. Writes <config>/games/<id>.toml through create_game in
// main.rs; anything the form doesn't cover can be added to that file later.

const gameForm = $("#new-game");
/** Whether the id has been typed in, rather than filled in from the name. */
let idEdited = false;

const slug = (name) =>
  name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");

/** The sources a game can be given here, from game_sources (main.rs). */
let gameSources = [];

/**
 * Adds `source` to the sources in the Add a game form: its name, what it
 * needs to know about the game (each required) and a button to take it
 * out again.
 */
function addGameSource(source) {
  const fields = source.settings.map((setting) => {
    const field = settingField(setting, { idPrefix: `new-game-${source.id}` });
    const input = field.querySelector(`[name="${setting.key}"]`);
    input.required = true;
    if (setting.kind === "number") input.inputMode = "numeric";
    return field;
  });
  const box = h(
    "div",
    { class: "new-game-source stack", "data-source": source.id },
    h(
      "div",
      { class: "row" },
      h("strong", {}, source.name),
      h(
        "button",
        {
          type: "button",
          class: "new-game-remove-source",
          onclick: () => {
            box.remove();
            $("#new-game-add-source").focus();
            updateAddSource();
          },
        },
        t("new-game-remove-source"),
      ),
    ),
    ...(fields.length ? fields : [h("p", { class: "muted hint" }, t("new-game-source-nothing"))]),
  );
  $("#new-game-sources").append(box);
  (box.querySelector("input, select") ?? box.querySelector("button")).focus();
  updateAddSource();
}

/** The sources not in the form yet. */
function sourcesLeft() {
  const added = new Set([...$("#new-game-sources").children].map((el) => el.dataset.source));
  return gameSources.filter((s) => !added.has(s.id));
}

function updateAddSource() {
  $("#new-game-add-source").disabled = !sourcesLeft().length;
}

$("#new-game-add-source").addEventListener("click", (e) => {
  popupMenu(
    e.currentTarget,
    sourcesLeft().map((source) => ({ label: source.name, run: () => addGameSource(source) })),
  );
});

/** What the form says for each source, as create_game takes them. */
function readGameSources() {
  const sources = {};
  for (const box of $("#new-game-sources").children) {
    const source = gameSources.find((s) => s.id === box.dataset.source);
    sources[source.id] = Object.fromEntries(
      source.settings.map((setting) => [setting.key, box.querySelector(`[name="${setting.key}"]`).value]),
    );
  }
  return sources;
}

async function openGameDialog() {
  gameForm.reset();
  idEdited = false;
  $("#new-game-sources").replaceChildren();
  gameSources = await invoke("game_sources").catch(() => []);
  updateAddSource();
  $("#new-game-error").hidden = true;
  $("#new-game-rulesets").replaceChildren(
    h("span", {}, t("new-game-rulesets")),
    ...state.overview.rulesets.map((r) =>
      h(
        "label",
        { class: "row" },
        h("input", { type: "checkbox", name: "rulesets", value: r }),
        h("span", {}, r),
        r === "bepinex"
          ? h("small", { class: "muted" }, t("new-game-ruleset-bepinex"))
          : r === "recursive-melonloader"
            ? h("small", { class: "muted" }, t("new-game-ruleset-melonloader"))
            : null,
      ),
    ),
  );
  if (!state.overview.rulesets.length) {
    $("#new-game-rulesets").append(
      h("p", { class: "muted hint" }, t("new-game-no-rulesets")),
    );
  }
  $("#game-dialog").showModal();
}

gameForm.elements.name.addEventListener("input", (e) => {
  if (!idEdited) gameForm.elements.id.value = slug(e.target.value);
});
gameForm.elements.id.addEventListener("input", () => (idEdited = true));
gameForm.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#game-dialog").close();
});

gameForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const form = new FormData(gameForm);
  const game = {
    id: form.get("id"),
    name: form.get("name"),
    install: form.get("install") || null,
    sources: readGameSources(),
    rulesets: form.getAll("rulesets"),
    link: form.get("link"),
  };
  const submit = gameForm.querySelector("[type=submit]");
  const existed = !!gameInfo(game.id);
  submit.disabled = true;
  let error = null;
  try {
    await invoke("create_game", { game });
  } catch (err) {
    error = String(err);
  } finally {
    submit.disabled = false;
  }
  state.overview = await run("overview");
  // The game can be saved even if its install folder couldn't be set, so
  // carry on to it with the error showing rather than leaving the dialog up.
  if (error && (existed || !gameInfo(game.id))) {
    $("#new-game-error").textContent = error;
    $("#new-game-error").hidden = false;
    $("#new-game-error").scrollIntoView({ block: "nearest" });
    return;
  }
  $("#game-dialog").close();
  await go(() => openGame(game.id));
  status(error ?? t("new-game-added", { game: game.name }), !!error);
});

// "Browse…" next to a folder field fills in the input it names, in the same form.
document.addEventListener("click", (e) => {
  const button = e.target.closest("button[data-browse]");
  if (button) pickFolder(button.form.elements[button.dataset.browse]);
});

// Game settings. General is sent back to set_game_settings as a
// GameInstall (see patchwork-core): the folder, how files are linked, the
// deployer's settings, how it's started, and where the game's other
// folders are. Appearance is editgame.js's and theme.js's. Each change is
// saved as it's made, and can be undone (see autosave.js).

const settingsDialog = $("#settings-dialog");
const settingsForm = $("#game-settings-form");
const saving = autosave($("#settings-game"));
/** The deployer's settings as last shown. */
let deployerSettings = [];
/** The game's other roots as last shown. */
let rootSettings = [];

/** The program the game's definition starts it with, as last shown. */
let usualExe = null;
/** What can run the game as last shown, if anything can be picked. */
let runnerChoices = null;
/** The game's settings as last shown, for what the form doesn't show. */
let shownInstall = {};
/** The game the dialog is about, which needn't be the open one. */
let settingsGame = null;
/** General as last saved, as sent to set_game_settings (null for a game
 *  that isn't set up), to tell whether it's changed. */
let savedGeneral = null;
/** Whether anything's been saved since the dialog opened, so the window
 *  catches up once it's closed. */
let gameChanged = false;

/**
 * The runner's settings under names of their own, since runners can share keys
 * with each other and with the rest of the form.
 */
function runnerSetting(runner, setting) {
  return { ...setting, key: `runner-${runner.id}-${setting.key}` };
}

/** Shows the settings and any problem of the runner the form says will be used. */
function showRunner() {
  const picked = settingsForm.elements.runner.value;
  const id = picked || runnerChoices?.automatic;
  for (const group of $("#game-settings-runner-fields").children) {
    group.hidden = group.dataset.runner !== id;
  }
  const runner = runnerChoices?.runners.find((r) => r.id === id);
  $("#game-settings-runner-note").textContent = picked
    ? (runner?.unavailable ?? "")
    : runner
      ? t("game-settings-runner-automatic-note")
      : t("game-settings-runner-none");
}

function renderLaunching(settings, install) {
  const options = settings.launchOptions;
  runnerChoices = settings.runners;
  $("#game-settings-launching").hidden = !runnerChoices;
  if (!runnerChoices) return;

  const launch = settingsForm.elements.launch;
  $("#game-settings-launch").hidden = options.length < 2;
  const fallback = options.find((o) => o.id === settings.defaultLaunch);
  launch.replaceChildren(
    h(
      "option",
      { value: "" },
      fallback ? t("game-settings-launch-default-is", { launch: fallback.name }) : t("game-settings-launch-default"),
    ),
    ...options.map((o) =>
      h("option", { value: o.id, disabled: !!o.unavailable, title: o.unavailable }, o.name),
    ),
  );
  launch.value = install.launch ?? "";

  // what Play runs, which the user can swap for another program
  const exe = settingsForm.elements.exe;
  exe.defaultValue = settings.exe ?? "";
  exe.value = exe.defaultValue;
  exe.placeholder = settings.usualExe
    ? t("game-settings-found", { path: settings.usualExe })
    : t("game-settings-not-found");
  usualExe = settings.usualExe;
  $("#game-settings-exe-note").textContent =
    options.length < 2
      ? t("game-settings-exe-note")
      : t("game-settings-exe-note-others", { game: options[0].name });

  const name = (id) => runnerChoices.runners.find((r) => r.id === id)?.name ?? id;
  const automatic = runnerChoices.automatic;
  const runner = settingsForm.elements.runner;
  runner.replaceChildren(
    h(
      "option",
      { value: "" },
      automatic ? t("game-settings-runner-automatic-is", { runner: name(automatic) }) : t("game-settings-runner-automatic"),
    ),
    ...runnerChoices.runners.map((r) =>
      h(
        "option",
        { value: r.id, title: r.unavailable },
        r.unavailable ? t("game-settings-runner-unavailable", { runner: r.name }) : r.name,
      ),
    ),
  );
  runner.value = install.runner ?? "";
  $("#game-settings-play-only").hidden = !settings.canPlayOnly;
  const playOnly = settingsForm.elements.playOnly;
  playOnly.defaultChecked = !!install.play_only;
  playOnly.checked = playOnly.defaultChecked;
  $("#game-settings-dll-overrides").hidden = !settings.usesWine;
  const dlls = settingsForm.elements.dllOverrides;
  dlls.defaultValue = install.dll_overrides ?? "";
  dlls.value = dlls.defaultValue;
  $("#game-settings-dll-overrides").toggleAttribute("data-in-use", !!dlls.defaultValue);
  $("#game-settings-runner-fields").replaceChildren(
    ...runnerChoices.runners
      .filter((r) => r.settings.length)
      .map((r) =>
        h(
          "div",
          { class: "stack", "data-runner": r.id },
          ...r.settings.map((s) => settingField(runnerSetting(r, s), { idPrefix: "game-setting" })),
        ),
      ),
  );
  showRunner();
}

settingsForm.elements.runner.addEventListener("change", showRunner);

// "Browse…" next to Executable starts where the game's program is.
settingsForm.addEventListener("click", (e) => {
  const button = e.target.closest("button[data-browse-file]");
  if (!button) return;
  pickFile(settingsForm.elements[button.dataset.browseFile], {
    title: t("game-settings-exe-pick-title"),
    start: usualExe ?? settingsForm.elements.path.value,
  });
});


function rootField(root, set) {
  const id = `game-settings-root-${root.id}`;
  const name = `root-${root.id}`;
  return h(
    "div",
    { class: "field" },
    h(
      "label",
      { for: id },
      root.id,
      " ",
      h("small", { class: "muted" }, t("game-settings-root-for", { kinds: new Intl.ListFormat(lang).format(root.allow) })),
    ),
    h(
      "div",
      { class: "row" },
      h("input", {
        id,
        name,
        value: set ?? "",
        // left empty, it's wherever patchwork finds it
        placeholder: root.path ? t("game-settings-found", { path: root.path }) : t("game-settings-not-found"),
        title: root.path
          ? t("game-settings-root-found", { path: root.path, prefix: root.origin === "prefix" ? "yes" : "no" })
          : "",
        autocomplete: "off",
      }),
      h("button", { type: "button", "data-browse": name }, t("browse")),
      h(
        "button",
        { type: "button", "data-open-folder": root.id, title: t("game-settings-root-open-title", { root: root.id }) },
        t("open"),
      ),
    ),
    root.path ? null : h("small", { class: "muted" }, root.problem),
  );
}

// "Make one" next to the Wine prefix has Wine make one in patchwork's own
// folder for the game (see Patchwork::make_prefix), and uses it.
$("#game-settings-make-prefix").addEventListener("click", () => {
  const id = settingsGame;
  saving.change(
    saving.labelOf(settingsForm.elements.prefix),
    async () => {
      const before = savedGeneral;
      const fix = { type: "makePrefix", game: id, name: gameInfo(id)?.name ?? id };
      status(t("game-settings-making-prefix"));
      await invokeResolving("apply_fix", { fix });
      gameChanged = true;
      await saving.refill(() => fillGeneral(id));
      const after = savedGeneral;
      if (!before) return {};
      return { undo: () => setGeneral(id, before), redo: () => setGeneral(id, after) };
    },
    { tab: "general" },
  );
});

// "Open" next to a folder opens it as saved, wherever patchwork finds it.
settingsForm.addEventListener("click", (e) => {
  const button = e.target.closest("button[data-open-folder]");
  if (!button) return;
  invoke("open_game_folder", { game: settingsGame, folder: button.dataset.openFolder }).catch((err) =>
    status(String(err), true),
  );
});

/** Fills in General for game `id`, from what's saved. */
async function fillGeneral(id) {
  const game = gameInfo(id);
  const [settings, env] = await Promise.all([
    invoke("game_settings", { game: game.id }),
    invoke("game_env", { game: game.id }),
  ]);
  settingsGame = game.id;
  // what's saved goes in as each box's defaultValue (see autosave.js)
  settingsForm.elements.path.defaultValue = settings.install?.path ?? "";
  settingsForm.elements.path.value = settingsForm.elements.path.defaultValue;
  const link = settingsForm.elements.link;
  const defaultLabel = [...link.options].find((o) => o.value === settings.defaultLink)?.text;
  link.options[0].text = t("game-settings-link-default", { link: defaultLabel ?? settings.defaultLink });
  link.value = settings.install?.link ?? "";
  // Advanced-only, unless it's been changed (see advanced.js)
  $("#game-settings-link").toggleAttribute("data-in-use", !!settings.install?.link);
  deployerSettings = settings.deployer;
  $("#game-settings-deployer").replaceChildren(
    ...deployerSettings.map((s) => settingField(s, { idPrefix: "game-setting" })),
  );
  rootSettings = settings.roots;
  const install = settings.install ?? {};
  $("#game-settings-roots").hidden = rootSettings.length === 0;
  shownInstall = install;
  renderLaunching(settings, install);
  $("#game-settings-prefix").hidden = !settings.usesPrefix;
  settingsForm.elements.prefix.defaultValue = install.prefix ?? "";
  settingsForm.elements.prefix.value = settingsForm.elements.prefix.defaultValue;
  settingsForm.elements.prefix.placeholder = settings.prefix
    ? t("game-settings-found", { path: settings.prefix })
    : t("game-settings-not-found");
  // nothing set or found: patchwork can make one of its own
  $("#game-settings-make-prefix").hidden = !!(install.prefix || settings.prefix);
  $("#game-settings-root-list").replaceChildren(
    ...rootSettings.map((r) => rootField(r, install.roots?.[r.id])),
  );
  $("#game-settings-env").textContent = env?.summary ? t("game-settings-env", { summary: env.summary }) : "";
  $("#game-settings-env").hidden = !env?.summary;
  savedGeneral = readGeneral();
}

defineScope("game", {
  title: ({ game }) => gameInfo(game).name,
  sections: () => [
    ["general", "game-settings-tab-general"],
    ["appearance", "settings-tab-appearance"],
  ],
  load: async ({ game }) => {
    await Promise.all([fillGeneral(game), renderGameAppearance(game), renderGameTheme(game)]);
    saving.use(game);
    saving.hideError();
  },
});

/** Opens game `id`'s settings on `tab`: "general" or "appearance". */
export function openGameSettings(id, tab) {
  return openSettingsPage({ scope: "game", tab, game: id }).catch((err) => status(errorText(err), true));
}

$("#game-settings-app").addEventListener("click", () => openSettings("accounts").catch(() => {}));

/**
 * General as the form has it, as set_game_settings takes it, or null for a
 * game that isn't set up and still has no folder. Throws if the folder's
 * been emptied.
 */
function readGeneral() {
  const deployer = {};
  for (const setting of deployerSettings) {
    const value = readSetting(settingsForm, setting);
    if (value != null) deployer[setting.key] = value;
  }
  const roots = {};
  for (const root of rootSettings) {
    const value = settingsForm.elements[`root-${root.id}`].value.trim();
    if (value) roots[root.id] = value;
  }
  // what isn't shown stays as it is, like settings for a runner that's gone
  const runners = structuredClone(shownInstall.runners ?? {});
  for (const runner of runnerChoices?.runners ?? []) {
    const set = {};
    for (const setting of runner.settings) {
      const value = readSetting(settingsForm, runnerSetting(runner, setting));
      if (value != null) set[setting.key] = value;
    }
    if (Object.keys(set).length) runners[runner.id] = set;
    else delete runners[runner.id];
  }
  const path = settingsForm.elements.path.value.trim();
  // a game that isn't set up can still have its appearance changed
  if (!path && !shownInstall.path) return null;
  if (!path) throw new Error(t("game-settings-path-empty"));
  return {
    path,
    link: settingsForm.elements.link.value || null,
    deployer,
    roots,
    prefix: settingsForm.elements.prefix.value.trim() || null,
    launch: runnerChoices ? settingsForm.elements.launch.value || null : (shownInstall.launch ?? null),
    exe: runnerChoices ? settingsForm.elements.exe.value.trim() || null : (shownInstall.exe ?? null),
    runner: runnerChoices ? settingsForm.elements.runner.value || null : (shownInstall.runner ?? null),
    runners,
    dll_overrides: runnerChoices
      ? settingsForm.elements.dllOverrides.value.trim() || null
      : (shownInstall.dll_overrides ?? null),
    play_only: !$("#game-settings-play-only").hidden
      ? settingsForm.elements.playOnly.checked
      : !!shownInstall.play_only,
  };
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** Saves game `id`'s General as `settings`, for undo and redo, and shows it
 *  if the dialog's on that game. */
async function setGeneral(id, settings) {
  // moving back while mods are deployed offers to move them too
  await invokeResolving("set_game_settings", { game: id, settings });
  gameChanged = true;
  if (settingsGame === id && settingsDialog.open) await saving.refill(() => fillGeneral(id));
  await caughtUp();
}

/** Saves game `id`'s Appearance edits as `changes`, for undo and redo. */
async function setAppearance(id, changes) {
  await saving.refill(() => setGameAppearance(id, changes));
  gameChanged = true;
  // its color is in the theme
  if (state.game === id) await applyTheme(id);
  await caughtUp();
}

/** Has the window catch up with a change undone from the main window
 *  (undo.js), as closing Settings does for one made there. */
async function caughtUp() {
  if (settingsDialog.open || !gameChanged) return;
  gameChanged = false;
  await refresh();
}

// Each field saves as it's changed: General's together, as one GameInstall,
// and Appearance's together, as the game's edits. The Theme saves itself
// (see theme.js).
saving.watch(settingsForm, (field) => {
  const id = settingsGame;
  if (field.closest("#game-settings-appearance")) {
    return saving.change(
      saving.labelOf(field),
      async () => {
        const saved = await saveGameAppearance();
        if (!saved) return null;
        gameChanged = true;
        if (state.game === id) await applyTheme(id);
        return { undo: () => setAppearance(id, saved.before), redo: () => setAppearance(id, saved.after) };
      },
      { tab: "appearance" },
    );
  }
  return saving.change(
    saving.labelOf(field),
    async () => {
      const settings = readGeneral();
      const before = savedGeneral;
      if (!settings || same(settings, before)) return null;
      // a new folder (or link method) while mods are deployed offers to
      // undeploy them and deploy them again once it's saved
      const after = [];
      await invokeResolving("set_game_settings", { game: id, settings }, { after });
      savedGeneral = settings;
      gameChanged = true;
      const afterwards = after.length
        ? async () => {
            for (const followUp of after) await followUp();
          }
        : null;
      // a game just set up has nothing to go back to
      if (!before) return { afterwards };
      return { undo: () => setGeneral(id, before), redo: () => setGeneral(id, settings), afterwards };
    },
    { tab: "general" },
  );
});

// Once it's closed (and anything typed is saved), the window catches up:
// the game's name in the picker and sidebar, its folder, and so on.
settingsDialog.addEventListener("close", () =>
  saving.queue(async () => {
    if (!gameChanged) return;
    gameChanged = false;
    await refresh();
  }),
);
