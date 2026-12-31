// Settings → Folders: where patchwork keeps its own files, how big each
// is, opening them, and moving the data folder, or just the mods' files,
// somewhere else (a bigger drive, say), with what's in it brought over. The backend looks folders
// up by id, so the window can only open ones patchwork knows about (see
// locations.rs).

import { CommandCancelled, invoke, listen, status } from "./state.js";
import { $, copyString, h } from "./dom.js";
import { onContext } from "./menu.js";
import { lang, t } from "./i18n.js";

/** Each folder's name and what's in it are the messages app-folder-<id>
 *  and app-folder-<id>-about. */
const FOLDERS = {
  config: {},
  data: {
    movable: "data-move-pick-data",
    title: "data-move-title",
    // a folder of its own, in a folder with other things in
    own: "patchwork",
  },
  store: {
    // it's most of Data's size, so it can move on its own
    movable: "data-move-pick-store",
    title: "data-move-title-store",
    own: "patchwork-mods",
    in: "data",
  },
  profiles: { in: "data" },
  backups: { in: "data" },
  cache: {},
};

/** The order folders are listed in, with what's in Data under it. */
const ORDER = ["config", "data", "store", "profiles", "backups", "cache"];

/** Formats for sizes in each unit, with as many decimals as each shows. */
const SIZES = [
  [1, "byte", 0],
  [1e3, "kilobyte", 0],
  [1e6, "megabyte", 1],
  [1e9, "gigabyte", 2],
].map(([scale, unit, digits]) => ({
  scale,
  format: new Intl.NumberFormat(lang, {
    style: "unit",
    unit,
    unitDisplay: "short",
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }),
}));

/** `bytes` in megabytes, with one decimal, like "1.5 MB": for a size
 *  that's going up, so its unit doesn't keep changing. */
export const megabytes = (bytes) => SIZES[2].format.format(bytes / 1e6);

/** `bytes` as a size in the language in use, like "1.5 MB". */
export function size(bytes) {
  return sizeIn(bytes, bytes);
}

/** `bytes` as a size in the unit `like` would be shown in, so "1.1 GB of
 *  2.3 GB" doesn't show its two sizes in different units. */
export function sizeIn(bytes, like) {
  const { scale, format } = SIZES.findLast((s) => like >= s.scale) ?? SIZES[0];
  return format.format(bytes / scale);
}

/** Each folder's size once it's worked out, for the bars. */
let sizes = new Map();

/** Fills in the Folders tab, as a tree with what's in Data under it, with
 *  sizes (and bars comparing them) as they're worked out. */
export async function renderFolders() {
  const { folders, home } = await invoke("app_folders");
  const homeNote = $("#app-folders-home");
  homeNote.hidden = !home;
  homeNote.textContent = home ? t("app-folders-home", { path: home }) : "";
  sizes = new Map();
  const rank = (f) => {
    const i = ORDER.indexOf(f.id);
    return i < 0 ? ORDER.length : i;
  };
  const sorted = [...folders].sort((a, b) => rank(a) - rank(b));
  $("#app-folders-list").replaceChildren(...sorted.map(folderRow));
  for (const f of folders) {
    if (!f.exists) continue;
    invoke("folder_size", { id: f.id }).then(
      (bytes) => {
        sizes.set(f.id, bytes);
        const cell = document.querySelector(`#app-folders-list [data-size="${f.id}"]`);
        if (cell) cell.textContent = size(bytes);
        showBars();
      },
      () => {},
    );
  }
}

/** Sets each folder's bar against the biggest one's. */
function showBars() {
  const biggest = Math.max(1, ...sizes.values());
  for (const [id, bytes] of sizes) {
    const bar = document.querySelector(`#app-folders-list [data-folder="${id}"] .app-folder-bar`);
    bar?.style.setProperty("--pw-folder-size", String(bytes / biggest));
  }
}

