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
// While the profile's game is running (core's `game_status`: checked when
// the profile's shown, now and then while the window's visible, and when
// a game patchwork started exits), Play is Stop, which asks first
// (#stop-game-dialog), since the game loses what it hasn't saved.
//
// A game that fails to start, or stops with an error later
// (`patchwork://game-exited`), is kept in Activity with a Game log button,
// which opens #game-log-dialog: the lines of its log that look like they say why
// (what a crash report says, if it printed one), then all of it, and the
// crash report it saved, if it says. Play's menu opens that for the last
// start too.
//
// Launch vanilla, in Play's menu for a profile deployed to the game's own
// folder (not an instance), undeploys whatever's there without asking, then
// starts the game the way Play would, with no mods. The profile isn't
// marked played and the game's changes aren't read back into it; Play
// deploys it again next time.
//
// For a game set to have mods only while it's played from patchwork (game
// settings' Launching), Play's deploy is only for that play: main.rs
// follows the game (see play.rs) and takes the mods back out once it's
// closed, sending `patchwork://play-undeployed`. Deploy still deploys for
// good.

import { activity, Cancelled, errorText, gameInfo, invoke, invokeResolving, listen, run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { cancelJob, deployFirst, undeployFirst } from "./deploy.js";
import { signIn } from "./accounts.js";
import { reopens } from "./nav.js";
import { keptIn, openProfile } from "./profile.js";
import { openSettingsPage } from "./settingspage.js";
import { t } from "./i18n.js";

/** Whether the game's being started, which takes a few seconds. */
let starting = false;

/** Whether the game's being stopped, which can take a few seconds. */
let stopping = false;

/** The profile (by id) whose game was last found running, if it was. */
let runningFor = null;

/** The profile (by id) Play was last shown for. */
let checkedFor = null;

/** Whether profile `p`'s game is running, as last checked. */
const isRunning = (p) => !!p && runningFor === p.id;

/** Checks whether the profile shown's game is running, and shows Play or Stop to match. */
export async function checkRunning() {
  const p = state.profile;
  if (!p?.launchOptions?.length) return;
  let running;
  try {
    running = (await invoke("game_status", { id: p.id })).running === true;
  } catch {
    return;
  }
  if (state.profile !== p) return;
  const was = isRunning(p);
  runningFor = running ? p.id : runningFor === p.id ? null : runningFor;
  if (was !== running) renderPlay(p);
}

// a game started or closed outside patchwork shows up before long
setInterval(() => {
  if (!document.hidden && !starting && !stopping) checkRunning();
}, 5000);
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) checkRunning();
});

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
  as.textContent = who ? t("play-as", { account: who.name }) : t("play-signed-out");
  as.classList.toggle("signed-out", !who);
  as.title = who ? t("play-as-title") : t("play-signed-out-title");
}

/** Play's menu's accounts part: a heading, each account, and signing in. */
function accountItems(p) {
  const group = p.accounts;
  if (!group) return [];
  const several = group.kinds.length > 1;
  return [
    h("hr"),
    group.accounts.length > 0 && h("p", { class: "menu-note muted" }, t("play-as-heading")),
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
      t(group.accounts.length ? "play-sign-in-another" : "play-sign-in"),
    ),
  ].filter(Boolean); // spread into replaceChildren, which (unlike h) keeps `false`
}

/** Makes account `a` of `group` the one its games start signed in to. */
async function playAs(group, a) {
  try {
    await invoke("set_default_account", { ext: group.ext, id: a.id });
    status(t("play-playing-as", { account: a.name }));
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
  // a profile just shown: is its game running?
  if (p.id !== checkedFor) {
    checkedFor = p.id;
    queueMicrotask(checkRunning);
  }
  const pick = picked(p);
  const button = $("#play");
  // Play deploying first shows Cancel for it, like Deploy does
  const busy = state.job?.button === "#play";
  const running = !busy && isRunning(p);
  button.classList.toggle("stop", running);
  // in the accent colour, except as Stop (red) or Cancel (plain, like Deploy's)
  button.classList.toggle("primary", !busy && !running);
  const label = busy
    ? state.job.cancelled
      ? "job-cancelling"
      : "play-cancel"
    : running
      ? stopping
        ? "play-stopping-short"
        : "play-stop"
      : "profile-play";
  button.textContent = t(label);
  button.disabled = busy ? state.job.cancelled : running ? stopping : !pick || !!state.job || starting;
  button.title = busy
    ? t("play-cancel-title")
    : running
      ? t("play-stop-title")
      : pick
      ? [
          t("play-title", {
            option: pick.name,
            account: playingAs(p)?.name ?? "none",
            deploy: p.deployStatus === "deployed" ? "no" : "yes",
          }),
          // what happens once it's closed, for a game with mods only while playing
          p.playOnly && t(keptIn(p) ? "play-title-after-kept" : "play-title-after-out"),
        ]
          .filter(Boolean)
          .join("\n")
      : t("play-none-usable");
  $("#play-menu").inert = !!state.job;
  $("#play-options").replaceChildren(...[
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
          ? h("span", { class: "muted" }, t("play-option-unavailable"))
          : o.default && h("span", { class: "muted" }, t("play-option-default")),
      ),
    ),
    p.canPlayVanilla &&
      h(
        "button",
        {
          type: "button",
          role: "menuitem",
          disabled: !pick,
          title: t("play-vanilla-title"),
          onclick: () => play(pick.id, { vanilla: true }).catch(() => {}),
        },
        h("span", { class: "tick", "aria-hidden": "true" }),
        t("play-vanilla"),
      ),
    h(
      "button",
      {
        type: "button",
        role: "menuitem",
        onclick: () => {
          $("#play-menu").open = false;
          openSettingsPage({ scope: "game", tab: "general" }).catch((err) => status(errorText(err), true));
        },
      },
      h("span", { class: "tick", "aria-hidden": "true" }),
      t("play-launch-settings"),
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
      t("play-last-log"),
    ),
    ...accountItems(p),
  ].filter(Boolean));
}

