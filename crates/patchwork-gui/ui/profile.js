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
import { askPackVersion, profileStarter } from "./profilestart.js";
import { renderNotices } from "./requirements.js";
import { gameArt } from "./games.js";
import { leaveOverview, overviewShown, renderOverview, showOverview } from "./overview.js";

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
        title: `All of ${game.name}'s profiles`,
        "aria-current": String(overviewShown()),
        onclick: () => go(showOverview),
      },
      game.name,
    ),
  );
  $("#game-art").replaceWith(gameArt(game, "game-art"));
  mountStarter("#new-profile-start", game.id, { placeholder: "Name, code or ticket" });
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
        h("span", { class: "profile-short", "aria-hidden": "true" }, [...p.name].slice(0, 3).join("")),
        p.sync &&
          h(
            "span",
            {
              class: "muted synced",
              title:
                p.sync === "follow"
                  ? "Following someone's profile; mods you add stay on this computer"
                  : "Synced with your other computers or friends",
            },
            p.sync === "follow" ? "↓" : "⇄",
          ),
        h("span", { class: "muted" }, String(p.mods)),
      ),
    ),
  );
  if (!ps.length) {
    $("#profiles").append(h("p", { class: "muted" }, "No profiles yet."));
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
  deploy.textContent = busy ? (state.job.cancelled ? "Cancelling…" : "Cancel") : "Deploy";
  deploy.title = busy ? "Stop before the next file (Esc)" : "";
  deploy.disabled = busy ? state.job.cancelled : !p?.install || !!state.job;
  deploy.classList.toggle("primary", !state.job && !!p?.install && p.deployStatus !== "deployed");
  $("#deploy-menu").hidden = !p;
  $("#deploy-menu").inert = !!state.job;
  const files = p?.gameFiles ?? 0;
  $("#capture").hidden = !p?.setup.capture;
  $("#undeploy").disabled = !files;
  $("#undeploy-note").textContent = !files
    ? "nothing's deployed"
    : p.deployStatus === "otherProfile"
      ? "another profile's mods"
      : `${files} file${files === 1 ? "" : "s"}`;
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
    $("#profile-meta").textContent = "No profile yet";
    $("#no-profile-title").textContent = `No profiles for ${game.name} yet`;
    mountStarter("#no-profile-start", game.id);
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
    `${enabled} of ${p.mods.length} mods enabled` + (setup ? ` · ${setup}` : ""),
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
  const play = p.launchOptions?.length ? "; Play deploys it first" : "";
  switch (p.deployStatus) {
    case "deployed":
      return p.hasChanges
        ? { state: "stale", text: "Changed since deployed", title: `Deploy to bring the game up to date${play}` }
        : { state: "deployed", text: "Deployed", title: "What's in the game is this profile as it is now" };
    case "stale":
      return { state: "stale", text: "Changed since deployed", title: `Deploy to bring the game up to date${play}` };
    case "otherProfile": {
      const other = state.overview.profiles.find((o) => o.id === p.deployedProfile)?.name;
      return {
        state: "other",
        text: other ? `${other} is deployed` : "Another profile is deployed",
        title: `Deploying this one takes the other's mods out first${play}`,
      };
    }
    default:
      return { state: "", text: "Not deployed", title: `Nothing of this profile's is in the game yet${play}` };
  }
}

/** Says which Steam beta branch the game is on, if it's on one. */
function renderSteamBranch(p) {
  const badge = $("#steam-branch");
  const branch = p?.steamBranch;
  badge.hidden = !branch;
  badge.textContent = branch ? `${branch} branch` : "";
  badge.title = branch
    ? `Steam has the ${branch} beta branch of the game installed, so mods made for the default branch may not work`
    : "";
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
            status("Done");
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
  const title = `Say which versions of the game ${m.name} works with`;
  return h("button", { type: "button", class: "issue-action", title, onclick }, "It works");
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

$("#no-profile-import").addEventListener("click", () => $("#import-profile").click());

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
  status(`Deleted ${profile.label}`);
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
  askName(`Rename ${profile.label}`, "Rename", profile.name, async (name) => {
    await invoke("rename_profile", { id: profile.id, name });
    state.overview = await run("overview");
    if (state.profile?.id === profile.id) {
      state.profile.name = name;
      state.profile.label = `${profile.game}/${name}`;
      $("#profile-title").textContent = name;
    }
    renderSidebar();
    status(`Renamed ${profile.label} to ${name}`);
  });
});

