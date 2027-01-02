// Settings → Extensions: extensions installed rather than built in
// (WebAssembly components; see extensions.rs). Installs them from the
// registry, a link or a file, updates, turns off and removes them, and
// lets one fetch from sites it wasn't allowed to. Before installing, or
// allowing more sites, it asks about the sites in #extension-hosts-dialog.
// Extensions load when Patchwork opens, so a bar offers a restart once
// anything has changed.

import { errorText, invoke, run, status } from "./state.js";
import { $, h } from "./dom.js";
import { andList, t } from "./i18n.js";

const installedList = $("#extensions-installed");
const availableList = $("#extensions-available");
const fromInput = $("#extensions-from");

/** Fills the section in from what's installed and listed now. */
export async function renderExtensions() {
  const list = await invoke("extensions_list");
  $("#extensions-unsupported").hidden = list.supported;
  $("#extensions-restart").hidden = !list.restart;
  $("#extensions-installed-section").hidden = !list.installed.length;
  $("#extensions-available-section").hidden = !list.available.length;
  $("#extensions-none").hidden = !!(list.installed.length || list.available.length);
  installedList.replaceChildren(...list.installed.map(installedRow));
  availableList.replaceChildren(...list.available.map((l) => availableRow(l, list.supported)));
  const problems = $("#extensions-problems");
  problems.hidden = !list.problems.length;
  problems.textContent = list.problems.join("\n");
}

/** Fills the section in again, saying in the status bar if it can't. */
const refresh = () => renderExtensions().catch((err) => status(errorText(err), true));

/** The lines under an extension's name: what it's for and where it reaches. */
function details({ description, games, hosts, replacesBuiltin, homepage }) {
  return [
    description && h("small", { class: "muted" }, description),
    games?.length && h("small", { class: "muted" }, t("extension-games", { games: andList(games) })),
    h(
      "small",
      { class: "muted" },
      hosts.length ? t("extension-hosts", { hosts: andList(hosts) }) : t("extension-no-hosts"),
    ),
    replacesBuiltin && h("small", { class: "muted" }, t("extension-replaces-builtin")),
    // dom.js opens it in the browser
    homepage && h("small", {}, h("a", { href: homepage }, t("extension-homepage"))),
  ];
}

/** Runs `work`, with `button` greyed out meanwhile, then fills the section in again. */
async function busy(button, work) {
  button.disabled = true;
  try {
    await work();
  } catch (err) {
    status(errorText(err), true);
  } finally {
    button.disabled = false;
    await refresh();
  }
}

/** An installed extension: on/off, its state, and what can be done with it. */
function installedRow(e) {
  const title = e.name ?? e.id;
  const state = !e.enabled
    ? t("extension-state-off")
    : e.changed
      ? t("extension-state-restart")
      : e.loaded
        ? null
        : e.wantsHosts.length
          ? t("extension-state-wants-hosts", { hosts: andList(e.wantsHosts) })
          : t("extension-state-not-loaded");
  const from =
    e.fromKind === "registry"
      ? t("extension-from-registry")
      : t(e.fromKind === "link" ? "extension-from-link" : "extension-from-file", { from: e.from });
  const toggle = h("input", {
    type: "checkbox",
    role: "switch",
    "aria-label": t("extension-enabled", { name: title }),
    onchange: () =>
      busy(toggle, () => run("extension_set_enabled", { id: e.id, enabled: toggle.checked })),
  });
  toggle.checked = e.enabled;
  const actions = [];
  if (e.update) {
    const update = h("button", { type: "button", class: "primary" }, t("extension-update", { version: e.update }));
    update.addEventListener("click", () => busy(update, () => install(e.id)));
    actions.push(update);
  }
  if (e.wantsHosts.length) {
    const allow = h("button", { type: "button" }, t("extension-allow"));
    allow.addEventListener("click", () => busy(allow, () => allowMore(e, title)));
    actions.push(allow);
  }
  const remove = h("button", { type: "button", class: "danger-text" }, t("remove-remove"));
  remove.addEventListener("click", () => busy(remove, () => run("extension_remove", { id: e.id })));
  actions.push(remove);
  return h(
    "li",
    { class: "extension", "data-extension": e.id, "data-off": !e.enabled ? "" : null },
    h(
      "div",
      { class: "extension-text" },
      h(
        "span",
        { class: "extension-name" },
        h("b", {}, title),
        e.version && h("span", { class: "muted" }, ` ${e.version}`),
      ),
      state && h("small", { class: e.wantsHosts.length ? "error" : "muted" }, state),
      ...details(e),
      h("small", { class: "muted extension-from" }, from),
    ),
    h("div", { class: "extension-actions" }, ...actions, h("span", { class: "switch" }, toggle)),
  );
}

