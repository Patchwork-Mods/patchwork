// A game's profiles: the sidebar, and the header and Mods tab of the open one.

import {
  activity,
  applyFix,
  errorText,
  gameInfo,
  invoke,
  invokeResolving,
  profilesOf,
  run,
  state,
  status,
  windowFixes,
} from "./state.js";
import { $, copyText, h, openExternal } from "./dom.js";
import { size } from "./locations.js";
import { showGames } from "./games.js";
import { renderMods } from "./mods.js";
import { refreshDetails } from "./details.js";
import { loadConflicts } from "./conflicts.js";
import { loadModConfigs } from "./config.js";
import { modSearch } from "./toolbar.js";
import { ADD_TAB, renderTabs } from "./browse.js";
import { clearLink } from "./addlink.js";
import { markUpdates } from "./deploy.js";
import { renderPlay } from "./play.js";
import { go, navigation, overtaken } from "./nav.js";
import { setupSummary } from "./setup.js";
import { showGameVersions } from "./gameversions.js";
import { freeName, nameProblem, openNewProfile, profileStarter } from "./profilestart.js";
import { renderNotices } from "./requirements.js";
import { gameArt, wipTitle } from "./games.js";
import { draggingProfile, leaveOverview, overviewShown, pressProfile, renderOverview, showOverview } from "./overview.js";
import { andList, t } from "./i18n.js";

/** Reloads everything, staying on whichever screen and profile is open.
 *  `options` are showProfile()'s, for the open profile. */
export async function refresh(options) {
  state.overview = await run("overview");
  for (const warning of state.overview.warnings) console.warn(warning);
  if (state.game && gameInfo(state.game)) {
    renderSidebar();
    if (state.profile) await openProfile(state.profile.id, options);
    else if (!overviewShown()) renderProfile();
  } else {
    await showGames();
  }
}

export function renderSidebar() {
  const game = gameInfo(state.game);
  const current = state.profile?.id;
  // its picture is a link to its profile overview (it can be turned off in
  // Settings → Appearance, for its name, but not while collapsed)
  const link = $("#game-link");
  Object.assign(link, {
    title: [t("sidebar-game-title", { game: game.name }), wipTitle(game)].filter(Boolean).join("\n"),
    onclick: () => go(showOverview),
  });
  link.setAttribute("aria-current", String(overviewShown()));
  $("#game-title").textContent = game.name;
  $("#game-art").replaceWith(gameArt(game, "game-art", "span"));
  showBanner(link, game);
  const ps = profilesOf(game.id);
  // profiles with folders of their own can differ a lot, so say how
  const summaries = game.ownFolders;
  // with none yet, the Mods tab has the same box, bigger
  $("#new-profile").hidden = !ps.length;
  // drawn once it's let go (see overview.js)
  if (draggingProfile()) return renderOverview();
  $("#profiles").replaceChildren(
    ...ps.map((p) =>
      h(
        "button",
        {
          "aria-current": String(p.id === current),
          "data-profile": p.id,
          onclick: () => go(() => switchProfile(p.id)),
          onpointerdown: (e) => pressProfile(e, p),
          oncontextmenu: (e) => openProfileMenu(e, p),
          title: p.name,
        },
        h("span", { class: "profile-name" }, p.name),
        summaries && p.summary && h("span", { class: "profile-summary muted" }, p.summary),
        // in the compact sidebar (see sidebar.js)
        h("span", { class: "profile-short", "aria-hidden": "true" }, shortName(p.name)),
        // under it, in the room the summary takes when it's open
        summaries &&
          p.version &&
          h(
            "span",
            { class: "profile-short-version", "aria-hidden": "true", style: `--chars: ${[...p.version].length}` },
            p.version,
          ),
        syncMark(p, state.overview.devicesLinked),
        h("span", { class: "muted" }, String(p.mods)),
      ),
    ),
  );
  if (!ps.length) {
    $("#profiles").append(h("p", { class: "muted" }, t("sidebar-no-profiles")));
  }
  renderOverview();
}

/** Line icons for syncMark(), drawn on a 24×24 grid. */
const SYNC_ICONS = {
  follow: ["M12 4v15", "M6 13l6 6 6-6"],
  people: [
    "M3 20v-1a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v1",
    "M9 12a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z",
    "M17 15a4 4 0 0 1 4 4v1",
    "M15 5.3a3.5 3.5 0 0 1 0 6.4",
  ],
  sync: ["M4 8h15", "M16 5l3 3-3 3", "M20 16H5", "M8 13l-3 3 3 3"],
  off: ["M4 8h15", "M16 5l3 3-3 3", "M20 16H5", "M8 13l-3 3 3 3", "M4 3l16 18"],
};

