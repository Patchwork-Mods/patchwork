// Adding mods from files on this computer, like `patchwork add local:<path>`:
// the "From file…" button by each link box (.link-pick-file) opens the
// system's file picker, and files or folders dropped on the window while a
// game is open are added the same way. Each one becomes a `local` mod (see
// local.rs in patchwork-sources): an archive is unpacked, a folder is taken
// as it is, and any other file is deployed as-is. Added on a kind's tab
// (see kinds.js), like Shader packs, a file is said to be of that kind.

import { listen, run, state, status } from "./state.js";
import { $ } from "./dom.js";
import { renderProfile } from "./profile.js";
import { refreshDetails } from "./details.js";
import { askForProfile } from "./profilestart.js";
import { addedKind } from "./kinds.js";
import { t } from "./i18n.js";

/** Whether files are being added, so a second drop waits its turn. */
let adding = false;

/**
 * Adds every path in `paths` to the open profile, asking for a profile
 * next to `form` first if the game has none. A path that fails is said in
 * the status bar, and the rest are still added.
 */
export async function addFiles(paths, form) {
  if (!paths.length || !state.game) return;
  if (adding) return status(t("add-file-busy"), true);
  if (!state.profile && !(await askForProfile(form, { after: true }))) return;
  const p = state.profile;
  const kind = addedKind();
  adding = true;
  const added = [];
  const failed = [];
  try {
    for (const path of paths) {
      status(
        paths.length > 1
          ? t("add-file-adding-of", { done: added.length + failed.length + 1, count: paths.length })
          : t("add-file-adding"),
      );
      try {
        const result = await run("add_mod", { id: p.id, source: "local", modId: path });
        added.push(result.name);
        let profile = result.profile;
        if (kind && !profile.mods.find((m) => m.name === result.name)?.kind) {
          profile = await run("set_mod_kind", { id: p.id, name: result.name, kind });
        }
        if (state.profile?.id === p.id) state.profile = profile;
      } catch (err) {
        failed.push(`${baseName(path)}: ${err}`);
      }
    }
  } finally {
    adding = false;
  }
  if (added.length && state.profile?.id === p.id) {
    renderProfile();
    refreshDetails();
  }
  if (failed.length) {
    status(t("add-file-failed", { files: failed.join("; ") }), true);
  } else {
    status(added.length === 1 ? t("add-file-added", { mod: added[0] }) : t("add-file-added-many", { count: added.length }));
  }
}

function baseName(path) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** The link box on the tab that's open, for asking for a profile beside it. */
function visibleForm() {
  return state.tab === "add" ? $("#browse-link") : $("#mods-link");
}

for (const form of [$("#mods-link"), $("#browse-link")]) {
  form.querySelector(".link-pick-file").addEventListener("click", async () => {
    let picked;
    try {
      picked = await window.__TAURI__.dialog.open({
        directory: false,
        multiple: true,
        title: t("add-file-title"),
      });
    } catch (err) {
      return status(String(err), true);
    }
    if (picked) await addFiles([picked].flat(), form);
  });
}

// Dropping files on the window. The webview's own drag and drop is off
// (Tauri takes it over to give the dropped files' paths), so nothing else
// on the page sees these.
const root = document.documentElement;

function dropping(on) {
  if (on && state.game) root.dataset.dropping = "";
  else delete root.dataset.dropping;
}

listen("tauri://drag-enter", ({ payload }) => dropping(payload?.paths?.length > 0));
listen("tauri://drag-leave", () => dropping(false));
listen("tauri://drag-drop", ({ payload }) => {
  dropping(false);
  if (!state.game) return;
  addFiles(payload?.paths ?? [], visibleForm()).catch(() => {});
});