function folderRow(f) {
  const about = FOLDERS[f.id] ?? {};
  const known = f.id in FOLDERS;
  const name = known ? t(`app-folder-${f.id}`) : f.id;
  // mods' files moved out of Data are a folder of their own
  const inside = about.in && !f.moved;
  const open = () => invoke("open_app_folder", { id: f.id }).catch((err) => status(String(err), true));
  const move = Boolean(about.movable);
  const clean = f.id === "store" && f.exists;
  const li = h(
    "li",
    { class: `app-folder${inside ? " app-folder-inside" : ""}`, "data-folder": f.id, title: f.path },
    h(
      "span",
      { class: "app-folder-name" },
      h("b", {}, name),
      f.moved ? h("small", { class: "muted" }, " ", t("app-folder-moved")) : null,
      h("small", { class: "muted app-folder-about" }, known ? t(`app-folder-${f.id}-about`) : ""),
    ),
    h("span", { class: "app-folder-bar", "aria-hidden": "true" }),
    h("small", { class: "muted app-folder-size", "data-size": f.id }, f.exists ? "…" : t("app-folder-not-made")),
    h(
      "span",
      { class: "app-folder-actions" },
      inside ? null : h("button", { type: "button", onclick: open }, t("open")),
      f.usual
        ? h(
            "button",
            {
              type: "button",
              title: t("app-folder-move-back-title", { path: f.usual }),
              onclick: () => startMove(f.id, f.usual),
            },
            t("app-folder-move-back"),
          )
        : null,
      move ? h("button", { type: "button", onclick: () => startMove(f.id) }, t("app-folder-move")) : null,
      clean ? h("button", { type: "button", onclick: startClean }, t("app-folder-clean")) : null,
    ),
  );
  onContext(li, () => [
    { label: t("open"), run: open },
    { label: t("app-folder-copy-path"), run: () => copyString(f.path, t("copied-path")) },
    f.usual && {
      label: t("app-folder-move-back"),
      title: t("app-folder-move-back-title", { path: f.usual }),
      run: () => startMove(f.id, f.usual),
    },
    move && { label: t("app-folder-move"), run: () => startMove(f.id) },
    clean && { label: t("app-folder-clean"), run: startClean },
  ]);
  return li;
}

// Removing mods' files nothing uses any more: what would go is worked out
// first, to ask before removing it.

const cleanDialog = $("#store-clean-dialog");
let cleaning = false;

async function startClean() {
  const go = $("#store-clean-go");
  go.disabled = true;
  go.textContent = t("store-clean-go");
  $("#store-clean-error").hidden = true;
  $("#store-clean-summary").textContent = t("store-clean-working");
  cleanDialog.showModal();
  try {
    const found = await invoke("clean_store", { remove: false });
    if (!found.bytes) {
      $("#store-clean-summary").textContent = t("store-clean-nothing");
      return;
    }
    $("#store-clean-summary").textContent = t("store-clean-found", { size: size(found.bytes), count: found.mods });
    go.textContent = t("store-clean-go-size", { size: size(found.bytes) });
    go.disabled = false;
  } catch (err) {
    $("#store-clean-summary").textContent = "";
    showCleanError(err);
  }
}

function showCleanError(err) {
  const p = $("#store-clean-error");
  p.textContent = String(err);
  p.hidden = false;
}

$("#store-clean-go").addEventListener("click", async () => {
  if (cleaning) return;
  cleaning = true;
  const go = $("#store-clean-go");
  go.disabled = true;
  go.textContent = t("store-clean-removing");
  try {
    const removed = await invoke("clean_store", { remove: true });
    cleanDialog.close();
    status(t("store-cleaned", { size: size(removed.bytes) }));
    renderFolders();
  } catch (err) {
    go.textContent = t("store-clean-go");
    showCleanError(err);
  } finally {
    cleaning = false;
  }
});

cleanDialog.addEventListener("cancel", (e) => {
  if (cleaning) e.preventDefault();
});

// Moving the data folder, or the mods' files (the store).

const dialog = $("#data-move-dialog");
const sep = (path) => (path.includes("\\") && !path.includes("/") ? "\\" : "/");
const join = (dir, name) => (dir.endsWith(sep(dir)) ? dir + name : dir + sep(dir) + name);
const baseName = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? "";

/** What's being moved: `data` or `store`. */
let what = "data";
/** Where it usually is, which it can go back to as it is. */
let usual = null;
/** The plan shown, once one's been worked out. */
let plan = null;
let moving = false;

async function pick() {
  const picked = await window.__TAURI__.dialog.open({ directory: true, title: t(FOLDERS[what].movable) });
  return picked || null;
}

/** Moves folder `id` to `to`, or to a folder picked first. */
async function startMove(id, to = null) {
  what = id;
  usual = to;
  const picked = to ?? (await pick());
  if (!picked) return;
  resetDialog();
  dialog.showModal();
  await showPlan(picked);
}

