// Profiles kept in step with other computers, three ways: My computers links
// the user's own, so every profile is on all of them; Share… shares one
// profile with friends, who can all change it, or read only, for others to
// follow. Either makes a ticket to paste on the other computer. sync.rs then
// keeps things in step in the background, and sends patchwork://synced
// whenever a profile changes. Changes that come in are shown, but never
// deployed by themselves. Both list the other computers syncing, which the
// user can name to tell apart; names stay on this computer.

import { activity, errorText, invoke, listen, run, state, status } from "./state.js";
import { $, copyText, h } from "./dom.js";
import { closeProfileMenu, menuTarget, openProfile, refresh, renderSidebar } from "./profile.js";
import { openGame } from "./games.js";
import { go } from "./nav.js";
import { offerDaemon, offerDaemonAfterJoining } from "./daemon.js";
import { openSettings } from "./settings.js";
import { autosave } from "./autosave.js";
import { selectTab } from "./browse.js";
import { andList, lang, t } from "./i18n.js";
import { showConfig } from "./form.js";

// Each sync that changed a profile or warned is kept in Activity, as news:
// it happened in the background. A sync that warns the same again isn't
// news twice (see activity.js).
listen("patchwork://synced", ({ payload: e }) => {
  if (e.changed || e.warnings.length) {
    activity.event({
      kind: "sync",
      profile: e.profile,
      message: t(e.changed ? "sync-updated" : "sync-synced"),
      details: e.warnings,
      unseen: true,
    });
  }
  if (e.received) {
    activity.event({
      kind: "sync",
      profile: e.profile,
      message: t("sync-received-settings", { count: e.received }),
      unseen: true,
    });
  }
  if (e.changed || e.received) {
    if (e.profile && e.profile === state.profile?.id) {
      status(t(e.changed ? "sync-updated" : "sync-received-settings", { count: e.received }));
    }
    refresh().catch(() => {});
  }
  // someone may have joined while it's shown
  if (e.profile && !$("#tab-sync").hidden && e.profile === state.profile?.id) {
    renderPeers("sync", e.profile).catch(() => {});
    if (e.changed) renderWhat(e.profile).catch(() => {});
  }
});

// Other computers, named, and how each is connected right now.

/** The profile's Sync tab's key, for selectTab() in browse.js. */
export const SYNC_TAB = "sync";

/** How often a list of computers is checked again while it's shown. */
const POLL_EVERY = 2000;

/** A computer's id, short enough to show; it's in full on hover. */
const shortId = (id) => (id.length > 12 ? `${id.slice(0, 12)}…` : id);

/** What a computer is to what's synced, by its role. */
const ROLES = { device: "sync-role-device", writer: "sync-role-writer", follower: "sync-role-follower" };

/** How the computer's set to connect, by setting. */
const MODES = { any: "sync-mode-any", direct: "sync-mode-direct", relay: "sync-mode-relay" };

/** A relay's host, which is all that's worth showing of its address. */
function relayHost(url) {
  try {
    return new URL(url).hostname;
  } catch {
    return url;
  }
}

/** How long ago `when` (an ISO time) was, in words. */
function ago(when) {
  const seconds = (Date.parse(when) - Date.now()) / 1000;
  const format = new Intl.RelativeTimeFormat(lang, { numeric: "auto" });
  const units = [
    ["year", 31536000],
    ["month", 2592000],
    ["week", 604800],
    ["day", 86400],
    ["hour", 3600],
    ["minute", 60],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return format.format(Math.round(seconds / size), unit);
  }
  return t("sync-just-now");
}

/** A round trip, in milliseconds, as shown. */
function latency(ms) {
  const digits = ms < 10 ? 1 : 0;
  return t("sync-latency", {
    ms: ms.toLocaleString(lang, { maximumFractionDigits: digits, minimumFractionDigits: digits }),
  });
}

/** What's known of how `peer` is connected, as a line under its name. */
function peerStatus(peer) {
  const parts = [t(ROLES[peer.role] ?? "sync-role-writer")];
  const link = peer.link;
  if (link) {
    parts.push(
      link.route.kind === "direct"
        ? t("sync-route-direct")
        : t("sync-route-relay", { relay: relayHost(link.route.url) }),
    );
    if (link.latency != null) parts.push(latency(link.latency));
  } else {
    parts.push(peer.online ? t("sync-route-connecting") : t("sync-offline"));
  }
  if (!peer.online) {
    parts.push(peer.lastSeen ? t("sync-last-seen", { when: ago(peer.lastSeen) }) : t("sync-never-seen"));
  }
  return h("small", { class: "muted peer-status" }, parts.join(" · "));
}

