// Progress: of each mod being downloaded, on its row or card, and of the
// job running (locking, deploying, setting a game up) as a whole, in the
// status bar and on the Activity page.
//
// A job goes through stages, each reported by the core's `progress` events
// (see `Stage` in the core's event.rs) with how many of its items are done
// and, for those that download, how many bytes: resolving mods, downloading
// them, downloading the game's own files, setting the game up and deploying.
// Every file to download is known before its stage starts, so the bars only
// go forwards. Downloads outside a job (syncing, say) have no stages, and
// the overall bar shows them together as they come.
//
// Themes style these through CSS alone (see "Download progress" and "Job
// progress" in default.css). A mod's row or card gets the `downloading`
// class while it downloads, `indeterminate` too when the server didn't say
// how big the file is, and `--pw-download-progress` from 0 to 1.
// #download-progress, the overall bar, gets the same variable and classes,
// for the stage running while there's a job. #job-progress, beside it,
// says which stage that is (.job-stage), how far it's got (.job-count,
// .job-size), how fast it's going (.job-speed), how long is left
// (.job-left) and what's gone wrong or needs the user (.job-trouble), and
// opens Activity. There, #job-stages lists the job's stages so far, each an
// li.job-stage with data-stage, .done once it's done and .current while
// it's running, with its own bar.

import { listen } from "./state.js";
import { $, h } from "./dom.js";
import { t } from "./i18n.js";
import { megabytes, sizeIn } from "./locations.js";
import { openActivity } from "./activity.js";

/** Downloads seen since the bar last emptied, by mod name. */
const downloads = new Map();
/** Hides the overall bar a moment after the last download ends. */
let hideTimer = null;
/** Lets the downloads of one lock add up, though they run one after another. */
const LINGER_MS = 1500;
/** How long a job that's gone quiet without finishing (one that failed,
 * say) stays up. */
const QUIET_MS = 20000;
/** A job is only shown once it's taken this long, so a deploy with nothing
 * to download doesn't flash its stages by. */
const SHOW_AFTER_MS = 300;
/** How far back download speed is worked out over. */
const SPEED_WINDOW_MS = 5000;
/** How long a stage has to run before saying how long it has left. */
const ESTIMATE_AFTER_MS = 3000;

/** The stages in the order a job goes through them. */
const STAGES = ["resolving", "downloading", "gameFiles", "setUp", "applying"];
/** The stages that download, and so have sizes and speeds. */
const DOWNLOADS = new Set(["downloading", "gameFiles"]);

/**
 * The job running, if there is one: `stages`, its stages so far by name,
 * each `{ p, started, samples }` (the last `progress` event, when it
 * started and recent `[time, bytes]` for the speed), `current`, the name of
 * the one last heard from, and `started`.
 */
let job = null;
let jobTimer = null;
let showTimer = null;
/** Whether a redraw's waiting for the next frame. */
let drawing = false;

listen("patchwork://event", ({ payload: e }) => {
  if (e.kind === "progress") {
    onProgress(e);
  } else if (e.kind === "downloading") {
    clearTimeout(hideTimer);
    downloads.set(e.name, { downloaded: e.downloaded, total: e.total ?? null, done: false });
    showRows(e.name);
    if (!job) showOverall();
  } else if (e.kind === "downloaded") {
    const d = downloads.get(e.name);
    if (!d) return;
    d.done = true;
    clearRows(e.name);
    if (!job) showOverall();
    if ([...downloads.values()].every((d) => d.done)) {
      clearTimeout(hideTimer);
      hideTimer = setTimeout(finishDownloads, LINGER_MS);
    }
  }
});

/** Whether a job's progress is showing, so what each step of it says
 *  needn't be (see deploy.js). */
export const jobShowing = () => !!job?.shown;

// The job

function onProgress(e) {
  const now = performance.now();
  if (!job) {
    job = { stages: new Map(), current: null, started: now, shown: false };
    clearTimeout(showTimer);
    showTimer = setTimeout(() => {
      if (!job) return;
      job.shown = true;
      draw();
    }, SHOW_AFTER_MS);
  }
  let stage = job.stages.get(e.stage);
  // started again, as a second pass of a lock does
  if (!stage || (e.done === 0 && e.bytes === 0 && finished(stage.p) && e.total > 0)) {
    stage = { started: now, samples: [] };
    job.stages.set(e.stage, stage);
  }
  stage.p = e;
  if (DOWNLOADS.has(e.stage)) {
    stage.samples.push([now, e.bytes]);
    while (stage.samples.length > 2 && now - stage.samples[0][0] > SPEED_WINDOW_MS) stage.samples.shift();
  }
  job.current = e.stage;
  // done once every stage is and nothing more comes for a moment, or if
  // it goes quiet partway (failing, say)
  clearTimeout(jobTimer);
  const done = [...job.stages.values()].every((s) => finished(s.p));
  jobTimer = setTimeout(endJob, done ? LINGER_MS : QUIET_MS);
  if (job.shown) draw();
}

