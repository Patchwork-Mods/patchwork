// Playing. Play starts the game the way last picked from its menu or the game
// settings, or the game's default way; picking one from the menu starts it
// that way and remembers it for the game. A profile that isn't deployed as it
// is now is deployed first, with Play showing Cancel meanwhile.
//
// For games patchwork starts itself signed in to an account (core's
// `profile_accounts`, like Minecraft's), #play-as says who that is, and the
// menu lists the accounts: picking one makes it the default for every game
// that uses them, as Settings → Accounts' "Make default" does.
//
// A game that fails to start, or stops with an error later
// (`patchwork://game-exited`), is kept in Activity with a Game log button,
// which opens #game-log-dialog: the lines of its log that look like they say why
// (what a crash report says, if it printed one), then all of it, and the
// crash report it saved, if it says. Play's menu opens that for the last
// start too.

import { activity, Cancelled, errorText, invoke, invokeResolving, listen, run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { cancelJob, deployFirst } from "./deploy.js";
import { signIn } from "./accounts.js";

/** Whether the game's being started, which takes a few seconds. */
let starting = false;

/** The option Play uses for profile `p`: the game's default, if it can be used. */
function picked(p) {
  const usable = p.launchOptions.filter((o) => !o.unavailable);
  return usable.find((o) => o.default) ?? usable[0];
}

/** Makes `id` what Play starts for profile `p`, here and in the CLI. */
async function remember(p, id) {
  if (p.launchOptions.length < 2 || p.launchOptions.find((o) => o.id === id)?.default) return;
  await run("set_launch_option", { game: p.game, option: id });
  for (const o of p.launchOptions) o.default = o.id === id;
}

/** The account profile `p`'s game starts signed in to, if it uses one. */
const playingAs = (p) => p.accounts?.accounts.find((a) => a.default);

/** Fills #play-as with who Play signs in as, or hides it. */
function renderPlayAs(p, shown) {
  const as = $("#play-as");
  as.hidden = !shown || !p.accounts;
  if (as.hidden) return;
  const who = playingAs(p);
  as.textContent = who ? `as ${who.name}` : "Not signed in";
  as.classList.toggle("signed-out", !who);
  as.title = who ? "Change who you play as" : "Sign in to play";
}

/** Play's menu's accounts part: a heading, each account, and signing in. */
function accountItems(p) {
  const group = p.accounts;
  if (!group) return [];
  const several = group.kinds.length > 1;
  return [
    h("hr"),
    group.accounts.length > 0 && h("p", { class: "menu-note muted" }, "Playing as"),
    ...group.accounts.map((a) =>
      h(
        "button",
        {
          type: "button",
          role: "menuitemradio",
          class: "account-item",
          "aria-checked": String(a.default),
          onclick: () => {
            $("#play-menu").open = false;
            if (!a.default) playAs(group, a).catch(() => {});
          },
        },
        h("span", { class: "tick", "aria-hidden": "true" }, a.default ? "✓" : ""),
        a.name,
        several && h("span", { class: "muted" }, group.kinds.find((k) => k.id === a.kind)?.title ?? a.kind),
      ),
    ),
    h(
      "button",
      {
        type: "button",
        role: "menuitem",
        class: "sign-in-item",
        onclick: () => {
          $("#play-menu").open = false;
          signIn(group).catch(() => {});
        },
      },
      h("span", { class: "tick", "aria-hidden": "true" }),
      group.accounts.length ? "Sign in with another account…" : "Sign in…",
    ),
  ].filter(Boolean); // spread into replaceChildren, which (unlike h) keeps `false`
}

/** Makes account `a` of `group` the one its games start signed in to. */
async function playAs(group, a) {
  try {
    await invoke("set_default_account", { ext: group.ext, id: a.id });
    status(`Playing as ${a.name}`);
  } catch (e) {
    status(errorText(e), true);
  }
  window.dispatchEvent(new CustomEvent("pw-accounts-changed", { detail: { ext: group.ext } }));
}

// Accounts changed, here, in Settings → Accounts or by signing in to start
// the game: shows them as they are now.
window.addEventListener("pw-accounts-changed", async (e) => {
  const p = state.profile;
  if (!p?.accounts || p.accounts.ext !== e.detail?.ext) return;
  const group = (await run("account_groups").catch(() => [])).find((g) => g.ext === p.accounts.ext);
  if (!group || state.profile !== p) return;
  p.accounts.accounts = group.accounts;
  renderPlay(p);
});

/** Shows Play, and its menu of launch options, once the game's folder is known. */
export function renderPlay(p) {
  const options = p?.launchOptions ?? [];
  $("#play-split").hidden = !options.length;
  renderPlayAs(p, options.length > 0);
  if (!options.length) return;
  const pick = picked(p);
  const play = $("#play");
  // Play deploying first shows Cancel for it, like Deploy does
  const busy = state.job?.button === "#play";
  play.textContent = busy ? (state.job.cancelled ? "Cancelling…" : "Cancel") : "Play";
  play.disabled = busy ? state.job.cancelled : !pick || !!state.job || starting;
  play.title = busy
    ? "Stop deploying before the next file; the game won't start (Esc)"
    : pick
      ? `Play ${pick.name}${playingAs(p) ? ` as ${playingAs(p).name}` : ""}` +
        (p.deployStatus === "deployed" ? "" : ", deploying the profile first")
      : "None of the game's launch options can be used";
  $("#play-menu").inert = !!state.job;
  $("#play-options").replaceChildren(
    ...options.map((o) =>
      h(
        "button",
        {
          type: "button",
          role: "menuitemradio",
          "aria-checked": String(o.id === pick?.id),
          disabled: !!o.unavailable,
          title: o.unavailable,
          onclick: () => {
            remember(p, o.id)
              .then(() => play(o.id))
              .catch(() => {});
          },
        },
        h("span", { class: "tick", "aria-hidden": "true" }, o.id === pick?.id ? "✓" : ""),
        o.name,
        o.unavailable
          ? h("span", { class: "muted" }, "unavailable")
          : o.default && h("span", { class: "muted" }, "default"),
      ),
    ),
    h(
      "button",
      {
        type: "button",
        role: "menuitem",
        onclick: () => {
          $("#play-menu").open = false;
          $("#game-settings").click();
        },
      },
      h("span", { class: "tick", "aria-hidden": "true" }),
      "Launch settings…",
    ),
    h(
      "button",
      {
        type: "button",
        role: "menuitem",
        onclick: () => {
          $("#play-menu").open = false;
          showGameLog(p.game).catch(() => {});
        },
      },
      h("span", { class: "tick", "aria-hidden": "true" }),
      "Last game log…",
    ),
    ...accountItems(p),
  );
}

/**
 * Starts the profile's game the way `option` (an id) says, deploying it
 * first if it isn't deployed as it is now. Cancelling that deploy doesn't
 * start the game.
 */
async function play(option) {
  $("#play-menu").open = false;
  const p = state.profile;
  if (p.deployStatus !== "deployed" && !(await deployFirst(p.id))) return;
  starting = true;
  renderPlay(state.profile);
  try {
    status("Starting the game…");
    status(await invokeResolving("launch_game", { id: p.id, option }));
  } catch (e) {
    // as run() would, but kept with the way to its log
    const message = errorText(e);
    if (!(e instanceof Cancelled)) {
      status(message, true, { record: false });
      const action = { type: "gameLog", game: p.game };
      activity.event({ kind: "game", game: p.game, profile: p.id, message, failed: true, action });
    }
    throw e;
  } finally {
    starting = false;
    renderPlay(state.profile);
  }
}

$("#play-as").addEventListener("click", () => {
  const menu = $("#play-menu");
  if (menu.inert) return;
  menu.open = true;
  menu.querySelector(".account-item[aria-checked=true], .sign-in-item")?.focus();
});

$("#play").addEventListener("click", () => {
  if (state.job) return cancelJob();
  const pick = picked(state.profile);
  if (pick) play(pick.id).catch(() => {});
});

// The game's log.

const duration = (s) =>
  s < 60 ? `${s} second${s === 1 ? "" : "s"}` : `${Math.round(s / 60)} minute${s < 90 ? "" : "s"}`;

listen("patchwork://game-exited", ({ payload: e }) => {
  // quitting the game the usual way isn't news
  if (e.ok) return;
  const message = `${e.name} stopped after ${duration(e.seconds)} (${e.status})`;
  status(message, true, { record: false });
  activity.event({ kind: "game", game: e.game, message, failed: true, action: { type: "gameLog", game: e.game } });
});

// An event's Game log button (see activity.js): the log of the last start,
// which is the one the event's about unless the game's been started since.
activity.actions.gameLog = {
  label: "Game log",
  title: "See what the game printed the last time it was started",
  run: (action, event) => showGameLog(action.game, event.message),
};

/** Opens #game-log-dialog on what `game` printed the last time it was
 * started, under `summary` if given. */
async function showGameLog(game, summary) {
  const log = await run("launch_log", { game });
  if (!log) return status("The game hasn't been started from patchwork yet");
  $("#game-log-summary").textContent = summary || `From ${log.path}`;
  const excerpt = $("#game-log-excerpt");
  excerpt.textContent = log.excerpt.join("\n");
  excerpt.hidden = !log.excerpt.length || !log.text.trim();
  const text = log.text.trim() ? log.text : "The game didn't print anything.";
  $("#game-log-text").textContent = (log.cut ? "…\n" : "") + text;
  // with nothing picked out, all of it is what there is to see
  $("#game-log-all").open = excerpt.hidden;
  $("#game-log-open").onclick = () => run("open_launch_log", { game }).catch(() => {});
  const crash = $("#game-log-crash");
  crash.hidden = !log.crashReport;
  crash.title = log.crashReport ?? "";
  crash.onclick = () => run("open_crash_report", { game }).catch(() => {});
  $("#game-log-copy").onclick = () =>
    navigator.clipboard
      .writeText(log.text)
      .then(() => status("Copied the game's log"))
      .catch((err) => status(errorText(err), true));
  $("#game-log-dialog").showModal();
}
