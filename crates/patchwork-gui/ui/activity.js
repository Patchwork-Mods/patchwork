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
//   { kind,       "deploy", "undeploy", "sync", "game", "error" or
//                 "download"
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
// across restarts in localStorage.

import { activity, errorText, invoke, state } from "./state.js";
import { $, ago, h } from "./dom.js";
import { openPage } from "./page.js";
import { openGame } from "./games.js";
import { issueAction, openProfile } from "./profile.js";
import { go } from "./nav.js";
import { revealMod } from "./mods.js";
import { lang } from "./i18n.js";

/** How many events are kept. */
const KEPT = 100;
const STORE_KEY = "patchwork.activity";
/** When the page was last open, for whether other sources' entries are news. */
const SEEN_KEY = "patchwork.activitySeen";

let seenAt = (() => {
  try {
    // the Downloads page's, from before it was part of Activity
    return Number(localStorage.getItem(SEEN_KEY) ?? localStorage.getItem("patchwork.downloadsSeen")) || Date.now();
  } catch {
    return Date.now();
  }
})();
/** What `seenAt` was when the page was opened, so what was news then stays
 * marked while it's open. */
let shownSince = seenAt;

function markSeen() {
  seenAt = Date.now();
  try {
    localStorage.setItem(SEEN_KEY, String(seenAt));
  } catch {
    // only means failures stand out again next time
  }
}

/** Which of Recent the page shows: "all" or "failed". */
let filter = "all";

/** The events, newest first. */
let events = (() => {
  try {
    const kept = JSON.parse(localStorage.getItem(STORE_KEY) ?? "[]");
    return Array.isArray(kept) ? kept : [];
  } catch {
    return [];
  }
})();

function save() {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(events));
  } catch {
    // only means they're gone after a restart
  }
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

const ALL_KEY = "patchwork.activityAllProfiles";
/** Whether a profile's Activity shows every profile's problems. */
let showAll = (() => {
  try {
    return localStorage.getItem(ALL_KEY) === "1";
  } catch {
    return false;
  }
})();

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
                    message: pp.id ? `Couldn't check for problems: ${pp.error}` : pp.error,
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
    const what = errors
      ? `${needs.length} problem${needs.length === 1 ? "" : "s"}, ${errors} stopping a deploy`
      : `${needs.length} thing${needs.length === 1 ? "" : "s"} to look at`;
    lines.push(`${what}: ${needs[0].message}${needs.length > 1 ? " …" : ""}`);
  }
  if (busy) lines.push(`${busy} download${busy === 1 ? "" : "s"} running or waiting on you`);
  if (news.length) lines.push(`${news.length} new: ${news[0].message}${news.length > 1 ? " …" : ""}`);
  button.title = lines.join("\n") || "Activity: what's happened lately, and what needs you";
}

$("#status-activity").addEventListener("click", () => {
  const dialog = $("#activity-dialog");
  if (dialog.open) return dialog.close();
  openActivity();
});

/** Opens the Activity page, at mod `mod`'s problems if given. What was news
 * shows as such until it's next opened, but stops counting on the button
 * straight away. */