/**
 * The mark after profile `p` in the sidebar for how it's synced, or
 * nothing. With the user's computers linked (`linked`), every profile is
 * synced with them, so only ones that aren't are marked; profiles shared
 * with other people, and ones followed from someone, are always marked.
 */
function syncMark(p, linked) {
  const [kind, title] =
    p.sync === "follow"
      ? ["follow", t("sidebar-following")]
      : p.sync === "people"
        ? ["people", t("sidebar-shared")]
        : p.sync && !linked
          ? ["sync", t("sidebar-synced")]
          : !p.sync && linked
            ? ["off", t("sidebar-not-synced")]
            : [];
  if (!kind) return null;
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const d of SYNC_ICONS[kind]) {
    const path = document.createElementNS(ns, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return h("span", { class: "muted synced", "data-sync": kind, title }, svg);
}

export async function switchProfile(id) {
  // another step taken while this loads wins: this then shows nothing
  const n = navigation();
  modSearch.value = "";
  clearLink();
  await run("use_profile", { id });
  if (overtaken(n)) return;
  state.overview.current = id;
  const game = state.overview.profiles.find((p) => p.id === id)?.game;
  if (game) state.overview.lastProfiles[game] = id;
  const profile = await run("profile", { id });
  if (!overtaken(n)) showProfile(profile);
}

export async function openProfile(id, options) {
  showProfile(await run("profile", { id }), options);
}

/**
 * Shows a profile, as loaded or as returned by a command that changed it.
 * With `keepMods`, the mods on screen are left as they are, for a change
 * that's already showing on them. With `keepSearch`, the Add mods tab's
 * search stays, for a profile made to add one of its mods to. With
 * `force`, every mod's versions are fetched again, out of date or not (F5).
 */
export function showProfile(profile, { keepMods = false, keepSearch = false, force = false } = {}) {
  leaveOverview();
  state.profile = profile;
  // The sidebar counts come from the overview, which commands that return
  // the changed profile (like adding a mod) don't reload.
  const listed = state.overview.profiles.find((p) => p.id === profile.id);
  if (listed) listed.mods = profile.mods.length;
  if (!keepSearch) {
    state.search = null;
    state.filters = {};
  }
  renderSidebar();
  renderProfile({ keepMods });
  if (profile.deployStatus === "unchecked") checkDeploy(profile.id);
  lookForNeeded(profile);
  refreshDetails({ force });
  loadConflicts();
  loadModConfigs();
}

// When each profile's needed mods were last looked for without finding out
// anything new, so showing it again soon after (offline, say) doesn't
// search again; and those being looked for now.
const lookedFor = new Map();
const LOOK_AGAIN_MS = 5 * 60 * 1000;

/**
 * Has the mods open profile `p`'s own files say it needs (its issues'
 * addNeeded fixes) looked for on the game's sources, if any haven't been,
 * and shows it again if that found out anything: each fix then names what
 * it adds, or offers a search.
 */
async function lookForNeeded(p) {
  const unknown = p.issues.some((i) =>
    [i.fix, ...(i.otherFixes ?? [])].some((f) => f?.type === "addNeeded" && !f.found),
  );
  const last = lookedFor.get(p.id);
  if (!unknown || last === "now" || (last && Date.now() - last < LOOK_AGAIN_MS)) return;
  lookedFor.set(p.id, "now");
  let learned = false;
  try {
    learned = await invoke("look_for_needed", { id: p.id });
  } catch (e) {
    console.warn("couldn't look for the mods a profile needs:", e);
  }
  lookedFor.set(p.id, learned ? 0 : Date.now());
  if (learned && state.profile?.id === p.id) {
    await openProfile(p.id, { keepMods: true, keepSearch: true }).catch(() => {});
  }
}

// The mods each profile was last locked ahead for (as its toLockAhead
// joined), so one that couldn't be (offline, or a mod to download from the
// browser) isn't tried again each time it's drawn, only once it's changed;
// the profile being locked now; and the wait for changes to stop coming.
const lockedAhead = new Map();
let lockingAhead = null;
let lockAheadTimer = null;
const LOCK_AHEAD_AFTER_MS = 1500;

/**
 * Has profile `p` locked in the background, downloading what it's
 * missing, once changes to it have stopped coming for a moment, if it has
 * mods its game's checks haven't seen yet (`toLockAhead`, see lock_ahead in
 * main.rs), and shows it again once it has: what the checks find in their
 * files (a mod a jar needs, say) then shows straight away rather than at
 * the next deploy.
 */
function lockAhead(p) {
  clearTimeout(lockAheadTimer);
  if (!p.toLockAhead?.length) return;
  lockAheadTimer = setTimeout(async () => {
    const now = state.profile;
    if (now?.id !== p.id || state.job || lockingAhead) return;
    const wanted = now.toLockAhead.join(" ");
    if (!wanted || lockedAhead.get(now.id) === wanted) return;
    lockedAhead.set(now.id, wanted);
    lockingAhead = now.id;
    let locked = false;
    try {
      locked = await invoke("lock_ahead", { id: now.id });
    } catch (e) {
      console.warn("couldn't lock a profile ahead of deploying it:", e);
    } finally {
      lockingAhead = null;
    }
    if (state.profile?.id !== now.id) return;
    if (locked) await openProfile(now.id, { keepSearch: true }).catch(() => {});
    // a change made meanwhile gets its turn
    else lockAhead(state.profile);
  }, LOCK_AHEAD_AFTER_MS);
}

// Profiles whose deploy is being checked, so showing one again meanwhile
// doesn't check it twice.
const checking = new Set();

/**
 * Has each of profiles `ids` whose deploy is `unchecked` (patchwork or the
 * registry changed since it was deployed) checked in the background: one
 * that would deploy the same files is recorded as deployed (see
 * check_deployed in keep.rs). Resolves to each one's `{ id, deployStatus }`
 * now, leaving out any already being checked, or to null if a deploy or
 * another check is running, so it couldn't.
 */
export async function checkDeployed(ids) {
  ids = ids.filter((id) => !checking.has(id));
  if (!ids.length) return [];
  for (const id of ids) checking.add(id);
  try {
    return await invoke("check_deployed", { ids });
  } catch (e) {
    console.warn("couldn't check what's deployed:", e);
    return [];
  } finally {
    for (const id of ids) checking.delete(id);
  }
}

/**
 * Checks the open profile `id`'s unchecked deploy and shows what it comes
 * to, trying again in a while if something else was at the game's files.
 */
async function checkDeploy(id) {
  const checked = await checkDeployed([id]);
  const p = state.profile;
  if (p?.id !== id || p.deployStatus !== "unchecked") return;
  if (checked === null) {
    setTimeout(() => {
      if (state.profile === p && p.deployStatus === "unchecked") checkDeploy(id);
    }, 5000);
    return;
  }
  const found = checked.find((c) => c.id === id);
  if (!found) return;
  p.deployStatus = found.deployStatus;
  renderProfile({ keepMods: true });
}

/**
 * Enables the deploy button if there's somewhere to deploy to, and makes it
 * stand out when deploying would change anything. Undeploy, in its menu, is
 * only enabled while something's deployed. While a deploy or undeploy runs
 * (`state.job`), the button that started it is Cancel and the rest wait.
 */
export function renderDeploy(p) {
  const deploy = $("#deploy");
  const busy = state.job?.button === "#deploy";
  deploy.textContent = busy ? (state.job.cancelled ? t("job-cancelling") : t("cancel")) : t("profile-deploy");
  // a quiet hint, since deploying downloads them first anyway
  const missing = p?.mods.filter((m) => m.notDownloaded).length ?? 0;
  deploy.title = busy
    ? t("job-cancel-title")
    : [
        missing && t("profile-deploy-not-downloaded", { count: missing }),
        p?.playOnly && p.launchOptions?.length && t("profile-deploy-play-only-title"),
      ]
        .filter(Boolean)
        .join("\n");
  deploy.disabled = busy ? state.job.cancelled : !p?.install || !!state.job;
  // with mods only while playing, Play is what deploys it
  deploy.classList.toggle(
    "primary",
    !state.job &&
      !!p?.install &&
      p.deployStatus !== "deployed" &&
      p.deployStatus !== "unchecked" &&
      !(p.playOnly && p.deployStatus === "notDeployed"),
  );
  $("#deploy-menu").hidden = !p;
  $("#deploy-menu").inert = !!state.job;
  const files = p?.gameFiles ?? 0;
  $("#capture").hidden = !p?.setup.capture;
  $("#undeploy").disabled = !files;
  $("#undeploy-note").textContent = !files
    ? t("profile-undeploy-nothing")
    : p.deployStatus === "otherProfile"
      ? t("profile-undeploy-other")
      : t("profile-undeploy-files", { count: files });
  renderPlay(p);
}

export function renderProfile({ keepMods = false } = {}) {
  leaveOverview();
  const p = state.profile;
  renderDeploy(p);
  renderNotices();
  $("#revert").hidden = !p?.hasChanges;
  $("#update").disabled = !p?.mods.length;
  markUpdates();
  $("#no-profile").hidden = !!p;
  renderSteamBranch(p);
  if (!p) {
    const game = gameInfo(state.game);
    $("#profile-title").textContent = game.name;
    $("#profile-meta").textContent = t("profile-none");
    $("#no-profile-title").textContent = t("no-profile-title", { game: game.name });
    mountStarter("#no-profile-start", game.id, { more: true, value: t("profile-default-name") });
    $("#mods").replaceChildren();
    $("#hidden-mods").hidden = true;
    $("#dependencies").hidden = true;
    activity.problems("issues", []);
    $("#mods-empty").hidden = true;
    $("#mods-toolbar").hidden = true;
    $("#mods-link").hidden = true;
    // games whose profiles have folders of their own don't need the game's
    renderGamePath(!!game.install || game.ownFolders);
    renderTabs();
    return;
  }

  // The game is in the sidebar and its folder is in its settings, so this
  // is just the profile, and where it stands against what's deployed.
  $("#profile-title").textContent = p.name;
  const enabled = p.mods.filter((m) => m.enabled).length;
  const setup = setupSummary(p);
  const deployed = deployText(p);
  $("#profile-meta").replaceChildren(
    t("profile-meta-enabled", { enabled, count: p.mods.length }),
    ...(setup ? [" · ", setup] : []),
    ...(deployed
      ? [" · ", h("span", { class: `deploy-state ${deployed.state}`, title: deployed.title }, deployed.text)]
      : []),
  );
  renderGamePath(!!p.install);

  if (!keepMods) renderMods(p.mods);
  lockAhead(p);
  $("#mods-toolbar").hidden = !p.mods.length;
  $("#mods-link").hidden = false;
  // shown on the Activity page, with a ⚠ on the mods they're about
  activity.problems(
    "issues",
    p.issues.map((i) => ({
      severity: i.severity,
      message: i.message,
      kind: i.kind.type,
      profile: p.id,
      mods: i.mods,
      buttons: () => issueAction(p, i),
    })),
  );
  renderTabs();
}

/**
 * Whether profile `p`'s game has mods only while it's played from patchwork,
 * but Deploy put `p`'s in for good, so they stay after the game's closed.
 */
export const keptIn = (p) => !!p?.playOnly && !!p.launchOptions?.length && p.deployedFiles != null && !p.forPlay;

/**
 * Where profile `p` stands against what's deployed, as `{ state, text,
 * title }` for the end of its details, or null while there's nowhere to
 * deploy it (the game's folder isn't known yet).
 */
function deployText(p) {
  if (!p.install) return null;
  const play = p.launchOptions?.length ? "yes" : "no";
  const stale = {
    state: "stale",
    text: t("profile-state-stale"),
    title: t("profile-state-stale-title", { play }),
  };
  switch (p.deployStatus) {
    case "unchecked":
      // being checked (see checkDeploy)
      return p.hasChanges
        ? stale
        : { state: "deployed", text: t("profile-state-checking"), title: t("profile-state-checking-title") };
    case "deployed":
      if (p.hasChanges) return stale;
      if (keptIn(p)) return { state: "deployed", text: t("profile-state-kept"), title: t("profile-state-kept-title") };
      return p.forPlay
        ? { state: "deployed", text: t("profile-state-for-play"), title: t("profile-state-for-play-title") }
        : { state: "deployed", text: t("profile-state-deployed"), title: t("profile-state-deployed-title") };
    case "stale":
      return stale;
    case "otherProfile": {
      const other = state.overview.profiles.find((o) => o.id === p.deployedProfile)?.name;
      return {
        state: "other",
        text: other ? t("profile-state-other", { profile: other }) : t("profile-state-another"),
        title: t("profile-state-other-title", { play }),
      };
    }
    default:
      // as it should be, between plays
      if (p.playOnly && p.launchOptions?.length) {
        return { state: "", text: t("profile-state-play-only"), title: t("profile-state-play-only-title") };
      }
      return { state: "", text: t("profile-state-not-deployed"), title: t("profile-state-not-deployed-title", { play }) };
  }
}

/** Says which Steam beta branch the game is on, if it's on one. */
function renderSteamBranch(p) {
  const badge = $("#steam-branch");
  const branch = p?.steamBranch;
  badge.hidden = !branch;
  badge.textContent = branch ? t("profile-steam-branch", { branch }) : "";
  badge.title = branch ? t("profile-steam-branch-title", { branch }) : "";
}

/**
 * Buttons to deal with issue `i` of profile `p` (`{ id, mods }`), for the
 * issues that have any: one per fix. `done()` runs after a fix, whether it
 * worked or not; the open profile is shown again anyway. Also used by
 * activity.js for other profiles' issues, whose `mods` it doesn't have.
 */
export function issueAction(p, i, { done } = {}) {
  if (i.fix) {
    const button = (fix) => {
      const onclick = async (e) => {
        e.target.disabled = true;
        try {
          // Fixes the window applies say how they're going themselves.
          if (windowFixes[fix.type]) {
            await applyFix(fix, p.id);
          } else {
            status(fix.doing);
            await applyFix(fix, p.id);
            // unless it ended in a search to pick from (searchMods)
            if (state.tab !== ADD_TAB) status(t("issue-fixed"));
          }
        } catch (err) {
          status(errorText(err), true);
        } finally {
          // a fix that opened a search for a mod to add (searchMods) keeps it
          const keepSearch = state.tab === ADD_TAB;
          if (state.profile?.id === p.id) await openProfile(p.id, { keepSearch }).catch(() => {});
          await done?.();
        }
      };
      return h("button", { type: "button", class: "issue-action", onclick }, fix.label);
    };
    return [i.fix, ...(i.otherFixes ?? [])].map(button);
  }
  if (i.kind.type !== "incompatibleGame") return null;
  const m = p.mods?.find((m) => m.name === i.mods[0]);
  if (!m) return null;
  const onclick = () => showGameVersions(m);
  const title = t("issue-it-works-title", { mod: m.name });
  return h("button", { type: "button", class: "issue-action", title, onclick }, t("issue-it-works"));
}

/**
 * Puts the game's wide picture in the sidebar's `link`: the expanded
 * sidebar shows it in place of the cover, the collapsed one as it opens.
 * Until it's loaded, or if it won't, the sidebar keeps the game's cover, as
 * it does with none.
 */
function showBanner(link, game) {
  if (link.dataset.banner === (game.banner ?? "")) return;
  link.dataset.banner = game.banner ?? "";
  link.classList.remove("has-banner");
  link.querySelector("#game-banner")?.remove();
  if (!game.banner) return;
  const img = h("img", {
    id: "game-banner",
    src: game.banner,
    alt: "",
    decoding: "async",
    onload: () => link.classList.add("has-banner"),
    onerror: () => img.remove(),
  });
  link.append(img);
}

/**
 * What the compact sidebar shows for a profile: the first three letters
 * of a one-word name, or the initials of a longer one ("My Mods" is MM).
 */
function shortName(name) {
  const words = name.split(/\s+/).filter(Boolean);
  if (words.length < 2) return [...name].slice(0, 3).join("");
  return words.slice(0, 3).map((w) => [...w][0].toUpperCase()).join("");
}

/**
 * Puts a profile starter for `game` in `selector`, unless one's there for it
 * already, so re-rendering doesn't lose what's typed in it.
 */
function mountStarter(selector, game, options) {
  const el = $(selector);
  if (el.dataset.game === game) return;
  el.dataset.game = game;
  el.replaceChildren(profileStarter(game, options));
}

$("#no-profile-more").addEventListener("click", () => openNewProfile(state.game, { from: "import" }));
$("#new-profile-button").addEventListener("click", () => openNewProfile(state.game));

// Right-clicking a profile in the sidebar: rename, duplicate, export or
// delete it. Delete asks again in a dialog before anything is deleted.

const profileMenu = $("#profile-menu");
/** The profile the menu was opened on. */
let menuProfile = null;

/** The profile the menu was opened on, for items wired up elsewhere. */
export const menuTarget = () => menuProfile;

/**
 * Does what the menu's item `selector` (like "#rename-profile") does, to
 * the open profile: for its Settings tab's buttons (see setup.js).
 */
export function runProfileAction(selector) {
  const profile = state.overview.profiles.find((p) => p.id === state.profile?.id);
  if (!profile) return;
  menuProfile = profile;
  $(selector).click();
}

/** Opens the menu on `profile`, from its card on the game's home page
 *  if `card` (which adds Customize cards…). */
export function openProfileMenu(e, profile, { card = false } = {}) {
  e.preventDefault();
  menuProfile = profile;
  $("#customize-cards").hidden = !card;
  $("#customize-cards-line").hidden = !card;
  profileMenu.hidden = false;
  // Kept inside the window when opened near its right or bottom edge.
  const x = Math.min(e.clientX, innerWidth - profileMenu.offsetWidth - 4);
  const y = Math.min(e.clientY, innerHeight - profileMenu.offsetHeight - 4);
  profileMenu.style.left = `${Math.max(x, 0)}px`;
  profileMenu.style.top = `${Math.max(y, 0)}px`;
  profileMenu.querySelector("button").focus();
}

export function closeProfileMenu() {
  profileMenu.hidden = true;
}

document.addEventListener("pointerdown", (e) => {
  if (!profileMenu.contains(e.target)) closeProfileMenu();
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeProfileMenu();
});
addEventListener("blur", closeProfileMenu);
addEventListener("resize", closeProfileMenu);
$("#profiles").addEventListener("scroll", closeProfileMenu);

$("#delete-profile").addEventListener("click", async () => {
  closeProfileMenu();
  const profile = menuProfile;
  const answer = await confirmDelete(profile);
  if (answer === "leave") {
    await run("sync_leave", { id: profile.id });
    status(t("share-left", { profile: profile.label }));
    state.overview = await run("overview");
    renderSidebar();
    return;
  }
  if (answer !== "delete") return;
  await run("remove_profile", { id: profile.id });
  state.overview = await run("overview");
  status(t("profile-deleted", { profile: profile.label }));
  if (state.profile?.id !== profile.id) {
    renderSidebar();
    return;
  }
  const next = profilesOf(state.game)[0];
  if (next) {
    await switchProfile(next.id);
  } else {
    state.profile = null;
    renderSidebar();
    renderProfile();
  }
});

// on a card: what cards show, in Settings → Layout (imported then, as
// Settings needs this module loaded first)
$("#customize-cards").addEventListener("click", () => {
  closeProfileMenu();
  import("./settings.js")
    .then(({ openSettings }) => openSettings("layout"))
    .then(() => document.querySelector('[data-pref="overview.card.size"]')?.closest(".pref-group")?.scrollIntoView({ block: "start" }))
    .catch((err) => status(errorText(err), true));
});

$("#rename-profile").addEventListener("click", () => {
  closeProfileMenu();
  const profile = menuProfile;
  // a synced profile's renamed only for the user, unless they suggest
  // the name to the people it's shared with (see core's `Naming`)
  const note = syncReach(profile).then((reach) => ({
    text: reachNote(reach, {
      follow: "profile-rename-follow",
      shared: "profile-rename-own",
      linked: "profile-rename-linked",
    }),
    suggest:
      reach && !reach.follow && (reach.people || !reach.linked)
        ? reach.names
          ? t("profile-rename-suggest-named", { people: reach.names, count: reach.people })
          : t("profile-rename-suggest")
        : null,
  }));
  askName(
    t("profile-rename-title", { profile: profile.label }),
    t("profile-rename-submit"),
    profile.name,
    note,
    async (name, { suggest }) => {
      await invoke("rename_profile", { id: profile.id, name, suggest });
      const renamed = await showRenamed(profile.id);
      const message = suggest ? "profile-renamed-suggested" : "profile-renamed";
      status(t(message, { profile: profile.label, name: renamed?.name ?? name }));
    },
  );
});

/**
 * Shows profile `id` under its name now, wherever it's shown, resolving to
 * it as the overview has it.
 */
async function showRenamed(id) {
  state.overview = await run("overview");
  const renamed = state.overview.profiles.find((p) => p.id === id);
  if (renamed && state.profile?.id === id) {
    state.profile.name = renamed.name;
    state.profile.label = renamed.label;
    $("#profile-title").textContent = renamed.name;
  }
  renderSidebar();
  return renamed;
}

// An issue's Rename it to the name someone suggested (see core's
// `Naming`): the sidebar and title show the new name.
windowFixes.useSharedName = async (fix, id) => {
  status(fix.doing);
  await invokeResolving("apply_fix", { id, fix });
  await showRenamed(id);
  status(t("issue-fixed"));
  return true;
};

$("#duplicate-profile").addEventListener("click", () => {
  closeProfileMenu();
  const profile = menuProfile;
  const copyName = freeName(
    profile.game,
    t("profile-copy-name", { profile: profile.name }),
    (n) => t("profile-copy-name-n", { profile: profile.name, n }),
  );
  const note = syncReach(profile).then((reach) => ({
    text: reachNote(
      reach,
      {
        follow: "profile-duplicate-follow",
        shared: "profile-duplicate-shared",
        linked: "profile-duplicate-linked",
      },
      { profile: profile.label },
    ),
  }));
  askName(t("profile-duplicate-title", { profile: profile.label }), t("profile-duplicate-submit"), copyName, note, async (name) => {
    const id = await invoke("duplicate_profile", { id: profile.id, name });
    state.overview = await run("overview");
    await go(() => switchProfile(id));
    status(t("profile-duplicated", { profile: profile.label, name }));
  });
});

const nameForm = $("#profile-name-form");
/** What the name dialog does with the name; see askName(). */
let nameAction = null;

/**
 * Who else a synced profile reaches from here, for the dialogs to say what
 * a change to it does for them: `null` if it isn't synced. `people` is how
 * many people it's shared with that this computer knows of, `names` them
 * if they've all said what to call them, and `linked` is whether the
 * user's other computers have it too.
 */
async function syncReach(profile) {
  if (!profile.sync) return null;
  const follow = profile.sync === "follow";
  const [people, linked] = await Promise.all([
    follow ? [] : invoke("sync_people", { id: profile.id }).catch(() => []),
    invoke("sync_linked").catch(() => false),
  ]);
  const names = people.map((p) => p.name).filter(Boolean);
  return {
    follow,
    people: people.length,
    names: names.length && names.length === people.length ? andList(names) : null,
    linked,
  };
}

/**
 * What `reach` (from syncReach()) means for a change, as sentences from
 * `ids`: `follow` for a profile this computer only follows, else `named`
 * (when the people are named, if given) or `shared` for the people it's
 * shared with, and `linked` for the user's other computers. When it's on
 * them and no people are known, they're all it's synced with; with
 * neither, it's shared with people not heard from yet. `args` go to each.
 */
function reachNote(reach, ids, args = {}) {
  if (!reach) return "";
  if (reach.follow) return t(ids.follow, args);
  const said = [];
  if (reach.people && reach.names && ids.named) {
    said.push(t(ids.named, { ...args, people: reach.names, count: reach.people }));
  } else if (reach.people || !reach.linked) {
    said.push(t(ids.shared, args));
  }
  if (reach.linked) said.push(t(ids.linked, args));
  return said.join(" ");
}

/**
 * Asks for a profile name, starting from `value`, and runs `action` with it
 * and `{ suggest }`, whether the suggest box is ticked. `note` is a promise
 * of `{ text, suggest }`: the text goes under the name, for what the change
 * does beyond this computer, and `suggest` labels a box to tick (left out:
 * there's none). If `action` fails, the dialog stays open with the error so
 * the name can be fixed.
 */
function askName(title, submit, value, note, action) {
  nameForm.reset();
  nameAction = action;
  $("#profile-name-title").textContent = title;
  $("#profile-name-submit").textContent = submit;
  $("#profile-name-error").hidden = true;
  const noteEl = $("#profile-name-note");
  noteEl.hidden = true;
  noteEl.textContent = "";
  $("#profile-name-suggest").hidden = true;
  // filled in when it's known, unless the dialog's been opened again since
  Promise.resolve(note).then(({ text, suggest } = {}) => {
    if (nameAction !== action) return;
    noteEl.textContent = text ?? "";
    noteEl.hidden = !text;
    $("#profile-name-suggest-label").textContent = suggest ?? "";
    $("#profile-name-suggest").hidden = !suggest;
  });
  nameForm.elements.name.value = value;
  $("#profile-name-dialog").showModal();
  nameForm.elements.name.select();
}

nameForm.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#profile-name-dialog").close();
});

nameForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const submit = $("#profile-name-submit");
  submit.disabled = true;
  try {
    const name = nameForm.elements.name.value;
    const problem = nameProblem(name);
    if (problem) throw new Error(problem);
    const suggest = !$("#profile-name-suggest").hidden && nameForm.elements.suggest.checked;
    await nameAction(name.trim(), { suggest });
  } catch (err) {
    $("#profile-name-error").textContent = errorText(err);
    $("#profile-name-error").hidden = false;
    return;
  } finally {
    submit.disabled = false;
  }
  $("#profile-name-dialog").close();
});

// Exporting. Formats that make files are saved where the user picks; the
// rest (codes, links) are text, shown in the dialog to copy.

const exportForm = $("#export-form");
/** The profile being exported, and the formats its game can be shared in. */
let exporting = null;
let exportFormats = [];

const exportFormat = () => exportFormats.find((f) => f.id === exportForm.elements.format.value);

$("#export-profile").addEventListener("click", async () => {
  closeProfileMenu();
  exporting = menuProfile;
  exportFormats = (await run("profile_formats", { game: exporting.game })).filter(
    (f) => f.exports,
  );
  exportForm.reset();
  exportForm.elements.format.replaceChildren(
    ...exportFormats.map((f) => h("option", { value: f.id }, f.id)),
  );
  $("#export-title").textContent = t("export-title-profile", { profile: exporting.label });
  showExportFormat();
  $("#export-dialog").showModal();
});