const finished = (p) => p.done >= p.total;

function endJob() {
  clearTimeout(showTimer);
  clearTimeout(jobTimer);
  job = null;
  $("#job-progress").hidden = true;
  $("#job-section").hidden = true;
  $("#job-stages").replaceChildren();
  if ([...downloads.values()].some((d) => !d.done)) showOverall();
  else finishDownloads();
}

/** Redraws the job's progress at the next frame, however many events come
 *  before it. */
function draw() {
  if (drawing) return;
  drawing = true;
  requestAnimationFrame(() => {
    drawing = false;
    if (!job?.shown) return;
    drawStatus();
    drawStages();
  });
}

/** How far stage `p` has got, from 0 to 1, or null if there's no telling. */
function stageFraction(p) {
  if (p.totalBytes) return Math.min(1, p.bytes / p.totalBytes);
  if (p.total) return Math.min(1, p.done / p.total);
  return null;
}

/** Bytes a second the stage's downloading at lately, if it is. */
function speed(stage) {
  const s = stage.samples;
  if (s.length < 2) return null;
  const [t0, b0] = s[0];
  const [t1, b1] = s.at(-1);
  if (t1 - t0 < 500) return null;
  return ((b1 - b0) * 1000) / (t1 - t0);
}

/** Milliseconds the stage has left, if it can be told. */
function timeLeft(stage, now) {
  const p = stage.p;
  const ran = now - stage.started;
  if (ran < ESTIMATE_AFTER_MS || finished(p)) return null;
  if (p.totalBytes) {
    const rate = speed(stage);
    return rate ? ((p.totalBytes - p.bytes) / rate) * 1000 : null;
  }
  // an item at a time, as fast as they've gone so far
  if (!p.done || p.stage === "resolving") return null;
  return ((p.total - p.done) * ran) / p.done;
}

function leftText(ms) {
  const seconds = Math.ceil(ms / 1000);
  if (seconds < 60) return t("job-left-seconds", { seconds: Math.max(5, Math.ceil(seconds / 5) * 5) });
  return t("job-left-minutes", { minutes: Math.round(seconds / 60) });
}

/** What's to say of a stage: its name, then how far it's got, as parts. */
function describe(stage, now) {
  const p = stage.p;
  const name = t(`job-stage-${p.stage}`);
  const count =
    p.stage === "setUp"
      ? t("job-steps", { done: p.done, total: p.total })
      : p.total
        ? t("job-count", { done: p.done, total: p.total })
        : "";
  let size = "";
  if (DOWNLOADS.has(p.stage) && (p.bytes || p.totalBytes)) {
    size = p.totalBytes
      ? t("size-of", { done: sizeIn(p.bytes, p.totalBytes), total: sizeIn(p.totalBytes, p.totalBytes) })
      : t("job-size-so-far", { done: megabytes(p.bytes) });
  }
  const rate = DOWNLOADS.has(p.stage) && !finished(p) ? speed(stage) : null;
  const left = timeLeft(stage, now);
  const trouble = [
    p.waiting ? t("job-waiting", { count: p.waiting }) : "",
    p.failed ? t("job-failed", { count: p.failed }) : "",
  ].filter(Boolean);
  return {
    name,
    count,
    size,
    speed: rate ? t("job-speed", { speed: sizeIn(rate, rate) }) : "",
    left: left === null ? "" : leftText(left),
    trouble: trouble.join(", "),
  };
}

function drawStatus() {
  const stage = job.stages.get(job.current);
  if (!stage) return;
  const parts = describe(stage, performance.now());
  const el = $("#job-progress");
  for (const key of ["stage", "count", "size", "speed", "left", "trouble"]) {
    const part = el.querySelector(`.job-${key}`);
    const text = key === "stage" ? parts.name : parts[key];
    part.textContent = text;
    part.hidden = !text;
  }
  el.classList.toggle("has-trouble", !!parts.trouble);
  el.hidden = false;
  const text = [parts.name, parts.count, parts.size, parts.speed, parts.left, parts.trouble]
    .filter(Boolean)
    .join(" · ");
  el.title = t("job-progress-title", { progress: text });
  const bar = $("#download-progress");
  const value = stageFraction(stage.p);
  setBar(bar, finished(stage.p) ? 1 : value);
  bar.setAttribute("aria-valuenow", String(Math.round((value ?? 0) * 100)));
  bar.setAttribute("aria-valuetext", text);
  bar.title = text;
  bar.hidden = false;
}