$("#duplicate-profile").addEventListener("click", () => {
  closeProfileMenu();
  const profile = menuProfile;
  askName(`Duplicate ${profile.label}`, "Duplicate", `${profile.name}-copy`, async (name) => {
    const id = await invoke("duplicate_profile", { id: profile.id, name });
    state.overview = await run("overview");
    await go(() => switchProfile(id));
    status(`Copied ${profile.label} to ${name}`);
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
    await nameAction(nameForm.elements.name.value.trim());
  } catch (err) {
    $("#profile-name-error").textContent = String(err);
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
  $("#export-title").textContent = `Export ${exporting.label}`;
  showExportFormat();
  $("#export-dialog").showModal();
});

/** Shows what the chosen format is, and clears any earlier export. */
function showExportFormat() {
  const format = exportFormat();
  $("#export-description").textContent = format?.description ?? "";
  $("#export-submit").textContent = format?.extension ? "Save…" : "Export";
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
  status(`Exporting ${profile.label}…`);
  let text;
  try {
    text = await invokeResolving("export_profile", { id: profile.id, format: format.id, path });
  } catch (err) {
    $("#export-error").textContent = errorText(err);
    $("#export-error").hidden = false;
    status(`Couldn't export ${profile.label}`, true);
    return;
  } finally {
    submit.disabled = false;
  }
  if (path) {
    $("#export-dialog").close();
    status(`Exported ${profile.label} to ${path}`);
  } else {
    exportForm.elements.text.value = text;
    $("#export-text").hidden = false;
    $("#export-copy").hidden = false;
    exportForm.elements.text.select();
    status(`Exported ${profile.label} as ${format.id}`);
  }
});

$("#export-copy").addEventListener("click", () => copyText(exportForm.elements.text));

// Importing, into the game that's open: from pasted text, or from a file.

const importForm = $("#import-form");
/** The file chosen to import from, which wins over pasted text. */
let importFile = null;

function showImportFile(path) {
  importFile = path;
  $("#import-file-name").textContent = path ?? "or a profile exported to a file";
}

$("#import-profile").addEventListener("click", () => {
  importForm.reset();
  showImportFile(null);
  $("#import-title").textContent = `Import a ${gameInfo(state.game).name} profile`;
  $("#import-error").hidden = true;
  $("#import-dialog").showModal();
});

$("#import-file").addEventListener("click", async () => {
  try {
    const path = await window.__TAURI__.dialog.open({ directory: false, multiple: false });
    if (path) {
      showImportFile(path);
      importForm.elements.text.value = "";
    }
  } catch (err) {
    status(String(err), true);
  }
});

importForm.elements.text.addEventListener("input", () => showImportFile(null));

importForm.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#import-dialog").close();
});

importForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const text = importForm.elements.text.value.trim();
  const error = $("#import-error");
  if (!importFile && !text) {
    error.textContent = "Paste a code or links, or choose a file.";
    error.hidden = false;
    return;
  }
  const submit = importForm.querySelector("[type=submit]");
  submit.disabled = true;
  error.hidden = true;
  let id;
  try {
    // a link to a pack asks which of its versions to import
    const packVersion = importFile ? null : await askPackVersion(state.game, text);
    if (packVersion === false) return;
    id = await invoke("import_profile", {
      input: importFile ? { path: importFile } : { text },
      game: state.game,
      name: importForm.elements.name.value.trim() || null,
      replace: importForm.elements.replace.checked,
      packVersion,
    });
  } catch (err) {
    error.textContent = String(err);
    error.hidden = false;
    return;
  } finally {
    submit.disabled = false;
  }
  $("#import-dialog").close();
  state.overview = await run("overview");
  await go(() => openProfile(id));
  status(`Imported ${state.profile.label}; deploy it to install its mods`);
});

/** Asks before deleting a profile; resolves to whether to go ahead. */
function confirmDelete(profile) {
  const dialog = $("#delete-profile-dialog");
  const mods = `${profile.mods} mod${profile.mods === 1 ? "" : "s"}`;
  $("#delete-profile-summary").textContent =
    `Delete ${profile.label} and its ${mods}? This can't be undone.`;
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
      $("#game-path-found").textContent =
        found.length === 1
          ? `Found in ${found[0].origin}`
          : `Found in ${found.length} places; this one's in ${found[0].origin}`;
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

$("#game-path").addEventListener("submit", async (e) => {
  e.preventDefault();
  const path = new FormData(e.target).get("path");
  await run("set_game_path", { game: state.game, path });
  await refresh();
});
