// Activity: one place for what's happened and what needs attention, opened
// from the status bar's Activity button (#status-activity) as a page
// (#activity-dialog; see page.js). See docs/design/activity.md.
//
// So far it has events: things that happened, like a deploy, a sync that
// brought changes, the game stopping with an error, or any error said in
// the status bar (which the next message would otherwise replace). Modules
// report them through `activity.event()` in state.js, so they needn't
// import this. An event is:
//
//   { kind,       "deploy", "undeploy", "sync", "game", "error",
//                 "warning" or "download". A warning said while a job ran
//                 goes once the job's outcome lists it among its details.
//     message,    what happened, in a sentence
//     details,    lines under it, like a deploy's warnings (optional): each
//                 a string, or `{ text, failed, title }`
//     summary,    what the details are, shown to open them (optional; by
//                 default "n warnings")
//     failed,     whether it went wrong (optional)
//     unseen,     whether it's news (optional; by default, if it failed or
//                 has details: a deploy you just did isn't news)
//     game, profile   what it's about, by id (optional; by default the
//                 open profile, or for a profile, its game)
//     profileName what that profile's called (optional; by default its
//                 name in the game list)
//     time        when it happened (optional; by default now), for news
//                 from before Patchwork opened, like what background
//                 sync did while it was closed (see daemon.js)
//     action }    a button for it, `{ type, ... }`, whose type names one of
//                 `activity.actions` (optional)
//
// Downloads keep their own history (see downloads.js), which comes into
// Recent through `activity.recent()`, with what's downloading now and
// what's waiting on the browser in their own sections above it
// (#downloads-active, #downloads-waiting). Those entries are news if they
// failed since the page was last open.
//
// Above them all is Needs you: problems, true until they're dealt with,
// like the open profile's issues (see Patchwork::issues) with their fixes,
// what a new mod may need, failed downloads, and what has to be downloaded
// from the browser. Modules give them through `activity.problems()` in
// state.js. Only the open profile's are shown (and the app's own), errors
// first. A mod's ⚠ opens the page at its problems.
//
// Elsewhere, every profile's are (an experiment: see step 5 of the design):
// from the game list, every game's; from a game's overview, that game's;
// and inside a profile, with "Show all profiles" (#activity-all-profiles,
// remembered on this computer). Other profiles' issues come from
// all_problems in main.rs, asked again whenever that changes, when the page
// opens and after one of their fixes; they're grouped by profile, each
// group (li.activity-group, its profile as data-profile) with Open. The
// button's `⚠ n` counts what the page would show.
//
// The button shows `⚠ n` while there are problems (.error if one is an
// error), how many events are news until the page is opened, and `↓ n`
// while downloads run or wait on the user; just "Activity" with none of
// those. A newer event just like the last one of its kind about the same thing (a
// sync warning the same again, say) moves that one up rather than adding
// another, so the same news doesn't come twice. The latest events are kept
// across restarts in patchwork's data folder (see activitystore.js).

import { activity, errorText, invoke, state } from "./state.js";
import { $, ago, h } from "./dom.js";
import { openPage } from "./page.js";
import { openGame } from "./games.js";
import { issueAction, openProfile } from "./profile.js";
import { go, reopens } from "./nav.js";
import { revealMod } from "./mods.js";
import { lang, t } from "./i18n.js";
import { keep, kept } from "./activitystore.js";

/** How many events are kept. */
const KEPT = 100;
/** How long before a deploy's (or sync's) outcome the warnings it repeats
 * may have been said. */
const WARNINGS_FOR = 30 * 60 * 1000;

/** When the page was last open, for whether other sources' entries are news. */
let seenAt = Number(kept.seen) || Date.now();
/** What `seenAt` was when the page was opened, so what was news then stays
 * marked while it's open. */
let shownSince = seenAt;

function markSeen() {
  seenAt = Date.now();
  // failing only means failures stand out again next time
  keep({ seen: seenAt });
}

