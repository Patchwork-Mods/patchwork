// The daemon, which does Patchwork's background tasks (such as keeping
// synced profiles in step) while Patchwork is closed (see daemon.rs): the
// Background tab in Settings, for installing it, turning its tasks on and
// off, and seeing how it's doing; offering it once something's shared or
// linked; and putting what it synced while Patchwork was closed in
// Activity. While Patchwork's open the daemon is paused, and Patchwork does
// these itself.

import { activity, invoke, run, status } from "./state.js";
import { $, ago, bellIcon, h } from "./dom.js";
import { refresh } from "./profile.js";
import { autosave } from "./autosave.js";
import { lang, t } from "./i18n.js";

/** Settings, where the Background tab is, for undoing its changes. */
const saving = () => autosave($("#settings-app"));

/** Remembers "Not now", so sharing again doesn't ask again. */
const OFFER_DISMISSED = "daemon-offer-dismissed";

/** How many of the daemon's recent doings to show. */
const SHOWN = 15;

/** The daemon's states, each meaning daemon-state-<state> to someone looking from the app. */
const STATES = new Set(["starting", "running", "paused", "waiting", "idle"]);

export async function renderDaemon() {
  const [daemon, settings] = await Promise.all([run("daemon_status"), run("daemon_tasks")]);
  show(daemon);
  showTasks(settings, daemon.running?.tasks ?? []);
}

/**
 * A checkbox for each of the daemon's tasks, with when it next runs if it's
 * running, and under a task that sends desktop notifications one more for
 * those (`.daemon-notify`). Rows already shown are updated in place, so
 * refreshing doesn't take focus from a checkbox or flip one that's being
 * changed. While the whole daemon's off they're greyed out, and keep their
 * own settings.
 */
function showTasks({ enabled, tasks }, running) {
  const master = $("#daemon-enabled");
  if (!master.disabled) master.checked = enabled;
  const on = master.checked;
  const list = $("#daemon-tasks");
  list.classList.toggle("off", !on);
  const keys = tasks.flatMap((t) => (t.notifies ? [t.id, `${t.id}.notify`] : [t.id]));
  const shown = [...list.children].map((row) => row.dataset.task);
  if (shown.join() !== keys.join()) {
    const toggle = (name, onchange) =>
      h("span", { class: "switch" }, h("input", { type: "checkbox", role: "switch", name, onchange }));
    list.replaceChildren(
      ...tasks.flatMap((task) => [
        h(
          "label",
          { class: "daemon-row", "data-task": task.id },
          h(
            "span",
            { class: "daemon-row-text" },
            h("span", { class: "daemon-task-name" }, task.description),
            h("small", { class: "muted" }),
          ),
          toggle(`daemon-task-${task.id}`, (e) => setTask(task.id, e.target)),
        ),
        task.notifies &&
          h(
            "label",
            { class: "daemon-row daemon-notify", "data-task": `${task.id}.notify` },
            bellIcon(),
            h("span", { class: "daemon-row-text" }, h("span", { class: "daemon-task-name" }, task.notifies)),
            toggle(`daemon-notify-${task.id}`, (e) => setNotify(task.id, e.target)),
          ),
      ].filter(Boolean)),
    );
  }
  for (const task of tasks) {
    const row = list.querySelector(`[data-task="${task.id}"]`);
    const input = row.querySelector("input");
    if (!input.dataset.busy) input.checked = task.enabled;
    input.disabled = !on || !!input.dataset.busy;
    const now = running.find((t) => t.id === task.id);
    let note = "";
    if (on && now?.running) note = t("daemon-task-running");
    else if (on && now?.enabled && now.next) {
      note = t("daemon-task-next", { time: when(new Date(now.next)) });
    }
    const small = row.querySelector("small");
    small.textContent = note;
    small.hidden = !note;
    const notify = list.querySelector(`[data-task="${task.id}.notify"] input`);
    if (notify) {
      if (!notify.dataset.busy) notify.checked = task.notify;
      notify.disabled = !on || !input.checked || !!notify.dataset.busy;
    }
  }
}

