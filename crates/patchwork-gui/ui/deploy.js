// Deploying the profile, updating its mods, and progress from main.rs.

import {
  activity,
  fixPreviews,
  gameInfo,
  invoke,
  invokeResolving,
  listen,
  run,
  showWarnings,
  state,
  status,
  WaitingForDownloads,
  windowFixes,
} from "./state.js";
import { afterDownloads, revealWaiting } from "./downloads.js";
import { $, h, link } from "./dom.js";
import { openProfile, renderDeploy, showProfile } from "./profile.js";
import { renderEntries } from "./changelog.js";
import { t } from "./i18n.js";
import { jobShowing } from "./progress.js";

// Deploying doesn't ask first: undeploying, or reverting to an earlier
// deploy in History, takes it back. While one runs, the button that started
// it (Deploy, or Play deploying first) turns into Cancel, which stops it
// before the next file.

/** Closes Deploy's menu. */
export function closeDeployMenus() {
  $("#deploy-menu").open = false;
}

/**
 * Deploys profile `id`, with `button` (a selector) showing Cancel until it's
 * done. With `verify`, every deployed file is read to check nothing's
 * changed it since, rather than just that it's there and the right size.
 * Resolves to whether it deployed; it says how it went in the status bar
 * either way. With `forPlay`, Play's deploying it: for a game with mods
 * only while it's played from patchwork, they come back out once it's
 * closed (see play.rs).
 */
export async function deployProfile(id, { verify = false, button = "#deploy", message, forPlay = false } = {}) {
  status(message ?? t(verify ? "deploy-checking" : "deploy-planning"));
  let outcome;
  try {
    outcome = await job(button, () => run("deploy", { id, verify, forPlay }), id);
  } catch (e) {
    if (!(e instanceof WaitingForDownloads)) throw e;
    // Activity's open for them, and it carries on once they're here; they
    // flash, so it's clear what Deploy is waiting on
    afterDownloads(id, () => deployProfile(id, { verify }));
    revealWaiting(id);
    return false;
  }
  if (outcome.outcome === "cancelled") {
    status(
      t(outcome.partway ? "deploy-stopped" : "deploy-cancelled"),
    );
    return false;
  }
  const { changes, files, unchanged, warnings } = outcome;
  const done = changes
    ? t("deploy-done", { changes, files })
    : t("deploy-nothing", { files: unchanged });
  showWarnings(done, warnings, { profile: id });
  return true;
}

// A blocker's or issue's Deploy (see state.js).
windowFixes.deploy = (_fix, id) => deployProfile(id);

// A blocker's or issue's Use the profile's, for synced settings the game
// changed (see core's in_game.rs): from an issue, it deploys, which puts
// the profile's values back; from deploying's blocker, trying again does.
windowFixes.putBack = async (fix, id) => {
  await invokeResolving("apply_fix", { id, fix });
  if (fix.deploy) await deployProfile(id);
  return true;
};

// A blocker's Undeploy and deploy again (see state.js), for a change to a
// game's folders or how its mods are linked: it undeploys, the change is
// made, and then the profile that was deployed there is deployed again.
windowFixes.redeploy = async (fix, id) => {
  await invokeResolving("apply_fix", { id, fix });
  return { afterwards: () => deployProfile(fix.profile.id) };
};

/**
 * Deploys profile `id` before playing, with Play showing Cancel meanwhile,
 * only for the play unless `forPlay` is false (see deployProfile).
 */
export const deployFirst = (id, { forPlay = true } = {}) =>
  deployProfile(id, { button: "#play", message: t("deploy-before-play"), forPlay });

/**
 * Undeploys everything from the game folder profile `id` deploys to, before
 * starting the game without mods, with Play showing Cancel meanwhile.
 * Unlike Undeploy in Deploy's menu it doesn't ask first: Launch vanilla is
 * the asking, and Play deploys the profile again. Resolves to whether the
 * game's empty now.
 */
