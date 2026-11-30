// The Downloads page (#downloads-dialog), opened from the status bar's
// Downloads button. It has three parts:
//
// - Downloading: what's downloading right now, from the core's
//   `downloading` and `downloaded` events, each with its bar (styled like a
//   mod row's, see progress.js).
// - Download from the browser: mods the user has to download themselves,
//   because their site (Nexus, without premium) won't hand patchwork the
//   file. Locking sends them as patchwork://pending, which opens the page.
//   Each is done once the browser hands back its "Mod Manager Download" link
//   (see accept_links in main.rs) or the user picks a file they downloaded,
//   and the profile is locked again once they all are.
// - Recent: the downloads that have run (see downloads.rs in the core), the
//   failed ones with Retry, which locks their profile again. A download that
//   broke off partway carries on from there when it's tried again, if its
//   server can send the rest.
//
// The status bar button says what's going on: how many are downloading or
// waiting, or that some failed, standing out (.failed) until the page has
// been opened since.

import { gameInfo, invoke, listen, run, state, status } from "./state.js";
import { $, ago, h, openExternal } from "./dom.js";
import { showProfile } from "./profile.js";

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
/** Which of them the page shows: "all" or "failed". */
let filter = "all";
/** The profiles being locked again by Retry, by id. */
const retrying = new Set();

/** When the page was last open, so failures since then stand out. */
const SEEN_KEY = "patchwork.downloadsSeen";
let seen = (() => {
  try {
    return Number(localStorage.getItem(SEEN_KEY)) || 0;
  } catch {
    return 0;
  }
})();

function markSeen() {
  seen = Date.now();
  try {
    localStorage.setItem(SEEN_KEY, String(seen));
  } catch {
    // only means failures stand out again next time
  }
}

const dialog = $("#downloads-dialog");

/** Opens the Downloads page, if it isn't already. */
export function showDownloads() {
  if (!dialog.open) dialog.showModal();
  markSeen();
  renderButton();
}

dialog.addEventListener("close", () => {
  markSeen();
  renderButton();
});

$("#status-downloads").addEventListener("click", showDownloads);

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
  showDownloads();
  // so "Mod Manager Download" links come back here
  invoke("handle_links").catch((err) => status(`Couldn't take links from the browser: ${err}`, true));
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
      if (!item) return say("Downloading from the browser…");
      item.failed = null;
      item.progress = { name: e.name, downloaded: 0, total: null };
      say(`Downloading ${item.pending.name}…`);
      return renderWaiting();
    case "failed":
      if (!item) return say(`Couldn't download from the browser: ${e.message}`, true);
      item.progress = null;
      item.failed = e.message;
      say(`Couldn't download ${item.pending.name}: ${e.message}`, true);
      return renderWaiting();
    case "downloaded":
      if (item) return markDone(item);
      return say(`Downloaded ${e.file.source}:${e.file.id}; it's used whenever a profile needs it`);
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

const megabytes = (bytes) => `${(bytes / 1e6).toFixed(1)} MB`;

function showProgress(row, { downloaded, total }) {
  const value = total ? Math.min(1, downloaded / total) : null;
  row.classList.add("downloading");
  row.classList.toggle("indeterminate", value === null);
  row.style.setProperty("--pw-download-progress", String(value ?? 0));
  const text = total ? `${megabytes(downloaded)} of ${megabytes(total)}` : `${megabytes(downloaded)}`;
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
  renderButton();
}

// Download from the browser

function renderWaiting() {
  $("#downloads-list").replaceChildren(...waiting.map(waitingRow));
  $("#downloads-waiting").hidden = !waiting.length;
  renderButton();
}

function waitingRow(item) {
  const buttons = [
    h(
      "button",
      { type: "button", title: "Open its page, then click Mod Manager Download there", onclick: () => openExternal(item.pending.page) },
      "Open page",
    ),
    h(
      "button",
      { type: "button", title: "Or download it however you like and choose the file", onclick: () => chooseFile(item) },
      "Choose file…",
    ),
  ];
  if (item.done) {
    return h(
      "li",
      { class: "row done" },
      h("span", { class: "name" }, item.pending.name),
      h("span", { class: "muted" }, "Downloaded"),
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
        h("span", { class: "error", title: item.failed }, `Couldn't download: ${item.failed}`),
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
  say(`Downloaded ${item.pending.name}`);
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
  status("Locking…");
  const profile = await run("lock_profile", { id });
  if (state.profile?.id === id) showProfile(profile);
  say("Everything's downloaded; deploy to apply");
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
    renderHistory();
  }, 250);
}

