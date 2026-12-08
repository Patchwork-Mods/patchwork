// TEMPORARY click probe; remove before committing. On with PATCHWORK_BENCH=1.
import { undoHooks } from "./state.js";

const core = window.__TAURI__.core;
const log = (line) => core.invoke("bench_log", { line });
const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

let probe = null;
/** Stalls over 30 ms in the last 3 s, as [start, length]. */
let recent = [];
let lastBeat = performance.now();
setInterval(() => {
  const now = performance.now();
  if (now - lastBeat > 30) recent.push([lastBeat, now - lastBeat]);
  recent = recent.filter(([at]) => now - at < 3000);
  lastBeat = now;
}, 4);
let press = null;

const inner = undoHooks.tracked;
undoHooks.tracked = async (command, args, call) => {
  const p = probe;
  const t = performance.now();
  try {
    return await inner(command, args, call);
  } finally {
    if (p && !p.done) p.ipc.push(`${command}@${(t - p.t0).toFixed(0)}-${(performance.now() - p.t0).toFixed(0)}`);
  }
};

function start(label, t0) {
  if (probe && !probe.done) return;
  const before = recent
    .filter(([at, len]) => at + len > t0 - 600)
    .map(([at, len]) => `${(at - t0).toFixed(0)}+${len.toFixed(0)}`);
  const late = (performance.now() - t0).toFixed(0);
  const pressed = press ? `pressAt=${(press.at - t0).toFixed(0)} pressLate=${press.late.toFixed(0)}` : "";
  const wall = (t) => (performance.timeOrigin + t).toFixed(0);
  const walls = `clickWall=${wall(t0)} clickRunWall=${wall(performance.now())}` + (press ? ` pressWall=${wall(press.at)} pressRunWall=${wall(press.at + press.late)}` : "");
  const p = { label, t0, extra: `clickLate=${late} ${pressed} ${walls} stallsBefore=[${before.join(" ")}]`, ipc: [], gaps: [], lastChange: 0, shown: null, painted: null, done: false };
  probe = p;
  let last = performance.now();
  const beat = setInterval(() => {
    const now = performance.now();
    if (now - last > 30) p.gaps.push(`${(last - t0).toFixed(0)}+${(now - last).toFixed(0)}`);
    last = now;
  }, 4);
  const screen = document.body.dataset.screen;
  const seen = new MutationObserver(() => {
    p.lastChange = performance.now() - t0;
    if (p.shown == null && document.body.dataset.screen !== screen) {
      p.shown = p.lastChange;
      frame().then(() => (p.painted = performance.now() - t0));
    }
  });
  seen.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  setTimeout(() => {
    p.done = true;
    clearInterval(beat);
    seen.disconnect();
    const f = (v) => (v == null ? "-" : v.toFixed(0));
    log(
      `BENCH ${p.label.padEnd(18)} ${p.extra} shown=${f(p.shown)} painted=${f(p.painted)} lastChange=${f(p.lastChange)} ` +
        `focus=${document.hasFocus()} win=${innerWidth}x${innerHeight}@${devicePixelRatio} ` +
        `stalls(at+ms)=[${p.gaps.join(" ")}] ipc=[${p.ipc.join(" ")}]`,
    );
  }, 2000);
}

(async () => {
  const mode = await core.invoke("bench_enabled");
  if (!mode) return;
  if (mode.startsWith("hover")) return hoverBench(mode).catch((e) => log(`HOVER failed: ${e}`));
  log("BENCH probe on: click games and Back; each line covers 2 s after the click");
  addEventListener(
    "pointerdown",
    (e) => (press = { at: e.timeStamp, late: performance.now() - e.timeStamp }),
    true,
  );
  document.addEventListener(
    "click",
    (e) => {
      const card = e.target.closest?.(".game-card[data-game]");
      if (card) start(`open ${card.dataset.game}`, e.timeStamp);
      else if (e.target.closest?.("#back")) start("back", e.timeStamp);
    },
    true,
  );
})();