export async function undeployFirst(id) {
  const game = state.game;
  status(t("play-vanilla-undeploying"));
  const outcome = await job(
    "#play",
    async () => {
      const plan = await run("plan_undeploy", { game, id });
      if (!plan.ops.length) return { outcome: "nothing", warnings: [] };
      return run("apply_plan");
    },
    id,
  );
  if (outcome.outcome === "cancelled") {
    status(t("play-vanilla-undeploy-stopped"));
    return false;
  }
  if (outcome.warnings?.length) {
    showWarnings(t("undeploy-done", { game: gameInfo(game)?.name ?? game }), outcome.warnings, {
      kind: "undeploy",
      profile: null,
    });
  }
  return true;
}

/**
 * Runs `work` as the job `button` cancels, and shows profile `id` again once
 * it's done (or failed), since what's deployed has changed either way.
 */
async function job(button, work, id) {
  state.job = { button, cancelled: false };
  closeDeployMenus();
  renderDeploy(state.profile);
  try {
    return await work();
  } finally {
    state.job = null;
    if (id && state.profile?.id === id) {
      await openProfile(id).catch(() => {});
    } else {
      renderDeploy(state.profile);
    }
  }
}

/** Calls off the running deploy or undeploy, if there is one. */
export function cancelJob() {
  if (!state.job || state.job.cancelled) return;
  state.job.cancelled = true;
  renderDeploy(state.profile);
  status(t("job-cancelling"));
  run("cancel_job").catch(() => {});
}

$("#deploy").addEventListener("click", () => {
  if (state.job) return cancelJob();
  deployProfile(state.profile.id).catch(() => {});
});

$("#verify-deploy").addEventListener("click", () => {
  closeDeployMenus();
  deployProfile(state.profile.id, { verify: true }).catch(() => {});
});

// Escape cancels too, unless it's closing a dialog.
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && state.job && !document.querySelector("dialog[open]")) cancelJob();
});

// Undeploy. Takes every file patchwork put in the game folder (or the open
// profile's instance) back out and puts back the game's own files that mods
// replaced, whichever profile was deployed. The profiles themselves aren't
// touched. Unlike deploying, it asks first.

$("#undeploy").addEventListener("click", async () => {
  closeDeployMenus();
  const game = gameInfo(state.game);
  status(t("undeploy-planning"));
  const plan = await run("plan_undeploy", { game: game.id, id: state.profile?.id });
  const files = plan.ops.length;
  $("#plan-dialog [value=apply]").disabled = !files;
  $("#plan-summary").textContent = t("undeploy-summary", { files, game: game.name });
  $("#plan-warnings").replaceChildren(...plan.warnings.map((w) => h("li", {}, w)));
  $("#plan-ops").replaceChildren(...plan.ops.map(opRow));
  status(t("status-ready"));
  $("#plan-dialog").returnValue = "";
  $("#plan-dialog").showModal();
});

$("#plan-dialog").addEventListener("close", async () => {
  if ($("#plan-dialog").returnValue !== "apply") return;
  const name = gameInfo(state.game).name;
  status(t("undeploy-running"));
  const outcome = await job("#deploy", () => run("apply_plan"), state.profile?.id);
  if (outcome.outcome === "cancelled") {
    status(t("undeploy-stopped"));
  } else {
    showWarnings(t("undeploy-done", { game: name }), outcome.warnings, { kind: "undeploy", profile: null });
  }
});

// A blocker's Undeploy and continue (or and deploy again) lists what it takes out, like Undeploy
// in the menu does, since picking it is all the asking there is.
fixPreviews.undeploy = fixPreviews.redeploy = async (fix) => {
  const plan = await invoke("preview_undeploy", { fix });
  const files = plan.ops.length;
  return h(
    "div",
    { class: "stack" },
    h("p", { class: "hint" }, t("undeploy-preview", { files })),
    plan.warnings.length > 0 && h("ul", { class: "warnings" }, plan.warnings.map((w) => h("li", {}, w))),
    h("ul", { class: "plan-ops" }, plan.ops.map(opRow)),
  );
};