/** A dot for whether `peer`'s connected, and which way. */
function peerDot(peer) {
  const how = peer.link ? peer.link.route.kind : peer.online ? "connecting" : "offline";
  const title = {
    direct: t("sync-route-direct"),
    relay: t("sync-route-relayed"),
    connecting: t("sync-route-connecting"),
    offline: t("sync-offline"),
  }[how];
  return h("span", { class: `peer-dot ${how}`, title, role: "img", "aria-label": title });
}

/** Lists the other computers syncing profile `profile`, or with null, the
 * user's other computers, in the `#<prefix>-peers` block, each with how
 * it's connected. A name is saved as soon as it's changed. On the Sync tab
 * (`prefix` "sync"), the computers that can change the profile can be
 * removed from it. */
async function renderPeers(prefix, profile) {
  const block = $(`#${prefix}-peers`);
  const list = $(`#${prefix}-peer-list`);
  // a list being typed or clicked in isn't pulled out from under the user
  if (list.contains(document.activeElement)) return;
  let found;
  try {
    found = await invoke("sync_peers", { id: profile });
  } catch (err) {
    if (prefix === "sync") showSyncError(err);
    else block.hidden = true;
    return;
  }
  if (list.contains(document.activeElement)) return;
  $(`#${prefix}-me`).textContent = t("sync-me", { id: shortId(found.me) });
  $(`#${prefix}-me`).title = found.me;
  const removable = prefix === "sync" && !state.profile?.following;
  list.replaceChildren(
    ...found.peers.map((peer) =>
      h(
        "li",
        { class: `peer${peer.online ? "" : " offline"}` },
        peerDot(peer),
        h(
          "div",
          { class: "peer-main" },
          h("div", { class: "peer-top" }, peerName(peer), goesBy(peer), peerId(peer.id)),
          peerStatus(peer),
        ),
        !peer.online && forgetButton(prefix, profile, peer),
        removable && peer.role !== "follower" && removeButton(prefix, profile, peer),
      ),
    ),
  );
  if (!found.peers.length) {
    list.append(h("li", { class: "muted" }, t("sync-no-peers")));
  }
  if (prefix === "sync") {
    const online = found.peers.filter((p) => p.online).length;
    $("#sync-summary").textContent = t("sync-summary", { online, count: found.peers.length });
    $("#sync-mode").textContent = t(MODES[found.connect] ?? MODES.any);
    $("#sync-error").hidden = true;
  }
  block.hidden = false;
}

function showSyncError(err) {
  $("#sync-error").textContent = errorText(err);
  $("#sync-error").hidden = false;
}

/** Keeps the `#<prefix>-peers` list up to date while `alive()` holds,
 * from now, whenever `visible()` too; started again, it stops the one
 * before. */
const polls = {};
function pollPeers(prefix, profile, alive, visible = () => true) {
  clearTimeout(polls[prefix]);
  const tick = async () => {
    if (!alive()) return;
    if (!document.hidden && visible()) await renderPeers(prefix, profile).catch(() => {});
    polls[prefix] = setTimeout(tick, POLL_EVERY);
  };
  tick();
}

/** Shows the open profile's Sync tab, for selectTab() in browse.js. */
export function showSyncTab() {
  const profile = state.profile?.id;
  if (!profile) return;
  pollPeers("sync", profile, () => !$("#tab-sync").hidden && state.profile?.id === profile);
  renderWhat(profile).catch(() => {});
}

// What's synced: a row for each kind of thing in the profile, saying
// whether it goes to everyone or just the user (their personal layer, which
// follows them to their own computers). Moving a mod is done from its own
// menu. Under it, the mods' settings the profile keeps in sync for
// everyone, by mod: each setting is the user's own unless it's synced,
// which is done from the ⋯ menus in its settings (form.js), so this only
// reads out what is, and opens a file's settings showing those.

