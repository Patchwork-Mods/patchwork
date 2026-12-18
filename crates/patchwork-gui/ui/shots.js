// Screenshots for the README: with PATCHWORK_BENCH="shots" (or
// "shots|<name>,<name>" for some of them), zzbench.js loads this, which
// opens each screen in turn and logs `SHOT <name>` once it's drawn.
// dev/screenshots/shoot.py takes the picture when it reads that line. The
// data is the demo homes dev/screenshots/seed.sh makes.

import { state, invoke, invokeResolving, status } from "./state.js";
import { t } from "./i18n.js";
import { deployProfile } from "./deploy.js";
import { showGames, openGame } from "./games.js";
import { setModsView } from "./mods.js";
import { selectTab, sources, ADD_TAB } from "./browse.js";
import { SYNC_TAB } from "./sync.js";
import { openSettingsPage } from "./settingspage.js";
import { openActivity } from "./activity.js";
import { askSwitch } from "./envswitch.js";
import { closeMenus } from "./menu.js";
import { swapThemePrefs } from "./theme.js";

const core = window.__TAURI__.core;
const log = (line) => core.invoke("bench_log", { line });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const $ = (s) => document.querySelector(s);

/** How long a shot stays up: shoot.py takes it as soon as it reads the line. */
const HOLD_MS = 1500;
/** How long to let a screen settle (pictures, a theme's fonts) before a shot. */
const SETTLE_MS = 2500;

const profileId = (game, name) => {
  const p = state.overview.profiles.find((p) => p.game === game && p.name === name);
  if (!p) throw new Error(`no profile ${game}/${name}: run dev/screenshots/seed.sh`);
  return p.id;
};

const LC = ["lethal-company", "Friday night LC"];
const SS = ["hollow-knight-silksong", "Second playthrough"];
const FO = ["minecraft", "Fabulously Optimized"];
const ROR = ["risk-of-rain-2", "Monsoon with friends"];
const PROFILES = [
  LC,
  SS,
  ["hollow-knight-silksong", "Co-op with SSMP"],
  ["hollow-knight-silksong", "Enemy randomizer"],
  FO,
  ["minecraft", "Create with friends"],
  ["minecraft", "Vanilla+ survival"],
  ROR,
];

/** Opens a profile's mods, as clicking it in the sidebar would. */
async function openMods([game, name], view = "list") {
  await openGame(game, profileId(game, name));
  setModsView(view);
}

/** Drops the open game's theme (the Minecraft one has Mojang's textures). */
const noGameTheme = () => ($("#theme-game").textContent = "");

/** Each shot: sets its screen up and resolves to what undoes it, if anything. */
const SHOTS = {
  zcollapsed: async () => {
    await openMods(LC);
    document.body.dataset.sidebar = "collapsed";
    return () => delete document.body.dataset.sidebar;
  },
  zcollapsedmc: async () => {
    await openMods(FO);
    document.body.dataset.sidebar = "collapsed";
    return () => delete document.body.dataset.sidebar;
  },
  library: async () => {
    await showGames();
  },
  profiles: async () => {
    await openGame("hollow-knight-silksong");
  },
  // Lethal Company has no game theme, so this one shows Sorbet, in light mode.
  folders: async () => {
    await openMods(LC);
    return await swapThemePrefs({ theme: "sorbet", mode: "light" });
  },
  "theme-cards": async () => {
    await openMods(SS, "cards");
  },
  "version-switch": async () => {
    await openMods(FO);
    noGameTheme();
    const p = state.profile;
    const picks = { version: "1.21.1" };
    const plan = await invokeResolving("plan_profile_env", { id: p.id, picks });
    askSwitch(p, plan, { picks });
    return () => $("#switch-dialog")?.close();
  },
  sync: async () => {
    await openMods(LC);
    selectTab(SYNC_TAB);
  },
  // Libraries hidden, so it shows mods people play with. MiscFixes is left
  // out too: its picture has a swear word in it.
  browse: async () => {
    await openMods(ROR);
    for (const source of sources()) {
      const categories = await invoke("search_categories", { game: state.game, source });
      const hide = categories.filter((c) => /^librar/i.test(c.name)).map((c) => c.id);
      state.filters[source] = { only: [], hide };
    }
    state.search = null;
    selectTab(ADD_TAB);
    for (let i = 0; i < 50 && !$("#results > *"); i++) await sleep(200);
    await sleep(SETTLE_MS);
    for (const card of document.querySelectorAll("#results > *")) {
      if (/MiscFixes/i.test(card.textContent)) card.remove();
    }
  },
  "context-menu": async () => {
    await openMods(LC);
    const row = document.querySelectorAll("#mods .mod-row")[1] ?? $("#mods li");
    const r = row.getBoundingClientRect();
    row.dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 220, clientY: r.top + r.height / 2 }),
    );
    return () => closeMenus();
  },
  activity: async () => {
    await openMods(LC);
    openActivity();
    return () => document.querySelector("dialog[open]")?.close();
  },
  appearance: async () => {
    await showGames();
    await openSettingsPage({ scope: "app", tab: "appearance" });
    return () => $("#settings-dialog")?.close();
  },
};

export async function shots(mode) {
  const only = mode.split("|")[1]?.split(",").filter(Boolean);
  const names = only?.length ? only : Object.keys(SHOTS);
  for (const name of names) if (!SHOTS[name]) throw new Error(`no shot ${name}; there are ${Object.keys(SHOTS).join(", ")}`);
  log("SHOTS waiting for the overview");
  while (!state.overview?.profiles?.length || !state.overview?.games?.length) await sleep(200);
  await sleep(SETTLE_MS);
  // Opening each profile fetches its mods' pictures, which the Minecraft
  // overview's cards show. Silksong's is deployed (to the stand-in folder
  // seed.sh made) so the Activity page has something in it.
  log("SHOTS warming up");
  for (const p of PROFILES) {
    await openMods(p);
    await sleep(SETTLE_MS);
  }
  await openMods(SS);
  await deployProfile(state.profile.id);
  for (const name of names) {
    const undo = await SHOTS[name]();
    await sleep(SETTLE_MS);
    status(t("status-ready"));
    // a dialog focuses its first button, which then shows a ring
    document.activeElement?.blur();
    await sleep(100);
    log(`SHOT ${name}`);
    await sleep(HOLD_MS);
    await undo?.();
    await sleep(300);
  }
  log("SHOTS-DONE");
}
