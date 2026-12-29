// TEMPORARY click probe; remove before committing. On with PATCHWORK_BENCH=1.
import { undoHooks } from "./state.js";

const core = window.__TAURI__.core;
const log = (line) => core.invoke("bench_log", { line });
const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

let probe = null;
/** Stalls over 30 ms in the last 3 s, as [start, length]. */
let recent = [];
/** Notes stalls for the probe, which says what came before each click. */
function heartbeat() {
  let lastBeat = performance.now();
  setInterval(() => {
    const now = performance.now();
    if (now - lastBeat > 30) recent.push([lastBeat, now - lastBeat]);
    recent = recent.filter(([at]) => now - at < 3000);
    lastBeat = now;
  }, 4);
}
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
  if (mode.startsWith("open")) return openBench(mode).catch((e) => log(`OPEN failed: ${e}`));
  if (mode.startsWith("drag")) return dragBench(mode).catch((e) => log(`HOVER failed: ${e}`));
  if (mode.startsWith("shots"))
    return import("./shots.js")
      .then((m) => m.shots(mode))
      .catch((e) => log(`SHOTS failed: ${e}`));
  heartbeat();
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
    const beat = (now) => {
      gaps.push(now - last);
      last = now;
      let more = true;
      if (step) {
        const t = performance.now();
        more = step() !== false;
        void document.body.offsetHeight;
        work.push(performance.now() - t);
      }
      if (more && now < end) requestAnimationFrame(beat);
      else done();
    };
    requestAnimationFrame(beat);
  });
  log(`HOVER-END ${name} frames ${stats(gaps.slice(1))} | style+layout ${stats(work)}`);
}

/**
 * Opens `profile`'s mods as the user would see them, in list view or with
 * `cards` in card view, and applies the variants that change how it's drawn.
 */
async function openMods(profile, variants) {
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
}

