// Which program the system opens nxm:// links with, under Accounts in
// Settings, and making it Patchwork (see links.rs), so Nexus's "Mod Manager
// Download" buttons send their downloads here (see downloads.js).

import { invoke, run, status } from "./state.js";
import { $ } from "./dom.js";
import { t } from "./i18n.js";

/** What to say about each handler (see LinkHandler in links.rs). */
function describe(handler) {
  switch (handler.kind) {
    case "patchwork":
      return t("links-patchwork");
    case "otherCopy":
      return t("links-other-copy", { path: handler.exec });
    case "other":
      return handler.name ? t("links-other", { program: handler.name }) : t("links-other-unknown");
    case "nothing":
      return t("links-nothing");
    case "bundled":
      return t("links-bundled");
  }
}

export async function renderLinks() {
  const handler = await run("link_handler");
  $("#links-state").textContent = describe(handler);
  $("#links-handle").hidden = handler.kind === "patchwork" || handler.kind === "bundled";
  $("#links-error").hidden = true;
}

$("#links-handle").addEventListener("click", async () => {
  const button = $("#links-handle");
  button.disabled = true;
  $("#links-error").hidden = true;
  try {
    await invoke("handle_links");
  } catch (err) {
    $("#links-error").textContent = String(err);
    $("#links-error").hidden = false;
    status(t("links-handle-failed"), true);
    return;
  } finally {
    button.disabled = false;
  }
  status(t("links-handled"));
  await renderLinks().catch(() => {});
});