/** Which of Recent the page shows: "all" or "failed". */
let filter = "all";

/** The events, newest first. */
let events = Array.isArray(kept.events) ? kept.events : [];

function save() {
  // failing only means they're gone after a restart
  keep({ events });
}

/** Profile `id` as the game list has it, or undefined (also before the
 * game list has loaded). */
const profileNamed = (id) => state.overview?.profiles.find((p) => p.id === id);
/** Game `id`, the same way. */
const gameNamed = (id) => state.overview?.games.find((g) => g.id === id);

/** Whether two events say the same thing about the same thing. */
const same = (a, b) =>
  a.kind === b.kind &&
  a.game === b.game &&
  a.profile === b.profile &&
  a.message === b.message &&
  JSON.stringify(a.details) === JSON.stringify(b.details);

/** Adds event `e` (see the top of this file). */
function record(e) {
  const profileId = "profile" in e ? e.profile : state.profile?.id;
  const profile = profileId ? profileNamed(profileId) : undefined;
  const details = e.details ?? [];
  const failed = !!e.failed;
  const event = {
    time: new Date(e.time ?? Date.now()).toISOString(),
    kind: e.kind,
    game: e.game ?? profile?.game ?? ("profile" in e && !e.profile && e.kind === "sync" ? null : state.game),
    profile: profileId ?? null,
    // as it was called then, in case it's renamed or deleted since
    profileName: profile?.name ?? e.profileName ?? null,
    message: e.message,
    details,
    failed,
    unseen: e.unseen ?? (failed || details.length > 0),
    action: e.action ?? null,
  };
  // a job's warnings, said as it ran, are among its outcome's details now
  if (details.length) {
    const said = new Set(details.map((d) => (typeof d === "string" ? d : d.text)));
    const since = Date.parse(event.time) - WARNINGS_FOR;
    events = events.filter((o) => !(o.kind === "warning" && said.has(o.message) && Date.parse(o.time) >= since));
  }
  const last = events.find((o) => o.kind === event.kind && o.game === event.game && o.profile === event.profile);
  if (last && same(last, event)) {
    events.splice(events.indexOf(last), 1);
    // not news twice, unless it was news nobody's seen yet
    event.unseen = last.unseen;
  }
  events.unshift(event);
  // one from earlier goes in its place
  events.sort((a, b) => Date.parse(b.time) - Date.parse(a.time));
  events.length = Math.min(events.length, KEPT);
  save();
  renderButton();
  if ($("#activity-dialog").open) renderEvents();
}

activity.changed = () => {
  if (scopeKey(scope()) !== asked) fetchEveryone();
  renderButton();
  if ($("#activity-dialog").open) {
    renderProblems();
    renderEvents();
  }
};
activity.open = (options) => openActivity(options);

/** The entries other modules gave Recent (see `activity.recent()`), shaped
 * like events. They're news if they failed since the page was last open,
 * or, while it's open, since before it was. */
function sourced() {
  const open = $("#activity-dialog").open;
  return Object.values(activity.sources).flatMap(({ entries }) =>
    entries.map((e) => {
      const profile = e.profile ? profileNamed(e.profile) : undefined;
      const time = Date.parse(e.time);
      return {
        ...e,
        game: e.game ?? profile?.game ?? null,
        profile: e.profile ?? null,
        profileName: profile?.name ?? e.profileName ?? null,
        details: e.details ?? [],
        failed: !!e.failed,
        unseen: !!e.failed && time > (open ? shownSince : seenAt),
        action: e.action ?? null,
      };
    }),
  );
}

const RANK = { error: 0, warning: 1, notice: 2 };

/** Whether a profile's Activity shows every profile's problems. */
let showAll = kept.allProfiles === true;

/** Whose problems show: null for the open profile's (and the app's), or
 * every profile's, `{ game }` for one game's only. */