function opRow(op) {
  switch (op.op) {
    case "remove":
      return h("li", { class: "remove" }, `− ${op.dst}`);
    case "backup":
      return h("li", {}, t("plan-op-backup", { path: op.dst }));
    case "place":
      return h("li", {}, op.modName ? `+ ${op.dst}  [${op.modName}]` : `+ ${op.dst}`);
  }
}

// Revert. Puts the profile's mods and locked versions back how they were at
// its last deploy; the game itself isn't touched.

$("#revert").addEventListener("click", () => {
  const dialog = $("#revert-dialog");
  $("#revert-summary").textContent = t("revert-summary", { profile: state.profile.label });
  dialog.returnValue = "";
  dialog.showModal();
});

$("#revert-dialog").addEventListener("close", async () => {
  if ($("#revert-dialog").returnValue !== "revert") return;
  showProfile(await run("revert_profile", { id: state.profile.id }));
  status(t("reverted"));
});

// Update. Checks which mods that follow the latest version have newer ones
// out, and shows what each would bring in from its changelog. The ones left
// ticked are then relocked at their newest versions, like `patchwork lock
// --update`; pinned mods stay where they are. Nothing changes in the game
// until the next deploy. Updates whose files have to be downloaded from
// the browser are queued instead (see downloads.js), and aren't offered
// again: once they're all that's left, the button downloads them.

$("#update").addEventListener("click", async () => {
  $("#update").disabled = true;
  if (!state.profile.mods.some(canUpdate) && queuedCount()) await downloadQueued();
  else await previewUpdates();
});

/**
 * Downloads the open profile's queued updates: Activity opens for the ones
 * from the browser, and they're done once those are here.
 */
async function downloadQueued() {
  const id = state.profile.id;
  status(t("update-downloading-queued"));
  try {
    await run("download_updates", { id });
    // they were all here already
    status(t("update-queued-done"));
  } catch (e) {
    if (!(e instanceof WaitingForDownloads)) throw e;
  } finally {
    // which puts the button back
    await openProfile(id);
  }
}

/** Offers to move one mod that follows the latest version to the newest one. */
export function updateMod(m) {
  return previewUpdates([m.key], m.name);
}

/** Shows the updates for several mods at once, to pick which to take. */
export function updateMods(mods) {
  return mods.length === 1 ? updateMod(mods[0]) : previewUpdates(mods.map((m) => m.key));
}

/**
 * Shows #update-dialog with the updates for the mods in `keys` (every mod,
 * if not given; `name` is the one mod's) and makes the ones that are kept
 * ticked.
 */
async function previewUpdates(keys, name) {
  const id = state.profile.id;
  status(name ? t("update-checking-mod", { mod: name }) : t("update-checking"));
  try {
    const { updates, failures } = await run("preview_updates", { id, keys });
    for (const f of failures) console.warn(f);
    if (!updates.length) {
      if (failures.length) {
        const count = failures.length;
        status(t("update-check-failed", { count }), true);
      } else {
        status(name ? t("update-mod-up-to-date", { mod: name }) : t("update-up-to-date"));
      }
      return;
    }
    const { action, picked } = await confirmUpdates(updates, failures);
    if (!picked.length) {
      status(t("status-ready"));
      return;
    }
    if (action === "ignore") await ignoreUpdates(id, picked);
    else await applyUpdates(id, picked);
  } finally {
    // the mods that changed get their details again, and the versions just
    // checked show up
    await openProfile(id);
  }
}

/**
 * Moves one mod that follows the latest version to the newest one straight
 * away, for its update popover, which has shown what the update brings in.
 */
export async function updateModNow(m) {
  const id = state.profile.id;
  try {
    await applyUpdates(id, [m]);
  } finally {
    await openProfile(id);
  }
}