/** The job's stages, on the Activity page, in the order they come. */
function drawStages() {
  const now = performance.now();
  const rows = STAGES.filter((s) => job.stages.has(s)).map((name) => {
    const stage = job.stages.get(name);
    const done = finished(stage.p) && name !== job.current;
    const parts = describe(stage, now);
    const detail = done
      ? [t("job-done"), parts.count, parts.size, parts.trouble]
      : [parts.count, parts.size, parts.speed, parts.left, parts.trouble];
    const li = h(
      "li",
      {
        class: `row job-stage${done ? " done" : ""}${name === job.current ? " current" : ""}`,
        "data-stage": name,
        role: "progressbar",
        "aria-label": parts.name,
      },
      h("span", { class: "job-stage-mark", "aria-hidden": "true" }, done ? "✓" : name === job.current ? "●" : "○"),
      h("span", { class: "name" }, parts.name),
      h("span", { class: "muted progress-text" }, detail.filter(Boolean).join(" · ")),
    );
    if (!done) {
      const value = stageFraction(stage.p);
      setBar(li, value);
      li.setAttribute("aria-valuenow", String(Math.round((value ?? 0) * 100)));
    }
    return li;
  });
  $("#job-stages").replaceChildren(...rows);
  $("#job-section").hidden = !rows.length;
}

$("#job-progress").addEventListener("click", () => openActivity());

// Each mod's download

/** How far one download has got, from 0 to 1, or null if there's no telling. */
function fraction(d) {
  if (d.done) return 1;
  if (!d.total) return null;
  return Math.min(1, d.downloaded / d.total);
}

/** The rows and cards showing the mod named `name`, in any of its lists. */
const rowsOf = (name) =>
  document.querySelectorAll(
    `#tab-mods :is(.mod-row, .mod-card)[data-name="${CSS.escape(name)}"]`,
  );

function setBar(el, value) {
  el.classList.add("downloading");
  el.classList.toggle("indeterminate", value === null);
  el.style.setProperty("--pw-download-progress", String(value ?? 0));
}

function clearBar(el) {
  el.classList.remove("downloading", "indeterminate");
  el.style.removeProperty("--pw-download-progress");
}

// Rows can be drawn again mid-download, so they're found afresh on every
// event, which come often enough that a new row soon gets its bar back.
function showRows(name) {
  const value = fraction(downloads.get(name));
  for (const row of rowsOf(name)) setBar(row, value);
}

function clearRows(name) {
  for (const row of rowsOf(name)) clearBar(row);
}

// Downloads outside a job

/**
 * Shows all the downloads together: by bytes when every size is known, or
 * else by how many there are, each counting as far as it's got.
 */
function showOverall() {
  const all = [...downloads.values()];
  if (!all.length) return;
  const bar = $("#download-progress");
  const sized = all.every((d) => d.total);
  const downloaded = all.reduce((sum, d) => sum + (d.done && d.total ? d.total : d.downloaded), 0);
  let value;
  if (sized) {
    const total = all.reduce((sum, d) => sum + d.total, 0);
    value = total ? downloaded / total : 0;
    bar.title = t("downloads-overall", {
      finished: all.filter((d) => d.done).length,
      count: all.length,
      done: megabytes(downloaded),
      total: megabytes(total),
    });
  } else {
    value = all.reduce((sum, d) => sum + (fraction(d) ?? 0), 0) / all.length;
    bar.title = t("downloads-overall-unsized", {
      finished: all.filter((d) => d.done).length,
      count: all.length,
      done: megabytes(downloaded),
    });
  }
  bar.setAttribute("aria-valuenow", String(Math.round(value * 100)));
  bar.setAttribute("aria-valuetext", bar.title);
  // nothing's known about any of them yet
  setBar(bar, value === 0 && all.every((d) => fraction(d) === null) ? null : value);
  bar.hidden = false;
}

function finishDownloads() {
  downloads.clear();
  if (job) return;
  const bar = $("#download-progress");
  bar.hidden = true;
  clearBar(bar);
}