function scope() {
  if (state.profile && !showAll) return null;
  return { game: state.profile ? null : (state.game ?? null) };
}
/** Says what `scope()` covers, for whether all_problems needs asking again:
 * the open profile is in it, since its problems are left out of what that
 * gives (profile.js keeps them up to date). */
const scopeKey = (s) => (s ? `${s.game ?? ""}\0${state.profile?.id ?? ""}` : null);

/** Every profile's issues, as all_problems last gave them: each
 * `{ id, game, issues, error }`. */
let everyone = [];
/** The scope they were last asked for, and how many times they have been,
 * so only the latest answer counts. */
let asked = null;
let asks = 0;

/** Asks main.rs for every profile's problems again, if they're shown. */
async function fetchEveryone() {
  const s = scope();
  asked = scopeKey(s);
  if (!s) return;
  const ask = ++asks;
  let list;
  try {
    list = await invoke("all_problems", { game: s.game });
  } catch (e) {
    list = [{ id: null, game: null, issues: [], error: errorText(e) }];
  }
  if (ask !== asks) return;
  everyone = list;
  activity.changed();
}

/** Profile `pp`'s issue `i` (from all_problems) as a problem. */
const issueProblem = (pp, i) => ({
  severity: i.severity,
  message: i.message,
  kind: i.kind.type,
  profile: pp.id,
  mods: i.mods,
  buttons: () => issueAction({ id: pp.id }, i, { done: fetchEveryone }),
});

/** The problems to show (see `scope()`), errors first. */
function problems() {
  const open = state.profile?.id ?? null;
  const s = scope();
  // profile.js's are the open profile's, even once it's been left
  const live = Object.entries(activity.problemSources).flatMap(([name, list]) =>
    name === "issues" ? list.filter((p) => p.profile === open) : list,
  );
  const inScope = (id) => !s.game || profileNamed(id)?.game === s.game;
  const shown = s
    ? [
        ...live.filter((p) => !p.profile || p.profile === open || inScope(p.profile)),
        ...everyone
          .filter((pp) => pp.id !== open && (!pp.id || inScope(pp.id)))
          .flatMap((pp) =>
            pp.error
              ? [
                  {
                    severity: "warning",
                    kind: "unchecked",
                    profile: pp.id,
                    message: pp.id ? t("activity-check-failed", { error: pp.error }) : pp.error,
                  },
                ]
              : pp.issues.map((i) => issueProblem(pp, i)),
          ),
      ]
    : live.filter((p) => !p.profile || p.profile === open);
  return shown.sort((a, b) => (RANK[a.severity] ?? 1) - (RANK[b.severity] ?? 1));
}

/** Everything in Recent, newest first. */
const recent = () =>
  [...events, ...sourced()].sort((a, b) => Date.parse(b.time) - Date.parse(a.time));

// The status bar's button.

/** Says on #status-activity how many problems there are, how many events
 * are news, and how many downloads are running or waiting. */
function renderButton() {
  const button = $("#status-activity");
  const needs = problems();
  const errors = needs.filter((p) => p.severity === "error").length;
  const problemCount = button.querySelector(".activity-problems");
  problemCount.textContent = needs.length ? `\u26a0 ${needs.length}` : "";
  problemCount.hidden = !needs.length;
  button.classList.toggle("error", errors > 0);
  const open = $("#activity-dialog").open;
  const news = [...events.filter((e) => e.unseen), ...(open ? [] : sourced().filter((e) => e.unseen))];
  const count = button.querySelector(".activity-count");
  count.textContent = news.length ? String(news.length) : "";
  count.hidden = !news.length;
  const busy = activity.busy;
  const downloads = button.querySelector(".activity-downloads");
  downloads.textContent = busy ? `\u2193 ${busy}` : "";
  downloads.hidden = !busy;
  button.classList.toggle("unseen", news.length > 0);
  // a failure among them stands out more
  button.classList.toggle("failed", news.some((e) => e.failed));
  button.querySelector(".activity-label").hidden = !!(needs.length || busy || news.length);
  const lines = [];
  if (needs.length) {
    lines.push(t("status-activity-problems", { count: needs.length, errors, message: needs[0].message }));
  }
  if (busy) lines.push(t("status-activity-downloads", { count: busy }));
  if (news.length) lines.push(t("status-activity-news", { count: news.length, message: news[0].message }));
  button.title = lines.join("\n") || t("status-activity-title");
}