function resetDialog() {
  plan = null;
  moving = false;
  $("#data-move-title").textContent = t(FOLDERS[what].title);
  $("#data-move-summary").textContent = t("data-move-working");
  $("#data-move-to").value = "";
  $("#data-move-how").textContent = "";
  $("#data-move-conflicts").hidden = true;
  $("#data-move-progress").hidden = true;
  $("#data-move-error").hidden = true;
  $("#data-move-close").hidden = false;
  $("#data-move-close").disabled = false;
  $("#data-move-pick").disabled = false;
  $("#data-move-stop").hidden = true;
  $("#data-move-restart").hidden = true;
  $("#data-move-go").hidden = false;
  $("#data-move-go").disabled = true;
}

function showError(err) {
  const p = $("#data-move-error");
  p.textContent = String(err);
  p.hidden = false;
}

/**
 * Works out moving to `picked`. A folder with other things in it gets a
 * folder of its own in it (`patchwork`, or `patchwork-mods` for mods'
 * files), rather than what's moved spread among them, unless it's called
 * that already. Where it usually is is used as it is.
 */
async function showPlan(picked) {
  $("#data-move-error").hidden = true;
  $("#data-move-go").disabled = true;
  const own = FOLDERS[what].own;
  try {
    let next = await invoke("plan_data_move", { what, to: picked });
    if (!next.empty && picked !== usual && baseName(picked).toLowerCase() !== own) {
      next = await invoke("plan_data_move", { what, to: join(picked, own) });
    }
    plan = next;
  } catch (err) {
    plan = null;
    $("#data-move-summary").textContent = "";
    $("#data-move-to").value = picked;
    showError(err);
    return;
  }
  $("#data-move-summary").textContent = t("data-move-summary", {
    size: size(plan.bytes),
    files: plan.files,
    from: plan.from,
  });
  $("#data-move-to").value = plan.to;
  $("#data-move-how").textContent = [
    plan.sameDrive === true
      ? t("data-move-same-drive")
      : plan.sameDrive === false
        ? t("data-move-other-drive")
        : t("data-move-maybe-other-drive"),
    what === "store" && plan.sameDrive !== true ? t("data-move-hard-links") : "",
    t("data-move-after"),
  ]
    .filter(Boolean)
    .join(" ");
  const conflicts = plan.conflicts;
  $("#data-move-conflicts").hidden = !conflicts.length;
  $("#data-move-conflict-list").replaceChildren(...conflicts.map((c) => h("li", {}, h("code", {}, c))));
  $("#data-move-go").disabled = conflicts.length > 0;
}

$("#data-move-pick").addEventListener("click", async () => {
  const picked = await pick();
  if (picked) await showPlan(picked);
});

$("#data-move-go").addEventListener("click", async () => {
  if (!plan || moving) return;
  moving = true;
  $("#data-move-go").hidden = true;
  $("#data-move-pick").disabled = true;
  $("#data-move-close").hidden = true;
  $("#data-move-stop").hidden = false;
  $("#data-move-progress").hidden = false;
  $("#data-move-bar").value = 0;
  $("#data-move-progress-text").textContent = t("data-move-starting");
  try {
    // restarts the app once it's done, so this only returns if it failed
    await invoke("move_data", { what, to: plan.to });
  } catch (err) {
    moving = false;
    $("#data-move-progress").hidden = true;
    $("#data-move-stop").hidden = true;
    const cancelled = err instanceof CommandCancelled;
    showError(
      cancelled ? t("data-move-stopped") : t("data-move-failed", { error: String(err) }),
    );
    // syncing and the daemon were stopped for it
    $("#data-move-restart").hidden = false;
    $("#data-move-close").hidden = false;
    $("#data-move-close").textContent = t("close");
  }
});

listen("patchwork://data-move", ({ payload: p }) => {
  if (!moving) return;
  $("#data-move-bar").value = p.total ? p.done / p.total : 0;
  $("#data-move-progress-text").textContent = t("size-of", { done: size(p.done), total: size(p.total) });
});

$("#data-move-stop").addEventListener("click", () => {
  $("#data-move-progress-text").textContent = t("data-move-stopping");
  invoke("cancel_job").catch(() => {});
});

$("#data-move-restart").addEventListener("click", () => invoke("restart_app"));

// Escape mustn't close it while it moves.
dialog.addEventListener("cancel", (e) => {
  if (moving) e.preventDefault();
});
