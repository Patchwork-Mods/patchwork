// Updating patchwork itself: the button at the top of the game picker,
// only there while a newer release is out, Check for updates in Settings →
// Advanced, and the dialog either opens when there's a newer release. See check_for_update,
// install_update and cancel_update in selfupdate.rs.

import { invoke, status, windowFixes } from "./state.js";
import { $, copyText, openExternal } from "./dom.js";
import { renderEntries } from "./changelog.js";
import { t } from "./i18n.js";
import { megabytes } from "./locations.js";

const { Channel } = window.__TAURI__.core;

// A blocker's or issue's Update Patchwork (see state.js) opens the update
// dialog. Whatever it was for can't go ahead until Patchwork restarts.
windowFixes.updatePatchwork = () => {
  openUpdate();
  return false;
};

const button = $("#self-update");
const settingsButton = $("#settings-check-update");
const settingsResult = $("#settings-update-result");
const dialog = $("#self-update-dialog");
const install = $("#self-update-install");
const later = $("#self-update-later");
const stop = $("#self-update-stop");
const progressBox = $("#self-update-progress");
const bar = $("#self-update-bar");
const progressText = $("#self-update-progress-text");
const error = $("#self-update-error");
/** The last check_for_update, for the dialog's buttons. */
let found = null;
/** Whether install_update is running, which the dialog has to stay open for. */
let updating = false;

async function check() {
  found = await invoke("check_for_update");
  button.hidden = !found.available;
  return found;
}

/** Puts the dialog's buttons back as they are before an update starts. */
function resetDialog() {
  progressBox.hidden = true;
  stop.hidden = true;
  later.hidden = false;
  install.hidden = !found.installable;
  install.disabled = false;
  install.textContent = t("self-update-install");
}

/**
 * Checks for a newer patchwork, and opens the dialog if there is one;
 * otherwise says so in the status bar and beside Settings' button (`said`).
 */
async function openUpdate(said = null) {
  // Closed mid-update somehow; show how it's going again.
  if (updating) {
    dialog.showModal();
    return;
  }
  const say = (text, error = false) => {
    status(text, error);
    if (said) said.textContent = text;
  };
  button.disabled = settingsButton.disabled = true;
  say(t("self-update-checking"));
  try {
    await check();
  } catch (e) {
    say(t("self-update-check-failed", { error: String(e) }), true);
    return;
  } finally {
    button.disabled = settingsButton.disabled = false;
  }
  if (!found.available) {
    say(t("self-update-up-to-date", { version: found.current }));
    return;
  }
  say(t("self-update-available", { version: found.latest }));
  $("#self-update-summary").textContent = t("self-update-summary", { latest: found.latest, current: found.current });
  const notes = $("#self-update-notes");
  notes.replaceChildren(...(found.notesHtml ? renderEntries([{ html: found.notesHtml }]) : []));
  notes.hidden = !found.notesHtml;
  // A package manager's copy is updated there, not from the download page,
  // which would leave a second copy beside it.
  const managed = found.managed;
  $("#self-update-managed").hidden = !managed;
  if (managed) {
    $("#self-update-managed-text").textContent = t("self-update-managed", { manager: managed.manager });
    $("#self-update-command-row").hidden = !managed.updateCommand;
    $("#self-update-command").value = managed.updateCommand ?? "";
  }
  $("#self-update-manual").hidden = found.installable || !!managed;
  $("#self-update-download").hidden = found.installable || !!managed;
  error.hidden = true;
  resetDialog();
  dialog.showModal();
}

button.addEventListener("click", () => openUpdate());
settingsButton.addEventListener("click", () => openUpdate(settingsResult));

$("#self-update-copy").addEventListener("click", () => copyText($("#self-update-command")));

$("#self-update-download").addEventListener("click", () => {
  openExternal(found.releasesUrl);
  dialog.close();
});

// Escape would hide the dialog while the update carries on behind it.
dialog.addEventListener("cancel", (e) => {
  if (updating) e.preventDefault();
});


/** Shows how the update's going, in the dialog and the status bar. */
function showProgress(p) {
  let text;
  if (p.kind === "downloading") {
    if (p.total) {
      bar.max = p.total;
      bar.value = p.downloaded;
      text = t("self-update-downloading-of", { done: megabytes(p.downloaded), total: megabytes(p.total) });
    } else {
      bar.removeAttribute("value");
      text = t("self-update-downloading", { done: megabytes(p.downloaded) });
    }
  } else {
    // Past the point it can be stopped.
    stop.disabled = true;
    bar.removeAttribute("value");
    text = t("self-update-installing");
  }
  progressText.textContent = text;
  status(t("self-update-progress", { progress: text }));
}

install.addEventListener("click", async () => {
  updating = true;
  install.disabled = true;
  install.textContent = t("self-update-updating");
  error.hidden = true;
  later.hidden = true;
  stop.hidden = false;
  stop.disabled = false;
  progressBox.hidden = false;
  bar.removeAttribute("value");
  progressText.textContent = t("self-update-starting");
  const progress = new Channel();
  progress.onmessage = showProgress;
  let outcome;
  try {
    // Restarts into the new version once it's in place.
    outcome = await invoke("install_update", { progress });
  } catch (e) {
    error.textContent = String(e);
    error.hidden = false;
    status(t("self-update-failed", { error: String(e) }), true);
    return;
  } finally {
    updating = false;
    resetDialog();
  }
  dialog.close();
  if (outcome === "cancelled") {
    status(t("self-update-cancelled"));
  } else {
    // It turned out there was nothing to install.
    status(t("self-update-up-to-date", { version: found.current }));
  }
});

stop.addEventListener("click", () => {
  stop.disabled = true;
  invoke("cancel_update").catch(() => {});
});

// Quietly, so being offline at startup doesn't greet people with an error.
// Not at all for a copy a package manager looks after, unless its package
// asks: its package usually arrives later than the release.
let automatic = false;
invoke("update_check_automatic")
  .then((a) => (automatic = a) && check())
  .catch(() => {});

// Offline at startup, it's checked once the internet's back (see network.js).
document.addEventListener("patchwork-network", ({ detail }) => {
  if (detail.online && automatic && !found) check().catch(() => {});
});