/** Shows what the chosen format is, and clears any earlier export. */
function showExportFormat() {
  const format = exportFormat();
  $("#export-description").textContent = format?.description ?? "";
  $("#export-submit").textContent = format?.extension ? t("export-save") : t("export-submit");
  $("#export-text").hidden = true;
  $("#export-copy").hidden = true;
  $("#export-error").hidden = true;
}

exportForm.elements.format.addEventListener("change", showExportFormat);

exportForm.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#export-dialog").close();
});

exportForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const format = exportFormat();
  if (!format) return;
  const profile = exporting;
  let path = null;
  if (format.extension) {
    try {
      path = await window.__TAURI__.dialog.save({
        defaultPath: `${profile.name}.${format.extension}`,
        filters: [{ name: format.id, extensions: [format.extension] }],
      });
    } catch (err) {
      status(String(err), true);
      return;
    }
    if (!path) return;
  }
  const submit = $("#export-submit");
  submit.disabled = true;
  $("#export-error").hidden = true;
  // Formats that carry exact versions lock the profile first, which can
  // mean downloading its mods.
  status(t("export-exporting", { profile: profile.label }));
  let text;
  try {
    text = await invokeResolving("export_profile", { id: profile.id, format: format.id, path });
  } catch (err) {
    $("#export-error").textContent = errorText(err);
    $("#export-error").hidden = false;
    status(t("export-failed", { profile: profile.label }), true);
    return;
  } finally {
    submit.disabled = false;
  }
  if (path) {
    $("#export-dialog").close();
    status(t("export-saved", { profile: profile.label, path }));
  } else {
    exportForm.elements.text.value = text;
    $("#export-text").hidden = false;
    $("#export-copy").hidden = false;
    exportForm.elements.text.select();
    status(t("export-done", { profile: profile.label, format: format.id }));
  }
});