/** "yes" if what's just the user's goes to all their linked computers. */
const devices = () => (state.profile?.devicesLinked ? "yes" : "no");

/** A cell saying what of something's in one place: `text`, or a dash for
 * nothing. */
const cell = (text, title) =>
  h("td", { class: text ? "" : "muted", title: text ? title : undefined }, text || "–");

/** Shows what of profile `profile` is synced with whom, on its Sync tab. */
async function renderWhat(profile) {
  const box = $("#sync-what");
  let what;
  try {
    what = await invoke("sync_overview", { id: profile });
  } catch {
    box.hidden = true;
    return;
  }
  if (state.profile?.id !== profile) return;
  box.hidden = !what.synced;
  if (!what.synced) return;
  const following = what.following ? "yes" : "no";
  $("#sync-what-everyone").textContent = t("sync-what-everyone", { following });
  $("#sync-what-everyone").title = t("sync-what-everyone-title", { following });
  $("#sync-what-mine").textContent = t("sync-what-mine");
  $("#sync-what-mine").title = t("sync-what-mine-title", { devices: devices() });

  const mods = (count) => count && t("sync-what-mods", { count });
  const rows = [
    h(
      "tr",
      {},
      h("th", { scope: "row", title: t("sync-what-mods-title") }, t("sync-what-mods-row")),
      cell(mods(what.everyone)),
      cell(mods(what.mine)),
    ),
    ...what.optional.map((f) =>
      h(
        "tr",
        {},
        h("th", { scope: "row", title: t("sync-what-optional-title") }, t("sync-what-optional-row", { folder: f.name })),
        cell(t("sync-what-optional-everyone", { count: f.mods })),
        cell(t(f.optedIn ? "sync-what-optional-on" : "sync-what-optional-off")),
      ),
    ),
  ];
  if (what.startingFiles) {
    rows.push(
      h(
        "tr",
        {},
        h("th", { scope: "row", title: t("sync-what-starting-title") }, t("sync-what-starting-row")),
        cell(t("sync-what-starting-everyone")),
        cell(null),
      ),
    );
  }
  $("#sync-what-rows").replaceChildren(...rows);
  renderSettings(profile, what);
}

/** What of a config file `f` (SyncedFile in core) is synced, in words. */
function syncedText(f) {
  const parts = [];
  if (f.whole) parts.push(t("sync-settings-whole"));
  if (f.groups) parts.push(t("sync-settings-groups", { count: f.groups }));
  if (f.settings) parts.push(t("sync-settings-settings", { count: f.settings }));
  const text = andList(parts);
  return f.except ? t("sync-settings-except", { what: text, count: f.except }) : text;
}

/** Shows what of profile `profile`'s mods' settings is synced, from its
 * overview `what`: a mod's name, then each of its files with what of it's
 * synced, which opens its settings showing those. */
function renderSettings(profile, what) {
  const list = $("#sync-settings-list");
  $("#sync-settings").hidden = false;
  $("#sync-settings-intro").textContent = t(
    what.following ? "sync-settings-intro-following" : "sync-settings-intro",
    { devices: devices(), any: what.settings.length ? "yes" : "no" },
  );
  const items = [];
  for (const m of what.settings) {
    const name = m.mod ?? t("sync-settings-other");
    m.files.forEach((f, i) =>
      items.push(
        h(
          "li",
          { class: "sync-setting" },
          h("span", { class: m.mod ? "sync-setting-name" : "sync-setting-name muted" }, i === 0 ? name : ""),
          h(
            "button",
            {
              type: "button",
              class: "link",
              title: t("sync-what-file-open"),
              onclick: () => showConfig({ path: f.path, title: f.title }, { show: "synced" }).catch(() => {}),
            },
            f.title ?? h("code", {}, f.path),
          ),
          h("small", { class: "muted" }, syncedText(f)),
          h("span", { class: "sync-setting-mark", "aria-hidden": "true" }, "⟳"),
        ),
      ),
    );
  }
  list.replaceChildren(...items);
}

$("#sync-mode-change").addEventListener("click", () => openSettings("computers").catch(() => {}));

function peerId(id) {
  return h("code", { class: "peer-id", title: id }, shortId(id));
}

/** What the person at `peer` goes by, beside the name the user's given it
 * (without one, it's the name box's placeholder instead). */
