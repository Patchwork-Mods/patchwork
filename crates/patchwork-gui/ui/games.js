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
import { $, copyString, h, initials, pickFolder } from "./dom.js";
import { onContext } from "./menu.js";
import { refresh, renderProfile, renderSidebar, switchProfile } from "./profile.js";
import { selectTab } from "./browse.js";
import { go } from "./nav.js";
import { openSettings, readSetting, settingField } from "./settings.js";
import { applyTheme, renderGameTheme } from "./theme.js";
import { renderGameAppearance, saveGameAppearance, setGameAppearance } from "./editgame.js";
import { autosave } from "./autosave.js";
import { leaveOverview, opensOnOverview, showOverview } from "./overview.js";
import { lang } from "./i18n.js";

function showScreen(screen) {
  if (screen !== "games" && document.body.dataset.screen === "games") trimOthers();
  document.body.dataset.screen = screen;
  $("#games-screen").hidden = screen !== "games";
  $("#sidebar").hidden = screen !== "game";
  $("#main").hidden = screen !== "game";
}

export async function showGames() {
  state.game = null;
  state.profile = null;
  // problems are the open profile's
  activity.changed();
  // Theme first, so the menu doesn't show for a frame in the game's look.
  // It's cached after the first time, so this doesn't wait on main.rs.
  await applyTheme(null);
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
let gameSort = "name";
try {
  const saved = localStorage.getItem("gameSort");
  if (saved in SORTS) gameSort = saved;
} catch {}
gameSortSelect.value = gameSort;
gameSortSelect.addEventListener("change", () => {
  gameSort = gameSortSelect.value in SORTS ? gameSortSelect.value : "name";
  try {
    localStorage.setItem("gameSort", gameSort);
  } catch {}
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
let lastQuery = "";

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
  fillSection($("#favorite-games"), shown.filter((g) => favorites.has(g.id)).map(card));
  fillSection($("#installed-games"), installed.map(card));
  fillOthers(card, query);
  // forget the cards of games that have gone
  const known = new Set(games.map((g) => g.id));
  for (const id of cards.keys()) if (!known.has(id)) cards.delete(id);
  $("#games-empty").hidden = shown.length > 0 || !query;
  $("#games-empty").replaceChildren(
    `No games match “${query}”. `,
    h("button", { type: "button", class: "link", onclick: openGameDialog }, "Add a game"),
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
  const drawn = othersAll.slice(0, othersShown).map(card);
  const extra = drawn.length < othersAll.length ? moreMarker : query ? null : (addCard ??= addGameCard());
  fillSection($("#other-games"), drawn, extra, othersAll.length);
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
function fillSection(section, items, extra = null, count = items.length) {
  const grid = section.querySelector(".game-grid");
  const want = extra ? [...items, extra] : items;
  const have = grid.children;
  if (have.length !== want.length || want.some((li, i) => have[i] !== li)) grid.replaceChildren(...want);
  section.querySelector(".count").textContent = count;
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
      h("span", { class: "game-name" }, g.name),
      h(
        "span",
        { class: "game-meta" },
        gameMeta(profiles),
        opened(profiles)?.keep && opened(profiles).keep !== "off" ? keepChip(profiles) : updatesBadge(profiles),
      ),
      g.missing ? h("span", { class: "badge", title: `Not found at ${g.install}` }, "Folder missing") : null,
      g.origin === "user"
        ? h("span", { class: "badge" }, "Added by you")
        : g.origin.endsWith("+ user")
          ? h("span", { class: "badge" }, "Customized")
          : null,
    ),
  );
  onContext(card, () => gameMenu(g));
  return card;
}

/**
 * The line under a game's name: what the games are sorted by, so "N mods"
 * when sorted by mods, and otherwise how many profiles it has (updates
 * have a badge of their own beside it).
 */
function gameMeta(profiles) {
  if (gameSort === "mods") {
    const title = profiles.length > 1 ? profiles.map((p) => `${p.name}: ${plural(p.mods, "mod")}`).join("\n") : null;
    return h("span", { class: "muted", title }, plural(modCount(profiles), "mod"));
  }
  return h("span", { class: "muted" }, plural(profiles.length, "profile"));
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
  const has = `${n} mod${n === 1 ? " has" : "s have"} a newer version`;
  const title = profiles.length > 1 ? `${p.name}: ${has}` : has;
  return h("span", { class: "game-updates", title }, `${n} update${n === 1 ? "" : "s"}`);
}

const plural = (n, what) => `${n} ${what}${n === 1 ? "" : "s"}`;

/** How a profile can be kept up to date, as the profile's menu and settings offer it. */
const KEEP_LEVELS = [
  { level: "off", label: "Off", title: "Deploy it yourself" },
  {
    level: "deploy",
    label: "Keep deployed",
    title: "Deploy it again whenever what's deployed falls behind (a sync from another computer, the game updating)",
  },
  {
    level: "update",
    label: "Update and keep deployed",
    title: "Also move its mods that follow the latest version to their newest, then deploy it",
  },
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
    text = "Checking…";
  } else {
    switch (o?.state) {
      case undefined:
      case "off":
        text = "Kept up to date";
        lines.push("Not checked yet");
        break;
      case "upToDate":
      case "deployed":
        text = "Up to date";
        break;
      case "notDeployed":
        text = "Not deployed";
        lines.push("Deploy it once and it's kept deployed from then on");
        break;
      case "paused":
        text = "Paused";
        lines.push(`Paused while ${o.deployed ?? "another profile"} is deployed`);
        break;
      case "waitingForGame":
        text = o.updated.length ? `${plural(o.updated.length, "update")} waiting` : "Waiting";
        lines.push("Deploys once the game's closed");
        break;
      case "needsYou":
        text = "Needs attention";
        problem = true;
        lines.push(o.blocker.title, o.blocker.detail);
        break;
      case "failed":
        text = "Deploy failed";
        problem = true;
        lines.push(o.error, "Deploy it again to try again");
        break;
      default:
        text = "Kept up to date";
    }
  }
  // what it says otherwise is still true while the app's open, but not
  // once it's closed
  const background = state.overview.background;
  const onlyWhileOpen = background && !problem && !keeping.has(p.id);
  if (onlyWhileOpen) {
    text = "Only while open";
    lines.splice(1, 0, background.detail, "Right-click the game to turn on background updates");
  }
  if (r?.skipped?.length) lines.push(`Couldn't update ${r.skipped.map((s) => s.name).join(", ")}`);
  if (p.keep === "deploy" && p.updates) lines.push(`${plural(p.updates, "mod")} ha${p.updates === 1 ? "s" : "ve"} a newer version`);
  if (r?.checked) lines.push(`Checked ${when(r.checked)}`);
  if (r?.lastChange) lines.push(`Last deployed by itself ${when(r.lastChange)}`);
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
  const name = profilesOf(g.id).length > 1 ? `${g.name}: ${p.name}` : g.name;
  if (level === "off") {
    status(`${name} isn't kept up to date any more`);
    await refreshGames();
    return;
  }
  await offerKeepInBackground(p.id);
  status(`Keeping ${name} up to date…`);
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
  status("Background updates are on");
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
    status("Something else is deploying; it'll be checked again shortly", true);
    return;
  }
  const pass = passes.find((x) => x.id === p.id);
  if (pass?.error) status(`Couldn't keep ${name} up to date: ${pass.error}`, true);
  else if (pass?.outcome) status(`${name} ${describeOutcome(pass.outcome)}`, ["needsYou", "failed"].includes(pass.outcome.state));
}

