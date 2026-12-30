// Downloads, shown on the Activity page (see activity.js) in three parts:
//
// - Downloading (#downloads-active): what's downloading right now, from the
//   core's `downloading` and `downloaded` events, each with its bar (styled
//   like a mod row's, see progress.js).
// - Download from the browser (#downloads-waiting): mods the user has to
//   download themselves, because their site (Nexus, without premium) won't
//   hand patchwork the file. Locking sends them as patchwork://pending
//   (and the command fails with WaitingForDownloads, which isn't shown as
//   an error), which opens Activity, unless they're for updates being
//   queued: a mod whose new version needs one (an update, or a version
//   picked) stays as it is and waits (its row says Queued; see mods.js's
//   queuedMark), while the rest of the change goes ahead, until the
//   profile's deployed or Update downloads them (once they're all it has
//   left to update; see deploy.js). Either finishes the queued updates
//   and so opens Activity for their downloads; deploying then deploys
//   once they're here (see `afterDownloads`, and deployProfile in
//   deploy.js). Each is done once the browser hands back its "Mod Manager
//   Download" link (see accept_links in main.rs) or the user picks a file
//   they downloaded, and the profile is locked again once all of its are,
//   finishing the updates that waited on them (see update_mods in
//   main.rs); then Activity closes if it opened for them and has nothing
//   else on its way. Those whose site says what the file will be
//   (CurseForge's) have no such link: the browser's downloads folder is
//   watched while they wait, and each is done once its file is there (see
//   download_watch.rs, which says so as if a link had brought it). Each profile's are kept apart, so one profile's lock
//   doesn't drop another's.
// - The downloads that have run (see downloads.rs in the core), in Recent:
//   those for one profile close together are one entry, the failed ones
//   with Retry, which locks their profile again. A download that broke off
//   partway carries on from there when it's tried again, if its server can
//   send the rest.
// - Failed downloads not yet done since, in Needs you: one line per
//   profile, with Retry, until a download of the mod works, the profile is
//   locked again by Retry or once what it waited on is here, or it's
//   dismissed.
//
// Activity's button says how many are downloading or waiting (`↓ n`).

import { activity, invoke, listen, run, state, status } from "./state.js";
import { $, h, openExternal } from "./dom.js";
import { openProfile } from "./profile.js";
import { lang, t } from "./i18n.js";
import { megabytes } from "./locations.js";
import { keep, kept } from "./activitystore.js";

/**
 * The pending downloads. Each is `{ pending, profile, done }` (`profile`
 * being the id of the profile that's waiting on it), plus while it
 * downloads `progress` (the name its progress comes under in
 * patchwork://event, and how far it's got) and, if it failed, `failed`.
 */
let waiting = [];

/** Opens `item`'s page, where the user starts its download. */
function openDownloadPage(item) {
  openExternal(item.pending.page);
}

/** What to do once each profile's downloads are here and it's been locked
 * again, by id: deploying, when that's what found them missing. Forgotten
 * when Activity is closed, so nothing deploys long after. */
const then = new Map();

/** Does `work` once profile `id`'s downloads from the browser are here and
 * it's been locked again, if Activity is still open then. */
export function afterDownloads(id, work) {
  then.set(id, work);
}

/** Whether Activity was opened for downloads from the browser, so it closes
 * again once they're done. */
let openedForThem = false;

/** What's downloading now, by the name its progress comes under. */
const active = new Map();

/** The downloads that have run, newest first, as download_history gives them. */
let history = [];
/** The profiles being locked again by Retry, by id. */
const retrying = new Set();

/** By profile id, when its failed downloads were last dealt with (it was
 * locked again, or they were dismissed): failures before then aren't
 * pointed out. Kept in patchwork's data folder (see activitystore.js). */
const settled = kept.settled && typeof kept.settled === "object" ? kept.settled : {};

/** Notes that profile `id`'s failed downloads so far have been dealt with. */
function settle(id) {
  settled[id] = new Date().toISOString();
  // failing only means they're pointed out again after a restart
  keep({ settled });
  showHistory();
}