function goesBy(peer) {
  if (!peer.goesBy || !peer.name || peer.name === peer.goesBy) return null;
  return h("small", { class: "peer-goes-by muted" }, t("sync-peer-goes-by", { name: peer.goesBy }));
}

/** The name box for `peer`: the user's own name for it, and what the
 * person there goes by until they give it one. */
function peerName(peer) {
  let saved = peer.name ?? "";
  const input = h("input", {
    class: "peer-name",
    type: "text",
    value: saved,
    placeholder: peer.goesBy || t("sync-peer-name-placeholder"),
    title: peer.goesBy ? t("sync-peer-goes-by-title", { name: peer.goesBy }) : t("sync-peer-name-title"),
    maxlength: 64,
    spellcheck: "false",
    "aria-label": t("sync-peer-name-label", { id: peer.id }),
  });
  input.addEventListener("keydown", (e) => {
    // Enter would submit the dialog's form
    if (e.key === "Enter") {
      e.preventDefault();
      input.blur();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      input.value = saved;
      input.blur();
    }
  });
  input.addEventListener("change", async () => {
    const name = input.value.trim();
    if (name === saved) return;
    try {
      await invoke("sync_name_peer", { peer: peer.id, name });
    } catch (err) {
      status(errorText(err), true);
      input.value = saved;
      return;
    }
    saved = name;
    input.value = name;
    status(name ? t("sync-named", { id: shortId(peer.id), name }) : t("sync-unnamed", { id: shortId(peer.id) }));
  });
  return input;
}

/** A button that stops listing `peer`, offline, for profile `profile` (or
 * the user's other computers with null) on this computer. It comes back if
 * it's ever online again, so it needn't be asked twice. */
function forgetButton(prefix, profile, peer) {
  const who = peer.name || peer.goesBy || shortId(peer.id);
  const attrs = { type: "button", class: "peer-forget", title: t("sync-forget-title") };
  const button = h("button", attrs, t("sync-forget"));
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      await invoke("sync_forget_peer", { id: profile, peer: peer.id });
    } catch (err) {
      status(t("sync-forget-failed", { peer: who }), true);
      $(`#${prefix}-error`).textContent = errorText(err);
      $(`#${prefix}-error`).hidden = false;
      button.disabled = false;
      return;
    }
    status(t("sync-forgot", { peer: who }));
    button.blur();
    renderPeers(prefix, profile).catch(() => {});
  });
  return button;
}

/** A button that removes `peer` from profile `profile`, once clicked twice. */
function removeButton(prefix, profile, peer) {
  const who = peer.name || peer.goesBy || shortId(peer.id);
  let armed = false;
  const attrs = { type: "button", class: "peer-remove", title: t("sync-remove-title") };
  const button = h("button", attrs, t("sync-remove"));
  const disarm = () => {
    armed = false;
    button.textContent = t("sync-remove");
    button.classList.remove("danger");
  };
  button.addEventListener("blur", disarm);
  button.addEventListener("click", async () => {
    if (!armed) {
      armed = true;
      button.textContent = t("sync-remove-sure", { peer: who });
      button.classList.add("danger");
      return;
    }
    button.disabled = true;
    status(t("sync-removing", { peer: who }));
    let removed;
    try {
      removed = await invoke("sync_remove_peers", { id: profile, peers: [peer.id] });
    } catch (err) {
      $(`#${prefix}-error`).textContent = errorText(err);
      $(`#${prefix}-error`).hidden = false;
      status(t("sync-remove-failed", { peer: who }), true);
      button.disabled = false;
      disarm();
      return;
    }
    status(t("sync-removed", { peer: who, told: removed.told, waiting: removed.toTell ?? 0 }));
    button.blur();
    renderPeers(prefix, profile).catch(() => {});
  });
  return button;
}

// How this computer connects to others, in Settings → My computers. Saved
// as it's changed, which starts syncing again (sync_set_connect).

const settingsDialog = $("#settings-dialog");
const connectBox = $("#sync-connect");

async function renderConnect() {
  const connect = await run("sync_connect");
  for (const input of connectBox.querySelectorAll("input[name=connect]")) {
    input.checked = input.value === connect;
  }
  connectBox.dataset.saved = connect;
}