// Hover bench: PATCHWORK_BENCH="hover|<profile id>|<variant>|..." opens the
// profile's mods as a list and sweeps a stand-in for the pointer over the
// rows, a new element each frame. Every `:hover` rule has `.bh` put in
// its place, so the class does what hovering would. Variants: notheme
// (no game theme), theme:<game> (that game's theme instead), css:<rules>
// (extra CSS), cards (card view).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let copyOnly = null;
const copied = [];
function copyHoverRules(list) {
  for (let i = list.cssRules.length - 1; i >= 0; i--) {
    const rule = list.cssRules[i];
    if (rule.cssRules?.length) copyHoverRules(rule);
    if (rule instanceof CSSStyleRule && rule.selectorText.includes(":hover") && (!copyOnly || copyOnly.test(rule.selectorText))) {
      const text = rule.cssText.replace(rule.selectorText, rule.selectorText.replaceAll(":hover", ".bh"));
      try {
        // in its place, since a :not(:hover) would still match
        list.deleteRule(i);
        list.insertRule(text, i);
        copied.push(list.cssRules[i]);
      } catch (e) {
        log(`HOVER can't copy ${rule.selectorText}: ${e}`);
      }
    }
  }
}

const stats = (gaps) => {
  const sorted = [...gaps].sort((a, b) => a - b);
  const at = (q) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] ?? 0;
  const mean = gaps.reduce((a, b) => a + b, 0) / (gaps.length || 1);
  return `n=${gaps.length} mean=${mean.toFixed(1)} p50=${at(0.5).toFixed(1)} p95=${at(0.95).toFixed(1)} max=${at(1).toFixed(1)} over20=${gaps.filter((g) => g > 20).length}`;
};

async function phase(name, ms, step) {
  const gaps = [];
  const work = [];
  log(`HOVER-START ${name}`);
  await new Promise((done) => {
    const end = performance.now() + ms;
    let last = performance.now();
    const tick = (now) => {
      gaps.push(now - last);
      last = now;
      if (step) {
        const t = performance.now();
        step();
        void document.body.offsetHeight;
        work.push(performance.now() - t);
      }
      if (now < end) requestAnimationFrame(tick);
      else done();
    };
    requestAnimationFrame(tick);
  });
  log(`HOVER-END ${name} frames ${stats(gaps.slice(1))} | style+layout ${stats(work)}`);
}