export function openActivity({ mod } = {}) {
  const dialog = $("#activity-dialog");
  if (!dialog.open) shownSince = seenAt;
  fetchEveryone();
  renderProblems();
  renderEvents();
  openPage(dialog);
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

const kindNames = {
  deploy: "Deploy",
  undeploy: "Undeploy",
  sync: "Sync",
  game: "Game",
  error: "Error",
  download: "Download",
};

/** Where an event happened: its game and profile, as far as it says. */
function where(e) {
  const parts = [];
  const game = e.game && gameNamed(e.game)?.name;
  if (e.profileName) parts.push(e.profileName);
  if (game) parts.push(game);
  return parts.join(" · ");
}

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

/** The buttons for event `e`: its action, and Open for what it's about. */
function buttons(e) {
  const out = [];
  const action = e.action && activity.actions[e.action.type];
  if (action && !action.hidden?.(e.action, e)) {
    const busy = !!action.disabled?.(e.action, e);
    out.push(
      h(
        "button",
        {
          type: "button",
          disabled: busy,
          title: action.title ?? "",
          onclick: () => action.run(e.action, e)?.catch?.(() => {}),
        },
        busy && action.busyLabel ? action.busyLabel : action.label,
      ),
    );
  }
  const profile = e.profile && profileNamed(e.profile);
  const showing = profile ? state.profile?.id === profile.id : !e.profile && e.game && state.game === e.game;
  if ((profile || (!e.profile && e.game && gameNamed(e.game))) && !showing) {
    out.push(
      h(
        "button",
        {
          type: "button",
          class: "link",
          title: `Go to ${profile ? profile.name : gameNamed(e.game).name}`,
          onclick: () => openAbout(e),
        },
        "Open",
      ),
    );
  }
  return out;
}

function eventRow(e) {
  const classes = ["activity-event"];
  if (e.failed) classes.push("failed");
  else if (e.details.length) classes.push("warned");
  if (e.unseen) classes.push("unseen");
  const place = where(e);
  const count = e.details.length;
  return h(
    "li",
    { class: classes.join(" "), "data-kind": e.kind },
    h(
      "div",
      { class: "row activity-line" },
      h("span", { class: "activity-kind badge" }, kindNames[e.kind] ?? e.kind),
      h("span", { class: "activity-message" }, e.message),
      ...buttons(e),
    ),
    h(
      "small",
      { class: "muted activity-meta" },
      place ? `${place} · ` : "",
      h("time", { datetime: e.time, title: new Date(e.time).toLocaleString(lang) }, ago(e.time)),
    ),
    count
      ? h(
          "details",
          { class: "activity-details", open: e.unseen },
          h("summary", {}, e.summary ?? `${count} warning${count === 1 ? "" : "s"}`),
          h("ul", { class: "warnings" }, ...e.details.map(detailRow)),
        )
      : null,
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
        title: "Dismiss",
        "aria-label": "Dismiss",
        onclick: () => p.dismiss(),
      },
      "\u00d7",
    );
  const li = h(
    "li",
    { class: `activity-problem ${p.severity}`, "data-kind": p.kind ?? "", "data-profile": p.profile ?? "" },
    h(
      "div",
      { class: "row activity-line" },
      h("span", { class: "activity-message" }, p.message),
      ...[p.buttons?.() ?? []].flat().filter(Boolean),
      dismiss,
    ),
    mods.length
      ? h(
          "small",
          { class: "activity-mods" },
          ...mods.flatMap((name, i) => [
            i ? ", " : "",
            !here
              ? name
              : h(
                  "button",
                  { type: "button", class: "link", title: `Show ${name} in the list`, onclick: () => goToMod(name) },
                  name,
                ),
          ]),
        )
      : null,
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

/** One profile's problems, for every profile's, with Open to go to it. */
function groupRow([id, list]) {
  const profile = id && profileNamed(id);
  const game = profile && gameNamed(profile.game);
  const name = !id ? "Patchwork" : profile ? profile.name : "A profile that's gone";
  const open =
    profile &&
    id !== state.profile?.id &&
    h(
      "button",
      { type: "button", class: "link", title: `Go to ${profile.name}`, onclick: () => openAbout({ profile: id }) },
      "Open",
    );
  return h(
    "li",
    { class: "activity-group", "data-profile": id ?? "" },
    h(
      "div",
      { class: "row activity-group-header" },
      h("h4", {}, name),
      game && state.game !== game.id ? h("small", { class: "muted" }, game.name) : null,
      open,
    ),
    h("ul", { class: "activity-problems-list" }, ...list.map(problemRow)),
  );
}

function renderProblems() {
  const list = problems();
  $("#activity-problems").replaceChildren(...(scope() ? groups(list).map(groupRow) : list.map(problemRow)));
  $("#activity-needs").hidden = !list.length && $("#downloads-waiting").hidden;
  const all = $("#activity-all");
  all.hidden = !state.profile;
  $("#activity-all-profiles").checked = showAll;
}

$("#activity-all-profiles").addEventListener("change", (e) => {
  showAll = e.target.checked;
  try {
    localStorage.setItem(ALL_KEY, showAll ? "1" : "0");
  } catch {
    // only means it's off again next time
  }
  activity.changed();
});

// Recent.

function renderEvents() {
  const all = recent();
  const shown = filter === "failed" ? all.filter((e) => e.failed) : all;
  $("#activity-events").replaceChildren(...shown.map(eventRow));
  const empty = $("#activity-empty");
  empty.hidden = shown.length > 0;
  empty.textContent =
    filter === "failed" && all.length
      ? "Nothing's gone wrong."
      : "Nothing's happened yet. Deploys, syncs, downloads, and anything that goes wrong show up here.";
  $("#activity-clear").hidden = !all.length;
  $("#activity-filter").hidden = !all.length;
}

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