$("#export-copy").addEventListener("click", () => copyText(exportForm.elements.text));

/**
 * Asks before deleting a profile; resolves to `"delete"` to go ahead,
 * `"leave"` to stop syncing it instead, or anything else to leave it be.
 */
async function confirmDelete(profile) {
  const dialog = $("#delete-profile-dialog");
  $("#delete-profile-summary").textContent = t("delete-profile-summary", {
    profile: profile.label,
    count: profile.mods,
  });
  // a synced one goes on for the others: say so, and offer to only stop
  // syncing it here (sync.rs's `leave`), which deleting it does too
  const reach = await syncReach(profile);
  const syncNote = $("#delete-profile-sync");
  syncNote.hidden = !reach;
  $("#delete-profile-leave").hidden = !reach;
  if (reach) {
    const said = reachNote(reach, {
      follow: "delete-profile-follow",
      named: "delete-profile-shared-named",
      shared: "delete-profile-shared",
      linked: "delete-profile-linked",
    });
    syncNote.textContent = `${said} ${t("delete-profile-leave-note")}`;
  }
  // its instance goes too, with whatever the game keeps there
  const instance = await invoke("instance_contents", { id: profile.id }).catch((e) => {
    console.warn(e);
    return null;
  });
  $("#delete-profile-instance").hidden = !instance;
  if (instance) {
    $("#delete-profile-instance-text").textContent = t("delete-profile-instance", { size: size(instance.bytes) });
    $("#delete-profile-open").onclick = () =>
      invoke("open_profile_folder", { profile: profile.id }).catch((e) => status(errorText(e), true));
  }
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(dialog.returnValue), {
      once: true,
    }),
  );
}