/** When a task next runs: just the time today, the day and time after. */
function when(date) {
  const today = date.toDateString() === new Date().toDateString();
  return date.toLocaleString(lang, today
    ? { timeStyle: "short" }
    : { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}

/** Greys out each notifications checkbox whose task is off, or all while the daemon is. */
function greyNotifies() {
  const on = $("#daemon-enabled").checked;
  for (const notify of $("#daemon-tasks").querySelectorAll(".daemon-notify")) {
    const id = notify.dataset.task.replace(/\.notify$/, "");
    const task = $("#daemon-tasks").querySelector(`[data-task="${id}"] input`);
    const input = notify.querySelector("input");
    input.disabled = !on || !task?.checked || !!input.dataset.busy;
  }
}

/**
 * Saves one of the daemon's checkboxes with `save(on)`, putting it back if
 * that fails, and records it to be undone as a change to `label`.
 */
/**
 * Tells the rest of the window the daemon's set up differently, so the
 * game cards can say whether kept profiles are kept up to date while the
 * app's closed (see games.js).
 */
const daemonChanged = () => window.dispatchEvent(new Event("pw-daemon-changed"));

async function setCheckbox(input, label, save, done) {
  const on = input.checked;
  input.disabled = true;
  input.dataset.busy = "1";
  try {
    await saving().queue(() => save(on));
    recordCheckbox(label, save, on);
    daemonChanged();
    status(done(on));
  } catch (err) {
    input.checked = !input.checked;
    $("#daemon-error").textContent = String(err);
    $("#daemon-error").hidden = false;
    status(t("daemon-change-failed"), true);
  } finally {
    delete input.dataset.busy;
    input.disabled = !$("#daemon-enabled").checked;
    greyNotifies();
  }
}

/** Records turning a checkbox `on` (or off) with `save(on)`, to be undone. */
function recordCheckbox(label, save, on) {
  const set = (on) => save(on).then(() => (daemonChanged(), renderDaemon()));
  saving().record({ label, tab: "daemon", undo: () => set(!on), redo: () => set(on) });
}

/** What a task's checkbox is called, for undoing it. */
const taskLabel = (input) => {
  const name = input.closest("label")?.querySelector(".daemon-task-name")?.textContent;
  return name ? t("daemon-task-label", { name }) : t("autosave-setting");
};

function setTask(id, input) {
  return setCheckbox(
    input,
    taskLabel(input),
    (enabled) => invoke("daemon_set_task", { id, enabled }),
    (on) => t(on ? "daemon-task-on" : "daemon-task-off"),
  );
}

function setNotify(id, input) {
  return setCheckbox(
    input,
    taskLabel(input),
    (notify) => invoke("daemon_set_notify", { id, notify }),
    (on) => t(on ? "daemon-notify-on" : "daemon-notify-off"),
  );
}

$("#daemon-enabled").addEventListener("change", async (e) => {
  const input = e.target;
  const list = $("#daemon-tasks");
  const tasks = () => list.querySelectorAll("input");
  const save = (enabled) => invoke("daemon_set_enabled", { enabled });
  input.disabled = true;
  try {
    await saving().queue(() => save(input.checked));
    recordCheckbox(t("daemon-task-label", { name: t("settings-daemon-enabled") }), save, input.checked);
    daemonChanged();
    status(t(input.checked ? "daemon-task-on" : "daemon-off"));
  } catch (err) {
    input.checked = !input.checked;
    $("#daemon-error").textContent = String(err);
    $("#daemon-error").hidden = false;
    status(t("daemon-change-failed"), true);
  } finally {
    input.disabled = false;
    list.classList.toggle("off", !input.checked);
    for (const task of tasks()) task.disabled = !input.checked || !!task.dataset.busy;
    greyNotifies();
  }
});

function show({ installed, running, version }) {
  const lines = [];
  if (installed) lines.push(t("daemon-installed", { service: installed }));
  else if (running) lines.push(t("daemon-not-installed-running"));
  else lines.push(t("daemon-not-installed"));
  if (running) lines.push(STATES.has(running.state) ? t(`daemon-state-${running.state}`) : "");
  else if (installed) lines.push(t("daemon-not-running"));
  $("#daemon-state").textContent = lines.join(" ");
  // the dot: green while it's working, amber while it's installed but not running
  $("#daemon-status").dataset.state = running ? "running" : installed ? "stopped" : "none";

  const outdated = running && running.version !== version;
  $("#daemon-version").hidden = !outdated;
  if (outdated) {
    $("#daemon-version").textContent =
      t("daemon-outdated", { running: running.version, version });
  }

  const activity = running?.activity ?? [];
  $("#daemon-recent").hidden = !running;
  $("#daemon-activity").replaceChildren(
    ...activity
      .slice(-SHOWN)
      .reverse()
      .map((a) =>
        h(
          "li",
          { class: a.error ? "error" : "", title: new Date(a.at).toLocaleString(lang) },
          h("span", { class: "muted" }, ago(a.at)),
          a.message,
        ),
      ),
  );
  $("#daemon-log").textContent = running ? t("daemon-log", { path: running.log }) : "";

  $("#daemon-install").hidden = !!installed && !!running;
  // what it does is kept apart from what it says, which is in the user's language
  $("#daemon-install").dataset.action = installed ? "start" : "install";
  $("#daemon-install").textContent = installed ? t("settings-daemon-start") : t("settings-daemon-install");
  $("#daemon-restart").hidden = !outdated;
  $("#daemon-uninstall").hidden = !installed && !running;
  $("#daemon-uninstall").textContent = installed ? t("settings-daemon-uninstall") : t("settings-daemon-stop");
  $("#daemon-error").hidden = true;
}

/** Runs a daemon command with the tab's buttons disabled, then shows how it's doing. */
async function act(command, doing, done, failed) {
  const buttons = document.querySelectorAll("#daemon button");
  for (const b of buttons) b.disabled = true;
  status(doing);
  try {
    await invoke(command);
    daemonChanged();
    status(done);
  } catch (err) {
    $("#daemon-error").textContent = String(err);
    $("#daemon-error").hidden = false;
    status(failed, true);
    return;
  } finally {
    for (const b of buttons) b.disabled = false;
  }
  await renderDaemon().catch(() => {});
}

$("#daemon-install").addEventListener("click", () => {
  if ($("#daemon-install").dataset.action === "start") {
    act("daemon_restart", t("daemon-starting"), t("daemon-started"), t("daemon-start-failed"));
  } else {
    act("daemon_install", t("daemon-installing"), t("daemon-installed-now"), t("daemon-install-failed"));
  }
});
$("#daemon-restart").addEventListener("click", () =>
  act("daemon_restart", t("daemon-restarting"), t("daemon-restarted"), t("daemon-restart-failed")),
);
$("#daemon-uninstall").addEventListener("click", () =>
  act("daemon_uninstall", t("daemon-stopping"), t("daemon-stopped"), t("daemon-stop-failed")),
);

/** How often the Background tab refreshes itself while it's showing. */
const REFRESH_MS = 3000;

// Keeps the Background tab current while it's open, rather than having a
// Refresh button. Skipped while a button's busy, since act() refreshes
// once it's done.
setInterval(() => {
  const panel = $("#daemon");
  if (panel.classList.contains("other-tab") || !panel.closest("dialog")?.open) return;
  if ([...panel.querySelectorAll("button")].some((b) => b.disabled)) return;
  Promise.all([invoke("daemon_status"), invoke("daemon_tasks")])
    .then(([daemon, settings]) => {
      const error = $("#daemon-error");
      const shownError = !error.hidden && error.textContent;
      show(daemon);
      showTasks(settings, daemon.running?.tasks ?? []);
      // keep showing what last went wrong
      if (shownError) {
        error.textContent = shownError;
        error.hidden = false;
      }
    })
    .catch(() => {});
}, REFRESH_MS);

// Offering background sync, where something's just been shared or linked.

function offerDismissed() {
  try {
    return localStorage.getItem(OFFER_DISMISSED) === "1";
  } catch {
    return false;
  }
}

/**
 * Offers to install background sync in `slot`, unless it's installed or
 * running already, or the offer's been turned down. Calls `after` once
 * it's been answered, with whether it was installed. True if it's offered.
 */
export async function offerDaemon(slot, after = () => {}) {
  slot.replaceChildren();
  if (offerDismissed()) return false;
  let daemon;
  try {
    daemon = await invoke("daemon_status");
  } catch {
    return false;
  }
  if (daemon.installed || daemon.running) return false;

  const text = h("p", {}, t("daemon-offer"));
  const error = h("p", { class: "error", hidden: true });
  const later = h("button", { type: "button" }, t("daemon-offer-later"));
  const install = h("button", { type: "button", class: "primary" }, t("daemon-offer-install"));
  const buttons = h("div", { class: "row end" }, later, install);
  later.addEventListener("click", () => {
    try {
      localStorage.setItem(OFFER_DISMISSED, "1");
    } catch {
      // asked again next time, then
    }
    slot.replaceChildren();
    after(false);
  });
  install.addEventListener("click", async () => {
    install.disabled = later.disabled = true;
    error.hidden = true;
    status(t("daemon-installing"));
    try {
      await invoke("daemon_install");
      daemonChanged();
    } catch (err) {
      error.textContent = String(err);
      error.hidden = false;
      status(t("daemon-install-failed"), true);
      install.disabled = later.disabled = false;
      return;
    }
    text.textContent = t("daemon-offer-done");
    buttons.remove();
    status(t("daemon-offer-installed"));
    after(true);
  });
  slot.replaceChildren(h("div", { class: "daemon-offer stack" }, text, error, buttons));
  return true;
}

/** After joining a profile, offers background sync in a dialog of its own. */
export async function offerDaemonAfterJoining(label) {
  const dialog = $("#daemon-offer-dialog");
  $("#daemon-offer-title").textContent = t("daemon-offer-joined", { profile: label });
  // long enough to see that it's installed
  const close = (installed) => setTimeout(() => dialog.close(), installed ? 1500 : 0);
  if (await offerDaemon($("#daemon-offer-slot"), close)) dialog.showModal();
}

// What background sync did while Patchwork was closed, kept in Activity as
// news when it opens (as sync events, like the ones sync.js keeps while it's
// open), at the time it happened.

/** Keeps what background sync did since Patchwork was last open in Activity. */
export async function recordMissed() {
  const missed = await invoke("daemon_missed");
  if (!missed.length) return;
  // they may be new, or have new mods
  await refresh().catch(() => {});
  for (const m of missed) {
    activity.event({
      kind: "sync",
      profile: m.id,
      profileName: m.label,
      time: m.at,
      message: m.created
        ? t("daemon-missed-created")
        : m.changed
          ? t("daemon-missed-changed")
          : t("daemon-missed-warned"),
      // a sync that failed outright isn't kept, so these only warned
      details: m.warnings,
      unseen: true,
    });
  }
  const changed = missed.filter((m) => m.created || m.changed).length;
  if (changed) {
    status(t("daemon-missed", { count: changed }));
  }
}