// What's said on the page is for while it's open.
$("#activity-dialog").addEventListener("close", () => {
  $("#downloads-status").hidden = true;
  openedForThem = false;
  then.clear();
});

const sameFile = (a, b) =>
  a.game === b.game && a.source === b.source && a.id === b.id && a.file === b.file;

listen("patchwork://pending", ({ payload: { profile: id, downloads, queued } }) => {
  // This is everything the profile is waiting on now, so it takes the place
  // of its list (other profiles' stay). Locking again while some are still
  // on their way keeps how they're going, rather than starting their rows
  // over. Locking after each change says what's queued, often nothing.
  const before = waiting.filter((w) => w.profile === id);
  if (!downloads.length && !before.length) return;
  const now = downloads.map(
    (pending) =>
      before.find((w) => sameFile(w.pending.file, pending.file)) ?? { pending, profile: id, done: false },
  );
  waiting = [...waiting.filter((w) => w.profile !== id), ...now];
  renderWaiting();
  $("#downloads-status").hidden = true;
  // queued updates wait for a deploy
  if (!queued && !$("#activity-dialog").open) {
    activity.open();
    openedForThem = true;
  }
  if (!downloads.length) return;
  // so "Mod Manager Download" links come back here
  invoke("handle_links").catch((err) => status(t("downloads-take-links-failed", { error: String(err) }), true));
});

/** Says `text` in the status bar, and on the page while it's open, where
 * background messages (like sync's) can't cover it up. */
function say(text, isError = false) {
  status(text, isError);
  const line = $("#downloads-status");
  line.textContent = text;
  line.classList.toggle("error", isError);
  line.hidden = false;
}

const itemFor = (file) => (file ? waiting.find((w) => sameFile(w.pending.file, file)) : undefined);

listen("patchwork://link", ({ payload: e }) => {
  const item = itemFor(e.file);
  switch (e.kind) {
    case "downloading":
      if (!item) return say(t("downloads-browser"));
      item.failed = null;
      item.progress = { name: e.name, downloaded: 0, total: null };
      say(t("downloads-downloading", { mod: item.pending.name }));
      return renderWaiting();
    case "failed":
      if (!item) return say(t("downloads-browser-failed", { error: e.message }), true);
      item.progress = null;
      item.failed = e.message;
      say(t("downloads-failed", { mod: item.pending.name, error: e.message }), true);
      return renderWaiting();
    case "downloaded":
      if (item) return markDone(item);
      return say(t("downloads-downloaded-file", { file: `${e.file.source}:${e.file.id}` }));
  }
});

// How far each one's got, updating bars in place rather than drawing the
// lists again every tenth of a second.
listen("patchwork://event", ({ payload: e }) => {
  if (e.kind === "downloading") {
    const progress = { downloaded: e.downloaded, total: e.total ?? null };
    const isNew = !active.has(e.name);
    active.set(e.name, progress);
    if (isNew) renderActive();
    else {
      const row = $("#downloads-active-list").querySelector(`[data-name="${CSS.escape(e.name)}"]`);
      if (row) showProgress(row, progress);
    }
    const index = waiting.findIndex((w) => w.progress?.name === e.name);
    if (index >= 0) {
      Object.assign(waiting[index].progress, progress);
      const row = $("#downloads-list").children[index];
      if (row) showProgress(row, waiting[index].progress);
    }
  } else if (e.kind === "downloaded") {
    active.delete(e.name);
    renderActive();
    loadHistory();
  }
});


function showProgress(row, { downloaded, total }) {
  const value = total ? Math.min(1, downloaded / total) : null;
  row.classList.add("downloading");
  row.classList.toggle("indeterminate", value === null);
  row.style.setProperty("--pw-download-progress", String(value ?? 0));
  const text = total ? t("size-of", { done: megabytes(downloaded), total: megabytes(total) }) : megabytes(downloaded);
  const label = row.querySelector(".progress-text");
  if (label) label.textContent = text;
  row.setAttribute("aria-valuenow", String(Math.round((value ?? 0) * 100)));
  row.setAttribute("aria-valuetext", text);
}

// Downloading