/** Saves `connect`, showing it picked, and redraws what shows it. */
async function setConnect(connect) {
  status(t("sync-reconnecting"));
  await invoke("sync_set_connect", { connect });
  for (const input of connectBox.querySelectorAll("input[name=connect]")) {
    input.checked = input.value === connect;
  }
  connectBox.dataset.saved = connect;
  if (!$("#tab-sync").hidden && state.profile) renderPeers("sync", state.profile.id).catch(() => {});
}

autosave($("#settings-app")).watch(connectBox, (input) => {
  if (input.name !== "connect" || !input.checked) return false;
  const label = t("settings-connect-label");
  return autosave($("#settings-app")).change(
    label,
    async () => {
      const before = connectBox.dataset.saved ?? "any";
      const after = input.value;
      if (after === before) return null;
      try {
        await setConnect(after);
      } catch (err) {
        await renderConnect().catch(() => {});
        throw err;
      }
      return {
        message: t("sync-connect-saved", { mode: t(MODES[after]) }),
        undo: () => setConnect(before),
        redo: () => setConnect(after),
      };
    },
    { tab: "computers" },
  );
});

// The user's name, in Settings → My computers, which the people they sync
// with see on settings they send (sync_set_my_name). Saved as it's
// changed.

const myName = $("#my-name");

async function renderMyName() {
  const me = await run("sync_me");
  myName.value = me.name ?? "";
  myName.defaultValue = myName.value;
}

/** Goes by `name`, showing it. */
async function setMyName(name) {
  await invoke("sync_set_my_name", { name });
  myName.value = name;
  myName.defaultValue = name;
}

autosave($("#settings-app")).watch($("#my-name-field"), () => {
  return autosave($("#settings-app")).change(
    t("settings-my-name"),
    async () => {
      const before = myName.defaultValue;
      const after = myName.value.trim();
      if (after === before) return null;
      await setMyName(after);
      return {
        message: t(after ? "sync-my-name-saved" : "sync-my-name-cleared"),
        undo: () => setMyName(before),
        redo: () => setMyName(after),
      };
    },
    { tab: "computers" },
  );
});

// Asking the user what to go by (#my-name-dialog), the first time they
// share a profile, join one or send settings over sync, so the people they
// sync with don't see them as "Someone". It's the same name as in
// Settings → My computers.

const myNameDialog = $("#my-name-dialog");
const myNameForm = $("#my-name-form");
/** The intro for each reason askMyName() is asked for. */
const WHY = { share: "my-name-why-share", join: "my-name-why-join", send: "my-name-why-send" };

/**
 * Asks the user for a name if they haven't given one, saying it's for
 * `reason` ("share", "join" or "send"). Resolves to whether to go ahead:
 * true if they have a name (or it can't be told), false if they cancelled.
 * Joining has happened already, so there it's Later rather than Cancel.
 */
export async function askMyName(reason) {
  const me = await invoke("sync_me").catch(() => null);
  if (!me || me.name) return true;
  myNameForm.reset();
  $("#my-name-why").textContent = t(WHY[reason]);
  $("#my-name-cancel").textContent = t(reason === "join" ? "my-name-skip" : "cancel");
  $("#my-name-error").hidden = true;
  myNameDialog.returnValue = "";
  myNameDialog.showModal();
  await new Promise((resolve) => myNameDialog.addEventListener("close", resolve, { once: true }));
  return myNameDialog.returnValue === "saved";
}

myNameForm.querySelector("[value=cancel]").addEventListener("click", () => myNameDialog.close());

myNameForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const name = myNameForm.elements.name.value.trim();
  const error = $("#my-name-error");
  if (!name) {
    error.textContent = t("my-name-empty");
    error.hidden = false;
    return;
  }
  try {
    await setMyName(name);
  } catch (err) {
    error.textContent = errorText(err);
    error.hidden = false;
    return;
  }
  status(t("sync-my-name-saved"));
  myNameDialog.close("saved");
});

// Sharing, from the profile's menu in the sidebar.

const shareForm = $("#share-form");
/** The profile being shared, and how it's synced already (or null). */
let sharing = null;
let sharingStatus = null;