$("#status-activity").addEventListener("click", () => {
  const dialog = $("#activity-dialog");
  if (dialog.open) return dialog.close();
  openActivity();
});

// An error in the status bar shows only its first line, cut short; it opens
// here, where the whole of it is kept (see state.js's status).
const statusText = $("#status");
const openFromStatus = () => {
  if (statusText.classList.contains("opens")) openActivity();
};
statusText.addEventListener("click", openFromStatus);
statusText.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" && e.key !== " ") return;
  e.preventDefault();
  openFromStatus();
});

/** Opens the Activity page, at mod `mod`'s problems if given. What was news
 * shows as such until it's next opened, but stops counting on the button
 * straight away. */
export function openActivity({ mod } = {}) {
  const dialog = $("#activity-dialog");
  if (!dialog.open) {
    shownSince = seenAt;
    showing = PAGE;
  }
  fetchEveryone();
  renderProblems();
  renderEvents();
  openPage(dialog);
  reopens(dialog, () => openActivity({ mod }));
  markSeen();
  for (const e of events) e.unseen = false;
  save();
  renderButton();
  if (mod) showProblemsOf(mod);
}

/** Scrolls to mod `name`'s problems and marks them for a moment. */
function showProblemsOf(name) {
  const open = state.profile?.id ?? "";
  const rows = [...$("#activity-problems").querySelectorAll(".activity-problem")].filter(
    (li) => (li.dataset.profile ?? "") === open && problemMods.get(li)?.includes(name),
  );
  rows[0]?.scrollIntoView({ block: "center" });
  for (const li of rows) {
    li.classList.remove("revealed");
    // read, so taking the class off and on again starts it over
    void li.offsetWidth;
    li.classList.add("revealed");
  }
}

// Failures while it was open have been seen too.
$("#activity-dialog").addEventListener("close", () => {
  markSeen();
  renderButton();
});

// The page.
//
// Each entry, in Needs you or Recent, starts with a mark saying how it went
// (.activity-mark: ✕ failed, ! warned or a problem, ✓ done, i a notice), so
// its colour is in one place and the text stays plain. What it's about (its
// kind, then its profile as a link to it, and its game when that's not the
// one open) is a line under it, and Recent's time is at the right.

/** The mark at the start of an entry, as `status` says: "failed", "warned",
 * "done", "error", "warning" or "notice". */
const MARKS = { failed: "✕", error: "✕", warned: "!", warning: "!", done: "✓", notice: "i" };
const mark = (status) => h("span", { class: `activity-mark ${status}`, "aria-hidden": "true" }, MARKS[status] ?? "");

/** Opens the profile (or game) event `e` is about. */
function openAbout(e) {
  $("#activity-dialog").close();
  const profile = e.profile && profileNamed(e.profile);
  const game = profile?.game ?? e.game;
  go(() =>
    profile
      ? profile.game === state.game
        ? openProfile(profile.id)
        : openGame(profile.game, profile.id)
      : openGame(game),
  ).catch(() => {});
}

/** What entry `e` is about, for the line under it: its profile, a link to
 * it unless it's open already, then its game unless that's the one open. */
function about(e) {
  const profile = e.profile && profileNamed(e.profile);
  const game = gameNamed(profile?.game ?? e.game);
  const parts = [];
  const name = profile?.name ?? e.profileName;
  const target = profile ? state.profile?.id !== profile.id : !e.profile && game && state.game !== game.id;
  const link = (text) =>
    h(
      "button",
      { type: "button", class: "link", title: t("activity-go-to", { name: text }), onclick: () => openAbout(e) },
      text,
    );
  if (name) parts.push(profile && target ? link(name) : h("span", {}, name));
  if (game && state.game !== game.id) parts.push(!name && target ? link(game.name) : h("span", {}, game.name));
  return parts;
}