/** What a pass came to, after the profile's name, as core's KeepOutcome::describe says it. */
function describeOutcome(o) {
  switch (o.state) {
    case "upToDate":
      return "is up to date";
    case "notDeployed":
      return "isn't deployed; deploy it once and it's kept deployed";
    case "paused":
      return `is paused while ${o.deployed ?? "another profile"} is deployed`;
    case "waitingForGame":
      return o.updated.length
        ? `has ${plural(o.updated.length, "update")} waiting for the game to close`
        : "has changes waiting for the game to close";
    case "deployed":
      return o.updated.length ? `was deployed with ${plural(o.updated.length, "update")}` : "was deployed again";
    case "needsYou":
      return `can't be kept up to date: ${o.blocker.title}`;
    case "failed":
      return `couldn't be deployed: ${o.error}`;
    default:
      return "isn't kept up to date";
  }
}

/** What right-clicking a game on the picker offers. */
function gameMenu(g) {
  const on = state.overview.favorites.includes(g.id);
  const profiles = profilesOf(g.id);
  // the profile the card shows, which opening the game opens
  const keep = profiles.length ? opened(profiles) : null;
  return [
    { label: "Open", run: () => go(() => openGame(g.id)) },
    profiles.length > 1 && {
      label: "Open profile",
      items: profiles.map((p) => ({ label: p.name, run: () => go(() => openGame(g.id, p.id)) })),
    },
    keep && {
      label: profiles.length > 1 ? `Keep ${keep.name} up to date` : "Keep up to date",
      items: [
        ...KEEP_LEVELS.map(({ level, label, title }) => ({
          label,
          title,
          checked: keep.keep === level,
          run: () => setKeep(g, keep, level),
        })),
        "-",
        {
          label: "Check now",
          title: "Deploy it now if it's fallen behind",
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
      label: "Update all profiles",
      title: "Move every mod that follows the latest version to its newest one, in each profile",
      run: () => updateAllProfiles(g, profiles),
    },
    "-",
    { label: on ? "Unfavorite" : "Favorite", run: () => setFavorite(g, !on) },
    { label: "Game settings…", run: () => openGameSettings(g.id, "general") },
    { label: "Edit appearance…", run: () => openGameSettings(g.id, "appearance") },
    g.install && "-",
    g.install && {
      label: "Open install folder",
      title: g.install,
      disabled: g.missing,
      run: () =>
        invoke("open_game_folder", { game: g.id, folder: "install" }).catch((err) => status(String(err), true)),
    },
    g.install && { label: "Copy install folder path", title: g.install, run: () => copyString(g.install, "Copied the path") },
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
  try {
    for (const p of profiles) {
      status(`Checking ${p.name} for updates…`);
      const { updates, failures } = await run("preview_updates", { id: p.id, keys: null });
      failed += failures.length;
      for (const f of failures) console.warn(f);
      if (!updates.length) continue;
      status(`Updating ${p.name}…`);
      const changes = await run("update_mods", { id: p.id, keys: updates.map((u) => u.key) });
      if (changes.length) touched++;
      mods += changes.length;
    }
  } catch {
    // run() has shown the error; the profiles done so far stay updated
    return;
  } finally {
    refreshGames();
  }
  const couldnt = failed ? `; couldn't check ${failed} mod${failed === 1 ? "" : "s"}` : "";
  status(
    mods
      ? `Updated ${mods} mod${mods === 1 ? "" : "s"} in ${touched} profile${touched === 1 ? "" : "s"} of ${g.name}; deploy to apply${couldnt}`
      : `Everything in ${g.name} is up to date${couldnt}`,
    failed > 0 && !mods,
  );
}

const starPath = "M12 2.5l2.9 6 6.6.8-4.9 4.6 1.3 6.5L12 17.2l-5.9 3.2 1.3-6.5-4.9-4.6 6.6-.8z";

/** The star in a card's corner, which pins the game to the top. */
function favoriteButton(g, on) {
  const label = on ? `Unfavorite ${g.name}` : `Favorite ${g.name}`;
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
      title: on ? "Unfavorite" : "Favorite: show it above the rest",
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
      title: "Change its name, picture or color",
      "aria-label": `Change how ${g.name} looks`,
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
 * `id` for the sidebar's.
 */
export function gameArt(g, id) {
  const art = h("div", { id, class: "game-art", "aria-hidden": "true" }, initials(g.name));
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
      h("span", { class: "game-name" }, "Add a game"),
      h("span", { class: "muted" }, "Set up one patchwork doesn't know yet"),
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
  const button = $("#detect-games");
  button.disabled = true;
  if (!quiet) status("Looking for games…");
  let detected;
  try {
    detected = await invoke("detect_games");
  } catch (err) {
    if (!quiet) status(String(err), true);
    else console.warn(err);
    return;
  } finally {
    button.disabled = false;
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
    return ids.length > 3 ? `${shown.join(", ")} and ${ids.length - 3} more` : shown.join(", ");
  };
  const games = (n) => `${n} game${n === 1 ? "" : "s"}`;
  const parts = [];
  if (added.length) parts.push(`Found ${games(added.length)}: ${names(added)}`);
  if (moved.length) parts.push(`found ${names(moved)} in a new folder`);
  if (ambiguous.length) parts.push(`${names(ambiguous)} found in more than one place; open it to pick`);
  if (missing.length) parts.push(`couldn't find ${games(missing.length)} where they were set up`);
  if (failed.length) parts.push(`couldn't set up ${names(failed.map(([id]) => id))}`);
  if (!parts.length) return "No new games found";
  const text = parts.join("; ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

$("#detect-games").addEventListener("click", () => detectGames());

gameSearch.addEventListener("input", () => {
  if (state.overview) renderGames();
});

gameSearch.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && gameSearch.value) {
    e.stopPropagation();
    gameSearch.value = "";
    gameSearch.dispatchEvent(new Event("input"));
  }
});

/**
 * Shows a game's profiles, opening `profile` if given. Otherwise a game
 * whose profiles have folders of their own opens on its profile overview,
 * and any other on the profile last used for it, or else its first one.
 */
export async function openGame(id, profile = null) {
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
    await applyTheme(id);
    renderSidebar();
    showScreen("game");
  }
}

$("#back").addEventListener("click", () => go(showGames));

// Adding a game. Writes <config>/games/<id>.toml through create_game in
// main.rs; anything the form doesn't cover can be added to that file later.

const gameForm = $("#new-game");
/** Whether the id has been typed in, rather than filled in from the name. */
let idEdited = false;

const slug = (name) =>
  name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");

function openGameDialog() {
  gameForm.reset();
  idEdited = false;
  $("#new-game-error").hidden = true;
  $("#new-game-rulesets").replaceChildren(
    h("span", {}, "Install rules"),
    ...state.overview.rulesets.map((r) =>
      h(
        "label",
        { class: "row" },
        h("input", { type: "checkbox", name: "rulesets", value: r }),
        h("span", {}, r),
        r === "bepinex"
          ? h("small", { class: "muted" }, "most Thunderstore games")
          : r === "recursive-melonloader"
            ? h("small", { class: "muted" }, "Thunderstore games on MelonLoader 0.7+")
            : null,
      ),
    ),
  );
  if (!state.overview.rulesets.length) {
    $("#new-game-rulesets").append(
      h("p", { class: "muted hint" }, "No shared rules are installed; files go in as they are."),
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
    thunderstore: form.get("thunderstore") || null,
    nexus: form.get("nexus") || null,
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
  status(error ?? `Added ${game.name}`, !!error);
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

const settingsDialog = $("#game-settings-dialog");
const settingsForm = $("#game-settings-form");
const saving = autosave(settingsDialog);
/** The deployer's settings as last shown. */
let deployerSettings = [];
/** The game's other roots as last shown. */
let rootSettings = [];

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
      ? "Patchwork uses the first runner that can start the game."
      : "Nothing can start the game right now.";
}

function renderLaunching(settings, install) {
  const options = settings.launchOptions;
  runnerChoices = settings.runners;
  $("#game-settings-launching").hidden = !runnerChoices;
  if (!runnerChoices) return;

  const launch = settingsForm.elements.launch;
  $("#game-settings-launch").hidden = options.length < 2;
  launch.replaceChildren(
    h("option", { value: "" }, "The game's default"),
    ...options.map((o) =>
      h("option", { value: o.id, disabled: !!o.unavailable, title: o.unavailable }, o.name),
    ),
  );
  launch.value = install.launch ?? "";

  const name = (id) => runnerChoices.runners.find((r) => r.id === id)?.name ?? id;
  const automatic = runnerChoices.automatic;
  const runner = settingsForm.elements.runner;
  runner.replaceChildren(
    h("option", { value: "" }, automatic ? `Automatic (${name(automatic)})` : "Automatic"),
    ...runnerChoices.runners.map((r) =>
      h("option", { value: r.id, title: r.unavailable }, r.unavailable ? `${r.name} (unavailable)` : r.name),
    ),
  );
  runner.value = install.runner ?? "";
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

const rootOrigins = { set: "", definition: "", prefix: " in the Wine prefix" };

function rootField(root, set) {
  const id = `game-settings-root-${root.id}`;
  const name = `root-${root.id}`;
  return h(
    "div",
    { class: "field" },
    h("label", { for: id }, root.id, " ", h("small", { class: "muted" }, `for ${root.allow.join(", ")}`)),
    h(
      "div",
      { class: "row" },
      h("input", {
        id,
        name,
        value: set ?? "",
        // left empty, it's wherever patchwork finds it
        placeholder: root.path ? `Found automatically: ${root.path}` : "Not found",
        title: root.path ? `Found${rootOrigins[root.origin] ?? ""}: ${root.path}` : "",
        autocomplete: "off",
      }),
      h("button", { type: "button", "data-browse": name }, "Browse…"),
      h("button", { type: "button", "data-open-folder": root.id, title: `Open the ${root.id} folder` }, "Open"),
    ),
    root.path ? null : h("small", { class: "muted" }, root.problem),
  );
}

$("#game-settings").addEventListener("click", () => openGameSettings(state.game, "general"));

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
  link.options[0].text = `Default (${defaultLabel ?? settings.defaultLink})`;
  link.value = settings.install?.link ?? "";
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
  settingsForm.elements.prefix.placeholder = settings.prefix ? `Found automatically: ${settings.prefix}` : "Not found";
  $("#game-settings-root-list").replaceChildren(
    ...rootSettings.map((r) => rootField(r, install.roots?.[r.id])),
  );
  $("#game-settings-title").textContent = `${game.name} settings`;
  $("#game-settings-env").textContent = env?.summary ? `Installed: ${env.summary}` : "";
  $("#game-settings-env").hidden = !env?.summary;
  savedGeneral = readGeneral();
}

/** Opens game `id`'s settings on `tab`: "general" or "appearance". */
async function openGameSettings(id, tab) {
  try {
    await Promise.all([fillGeneral(id), renderGameAppearance(id), renderGameTheme(id)]);
  } catch (err) {
    status(String(err), true);
    return;
  }
  gameChanged = false;
  saving.open({ key: id, tab });
}

$("#game-settings-app").addEventListener("click", () => {
  settingsDialog.close();
  openSettings("accounts").catch(() => {});
});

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
  if (!path) throw new Error("The install folder can't be empty.");
  return {
    path,
    link: settingsForm.elements.link.value || null,
    deployer,
    roots,
    prefix: settingsForm.elements.prefix.value.trim() || null,
    launch: runnerChoices ? settingsForm.elements.launch.value || null : (shownInstall.launch ?? null),
    runner: runnerChoices ? settingsForm.elements.runner.value || null : (shownInstall.runner ?? null),
    runners,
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
}

/** Saves game `id`'s Appearance edits as `changes`, for undo and redo. */
async function setAppearance(id, changes) {
  await saving.refill(() => setGameAppearance(id, changes));
  gameChanged = true;
  // its color is in the theme
  if (state.game === id) await applyTheme(id);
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
