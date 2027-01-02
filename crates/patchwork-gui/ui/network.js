// Offline mode. network.rs tells the window (patchwork://network) each time
// the internet goes or comes back; while it's gone, :root[data-offline] shows
// the .offline-mark in each screen's header (see default.css), and fetching
// what's out of date about the open profile's mods is left until it's back
// (see details.rs). Once it's back, that's fetched, and anything else that
// waits on it hears "patchwork-network" on document.

import { invoke, listen, state, status } from "./state.js";
import { t } from "./i18n.js";
import { refreshDetails } from "./details.js";

let online = true;

/** Whether the internet was there when last checked. */
export const isOnline = () => online;

function show(now) {
  document.documentElement.toggleAttribute("data-offline", !now);
  if (now === online) return;
  online = now;
  status(t(now ? "network-back" : "network-lost"));
  if (now && state.profile) refreshDetails();
  document.dispatchEvent(new CustomEvent("patchwork-network", { detail: { online: now } }));
}

listen("patchwork://network", ({ payload }) => show(payload));
invoke("network_online")
  .then(show)
  .catch(() => {});

for (const mark of document.querySelectorAll(".offline-mark")) {
  mark.addEventListener("click", async () => {
    mark.disabled = true;
    const now = await invoke("network_check").catch(() => false);
    mark.disabled = false;
    show(now);
    if (!now) status(t("network-still-offline"));
  });
}
