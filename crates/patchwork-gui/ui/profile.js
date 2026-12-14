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
import { $, copyText, h } from "./dom.js";
import { size } from "./locations.js";
import { showGames } from "./games.js";
import { renderMods } from "./mods.js";
import { refreshDetails } from "./details.js";
import { loadConflicts } from "./conflicts.js";
import { loadModConfigs } from "./config.js";
import { modSearch } from "./toolbar.js";
import { renderTabs } from "./browse.js";
import { clearLink } from "./addlink.js";
import { markUpdates } from "./deploy.js";
import { renderPlay } from "./play.js";
import { go } from "./nav.js";
import { setupSummary } from "./setup.js";
import { showGameVersions } from "./gameversions.js";
import { freeName, nameProblem, openNewProfile, profileStarter } from "./profilestart.js";
import { renderNotices } from "./requirements.js";
import { gameArt } from "./games.js";
import { leaveOverview, overviewShown, renderOverview, showOverview } from "./overview.js";
import { t } from "./i18n.js";

/** Reloads everything, staying on whichever screen and profile is open. */
export async function refresh() {
  state.overview = await run("overview");
  for (const warning of state.overview.warnings) console.warn(warning);
  if (state.game && gameInfo(state.game)) {
    renderSidebar();
    if (state.profile) await openProfile(state.profile.id);
    else if (!overviewShown()) renderProfile();
  } else {
    await showGames();
  }
}

export function renderSidebar() {
  const game = gameInfo(state.game);
  const current = state.profile?.id;
  // the game's name opens its profile overview
  $("#game-title").replaceChildren(
    h(
      "button",
      {
        type: "button",
        class: "game-title-link",
        title: t("sidebar-game-title", { game: game.name }),
        "aria-current": String(overviewShown()),
        onclick: () => go(showOverview),
      },
      game.name,
    ),
  );
  // its picture does the same in the collapsed sidebar
  const artLink = $("#game-art-link");
  Object.assign(artLink, {
    title: t("sidebar-game-title", { game: game.name }),
    onclick: () => go(showOverview),
  });
  artLink.setAttribute("aria-label", game.name);
  $("#game-art").replaceWith(gameArt(game, "game-art"));
  showBanner(artLink, game);
  const ps = profilesOf(game.id);
  // profiles with folders of their own can differ a lot, so say how
  const summaries = game.ownFolders;
  // with none yet, the Mods tab has the same box, bigger
  $("#new-profile").hidden = !ps.length;
  $("#profiles").replaceChildren(
    ...ps.map((p) =>
      h(
        "button",
        {
          "aria-current": String(p.id === current),
          onclick: () => go(() => switchProfile(p.id)),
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
        p.sync &&
          h(
            "span",
            {
              class: "muted synced",
              title:
                p.sync === "follow" ? t("sidebar-following") : t("sidebar-synced"),
            },
            p.sync === "follow" ? "↓" : "⇄",
          ),
        h("span", { class: "muted" }, String(p.mods)),
      ),
    ),
  );
  if (!ps.length) {
    $("#profiles").append(h("p", { class: "muted" }, t("sidebar-no-profiles")));
  }
  renderOverview();
}

export async function switchProfile(id) {
  modSearch.value = "";
  clearLink();
  await run("use_profile", { id });
  state.overview.current = id;
  const game = state.overview.profiles.find((p) => p.id === id)?.game;
  if (game) state.overview.lastProfiles[game] = id;
  await openProfile(id);
}

export async function openProfile(id, options) {
  showProfile(await run("profile", { id }), options);
}

/**
 * Shows a profile, as loaded or as returned by a command that changed it.
 * With `keepMods`, the mods on screen are left as they are, for a change
 * that's already showing on them. With `keepSearch`, the Add mods tab's
 * search stays, for a profile made to add one of its mods to.
 */
export function showProfile(profile, { keepMods = false, keepSearch = false } = {}) {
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
  refreshDetails();
  loadConflicts();
  loadModConfigs();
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
  deploy.title = busy ? t("job-cancel-title") : "";
  deploy.disabled = busy ? state.job.cancelled : !p?.install || !!state.job;
  deploy.classList.toggle("primary", !state.job && !!p?.install && p.deployStatus !== "deployed");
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
    case "deployed":
      return p.hasChanges
        ? stale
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
            status(t("issue-fixed"));
          }
        } catch (err) {
          status(errorText(err), true);
        } finally {
          if (state.profile?.id === p.id) await openProfile(p.id).catch(() => {});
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
 * Puts the game's wide picture in the collapsed sidebar's `link`, which
 * shows it as it opens; until it's loaded, or if it won't, the sidebar
 * keeps the game's usual picture, as it does with none.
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
    // only once the sidebar's collapsed, which shows it
    loading: "lazy",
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

export function openProfileMenu(e, profile) {
  e.preventDefault();
  menuProfile = profile;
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
  if (!(await confirmDelete(profile))) return;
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

$("#rename-profile").addEventListener("click", () => {
  closeProfileMenu();
  const profile = menuProfile;
  askName(t("profile-rename-title", { profile: profile.label }), t("profile-rename-submit"), profile.name, async (name) => {
    await invoke("rename_profile", { id: profile.id, name });
    state.overview = await run("overview");
    // as core tidied it up
    const renamed = state.overview.profiles.find((p) => p.id === profile.id) ?? { name, label: profile.label };
    if (state.profile?.id === profile.id) {
      state.profile.name = renamed.name;
      state.profile.label = renamed.label;
      $("#profile-title").textContent = renamed.name;
    }
    renderSidebar();
    status(t("profile-renamed", { profile: profile.label, name: renamed.name }));
  });
});

$("#duplicate-profile").addEventListener("click", () => {
  closeProfileMenu();
  const profile = menuProfile;
  const copyName = freeName(
    profile.game,
    t("profile-copy-name", { profile: profile.name }),
    (n) => t("profile-copy-name-n", { profile: profile.name, n }),
  );
  askName(t("profile-duplicate-title", { profile: profile.label }), t("profile-duplicate-submit"), copyName, async (name) => {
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
 * Asks for a profile name, starting from `value`, and runs `action` with it.
 * If that fails, the dialog stays open with the error so the name can be
 * fixed.
 */
function askName(title, submit, value, action) {
  nameForm.reset();
  nameAction = action;
  $("#profile-name-title").textContent = title;
  $("#profile-name-submit").textContent = submit;
  $("#profile-name-error").hidden = true;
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
    await nameAction(name.trim());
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

/** Asks before deleting a profile; resolves to whether to go ahead. */
async function confirmDelete(profile) {
  const dialog = $("#delete-profile-dialog");
  $("#delete-profile-summary").textContent = t("delete-profile-summary", {
    profile: profile.label,
    count: profile.mods,
  });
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
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "delete"), {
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