/** Relocks the mods in `picked` (each with its `key` and `name`) at their newest versions. */
async function applyUpdates(id, picked) {
  status(
    picked.length === 1
      ? t("update-updating", { mod: picked[0].name })
      : t("update-updating-many", { count: picked.length }),
  );
  const { changes, queued: waiting } = await run("update_mods", { id, keys: picked.map((u) => u.key) });
  const updated = changes.filter((c) => picked.some((u) => u.name === c.name));
  const extra = changes.length - updated.length;
  // those that wait on downloads from the browser
  const queued = picked.filter((u) => waiting.includes(u.key)).length;
  if (!changes.length) {
    status(queued ? t("update-queued", { count: queued }) : t("update-nothing"));
    return;
  }
  status(
    updated.length === 1
      ? t("update-done", { mod: updated[0].name, version: updated[0].to ?? t("update-no-version"), extra, queued })
      : t("update-done-many", { count: updated.length, extra, queued }),
  );
}

/**
 * Ignores the updates in `picked` (each with its `key` and `to`): they're
 * not pointed out, counted or taken by Update all until a newer version is
 * out (see `seen` in profile.rs).
 */
async function ignoreUpdates(id, picked) {
  for (const u of picked) {
    // the name it has in the profile, which may not be its source's
    const name = state.profile.mods.find((m) => m.key === u.key)?.name ?? u.name;
    await run("dismiss_update", { id, name, version: u.to });
  }
  status(t("update-ignored", { count: picked.length, mod: picked[0].name }));
}

/**
 * Lists `updates` in #update-dialog, each with its changelog and ticked
 * (unless it was ignored before), and resolves to `{ action, picked }`
 * once it's closed: whether Update or Ignore was pressed, and the ones
 * still ticked (none if cancelled).
 */
function confirmUpdates(updates, failures) {
  const dialog = $("#update-dialog");
  const confirm = $("#update-dialog [value=update]");
  const ignore = $("#update-dialog [value=ignore]");
  const count = updates.length;
  // [update, its checkbox], in the order they're shown
  const boxes = [];
  let syncGroup = () => {};
  const sync = () => {
    syncGroup();
    const ticked = boxes.filter(([, b]) => b.checked).length;
    confirm.disabled = ignore.disabled = !ticked;
    confirm.textContent = ticked === count ? t("update-update") : t("update-some", { count: ticked });
    ignore.textContent = ticked === count ? t("update-ignore") : t("update-ignore-some", { count: ticked });
  };
  $("#update-title").textContent =
    count === 1 ? t("update-title-mod", { mod: updates[0].name }) : t("update-title-many", { count });
  $("#update-summary").textContent = t(count === 1 ? "update-summary-one" : "update-summary-many");
  $("#update-warnings").replaceChildren(
    ...failures.map((f) => h("li", {}, t("update-check-failed-mod", { mod: f }))),
  );
  // dependencies' updates are folded into one group at the end, under a
  // box that ticks or unticks them all, unless there's nothing else
  const mods = updates.filter((u) => !u.dependency);
  const deps = mods.length ? updates.filter((u) => u.dependency) : [];
  const item = (u, open) => {
    const box = h("input", {
      type: "checkbox",
      checked: !u.skipped,
      "aria-label": t("update-mod-label", { mod: u.name }),
      onchange: sync,
    });
    boxes.push([u, box]);
    const notes = u.changes.length
      ? renderEntries(u.changes)
      : [
          h(
            "p",
            { class: "muted" },
            u.changelogError ? t("update-changelog-failed", { error: u.changelogError }) : t("update-no-changelog"),
            u.url && [" ", link(u.url, t("update-mod-page"))],
          ),
        ];
    return h(
      "li",
      {},
      box,
      h(
        "details",
        { open },
        h(
          "summary",
          {},
          h("span", { class: "mod-name" }, u.name),
          h("span", { class: "muted" }, ` ${u.from ?? t("update-new")} → ${u.to}`),
          u.skipped && h("span", { class: "muted" }, ` ${t("update-was-ignored")}`),
        ),
        h("div", { class: "changelog" }, notes),
      ),
    );
  };
  // a long list starts folded up, so it can be read through
  const shown = mods.length ? mods : updates;
  const items = shown.map((u) => item(u, shown.length <= 3));
  if (deps.length) {
    const depBoxes = [];
    const group = h("input", {
      type: "checkbox",
      "aria-label": t("update-deps-label"),
      onchange: () => {
        for (const b of depBoxes) b.checked = group.checked;
        sync();
      },
    });
    const depItems = deps.map((u) => {
      const li = item(u, false);
      depBoxes.push(boxes.at(-1)[1]);
      return li;
    });
    syncGroup = () => {
      const ticked = depBoxes.filter((b) => b.checked).length;
      group.checked = ticked === depBoxes.length;
      group.indeterminate = ticked > 0 && ticked < depBoxes.length;
    };
    items.push(
      h(
        "li",
        { class: "update-deps" },
        group,
        h(
          "details",
          {},
          h("summary", {}, h("span", { class: "mod-name" }, t("update-deps", { count: deps.length }))),
          h("ul", { class: "update-list" }, depItems),
        ),
      ),
    );
  }
  $("#update-list").replaceChildren(...items);
  sync();
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener(
      "close",
      () =>
        resolve({
          action: dialog.returnValue,
          picked: ["update", "ignore"].includes(dialog.returnValue)
            ? boxes.filter(([, b]) => b.checked).map(([u]) => u)
            : [],
        }),
      { once: true },
    ),
  );
}