$("#share-profile").addEventListener("click", async () => {
  closeProfileMenu();
  sharing = menuTarget();
  sharingStatus = await run("sync_status", { id: sharing.id });
  shareForm.reset();
  $("#share-title").textContent = t("share-title-profile", { profile: sharing.label });
  const following = sharingStatus && !sharingStatus.writable;
  // A profile this computer only follows can only be passed on to follow.
  shareForm.elements.mode.value = following ? "read" : "write";
  shareForm.querySelector("[value=write]").disabled = following;
  const note = $("#share-state");
  note.hidden = !sharingStatus;
  note.textContent = following
    ? t("share-following")
    : t("share-already");
  $("#share-leave").hidden = !sharingStatus;
  $("#share-who").hidden = !sharingStatus;
  $("#share-offer").replaceChildren();
  showTicket(null);
  $("#share-dialog").showModal();
});

/** Shows the ticket made for the profile, or goes back to choosing how. */
function showTicket(ticket) {
  $("#share-ticket").hidden = !ticket;
  $("#share-copy").hidden = !ticket;
  $("#share-modes").hidden = !!ticket;
  $("#share-submit").hidden = !!ticket;
  $("#share-error").hidden = true;
  if (ticket) {
    shareForm.elements.ticket.value = ticket;
    shareForm.elements.ticket.select();
  }
}

shareForm.querySelector("[value=cancel]").addEventListener("click", () => {
  $("#share-dialog").close();
});

shareForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const profile = sharing;
  const writable = shareForm.elements.mode.value === "write";
  const submit = $("#share-submit");
  if (!(await askMyName("share"))) return;
  submit.disabled = true;
  status(t("share-sharing", { profile: profile.label }));
  let ticket;
  try {
    ticket = await invoke("sync_share", { id: profile.id, writable });
  } catch (err) {
    $("#share-error").textContent = String(err);
    $("#share-error").hidden = false;
    status(t("share-failed", { profile: profile.label }), true);
    return;
  } finally {
    submit.disabled = false;
  }
  $("#share-note").textContent = writable
    ? t("share-note-write")
    : t("share-note-read");
  showTicket(ticket);
  sharingStatus ??= { writable };
  $("#share-who").hidden = false;
  status(t("share-keep-open", { profile: profile.label }));
  state.overview = await run("overview");
  renderSidebar();
  await offerDaemon($("#share-offer"));
});

$("#share-copy").addEventListener("click", () => copyText(shareForm.elements.ticket));

// the profile shared may not be the one that's open
$("#share-sync-tab").addEventListener("click", async () => {
  const profile = sharing;
  $("#share-dialog").close();
  const game = state.overview.profiles.find((p) => p.id === profile.id)?.game;
  await go(() => (game && game !== state.game ? openGame(game, profile.id) : openProfile(profile.id)));
  selectTab(SYNC_TAB);
});

$("#share-computers").addEventListener("click", () => {
  $("#share-dialog").close();
  openSettings("computers").catch(() => {});
});

$("#share-leave").addEventListener("click", async () => {
  const profile = sharing;
  try {
    await invoke("sync_leave", { id: profile.id });
  } catch (err) {
    $("#share-error").textContent = String(err);
    $("#share-error").hidden = false;
    return;
  }
  $("#share-dialog").close();
  status(t("share-left", { profile: profile.label }));
  state.overview = await run("overview");
  renderSidebar();
});

/**
 * Joins what `ticket` was made for: a shared profile, or the user's other
 * computers. Throws if it can't, for the caller to show; showJoined() then
 * opens it.
 */
export async function joinTicket(ticket) {
  status(t("join-waiting"));
  try {
    return await invoke("sync_join", { ticket });
  } catch (err) {
    status(t("join-failed"), true);
    throw err;
  }
}

/** Opens what joinTicket() joined, wherever it belongs. */
export async function showJoined(joined) {
  if (joined.kind === "devices") {
    linked(joined);
    return;
  }
  state.overview = await run("overview");
  const { id } = joined;
  const profile = state.overview.profiles.find((p) => p.id === id);
  await go(() => (profile.game === state.game ? openProfile(id) : openGame(profile.game, id)));
  renderSidebar();
  // its mods are still coming: patchwork://joined says when they're here
  if (!fetched.has(id)) status(t("join-fetching", { profile: profile.label }));
  await askMyName("join");
  await offerDaemonAfterJoining(profile.label);
}

