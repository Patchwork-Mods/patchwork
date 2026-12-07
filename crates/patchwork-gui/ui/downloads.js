// Downloads, shown on the Activity page (see activity.js) in three parts:
//
// - Downloading (#downloads-active): what's downloading right now, from the
//   core's `downloading` and `downloaded` events, each with its bar (styled
//   like a mod row's, see progress.js).
// - Download from the browser (#downloads-waiting): mods the user has to
//   download themselves, because their site (Nexus, without premium) won't
//   hand patchwork the file. Locking sends them as patchwork://pending,
//   which opens Activity. Each is done once the browser hands back its "Mod
//   Manager Download" link (see accept_links in main.rs) or the user picks a
//   file they downloaded, and the profile is locked again once they all are.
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
import { showProfile } from "./profile.js";
import { lang, t } from "./i18n.js";
import { megabytes } from "./locations.js";

/**
 * The pending downloads, and whose they are. Each is `{ pending, done }`,
 * plus while it downloads `progress` (the name its progress comes under in
 * patchwork://event, and how far it's got) and, if it failed, `failed`.
 */
let waiting = [];
let profileId = null;

/** What's downloading now, by the name its progress comes under. */
const active = new Map();

/** The downloads that have run, newest first, as download_history gives them. */
let history = [];
/** The profiles being locked again by Retry, by id. */
const retrying = new Set();

const SETTLED_KEY = "patchwork.downloadsSettled";
/** By profile id, when its failed downloads were last dealt with (it was
 * locked again, or they were dismissed): failures before then aren't
 * pointed out. */
const settled = (() => {
  try {
    return JSON.parse(localStorage.getItem(SETTLED_KEY) ?? "{}") ?? {};
  } catch {
    return {};
  }
})();

/** Notes that profile `id`'s failed downloads so far have been dealt with. */
function settle(id) {
  settled[id] = new Date().toISOString();
  try {
    localStorage.setItem(SETTLED_KEY, JSON.stringify(settled));
  } catch {
    // only means they're pointed out again after a restart
  }
  showHistory();
}

// What's said on the page is for while it's open.
$("#activity-dialog").addEventListener("close", () => {
  $("#downloads-status").hidden = true;
});

const sameFile = (a, b) =>
  a.game === b.game && a.source === b.source && a.id === b.id && a.file === b.file;

listen("patchwork://pending", ({ payload }) => {
  // Deploying again while some are still on their way keeps how they're
  // going, rather than starting their rows over.
  const id = state.profile?.id ?? null;
  const before = id === profileId ? waiting : [];
  waiting = payload.map(
    (pending) => before.find((w) => sameFile(w.pending.file, pending.file)) ?? { pending, done: false },
  );
  profileId = id;
  renderWaiting();
  $("#downloads-status").hidden = true;
  activity.open();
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
  showCount();
}

function waitingRow(item) {
  const buttons = [
    h(
      "button",
      {
        type: "button",
        title: t("downloads-open-page-title"),
        onclick: () => openExternal(item.pending.page),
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
    return h(
      "li",
      { class: "row done" },
      h("span", { class: "name" }, item.pending.name),
      h("span", { class: "muted" }, t("downloads-done")),
    );
  }
  if (item.progress) {
    const li = h(
      "li",
      { class: "row", role: "progressbar", "aria-label": item.pending.name },
      h("span", { class: "name" }, item.pending.name),
      h("span", { class: "muted progress-text" }),
    );
    showProgress(li, item.progress);
    return li;
  }
  if (item.failed) {
    return h(
      "li",
      { class: "row failed" },
      h(
        "span",
        { class: "name" },
        item.pending.name,
        h("span", { class: "error", title: item.failed }, t("downloads-row-failed", { error: item.failed })),
      ),
      ...buttons,
    );
  }
  return h("li", { class: "row" }, h("span", { class: "name" }, item.pending.name), ...buttons);
}

async function chooseFile(item) {
  try {
    const path = await window.__TAURI__.dialog.open({ directory: false, multiple: false });
    if (!path) return;
    await run("provide_download", { file: item.pending.file, path });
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
  if (waiting.every((w) => w.done)) finish().catch(() => {});
}

/** Locks the profile again now that everything it was waiting on is here. */
async function finish() {
  const id = profileId;
  waiting = [];
  renderWaiting();
  if (!id) return;
  await relock(id);
}

/**
 * Locks profile `id` again, which downloads whatever it's missing, and shows
 * it again if it's open. Mods it still has to wait on come back as
 * patchwork://pending.
 */
async function relock(id) {
  status(t("downloads-locking"));
  const profile = await run("lock_profile", { id });
  // it has everything it needs now
  settle(id);
  if (state.profile?.id === id) showProfile(profile);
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
