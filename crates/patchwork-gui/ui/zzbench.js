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
  if (!(await core.invoke("bench_enabled"))) return;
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