/** Joined profiles whose mods have been fetched already, in case that
 * happens before showJoined() has opened them. */
const fetched = new Set();

// A profile sync_join returned straight away, once its files and mods are
// here (or couldn't be fetched).
listen("patchwork://joined", async ({ payload: e }) => {
  fetched.add(e.profile);
  if (e.warnings.length) {
    activity.event({ kind: "sync", profile: e.profile, message: t("join-done-warnings", { profile: e.label }), details: e.warnings });
    status(t("join-done-warnings", { profile: e.label }), true);
  } else {
    status(t("join-done", { profile: e.label }));
  }
  if (e.profile === state.profile?.id) await refresh().catch(() => {});
});

// My computers, in Settings: linking this computer to the user's others, by
// making a ticket here or pasting one from there. Its buttons act at once,
// apart from the dialog's Save.

/** Shows whether this computer's linked, for when Settings opens. */
export async function renderComputers() {
  $("#computers-text").value = "";
  $("#computers-paste").value = "";
  $("#computers-offer").replaceChildren();
  const isLinked = await run("sync_linked");
  showComputers(isLinked, null);
  await renderConnect();
  await renderMyName();
  if (isLinked) pollComputers();
}

/** Keeps the user's other computers up to date while Settings is open. */
function pollComputers() {
  pollPeers(
    "computers",
    null,
    () => settingsDialog.open && !$("#computers-unlink").hidden,
    () => !$("#settings-app").hidden && !$("#computers").classList.contains("other-tab"),
  );
}

/** Shows whether this computer's linked, and the ticket made for linking
 * another, if there is one. */
function showComputers(isLinked, ticket) {
  $("#computers-state").hidden = !isLinked;
  $("#computers-unlink").hidden = !isLinked;
  if (!isLinked) $("#computers-peers").hidden = true;
  $("#computers-ticket").hidden = !ticket;
  $("#computers-copy").hidden = !ticket;
  $("#computers-create").hidden = !!ticket;
  // a computer that's linked already links others by its own ticket
  $("#computers-join").hidden = isLinked || !!ticket;
  $("#computers-submit").hidden = isLinked || !!ticket;
  $("#computers-error").hidden = true;
  if (ticket) {
    $("#computers-text").value = ticket;
    $("#computers-text").select();
  }
}

function computersError(err) {
  $("#computers-error").textContent = String(err);
  $("#computers-error").hidden = false;
}

$("#computers-create").addEventListener("click", async () => {
  const create = $("#computers-create");
  create.disabled = true;
  status(t("computers-linking"));
  let ticket;
  try {
    ticket = await invoke("sync_link");
  } catch (err) {
    computersError(err);
    status(t("computers-link-failed"), true);
    return;
  } finally {
    create.disabled = false;
  }
  showComputers(true, ticket);
  pollComputers();
  status(t("computers-keep-open"));
  await refresh().catch(() => {});
  await offerDaemon($("#computers-offer"));
});

$("#computers-copy").addEventListener("click", () => copyText($("#computers-text")));

$("#computers-submit").addEventListener("click", async () => {
  const ticket = $("#computers-paste").value.trim();
  if (!ticket) {
    computersError(t("computers-paste-first"));
    return;
  }
  const submit = $("#computers-submit");
  submit.disabled = true;
  status(t("computers-waiting"));
  let joined;
  try {
    joined = await invoke("sync_join", { ticket });
  } catch (err) {
    computersError(err);
    status(t("computers-link-failed"), true);
    return;
  } finally {
    submit.disabled = false;
  }
  $("#computers-paste").value = "";
  if (joined.kind === "devices") {
    showComputers(true, null);
    pollComputers();
    await linked(joined);
    await offerDaemon($("#computers-offer"));
  } else {
    // a ticket from Share… works here too, for just that profile
    showComputers(false, null);
    status(t("computers-was-profile"));
    await refresh().catch(() => {});
  }
});

$("#computers-unlink").addEventListener("click", async () => {
  try {
    await invoke("sync_unlink");
  } catch (err) {
    computersError(err);
    return;
  }
  showComputers(false, null);
  status(t("computers-unlinked"));
});

/** Says this computer's been linked to the user's others. */
async function linked({ profiles }) {
  status(t("computers-linked", { count: profiles }));
  await refresh().catch(() => {});
}