function renderActive() {
  const rows = [...active].map(([name, progress]) => {
    const li = h(
      "li",
      { class: "row", role: "progressbar", "aria-label": name, "data-name": name },
      h("span", { class: "name" }, name),
      h("span", { class: "muted progress-text" }),
    );
    showProgress(li, progress);
    return li;
  });
  $("#downloads-active-list").replaceChildren(...rows);
  $("#downloads-active").hidden = !rows.length;
  showCount();
}

// Download from the browser

function renderWaiting() {
  $("#downloads-list").replaceChildren(...waiting.map(waitingRow));
  $("#downloads-waiting").hidden = !waiting.length;
  $("#downloads-open-all").hidden = toOpen().length < 2;
  showCount();
  watchFolder();
}

/** The browser's downloads folder, once watch_downloads has said. */
let downloadsFolder = null;
/** What the folder's being watched for, so it's only set again on a change. */
let watchedFor = null;

/** Has the downloads folder watched for what's still waiting, if its file's
 * known ahead (see download_watch.rs), or stops watching once nothing is. */
function watchFolder() {
  const pending = waiting.filter((w) => !w.done && !w.progress && w.pending.expect).map((w) => w.pending);
  const key = JSON.stringify(pending.map((p) => p.file));
  if (key === watchedFor) return;
  watchedFor = key;
  invoke("watch_downloads", { pending })
    .then((dir) => {
      downloadsFolder = dir ?? null;
    })
    .catch(() => {});
}

/** The downloads still to be started from their pages. */
const toOpen = () => waiting.filter((w) => !w.done && !w.progress);

// Open all pages, for when several are waiting (say after Update all).
$("#downloads-open-all").addEventListener("click", () => {
  for (const item of toOpen()) openDownloadPage(item);
});

// Each is a row like Needs you's problems (an li.activity-problem with a
// mark and data-severity), so it's seen as something to do rather than
// read past: a warning until it's downloading, then a notice with its bar,
// and done or failed after.
function waitingRow(item) {
  const name = h("span", { class: "activity-message name" }, item.pending.name, whose(item));
  const row = (severity, sign, detail, buttons = []) =>
    h(
      "li",
      {
        class: "activity-problem download-waiting",
        "data-severity": severity,
        "data-kind": "download",
        "data-profile": item.profile,
      },
      h("span", { class: `activity-mark ${severity}`, "aria-hidden": "true" }, sign),
      h(
        "div",
        { class: "activity-body" },
        h("div", { class: "activity-line" }, name),
        detail,
        buttons.length ? h("div", { class: "row activity-actions" }, ...buttons) : null,
      ),
    );
  const expect = item.pending.expect;
  const buttons = () => [
    h(
      "button",
      {
        type: "button",
        class: "primary",
        title: t(expect ? "downloads-open-page-file-title" : "downloads-open-page-title"),
        onclick: () => openDownloadPage(item),
      },
      t("downloads-open-page"),
    ),
    h(
      "button",
      { type: "button", title: t("downloads-choose-file-title"), onclick: () => chooseFile(item) },
      t("downloads-choose-file"),
    ),
  ];
  if (item.done) {
    const li = row("done", "✓", h("span", { class: "activity-mods" }, t("downloads-done")));
    li.classList.add("done");
    return li;
  }
  if (item.progress) {
    const li = row("notice", "↓", h("span", { class: "activity-mods progress-text" }));
    li.setAttribute("role", "progressbar");
    li.setAttribute("aria-label", item.pending.name);
    showProgress(li, item.progress);
    return li;
  }
  if (item.failed) {
    const li = row(
      "error",
      "✕",
      h("span", { class: "error", title: item.failed }, t("downloads-row-failed", { error: item.failed })),
      buttons(),
    );
    li.classList.add("failed");
    return li;
  }
  const hint = expect ? t("downloads-row-hint-file", { file: expect.name }) : t("downloads-row-hint");
  return row("warning", "↓", h("span", { class: "activity-mods" }, hint), buttons());
}

/**
 * Brings profile `id`'s downloads from the browser into view and flashes
 * them, for when something the user did (Deploy, say) is waiting on them:
 * Activity's opened for them if it isn't open already.
 */