/** One the registry lists that isn't installed. */
function availableRow(l, supported) {
  const button = h("button", { type: "button", disabled: !supported }, t("settings-extensions-install"));
  button.addEventListener("click", () => busy(button, () => install(l.id)));
  return h(
    "li",
    { class: "extension", "data-extension": l.id },
    h(
      "div",
      { class: "extension-text" },
      h("span", { class: "extension-name" }, h("b", {}, l.name), h("span", { class: "muted" }, ` ${l.version}`)),
      ...details(l),
    ),
    h("div", { class: "extension-actions" }, button),
  );
}

/**
 * Asks about the sites in `hosts` in #extension-hosts-dialog, with `title`,
 * `summary` and `yes` as its heading, text and button, and `note` under the
 * list if given. Resolves to whether the user said yes.
 */
function askHosts({ title, summary, hosts, yes, note }) {
  const dialog = $("#extension-hosts-dialog");
  dialog.querySelector("h2").textContent = title;
  $("#extension-hosts-summary").textContent = summary;
  $("#extension-hosts-list").replaceChildren(...hosts.map((host) => h("li", {}, h("code", {}, host))));
  $("#extension-hosts-list").hidden = !hosts.length;
  $("#extension-hosts-note").hidden = !note;
  $("#extension-hosts-note").textContent = note ?? "";
  $("#extension-hosts-yes").textContent = yes;
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "yes"), { once: true }),
  );
}

/**
 * Installs (or updates) the extension `what` names: a listed id, a link or
 * a file. It's fetched and looked at first; if it fetches from sites it
 * isn't allowed to yet, or takes a built-in extension's place, the user is
 * asked. Gives whether it was installed.
 */
async function install(what) {
  const p = await run("extension_prepare", { what });
  const name = p.name ?? p.id;
  if (p.newHosts.length || (p.replacesBuiltin && !p.update)) {
    const ok = await askHosts({
      title: t(p.update ? "extension-ask-update-title" : "extension-ask-title", { name }),
      summary: p.newHosts.length
        ? t(p.update ? "extension-ask-more-hosts" : "extension-ask-hosts", { name, count: p.newHosts.length })
        : t("extension-ask-no-hosts", { name }),
      hosts: p.newHosts,
      yes: t(p.update ? "extension-ask-yes-update" : "extension-ask-yes"),
      note: p.replacesBuiltin ? t("extension-replaces-builtin") : null,
    });
    if (!ok) {
      await invoke("extension_cancel");
      return false;
    }
  }
  await run("extension_install", { id: p.id });
  status(t(p.update ? "extension-updated" : "extension-installed", { name }));
  return true;
}

/** Lets installed extension `e` fetch from the sites it wants, if the user says so. */
async function allowMore(e, name) {
  const ok = await askHosts({
    title: t("extension-allow-title", { name }),
    summary: t("extension-ask-more-hosts", { name, count: e.wantsHosts.length }),
    hosts: e.wantsHosts,
    yes: t("extension-allow"),
  });
  if (ok) await run("extension_allow", { id: e.id, hosts: e.wantsHosts });
}

/** Installs what's in the box (a link or a file's path), emptying it after. */
function installTyped() {
  const what = fromInput.value.trim();
  if (!what) return fromInput.focus();
  busy($("#extensions-from-install"), async () => {
    if (await install(what)) fromInput.value = "";
  });
}

$("#extensions-from-install").addEventListener("click", installTyped);
fromInput.addEventListener("keydown", (e) => {
  if (e.key !== "Enter") return;
  e.preventDefault();
  installTyped();
});

$("#extensions-from-file").addEventListener("click", async () => {
  let picked;
  try {
    picked = await window.__TAURI__.dialog.open({
      directory: false,
      multiple: false,
      title: t("extension-file-title"),
      filters: [{ name: t("extension-file-filter"), extensions: ["wasm"] }],
    });
  } catch (err) {
    return status(String(err), true);
  }
  if (picked) busy($("#extensions-from-file"), () => install(picked));
});

$("#extensions-restart-button").addEventListener("click", () => run("extensions_restart").catch(() => {}));