/**
 * Whether a mod follows the latest version and has an update, which the
 * backend works out (`m.update`) the same way as the Update dialog does.
 */
const canUpdate = (m) => !m.version && !!m.update && !state.profile.waitingUpdates.includes(m.key);

/** How many of the open profile's updates are queued (see downloads.js). */
const queuedCount = () => state.profile?.waitingUpdates.length ?? 0;

/**
 * Has the Update button (an icon) stand out, with the count after it, while
 * any mod that follows the latest version has a newer one it could move to.
 */
export function markUpdates() {
  const count = state.profile?.mods.filter(canUpdate).length ?? 0;
  // with nothing else to update, it downloads the queued ones
  const queued = count ? 0 : queuedCount();
  const button = $("#update");
  button.classList.toggle("has-updates", count > 0);
  button.classList.toggle("has-queued", queued > 0);
  $("#update-count").textContent = count || queued || "";
  const label = queued ? t("update-button-queued", { count: queued }) : t("update-button", { count });
  button.title = label;
  button.setAttribute("aria-label", label);
}

// Progress from long-running commands (adding, locking, deploying).

/** Says what a job's doing now, unless its progress is showing (see
 *  progress.js), which says it better than a name at a time. */
function step(text) {
  if (!jobShowing()) return status(text);
  const line = $("#status");
  if (line.textContent && !line.classList.contains("error")) status("");
}

listen("patchwork://event", ({ payload: e }) => {
  // "Cancelling…" stays up until the deploy stops
  if (state.job?.cancelled && e.kind !== "warning") return;
  switch (e.kind) {
    case "resolving":
      return step(t("event-resolving", { name: e.name }));
    case "fetching":
      return step(t("event-downloading", { name: e.name }));
    case "downloaded":
      // Downloads also run in the background (syncing), with nothing to
      // say when they're done, so the message goes once it's out of date.
      if ($("#status").textContent === t("event-downloading", { name: e.name })) status("");
      return;
    case "building":
      return status(t("event-building", { step: e.step }));
    case "applying":
      return step(t(e.op === "remove" ? "event-removing" : "event-deploying", { path: e.dst }));
    case "warning":
      // kept as a warning, not an error: a deploy's are in its outcome too,
      // which takes their place in Activity (see activity.js)
      status(e.message, true, { record: false });
      return activity.event({ kind: "warning", message: e.message });
  }
});
