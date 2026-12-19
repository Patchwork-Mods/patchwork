// F5 (or Ctrl+R) refreshes whatever's showing, in place, rather than
// reloading the window and losing where the user was:
//
// - the game picker: the games and their profiles, and looks for games
//   installed or moved since;
// - a game's home page or a profile: the profile, its mods and the
//   sidebar, and every mod's versions fetched again (so updates show up
//   straight away, not when they're next out of date); on Add mods, the
//   search runs again;
// - Settings: the part showing, from what's saved, unless something typed
//   in it isn't saved yet.
//
// Anywhere else (another page, a dialog) it does nothing, but still never
// reloads the window.

import { $ } from "./dom.js";
import { errorText, state, status } from "./state.js";
import { refresh } from "./profile.js";
import { detectGames } from "./games.js";
import { ADD_TAB, searchAgain } from "./browse.js";
import { reloadSettings } from "./settingspage.js";
import { t } from "./i18n.js";

/** Whether a refresh is running, so holding F5 doesn't start a pile of them. */
let refreshing = false;

async function refreshShown() {
  if ($("#settings-dialog").open) {
    if (await reloadSettings()) status(t("refresh-done"));
    else status(t("refresh-settings-typing"));
    return;
  }
  // another page (Activity), or a dialog over the window
  if (document.querySelector("dialog[open]")) return;
  status(t("refresh-busy"));
  const searching = state.profile && state.tab === ADD_TAB;
  await refresh({ force: true, keepSearch: searching });
  if (!state.game) await detectGames({ quiet: true });
  if (searching) searchAgain();
  // a search says how it went itself
  else status(t("refresh-done"));
}

document.addEventListener("keydown", (e) => {
  const f5 = e.key === "F5" && !e.altKey;
  const ctrlR = e.key.toLowerCase() === "r" && (e.ctrlKey || e.metaKey) && !e.altKey;
  if (!f5 && !ctrlR) return;
  // the window's own reload (and a hard one with Shift) is never wanted
  e.preventDefault();
  if (refreshing || e.repeat) return;
  refreshing = true;
  refreshShown()
    .catch((err) => status(errorText(err), true))
    .finally(() => {
      refreshing = false;
    });
});