/**
 * Starts the profile's game the way `option` (an id) says, deploying it
 * first if it isn't deployed as it is now. Cancelling that deploy doesn't
 * start the game. With `vanilla`, it undeploys the game's folder first
 * instead, and starts it without mods. Mods Deploy kept in (see keptIn)
 * stay kept in, deployed again or not.
 */
async function play(option, { vanilla = false } = {}) {
  $("#play-menu").open = false;
  const p = state.profile;
  if (vanilla) {
    if (!(await undeployFirst(p.id))) return;
  } else if (p.deployStatus !== "deployed" && !(await deployFirst(p.id, { forPlay: !keptIn(p) }))) return;
  starting = true;
  renderPlay(state.profile);
  try {
    status(t("play-starting"));
    const launched = await invokeResolving("launch_game", { id: p.id, option, vanilla });
    status(launched.said);
    runningFor = p.id;
    for (const m of launched.moved) {
      const message = t("play-env-moved", { profile: p.name, axis: m.name, from: m.from, to: m.to });
      activity.event({ kind: "game", game: p.game, profile: p.id, message, unseen: true });
    }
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
    // Steam's command hands the game over and exits, so it shows up later
    setTimeout(checkRunning, 4000);
  }
}

/** Asks whether to stop profile `p`'s game, and stops it if so. */
async function askToStop(p) {
  const game = gameInfo(p.game)?.name ?? p.game;
  $("#stop-game-title").textContent = t("stop-game-title", { game });
  $("#stop-game-detail").textContent = t("stop-game-detail", { game });
  const dialog = $("#stop-game-dialog");
  dialog.returnValue = "";
  dialog.showModal();
  await new Promise((done) => dialog.addEventListener("close", done, { once: true }));
  if (dialog.returnValue !== "stop" || state.profile !== p) return;
  stopping = true;
  renderPlay(p);
  try {
    status(t("play-stopping", { game }));
    await run("stop_game", { id: p.id });
    status(t("play-stopped", { game }));
  } finally {
    stopping = false;
    await checkRunning();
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
  if (isRunning(state.profile)) return askToStop(state.profile).catch(() => {});
  const pick = picked(state.profile);
  if (pick) play(pick.id).catch(() => {});
});

// The game's log.


listen("patchwork://game-exited", ({ payload: e }) => {
  checkRunning();
  // main.rs read back what it changed in config files first, so synced
  // settings it changed show (as an issue, and as needing a deploy)
  if (state.profile?.id === e.profile) openProfile(e.profile).catch(() => {});
  // quitting the game the usual way isn't news
  if (e.ok) return;
  const message =
    e.seconds < 60
      ? t("play-exited-seconds", { game: e.name, seconds: e.seconds, status: e.status })
      : t("play-exited-minutes", { game: e.name, minutes: Math.round(e.seconds / 60), status: e.status });
  status(message, true, { record: false });
  activity.event({ kind: "game", game: e.game, message, failed: true, action: { type: "gameLog", game: e.game } });
});

// Mods only while playing: the game's closed and its mods came back out
// (or couldn't), so the profile's shown as it is now.
listen("patchwork://play-undeployed", ({ payload: e }) => {
  const game = gameInfo(e.game)?.name ?? e.game;
  if (e.error) {
    const message = t("play-undeploy-failed", { game, error: e.error });
    status(message, true, { record: false });
    activity.event({ kind: "game", game: e.game, message, failed: true });
  } else {
    status(t("play-undeployed", { game }));
  }
  if (state.profile?.game === e.game && !state.job) openProfile(state.profile.id).catch(() => {});
});

// An event's Game log button (see activity.js): the log of the last start,
// which is the one the event's about unless the game's been started since.
activity.actions.gameLog = {
  label: t("game-log-button"),
  title: t("game-log-button-title"),
  run: (action, event) => showGameLog(action.game, event.message),
};

/** Opens #game-log-dialog on what `game` printed the last time it was
 * started, under `summary` if given. */
async function showGameLog(game, summary) {
  const log = await run("launch_log", { game });
  if (!log) return status(t("game-log-none"));
  $("#game-log-summary").textContent = summary || t("game-log-from", { path: log.path });
  const excerpt = $("#game-log-excerpt");
  excerpt.textContent = log.excerpt.join("\n");
  excerpt.hidden = !log.excerpt.length || !log.text.trim();
  const text = log.text.trim() ? log.text : t("game-log-empty");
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
      .then(() => status(t("game-log-copied")))
      .catch((err) => status(errorText(err), true));
  $("#game-log-dialog").showModal();
  reopens($("#game-log-dialog"), () => showGameLog(game, summary));
}