async function hoverBench(mode) {
  const [, profile = "00cc87a6-cc34-4f80-b611-2298c6212fa0", ...variants] = mode.split("|");
  log("HOVER waiting for the overview");
  const { state } = await import("./state.js");
  while (!state.overview?.profiles?.length || !state.overview?.games?.length) await sleep(200);
  await sleep(1500);
  log("HOVER opening the profile");
  const { openProfile } = await import("./profile.js");
  const { setModsView } = await import("./mods.js");
  // as openGame does, but without making the profile the game's current one
  const { applyTheme } = await import("./theme.js");
  state.game = state.overview.profiles.find((p) => p.id === profile).game;
  await openProfile(profile);
  // theme:<game> puts another game's theme on this profile, to compare
  // themes over the same mods
  const themeOf = variants.find((v) => v.startsWith("theme:"));
  await applyTheme(themeOf ? themeOf.slice(6) : state.game);
  document.body.dataset.screen = "game";
  for (const [el, shown] of [["games-screen", false], ["sidebar", true], ["main", true]]) document.getElementById(el).hidden = !shown;
  setModsView(variants.includes("cards") ? "cards" : "list");
  log("HOVER opened");
  await sleep(4000);
  for (const v of variants) {
    if (v === "notheme") document.getElementById("theme-game").textContent = "";
    // into one of the page's own style elements: Tauri puts a nonce in the
    // CSP, so a new <style> would be blocked
    if (v.startsWith("css:")) document.getElementById("theme-user").textContent += `\n${v.slice(4)}`;
  }
  const only = variants.find((v) => v.startsWith("only:"));
  if (only) copyOnly = new RegExp(only.slice(5));
  for (const sheet of variants.includes("nocopy") ? [] : document.styleSheets) {
    try {
      copyHoverRules(sheet);
    } catch (e) {
      log(`HOVER can't read a sheet: ${e}`);
    }
  }
  await sleep(500);
  // two points a row (its picture and its name), down the visible rows and back
  const scroller = document.getElementById("tab-mods");
  const box = scroller.getBoundingClientRect();
  const points = [];
  for (const row of document.querySelectorAll("#mods > :is(.mod-row, .mod-card)")) {
    const r = row.getBoundingClientRect();
    if (r.top < box.top || r.bottom > box.bottom) continue;
    for (const part of row.querySelectorAll(":scope img, :scope .no-icon, :scope .mod-title")) {
      const p = part.getBoundingClientRect();
      if (p.width && p.top >= box.top && p.bottom <= box.bottom) points.push([p.left + p.width / 2, p.top + p.height / 2]);
    }
  }
  const sweep = [...points, ...points.slice().reverse()];
  log(`HOVER ${sweep.length} points, ${document.querySelectorAll("#mods > *").length} items, window ${innerWidth}x${innerHeight}`);
  let i = 0;
  let chain = [];
  const step = () => {
    const prev = chain;
    for (const el of chain) el.classList.remove("bh");
    const [x, y] = sweep[i++ % sweep.length];
    chain = [];
    for (let el = document.elementFromPoint(x, y); el && el.id !== "mods"; el = el.parentElement) chain.push(el);
    for (const el of chain) el.classList.add("bh");
    // as a real pointer would, so a card works out how far its sheet rises
    for (const el of chain) if (!prev.includes(el)) el.dispatchEvent(new PointerEvent("pointerenter"));
  };
  if (variants.includes("probe")) {
    const el = document.querySelector("#mods .follow-toggle");
    const sels = [
      ':is(.mod-row, .mod-card):not(:hover, :focus-within) .follow-toggle[aria-pressed="false"]',
      '.mod-row:not(:hover) .follow-toggle',
      ':is(.mod-row, .mod-card):not(:hover) .follow-toggle',
      '.follow-toggle[aria-pressed="false"]',
    ];
    log(`HOVER probe color=${getComputedStyle(el).color} pressed=${el.getAttribute("aria-pressed")} ` + sels.map((q) => `${q} => ${el.matches(q)}`).join(" | "));
    let found = 0;
    for (const sheet of document.styleSheets) for (const r of sheet.cssRules) if (r.selectorText?.includes("focus-within) .follow")) found++, log(`HOVER probe rule ${r.cssText.slice(0, 200)}`);
    log(`HOVER probe found ${found}`);
  }
  if (variants.includes("rules")) {
    const used = new Map();
    for (let n = 0; n < sweep.length; n++) {
      step();
      for (const rule of copied) {
        try {
          const hit = chain.filter((el) => el.matches(rule.selectorText)).concat(...chain.map((el) => [...el.querySelectorAll(rule.selectorText)]));
          if (hit.length) used.set(rule.selectorText + " {" + rule.style.cssText + "}", hit[0].className);
        } catch {}
      }
    }
    for (const [rule, el] of used) log(`HOVER rule ${rule}  <- ${el}`);
  }
  if (variants.includes("hold")) {
    const rows = [...document.querySelectorAll("#mods > :is(.mod-row, .mod-card)")];
    rows[1].classList.add("bh");
    rows[1].dispatchEvent(new PointerEvent("pointerenter"));
    await sleep(100);
    for (const [n, row] of [[1, rows[1]], [2, rows[2]]]) {
      const bell = row.querySelector(".follow-toggle");
      const chip = row.querySelector(".mod-priority");
      const c = (el) => (el ? `${getComputedStyle(el).color}/${getComputedStyle(el).boxShadow.slice(0, 30)}` : "none");
      log(`HOVER hold row ${n} bell=${c(bell)} chip=${c(chip)} remove=${c(row.querySelector(".remove"))} handle=${c(row.querySelector(".drag-handle"))}`);
    }
    log(`HOVER hold row 1 background=${getComputedStyle(rows[1]).backgroundColor}`);
    log("HOVER-HOLD");
    await sleep(5000);
    rows[1].classList.remove("bh");
  }
  const root = document.documentElement;
  log(`HOVER theme=${root.dataset.gameTheme} inactive=${root.hasAttribute("data-inactive")} motion=${root.dataset.motion} dust=${getComputedStyle(root).getPropertyValue("--hk-dust")}`);
  await phase("idle", 4000);
  await phase("hover", 6000, step);
  for (const el of chain) el.classList.remove("bh");
  await phase("idle2", 3000);
  // scrolling, as wheel.js does it: 12 px a frame down, then back up
  const max = scroller.scrollHeight - scroller.clientHeight;
  let dir = 12;
  await phase("scroll", 6000, () => {
    if (scroller.scrollTop + dir > max || scroller.scrollTop + dir < 0) dir = -dir;
    scroller.scrollTop += dir;
  });
  scroller.scrollTop = 0;
  log("HOVER-DONE");
}