/**
 * Asks where the game is installed if patchwork doesn't know, with the folder
 * filled in if it can be found. Looks once each time a game is opened, not
 * on every render.
 */
function renderGamePath(installed) {
  const form = $("#game-path");
  form.hidden = installed;
  if (installed || form.dataset.game === state.game) return;
  const game = (form.dataset.game = state.game);
  form.elements.path.value = "";
  $("#game-path-found").textContent = "";
  $("#game-path-found-list").replaceChildren();
  invoke("find_installs", { game }).then(
    (found) => {
      // not if the user has moved on or started typing
      if (state.game !== game || !found.length || form.elements.path.value) return;
      form.elements.path.value = found[0].path;
      $("#game-path-found").textContent = t("game-path-found", { count: found.length, origin: found[0].origin });
      $("#game-path-found-list").replaceChildren(
        ...found.map((f) => h("option", { value: f.path }, f.origin)),
      );
    },
    (e) => console.warn(e),
  );
}

// A blocker's Choose folder… (see state.js): asks where the game is, and
// uses that.
windowFixes.chooseGamePath = async (fix) => {
  const path = await window.__TAURI__.dialog.open({ directory: true, multiple: false });
  if (!path) return false;
  await invokeResolving("apply_fix", { fix: { type: "setGamePath", game: fix.game, path } });
  return true;
};

// A game setup's Get it from its website (see state.js): opens the page.
// Nothing changes until the user's installed it, so there's nothing to try
// again yet.
windowFixes.openPage = async (fix) => {
  openExternal(fix.url);
  return false;
};

// A blocker's Choose a prefix… (see state.js): asks which Wine prefix the
// game runs in, and uses that. One that isn't there yet comes back as a
// blocker offering to make it.
windowFixes.choosePrefix = async (fix) => {
  const path = await window.__TAURI__.dialog.open({ directory: true, multiple: false });
  if (!path) return false;
  await invokeResolving("apply_fix", { fix: { type: "setPrefix", game: fix.game, path } });
  return true;
};

$("#game-path").addEventListener("submit", async (e) => {
  e.preventDefault();
  const path = new FormData(e.target).get("path");
  await run("set_game_path", { game: state.game, path });
  await refresh();
});