async function hoverBench(mode) {
  const [, id, ...variants] = mode.split("|");
  const profile = id || "00cc87a6-cc34-4f80-b611-2298c6212fa0";
  await openMods(profile, variants);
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
  const scroller = document.getElementById("mods-scroll");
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
  // `toggle`: hovers the second card and lets it go every 800 ms for a
  // while, to film its sheet sliding (ending in HOVER-TOGGLED)
  if (variants.includes("toggle")) {
    const card = document.querySelectorAll("#mods > :is(.mod-row, .mod-card)")[1];
    const r = card.getBoundingClientRect();
    log(`HOVER toggle card at ${r.left},${r.top} ${r.width}x${r.height} dpr ${devicePixelRatio}`);
    log("HOVER-TOGGLING");
    for (let n = 0; n < 8; n++) {
      card.classList.add("bh");
      card.dispatchEvent(new PointerEvent("pointerenter"));
      await sleep(800);
      card.classList.remove("bh");
      await sleep(800);
    }
    log("HOVER-TOGGLED");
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

// Drag bench: PATCHWORK_BENCH="drag|<profile id>|<variant>|..." opens the
// profile's mods (list view, or card view with `cards`), presses the
// second mod's handle and drags it: down and back up through the mods in
// view (`drag`), then held at the bottom and top edges so the tab scrolls
// (`dragscroll`), and lets it go where it started. Nothing is saved: the
// commands that would save the mods' order refuse to while it runs (see
// bench_refuses in main.rs).
// Besides the frame gaps and CPU, it times reorder.js's own frame and
// slide callbacks and the style and layout each leaves to do. Variants
// as the hover bench's (notheme, theme:<game>, css:<rules>, cards);
// `hover` also moves the `.bh` stand-in for :hover along with the pointer.
async function dragBench(mode) {
  const [, id, ...variants] = mode.split("|");
  const profile = id || "00cc87a6-cc34-4f80-b611-2298c6212fa0";
  await openMods(profile, variants);
  const hover = variants.includes("hover");
  if (hover) for (const sheet of document.styleSheets) try { copyHoverRules(sheet); } catch {}
  await sleep(500);

  // a synthetic pointer isn't one the webview knows, so it can't be captured
  const capture = Element.prototype.setPointerCapture;
  Element.prototype.setPointerCapture = function (id) {
    try { capture.call(this, id); } catch {}
  };
  // reorder.js's callbacks, timed by name, each with the style and layout it leaves
  const timed = { frame: [], tick: [], layout: [] };
  const raf = window.requestAnimationFrame;
  window.requestAnimationFrame = (cb) =>
    raf((now) => {
      const list = timed[cb.name];
      if (!list) return cb(now);
      const t = performance.now();
      cb(now);
      const t2 = performance.now();
      void document.body.offsetHeight;
      list.push(t2 - t);
      timed.layout.push(performance.now() - t2);
    });
  const report = (name) => {
    log(`HOVER ${name} js: frame ${stats(timed.frame)} | slide ${stats(timed.tick)} | its layout ${stats(timed.layout)}`);
    for (const k in timed) timed[k] = [];
  };

  const scroller = document.getElementById("mods-scroll");
  const mods = document.getElementById("mods");
  const items = () => [...mods.querySelectorAll(":scope > :is(.mod-row, .mod-card)")];
  const box = scroller.getBoundingClientRect();
  const item = items()[1];
  const handle = item?.querySelector(".drag-handle");
  if (!handle) throw new Error("no mod with a handle to drag");
  const h0 = handle.getBoundingClientRect();
  const start = [h0.left + h0.width / 2, h0.top + h0.height / 2];
  const order = () => [...mods.children].map((el) => el.dataset.name).join("\n");
  const before = order();
  // where the pointer goes: the middle of each mod in view (keeping off the
  // edges that scroll), at the handle's height in a row
  const inner = { top: box.top + 60, bottom: box.bottom - 60 };
  // cards follow the pointer anywhere, rows only up and down (as reorder.js has it)
  const grid = getComputedStyle(mods).display === "grid";
  const stops = items()
    .map((el) => el.getBoundingClientRect())
    .filter((r) => r.top >= inner.top && r.bottom <= inner.bottom)
    .map((r) => [grid ? r.left + r.width / 2 : start[0], r.top + r.height / 2]);
  const path = [start, ...stops, ...stops.slice().reverse(), start];
  log(`HOVER dragging ${item.dataset.name}: ${stops.length} mods in view, ${items().length} in all, window ${innerWidth}x${innerHeight}`);

  let at = start;
  let chain = [];
  const pointer = (type, target, [x, y]) => {
    at = [x, y];
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", isPrimary: true, button: 0, buttons: type === "pointerup" ? 0 : 1, clientX: x, clientY: y }));
    if (!hover) return;
    for (const el of chain) el.classList.remove("bh");
    chain = [];
    for (let el = document.elementFromPoint(x, y); el && el !== document.body; el = el.parentElement) chain.push(el);
    for (const el of chain) el.classList.add("bh");
  };
  // moves the pointer along `points`, `speed` px a frame
  const along = (points, speed) => {
    let leg = 0;
    let [x, y] = points[0];
    return () => {
      let go = speed;
      while (go > 0 && leg < points.length - 1) {
        const [tx, ty] = points[leg + 1];
        const d = Math.hypot(tx - x, ty - y);
        if (d <= go) {
          [x, y] = [tx, ty];
          go -= d;
          leg++;
        } else {
          x += ((tx - x) / d) * go;
          y += ((ty - y) / d) * go;
          go = 0;
        }
      }
      pointer("pointermove", window, [x, y]);
      return leg < points.length - 1;
    };
  };

  // `bundle`: selects the 2nd, 4th and 6th mods, drags the 2nd and holds
  // still a few times (logging HOVER SHOT n) for a screenshot
  if (variants.includes("bundle")) {
    for (const el of [items()[1], items()[3], items()[5]]) {
      const r = (el.querySelector(".row-head, .card-body") ?? el).getBoundingClientRect();
      el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true, clientX: r.left + 5, clientY: r.top + 5 }));
    }
    await sleep(500);
    log("HOVER SHOT 1 selected");
    await sleep(2500);
    pointer("pointerdown", handle, start);
    await phase("pick", 400, along([start, [start[0] + (grid ? 40 : 0), start[1] + 30]], 2));
    log("HOVER SHOT 2 gathering");
    await sleep(2500);
    const far = stops.at(-2) ?? stops.at(-1);
    await phase("carry", 2000, along([at, far], 6));
    log("HOVER SHOT 3 carried");
    await sleep(2500);
    pointer("pointerup", window, at);
    await sleep(60);
    log("HOVER SHOT 4 spreading");
    await sleep(2500);
    log("HOVER-DONE");
    return;
  }
  await phase("idle", 3000);
  let t = performance.now();
  pointer("pointerdown", handle, start);
  void document.body.offsetHeight;
  log(`HOVER pick up: ${(performance.now() - t).toFixed(1)} ms (handler, style and layout)`);
  // a pointer held still: what the drag costs with nothing moving
  await phase("held", 2000, () => pointer("pointermove", window, start));
  report("held");
  await phase("drag", 15000, along(path, 6));
  report("drag");
  await phase("dragfast", 10000, along(path, 24));
  report("dragfast");
  const max = () => scroller.scrollHeight - scroller.clientHeight;
  if (max() > 0) {
    let down = true;
    let deepest = 0;
    // to the end and back, however long that takes, so it's let go where it started
    await phase("dragscroll", 60000, () => {
      pointer("pointermove", window, [start[0], down ? box.bottom - 10 : box.top + 10]);
      deepest = Math.max(deepest, scroller.scrollTop);
      if (down && scroller.scrollTop >= max() - 1) down = false;
      return down || scroller.scrollTop > 0;
    });
    log(`HOVER scrolled to ${deepest} of ${max()}, ${down ? "and never back up" : `and back to ${scroller.scrollTop}`}`);
    report("dragscroll");
  }
  await phase("back", 1000, along([at, start], 12));
  await sleep(300);
  t = performance.now();
  pointer("pointerup", window, start);
  void document.body.offsetHeight;
  log(`HOVER let go: ${(performance.now() - t).toFixed(1)} ms (handler, style and layout)`);
  await phase("settle", 1000);
  report("settle");
  for (const el of chain) el.classList.remove("bh");
  log(`HOVER order ${order() === before ? "unchanged" : "changed"}`);
  Element.prototype.setPointerCapture = capture;
  window.requestAnimationFrame = raf;
  log("HOVER-DONE");
}