/** The profile a record was downloaded for, if it's still here. */
function profileOf(record) {
  return record.profile ? state.overview?.profiles.find((p) => p.id === record.profile) : undefined;
}

/** Profiles that failed downloads can be tried again for, by id. */
function retryable() {
  const ids = new Set();
  for (const r of history) if (r.error && profileOf(r)) ids.add(r.profile);
  return ids;
}

const failedSince = (time) => history.filter((r) => r.error && Date.parse(r.finished) > time);

function renderHistory() {
  const shown = filter === "failed" ? history.filter((r) => r.error) : history;
  $("#downloads-history").replaceChildren(...shown.map(historyRow));
  const none = $("#downloads-none");
  none.hidden = shown.length > 0;
  none.textContent =
    filter === "failed" && history.length ? "No downloads failed." : "Nothing's been downloaded yet.";
  $("#downloads-clear").disabled = !history.length;
  const retry = $("#downloads-retry-all");
  const ids = retryable();
  retry.hidden = ids.size < 2;
  retry.disabled = [...ids].every((id) => retrying.has(id));
  renderButton();
}

function size(record) {
  if (record.total && record.bytes < record.total) return `${megabytes(record.bytes)} of ${megabytes(record.total)}`;
  return megabytes(record.total ?? record.bytes);
}

function historyRow(record) {
  const profile = profileOf(record);
  const game = record.game && state.overview ? gameInfo(record.game)?.name : undefined;
  const where = [game, profile?.name].filter(Boolean).join(" · ");
  const details = [where, record.host, size(record), ago(record.finished)].filter(Boolean);
  if (record.resumed) details.push(`carried on from ${megabytes(record.resumed)}`);
  const children = [
    h(
      "span",
      { class: "name" },
      record.name,
      h("span", { class: "muted details", title: new Date(record.finished).toLocaleString() }, details.join(" · ")),
      record.error
        ? h(
            "span",
            { class: "error", title: record.error },
            record.resumable
              ? `Stopped at ${megabytes(record.bytes)}: ${record.error}. Retry carries on from there.`
              : `Couldn't download: ${record.error}`,
          )
        : null,
    ),
  ];
  if (record.error && profile) {
    const busy = retrying.has(profile.id);
    children.push(
      h(
        "button",
        {
          type: "button",
          disabled: busy,
          title: `Lock ${profile.name} again, which downloads what it's missing`,
          onclick: () => retry([profile.id]),
        },
        busy ? "Retrying…" : "Retry",
      ),
    );
  }
  return h("li", { class: `row${record.error ? " failed" : ""}` }, ...children.filter(Boolean));
}

/** Locks profiles `ids` again, one after another, for their failed downloads. */
async function retry(ids) {
  ids = ids.filter((id) => !retrying.has(id));
  for (const id of ids) retrying.add(id);
  renderHistory();
  try {
    for (const id of ids) {
      try {
        await relock(id);
      } catch {
        // run() has said why; the history shows which failed again
      } finally {
        retrying.delete(id);
        renderHistory();
      }
    }
  } finally {
    loadHistory();
  }
}

$("#downloads-retry-all").addEventListener("click", () => retry([...retryable()]));

$("#downloads-clear").addEventListener("click", async () => {
  try {
    await run("clear_download_history");
    history = [];
    renderHistory();
  } catch {
    // run() has said why
  }
});

for (const tab of $("#downloads-filter").querySelectorAll("[data-filter]")) {
  tab.addEventListener("click", () => {
    filter = tab.dataset.filter;
    for (const t of $("#downloads-filter").querySelectorAll("[data-filter]")) {
      t.setAttribute("aria-selected", String(t === tab));
    }
    renderHistory();
  });
}

// The status bar button

function renderButton() {
  const button = $("#status-downloads");
  const left = waiting.filter((w) => !w.done).length;
  const failed = failedSince(seen).length;
  button.classList.toggle("failed", failed > 0 && !dialog.open);
  if (active.size) {
    button.textContent = `Downloading ${active.size}…`;
    button.title = "Show what's downloading";
  } else if (left) {
    button.textContent = `Downloads (${left} left)`;
    button.title = "Show the mods waiting on downloads from the browser";
  } else if (failed && !dialog.open) {
    button.textContent = `${failed} download${failed === 1 ? "" : "s"} failed`;
    button.title = "Show the downloads that failed, to try them again";
  } else {
    button.textContent = "Downloads";
    button.title = "Show the downloads that have run";
  }
}

loadHistory();
