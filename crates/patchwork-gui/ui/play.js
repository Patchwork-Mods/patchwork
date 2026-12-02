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
// (`patchwork://game-exited`), puts #status-game-log in the status bar, which
// opens #game-log-dialog: the lines of its log that look like they say why,
// then all of it. Play's menu opens that for the last start too.

import { errorText, invoke, listen, run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { cancelJob, deployFirst, deployProfile } from "./deploy.js";
import { deployItems } from "./profile.js";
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
  ];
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
  // the main button, so always coloured, except as Cancel
  play.classList.toggle("primary", !busy);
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
    ...deployMenuItems(p),
  );
}

/**
 * Deploying's part of Play's menu, as Play deploys first: Deploy on its
 * own, then what was Deploy's menu (moved here, ids and all; see
 * renderDeploy() in profile.js).
 */
function deployMenuItems(p) {
  return [
    h("hr"),
    h(
      "button",
      {
        type: "button",
        role: "menuitem",
        id: "deploy-only",
        disabled: !p.install,
        title: "Put the profile's mods in place without starting the game",
        onclick: () => deployProfile(p.id).catch(() => {}),
      },
      h("span", { class: "tick", "aria-hidden": "true" }),
      "Deploy",
      h("span", { class: "muted" }, p.deployStatus === "deployed" ? "up to date" : "without playing"),
    ),
    ...deployItems(),
  ];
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
    offerGameLog(null);
    status(await run("launch_game", { id: p.id, option }));
  } catch (e) {
    offerGameLog(p.game, "The game didn't start");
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

/** The game #status-game-log shows the log of, or null when it's hidden. */
let logGame = null;

/** Puts #status-game-log in the status bar for `game`'s log, or takes it
 * away given null. */
function offerGameLog(game, why = "") {
  logGame = game;
  const button = $("#status-game-log");
  button.hidden = !game;
  button.title = why;
}

$("#status-game-log").addEventListener("click", () => {
  const game = logGame;
  offerGameLog(null);
  if (game) showGameLog(game, $("#status").textContent).catch(() => {});
});

const duration = (s) =>
  s < 60 ? `${s} second${s === 1 ? "" : "s"}` : `${Math.round(s / 60)} minute${s < 90 ? "" : "s"}`;

listen("patchwork://game-exited", ({ payload: e }) => {
  // quitting the game the usual way isn't news
  if (e.ok) return;
  status(`${e.name} stopped after ${duration(e.seconds)} (${e.status})`, true);
  offerGameLog(e.game, "See what the game printed");
});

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
  $("#game-log-copy").onclick = () =>
    navigator.clipboard
      .writeText(log.text)
      .then(() => status("Copied the game's log"))
      .catch((err) => status(errorText(err), true));
  $("#game-log-dialog").showModal();
}