// Open bench: PATCHWORK_BENCH="open|<game>|<profile id>|<rounds>" goes back
// to the games and opens the profile, `rounds` times, as Back and a game
// card's click do. Per round: when openGame resolves, when the frame after
// it is drawn, main-thread stalls over 30 ms, and the IPC calls made.
async function openBench(mode) {
  const [, game, profile, rounds = "8", other] = mode.split("|");
  const { state } = await import("./state.js");
  const { openGame, showGames } = await import("./games.js");
  while (!state.overview?.profiles?.length || !state.overview?.games?.length) await sleep(200);
  await sleep(3000);
  const measure = async (label, run) => {
    const t0 = performance.now();
    const p = { done: false, t0, ipc: [] };
    probe = p;
    const gaps = [];
    let last = t0;
    const beat = setInterval(() => {
      const now = performance.now();
      if (now - last > 30) gaps.push(`${(last - t0).toFixed(0)}+${(now - last).toFixed(0)}`);
      last = now;
    }, 4);
    await run();
    const resolved = performance.now() - t0;
    // style + layout, forced now (the frame would do it anyway)
    void document.body.offsetHeight;
    const laid = performance.now() - t0;
    // the first frame with the page in it starts (painted straight after)
    const [first, firstRows] = await new Promise((r) => requestAnimationFrame(() => r([performance.now() - t0, document.querySelectorAll("#mods > li").length])));
    // every row drawn: mods.js draws the rest of a long list after that frame
    await frame();
    await frame();
    const painted = performance.now() - t0;
    await sleep(1500);
    clearInterval(beat);
    p.done = true;
    log(`OPEN ${label.padEnd(5)} resolved=${resolved.toFixed(0)} laid=${laid.toFixed(0)} first=${first.toFixed(0)} firstRows=${firstRows} rows=${document.querySelectorAll("#mods > li").length} painted=${painted.toFixed(0)} stalls(at+ms)=[${gaps.join(" ")}] ipc=[${p.ipc.join(" ")}]`);
    return label === "open" ? first : painted;
  };
  const opens = [];
  const backs = [];
  if (other) {
    await openGame(game, profile);
    await sleep(2000);
  }
  for (let i = 0; i < Number(rounds); i++) {
    if (other) {
      const { switchProfile } = await import("./profile.js");
      backs.push(await measure("other", () => switchProfile(other)));
      opens.push(await measure("switch", () => switchProfile(profile)));
      continue;
    }
    backs.push(await measure("back", () => showGames()));
    opens.push(await measure("open", () => openGame(game, profile)));
  }
  const med = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)].toFixed(0);
  // the first open is the cold one (theme not cached yet)
  log(`OPEN-SUMMARY first=${opens[0].toFixed(0)} median(open, rest)=${med(opens.slice(1))} median(back)=${med(backs.slice(1))} win=${innerWidth}x${innerHeight}@${devicePixelRatio}`);
  log("OPEN-DONE");
}