/** The line under an entry: `first` (its kind, say), then what it's about. */
const metaLine = (first, parts) =>
  h(
    "div",
    { class: "activity-meta" },
    ...[first ? h("span", {}, first) : null, ...parts]
      .filter(Boolean)
      .flatMap((p, i) => (i ? [h("span", { class: "sep", "aria-hidden": "true" }, "·"), p] : [p])),
  );

/** Event `e`'s action as a button, if it has one. */
function actionButton(e) {
  const action = e.action && activity.actions[e.action.type];
  if (!action || action.hidden?.(e.action, e)) return null;
  const busy = !!action.disabled?.(e.action, e);
  return h(
    "button",
    {
      type: "button",
      disabled: busy,
      title: action.title ?? "",
      onclick: () => action.run(e.action, e)?.catch?.(() => {}),
    },
    busy && action.busyLabel ? action.busyLabel : action.label,
  );
}

/** When event `e` happened: how long ago if it was today, else the time of
 * day (its day is the heading above it). */
function when(e) {
  const date = new Date(e.time);
  const today = dayOf(Date.now()) === dayOf(e.time);
  return h(
    "time",
    { class: "activity-time", datetime: e.time, title: date.toLocaleString(lang) },
    today ? ago(e.time) : date.toLocaleTimeString(lang, { hour: "numeric", minute: "2-digit" }),
  );
}

/** How event `e` went, for its mark: details without a summary of their own
 * are warnings. */
const outcome = (e) => (e.failed ? "failed" : e.details.length && !e.summary ? "warned" : "done");

/** Event `e`'s row, with `more` like it folded in under it. */
function eventRow(e, more = []) {
  const status = outcome(e);
  const classes = ["activity-event", status];
  if (e.unseen || more.some((m) => m.unseen)) classes.push("unseen");
  const count = e.details.length;
  return h(
    "li",
    { class: classes.join(" "), "data-kind": e.kind },
    mark(status),
    h(
      "div",
      { class: "activity-body" },
      h("div", { class: "activity-line" }, h("span", { class: "activity-message" }, e.message), actionButton(e)),
      metaLine(t("activity-kind", { kind: e.kind }), about(e)),
      count
        ? h(
            "details",
            { class: "activity-details", open: e.unseen },
            h("summary", {}, e.summary ?? t("activity-warnings", { count })),
            h("ul", { class: "warnings" }, ...e.details.map(detailRow)),
          )
        : null,
      more.length
        ? h(
            "details",
            { class: "activity-details" },
            h("summary", {}, t("activity-more-alike", { count: more.length })),
            h("ul", { class: "warnings" }, ...more.map((m) => h("li", {}, m.message))),
          )
        : null,
    ),
    when(e),
  );
}

/** One of an event's details: a line, or `{ text, failed, title }`. */
function detailRow(d) {
  if (typeof d === "string") return h("li", {}, d);
  return h("li", { class: d.failed ? "failed" : "", title: d.title ?? "" }, d.text);
}

// Needs you.

/** Which mods each problem's row is about. */
const problemMods = new WeakMap();

/** Closes the page and shows mod `name` in the list. */
function goToMod(name) {
  $("#activity-dialog").close();
  revealMod(name);
}

