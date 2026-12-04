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
//     action }    a button for it, `{ type, ... }`, whose type names one of
//                 `activity.actions` (optional)
//
// Downloads keep their own history (see downloads.js), which comes into
// Recent through `activity.recent()`, with what's downloading now and
// what's waiting on the browser in their own sections above it
// (#downloads-active, #downloads-waiting). Those entries are news if they
// failed since the page was last open.
//
// The button shows how many events are news until the page is opened, and
// `↓ n` while downloads run or wait on the user. A newer event just like the last one of its kind about the same thing (a
// sync warning the same again, say) moves that one up rather than adding
// another, so the same news doesn't come twice. The latest events are kept
// across restarts in localStorage.

import { activity, state } from "./state.js";
import { $, ago, h } from "./dom.js";
import { openPage } from "./page.js";
import { openGame } from "./games.js";
import { openProfile } from "./profile.js";
import { go } from "./nav.js";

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
    time: new Date().toISOString(),
    kind: e.kind,
    game: e.game ?? profile?.game ?? ("profile" in e && !e.profile && e.kind === "sync" ? null : state.game),
    profile: profileId ?? null,
    // as it was called then, in case it's renamed or deleted since
    profileName: profile?.name ?? null,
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
  events.length = Math.min(events.length, KEPT);
  save();
  renderButton();
  if ($("#activity-dialog").open) renderEvents();
}

// From now on events come straight here; any from before this loaded first.
activity.event = record;
for (const e of activity.early.splice(0)) record(e);
activity.changed = () => {
  renderButton();
  if ($("#activity-dialog").open) renderEvents();
};
activity.open = () => openActivity();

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
        profileName: profile?.name ?? null,
        details: e.details ?? [],
        failed: !!e.failed,
        unseen: !!e.failed && time > (open ? shownSince : seenAt),
        action: e.action ?? null,
      };
    }),
  );
}

/** Everything in Recent, newest first. */
const recent = () =>
  [...events, ...sourced()].sort((a, b) => Date.parse(b.time) - Date.parse(a.time));

// The status bar's button.

/** Says on #status-activity how many events are news, if any are, and
 * how many downloads are running or waiting. */
function renderButton() {
  const button = $("#status-activity");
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
  const lines = [];
  if (busy) lines.push(`${busy} download${busy === 1 ? "" : "s"} running or waiting on you`);
  if (news.length) lines.push(`${news.length} new: ${news[0].message}${news.length > 1 ? " …" : ""}`);
  button.title = lines.join("\n") || "What's happened lately";
}

$("#status-activity").addEventListener("click", () => {
  const dialog = $("#activity-dialog");
  if (dialog.open) return dialog.close();
  openActivity();
});

/** Opens the Activity page. What was news shows as such until it's next
 * opened, but stops counting on the button straight away. */
export function openActivity() {
  const dialog = $("#activity-dialog");
  if (!dialog.open) shownSince = seenAt;
  renderEvents();
  openPage(dialog);
  markSeen();
  for (const e of events) e.unseen = false;
  save();
  renderButton();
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
      h("time", { datetime: e.time, title: new Date(e.time).toLocaleString() }, ago(e.time)),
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

renderButton();
