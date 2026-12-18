// What Activity keeps between runs: in patchwork's data folder
// (`<data>/activity.json`, see src/activity.rs), not the webview's storage.
// Each script owns some top-level keys:
//
//   events        activity.js: the latest events, newest first
//   seen          activity.js: when the page was last open (ms)
//   allProfiles   activity.js: whether a profile's Activity shows every
//                 profile's problems
//   settled       downloads.js: by profile id, when its failed downloads
//                 were last dealt with
//
// `kept` is what was there when the window opened, read before anything
// imports this goes on; `keep({ key: value })` saves those keys, in turn,
// leaving the others. Builds before 0.4.0 kept these in localStorage: the
// first time there's no file, they're brought over from there and removed.

import { invoke } from "./state.js";

/** The localStorage keys older builds used, and what each became. */
const OLD = {
  "patchwork.activity": ["events", (v) => JSON.parse(v)],
  "patchwork.activitySeen": ["seen", Number],
  // the Downloads page's, from before it was part of Activity
  "patchwork.downloadsSeen": ["seen", Number],
  "patchwork.activityAllProfiles": ["allProfiles", (v) => v === "1"],
  "patchwork.downloadsSettled": ["settled", (v) => JSON.parse(v)],
};

/** What localStorage had, as keys of the file. */
function fromLocalStorage() {
  const found = {};
  try {
    for (const [old, [key, read]] of Object.entries(OLD)) {
      const v = localStorage.getItem(old);
      if (v === null || key in found) continue;
      try {
        found[key] = read(v);
      } catch {
        // one that can't be read is left behind
      }
    }
  } catch {
    // no localStorage: nothing to bring over
  }
  return found;
}

function forgetLocalStorage() {
  try {
    for (const old of Object.keys(OLD)) localStorage.removeItem(old);
  } catch {
    // nothing to forget
  }
}

async function load() {
  let saved;
  try {
    saved = await invoke("activity_state");
  } catch (e) {
    console.warn("couldn't read Activity's history", e);
    return {};
  }
  if (saved) return saved;
  const found = fromLocalStorage();
  if (Object.keys(found).length) {
    try {
      await invoke("save_activity", { changed: found });
      forgetLocalStorage();
    } catch (e) {
      console.warn("couldn't bring Activity's history over", e);
    }
  }
  return found;
}

/** What was kept, as the window opened. */
export const kept = await load();

/** Saves run one at a time, in the order they're asked for. */
let saving = Promise.resolve();

/** Saves `changed`'s keys (see the top of this file). Failing only means
 * they're as before after a restart. */
export function keep(changed) {
  saving = saving
    .then(() => invoke("save_activity", { changed }))
    .catch((e) => console.warn("couldn't save Activity's history", e));
  return saving;
}