function problemRow(p) {
  const mods = p.mods ?? [];
  // only the open profile's mods are in the list to go to
  const here = !p.profile || p.profile === state.profile?.id;
  const dismiss =
    p.dismiss &&
    h(
      "button",
      {
        type: "button",
        class: "dismiss",
        title: t("activity-dismiss"),
        "aria-label": t("activity-dismiss"),
        onclick: () => p.dismiss(),
      },
      "×",
    );
  const buttons = [p.buttons?.() ?? []].flat().filter(Boolean);
  const li = h(
    "li",
    { class: "activity-problem", "data-severity": p.severity, "data-kind": p.kind ?? "", "data-profile": p.profile ?? "" },
    mark(p.severity),
    h(
      "div",
      { class: "activity-body" },
      h("div", { class: "activity-line" }, h("span", { class: "activity-message" }, p.message), dismiss),
      mods.length
        ? h(
            "div",
            { class: "activity-mods" },
            ...mods.flatMap((name, i) => [
              i ? ", " : "",
              !here
                ? name
                : h(
                    "button",
                    { type: "button", class: "link", title: t("activity-show-mod", { mod: name }), onclick: () => goToMod(name) },
                    name,
                  ),
            ]),
          )
        : null,
      buttons.length ? h("div", { class: "row activity-actions" }, ...buttons) : null,
    ),
  );
  problemMods.set(li, mods);
  return li;
}

/** Problems `list` by profile, for every profile's: the app's first, then
 * the open profile's, then the rest by game and name. */
function groups(list) {
  const open = state.profile?.id;
  const byProfile = new Map();
  for (const p of list) {
    const id = p.profile ?? null;
    if (!byProfile.has(id)) byProfile.set(id, []);
    byProfile.get(id).push(p);
  }
  const order = (id) => {
    if (!id) return ["0"];
    if (id === open) return ["1"];
    const profile = profileNamed(id);
    return ["2", gameNamed(profile?.game)?.name ?? "", profile?.name ?? ""];
  };
  const compare = (a, b) => {
    const [x, y] = [order(a), order(b)];
    for (let i = 0; i < Math.max(x.length, y.length); i++) {
      const c = (x[i] ?? "").localeCompare(y[i] ?? "", lang);
      if (c) return c;
    }
    return 0;
  };
  return [...byProfile].sort(([a], [b]) => compare(a, b));
}

/** One profile's problems, for every profile's, with Open to go to it: under
 * its game's name when that game isn't open, else its own. */
function groupRow([id, list]) {
  const profile = id && profileNamed(id);
  const game = profile && gameNamed(profile.game);
  // Outside the profile's game, the game leads; its profile is said only
  // if the game has others, since every game's first is just "Default".
  const otherGame = game && state.game !== game.id;
  const siblings = otherGame && state.overview.profiles.some((p) => p.game === game.id && p.id !== id);
  const name = !id ? t("activity-patchwork") : profile ? (otherGame ? game.name : profile.name) : t("activity-gone");
  const sub = otherGame && siblings ? t("activity-group-profile", { name: profile.name }) : null;
  const open =
    profile &&
    id !== state.profile?.id &&
    h(
      "button",
      {
        type: "button",
        class: "link",
        title: t("activity-go-to", { name: profile.name }),
        onclick: () => openAbout({ profile: id }),
      },
      t("activity-open"),
    );
  return h(
    "li",
    { class: "activity-group", "data-profile": id ?? "" },
    h(
      "div",
      { class: "row activity-group-header" },
      h("h4", {}, name),
      sub ? h("span", { class: "muted" }, sub) : null,
      open,
    ),
    h("ul", { class: "activity-problems-list" }, ...list.map(problemRow)),
  );
}

function renderProblems() {
  const list = problems();
  $("#activity-problems").replaceChildren(...(scope() ? groups(list).map(groupRow) : list.map(problemRow)));
  $("#activity-needs").hidden = !list.length && $("#downloads-waiting").hidden;
  const count = $("#activity-needs-count");
  count.textContent = list.length ? list.length.toLocaleString(lang) : "";
  count.hidden = !list.length;
  count.title = t("activity-needs-count-title", { count: list.length });
  count.classList.toggle("error", list.some((p) => p.severity === "error"));
  const all = $("#activity-all");
  all.hidden = !state.profile;
  $("#activity-all-profiles").checked = showAll;
}