export function revealWaiting(id) {
  if (!$("#activity-dialog").open) {
    activity.open();
    openedForThem = true;
  }
  const rows = [...$("#downloads-list").children].filter(
    (li, i) => waiting[i]?.profile === id && !waiting[i].done,
  );
  rows[0]?.scrollIntoView({ block: "center", behavior: "smooth" });
  for (const li of rows) {
    li.classList.remove("revealed");
    // read, so taking the class off and on again starts it over
    void li.offsetWidth;
    li.classList.add("revealed");
  }
}

/** The name of the profile waiting on `item`, when more than one is waiting. */
function whose(item) {
  if (waiting.every((w) => w.profile === item.profile)) return null;
  const name = state.overview?.profiles.find((p) => p.id === item.profile)?.name;
  return name ? h("span", { class: "muted" }, ` · ${name}`) : null;
}

async function chooseFile(item) {
  try {
    const path = await window.__TAURI__.dialog.open({
      directory: false,
      multiple: false,
      defaultPath: downloadsFolder ?? undefined,
    });
    if (!path) return;
    await run("provide_download", { pending: item.pending, path });
    markDone(item);
  } catch (err) {
    status(String(err), true);
  }
}

function markDone(item) {
  item.done = true;
  item.progress = item.failed = null;
  say(t("downloads-downloaded", { mod: item.pending.name }));
  renderWaiting();
  const theirs = waiting.filter((w) => w.profile === item.profile);
  if (theirs.every((w) => w.done)) finish(item.profile).catch(() => {});
}

/** Locks profile `id` again now that everything it was waiting on is here. */
async function finish(id) {
  try {
    await relock(id);
  } finally {
    // Its rows show they're done until it's locked again. Locking can come
    // back waiting on more (a dependency's new version, say), which has
    // replaced its list by now: only what's done goes.
    waiting = waiting.filter((w) => w.profile !== id || !w.done);
    renderWaiting();
  }
  const work = then.get(id);
  then.delete(id);
  if (openedForThem && !waiting.length && !active.size) $("#activity-dialog").close();
  await work?.();
}

/**
 * Locks profile `id` again, which downloads whatever it's missing and
 * finishes the updates that were waiting on downloads, and shows it again
 * if it's open. Mods it still has to wait on come back as
 * patchwork://pending.
 */
async function relock(id) {
  status(t("downloads-locking"));
  await run("update_mods", { id, keys: [] });
  // it has everything it needs now
  settle(id);
  if (state.profile?.id === id) await openProfile(id);
  say(t("downloads-all-done"));
}

// Recent

let loading = null;

/** Fetches the history again, a moment after the last call so a lock's many
 * downloads finishing together fetch it once. */
function loadHistory() {
  clearTimeout(loading);
  loading = setTimeout(async () => {
    try {
      history = await invoke("download_history");
    } catch {
      return;
    }
    showHistory();
  }, 250);
}

/** The profile a record was downloaded for, if it's still here. */
function profileOf(record) {
  return record.profile ? state.overview?.profiles.find((p) => p.id === record.profile) : undefined;
}

/** How far apart downloads can finish and still be one entry in Recent. */
const TOGETHER = 2 * 60 * 1000;

/** The history in runs, newest first: the downloads for one profile (or
 * from the browser, for none) that finished close together. */
function runs() {
  const out = [];
  let last = null;
  for (const record of history) {
    const group = out.at(-1);
    if (
      group &&
      group[0].profile === record.profile &&
      group[0].game === record.game &&
      Date.parse(last.finished) - Date.parse(record.finished) <= TOGETHER
    ) {
      group.push(record);
    } else {
      out.push([record]);
    }
    last = record;
  }
  return out;
}

function size(record) {
  if (record.total && record.bytes < record.total) {
    return t("size-of", { done: megabytes(record.bytes), total: megabytes(record.total) });
  }
  return megabytes(record.total ?? record.bytes);
}