$("#activity-all-profiles").addEventListener("change", (e) => {
  showAll = e.target.checked;
  keep({ allProfiles: showAll });
  activity.changed();
});

// Recent.
//
// Grouped by day, newest first. Three or more events in a row that are
// alike (the same kind, about the same thing, gone the same way, with
// nothing more to them) fold into the first, the rest listed under it. Only
// the latest are shown at first, with Show older for the rest.

/** How many rows Recent shows at first, and how many more Show older adds. */
const PAGE = 25;
let showing = PAGE;

/** The start of the day `time` is in, here. */
function dayOf(time) {
  const d = new Date(time);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

/** A heading for the day starting at `day`. */
function dayTitle(day) {
  const now = new Date();
  if (day === dayOf(now)) return t("activity-today");
  if (day === new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime()) return t("activity-yesterday");
  const date = new Date(day);
  return date.toLocaleDateString(lang, {
    weekday: "long",
    month: "long",
    day: "numeric",
    ...(date.getFullYear() === now.getFullYear() ? {} : { year: "numeric" }),
  });
}

/** Whether `a` and `b` could fold into one row. */
const alike = (a, b) =>
  a.kind === b.kind &&
  a.profile === b.profile &&
  a.game === b.game &&
  a.failed === b.failed &&
  !a.details.length &&
  !b.details.length &&
  !a.action &&
  !b.action &&
  dayOf(a.time) === dayOf(b.time);

/** Events `list` as rows: each `[event, more]`, `more` being those folded
 * into it. */
function fold(list) {
  const runs = [];
  for (const e of list) {
    const run = runs.at(-1);
    if (run && alike(run[0], e)) run.push(e);
    else runs.push([e]);
  }
  return runs.flatMap((run) => (run.length >= 3 ? [[run[0], run.slice(1)]] : run.map((e) => [e, []])));
}

function renderEvents() {
  const all = recent();
  const shown = filter === "failed" ? all.filter((e) => e.failed) : all;
  const rows = fold(shown);
  const days = new Map();
  for (const row of rows.slice(0, showing)) {
    const day = dayOf(row[0].time);
    if (!days.has(day)) days.set(day, []);
    days.get(day).push(row);
  }
  $("#activity-events").replaceChildren(
    ...[...days].map(([day, list]) =>
      h(
        "li",
        { class: "activity-day" },
        h("h4", { class: "activity-day-title" }, dayTitle(day)),
        h("ul", { class: "activity-day-events" }, ...list.map(([e, more]) => eventRow(e, more))),
      ),
    ),
  );
  const older = $("#activity-older");
  older.hidden = rows.length <= showing;
  older.textContent = t("activity-show-older", { count: rows.length - showing });
  const empty = $("#activity-empty");
  empty.hidden = shown.length > 0;
  empty.textContent =
    filter === "failed" && all.length
      ? t("activity-empty-failed")
      : t("activity-empty");
  $("#activity-clear").hidden = !all.length;
  $("#activity-filter").hidden = !all.length;
}

$("#activity-older").addEventListener("click", () => {
  showing += PAGE;
  renderEvents();
});

for (const tab of $("#activity-filter").querySelectorAll("[data-filter]")) {
  tab.addEventListener("click", () => {
    filter = tab.dataset.filter;
    for (const t of $("#activity-filter").querySelectorAll("[data-filter]")) {
      t.setAttribute("aria-selected", String(t === tab));
    }
    renderEvents();
  });
}

$("#activity-dialog .back").addEventListener("click", () => $("#activity-dialog").close());

$("#activity-clear").addEventListener("click", async () => {
  events = [];
  save();
  renderButton();
  renderEvents();
  for (const source of Object.values(activity.sources)) {
    try {
      await source.clear?.();
    } catch {
      // it's said why
    }
  }
});

// From now on events come straight here; any from before this loaded first.
activity.event = record;
for (const e of activity.early.splice(0)) record(e);
renderButton();