/** A download as a line under its entry in Recent. */
function line(record) {
  const title = new Date(record.finished).toLocaleString(lang);
  if (record.error) {
    const text = record.resumable
      ? t("downloads-stopped-at", { mod: record.name, size: megabytes(record.bytes), error: record.error })
      : t("downloads-line-failed", { mod: record.name, error: record.error });
    return { text, failed: true, title: `${title}\n${record.error}` };
  }
  const parts = [record.name, record.host, size(record)];
  if (record.resumed) parts.push(t("downloads-resumed", { size: megabytes(record.resumed) }));
  return { text: parts.filter(Boolean).join(" · "), title };
}

/** A run of downloads as an entry in Recent (see activity.js). */
function entry(group) {
  const failed = group.filter((r) => r.error);
  const count = group.length;
  const first = group[0];
  let message;
  if (count === 1) message = t(first.error ? "downloads-failed-mod" : "downloads-downloaded", { mod: first.name });
  else if (failed.length) message = t("downloads-failed-some", { failed: failed.length, count });
  else message = t("downloads-downloaded-many", { count });
  return {
    kind: "download",
    time: first.finished,
    game: first.game ?? null,
    profile: first.profile ?? null,
    message,
    failed: failed.length > 0,
    details: [...failed, ...group.filter((r) => !r.error)].map(line),
    summary: count === 1 ? t("downloads-details") : t("downloads-count", { count }),
    action: failed.length && first.profile ? { type: "retryDownloads", profile: first.profile } : null,
  };
}

/** Gives Activity's Recent the downloads that have run, and Needs you the
 * failed ones. */
function showHistory() {
  activity.recent("downloads", runs().map(entry), clearHistory);
  activity.problems("downloads", failures());
}

/**
 * Each profile's downloads that failed and haven't been dealt with since, as
 * a problem for Needs you (see activity.js): those whose latest try failed,
 * after the profile was last settled.
 */
function failures() {
  const latest = new Map();
  for (const record of history) {
    if (!record.profile) continue;
    const key = `${record.profile}\0${record.name}`;
    // newest first, so the first is the latest try
    if (!latest.has(key)) latest.set(key, record);
  }
  const byProfile = new Map();
  for (const record of latest.values()) {
    if (!record.error) continue;
    const since = settled[record.profile];
    if (since && Date.parse(record.finished) <= Date.parse(since)) continue;
    if (!byProfile.has(record.profile)) byProfile.set(record.profile, []);
    byProfile.get(record.profile).push(record);
  }
  return [...byProfile].map(([id, failed]) => ({
    severity: "warning",
    kind: "downloadFailed",
    profile: id,
    message:
      failed.length === 1
        ? t("downloads-failed", { mod: failed[0].name, error: failed[0].error })
        : t("downloads-failed-many", { count: failed.length }),
    mods: failed.map((r) => r.name),
    buttons: () =>
      h(
        "button",
        {
          type: "button",
          disabled: retrying.has(id),
          title: t("downloads-retry-title"),
          onclick: () => retry([id]),
        },
        t(retrying.has(id) ? "downloads-retrying" : "downloads-retry"),
      ),
    dismiss: () => settle(id),
  }));
}

async function clearHistory() {
  await run("clear_download_history");
  history = [];
  showHistory();
}

// A failed run's Retry button in Recent.
activity.actions.retryDownloads = {
  label: t("downloads-retry"),
  busyLabel: t("downloads-retrying"),
  title: t("downloads-retry-title"),
  disabled: (action) => retrying.has(action.profile),
  // not for a profile that's been deleted since
  hidden: (action) => !profileOf(action),
  run: (action) => retry([action.profile]),
};

/** Locks profiles `ids` again, one after another, for their failed downloads. */
async function retry(ids) {
  ids = ids.filter((id) => !retrying.has(id));
  for (const id of ids) retrying.add(id);
  showHistory();
  try {
    for (const id of ids) {
      try {
        await relock(id);
      } catch {
        // run() has said why; the history shows which failed again
      } finally {
        retrying.delete(id);
        showHistory();
      }
    }
  } finally {
    loadHistory();
  }
}

/** Says on Activity's button how many are downloading or waiting on the user. */
function showCount() {
  activity.downloading(active.size + waiting.filter((w) => !w.done && !w.progress).length);
}

loadHistory();
