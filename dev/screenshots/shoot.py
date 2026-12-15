#!/usr/bin/env python3
"""Takes the README's screenshots of the GUI, on niri.

usage: dev/screenshots/shoot.py [--size WxH] [--out DIR] [shot ...]

Run dev/screenshots/seed.sh first: this opens the GUI on its demo home
(target/screenshots/a), floats the window at --size (default 1440x900),
and saves each shot (default: all of them; see SHOTS in
crates/patchwork-gui/ui/shots.js) as DIR/<name>.png (default
docs/images/screenshots). The friend's home (b) syncs meanwhile, so the
Sync tab has someone online. The window's own storage is kept apart
too, so none of your history shows. Optimizes the pictures with oxipng if it's
there. The window pops up while it runs; keep the pointer off it, since
what it's over is drawn hovered.
"""
import argparse, json, os, shutil, signal, subprocess, sys, time

root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
base = os.path.join(root, "target", "screenshots")

ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
ap.add_argument("--size", default="1440x900")
ap.add_argument("--out", default=os.path.join(root, "docs", "images", "screenshots"))
ap.add_argument("--binary", default=os.path.join(root, "target", "debug", "patchwork-gui"))
ap.add_argument("shots", nargs="*")
args = ap.parse_args()
width, height = (int(n) for n in args.size.split("x"))
os.makedirs(args.out, exist_ok=True)
for home in "ab":
    if not os.path.isdir(os.path.join(base, home)):
        sys.exit(f"no demo home in {base}: run dev/screenshots/seed.sh first")


def niri(*a):
    return subprocess.run(["niri", "msg", *a], check=True, capture_output=True, text=True).stdout


def window_of(pid):
    for w in json.loads(niri("--json", "windows")):
        if w["pid"] == pid:
            return w["id"]
    return None


cli = os.path.join(os.path.dirname(args.binary), "patchwork")
friend = subprocess.Popen(
    [cli, "sync", "run"],
    env=dict(os.environ, PATCHWORK_HOME=os.path.join(base, "b")),
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
# The window keeps some things (Activity, sort orders) in WebKit's storage,
# under the data folder, so it gets one of its own, emptied each time. Steam
# is in the real one, so it's pointed at.
xdg_data = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
webdata = os.path.join(base, "webview")
shutil.rmtree(webdata, ignore_errors=True)
env = dict(
    os.environ,
    PATCHWORK_HOME=os.path.join(base, "a"),
    PATCHWORK_BENCH="shots|" + ",".join(args.shots),
    XDG_DATA_HOME=os.path.join(webdata, "data"),
    XDG_CACHE_HOME=os.path.join(webdata, "cache"),
)
if "PATCHWORK_STEAM_PATH" not in env and os.path.isdir(os.path.join(xdg_data, "Steam")):
    env["PATCHWORK_STEAM_PATH"] = os.path.join(xdg_data, "Steam")
gui = subprocess.Popen([args.binary], env=env, stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
log = open(os.path.join(base, "gui.log"), "w")
taken, failed = [], False
try:
    deadline = time.monotonic() + 30
    while (win := window_of(gui.pid)) is None:
        if time.monotonic() > deadline or gui.poll() is not None:
            sys.exit("the GUI's window didn't show up")
        time.sleep(0.2)
    niri("action", "focus-window", "--id", str(win))
    if not any(w["id"] == win and w["is_floating"] for w in json.loads(niri("--json", "windows"))):
        niri("action", "toggle-window-floating", "--id", str(win))
    niri("action", "set-window-width", "--id", str(win), str(width))
    niri("action", "set-window-height", "--id", str(win), str(height))
    niri("action", "center-window", "--id", str(win))

    deadline = time.monotonic() + 300
    for line in gui.stderr:
        log.write(line)
        log.flush()
        if time.monotonic() > deadline:
            print("timed out")
            failed = True
            break
        if line.startswith("SHOT "):
            name = line.split()[1]
            path = os.path.join(args.out, f"{name}.png")
            niri("action", "screenshot-window", "--id", str(win), "--write-to-disk", "true", "--path", path)
            taken.append(path)
            print(f"took {name}")
        elif line.startswith("SHOTS failed"):
            print(line.strip())
            failed = True
            break
        elif line.startswith("SHOTS-DONE"):
            break
finally:
    for p in (gui, friend):
        p.send_signal(signal.SIGTERM)
        try:
            p.wait(5)
        except subprocess.TimeoutExpired:
            p.kill()

# niri writes the file a moment after the action returns
time.sleep(0.5)
if taken and shutil.which("oxipng"):
    subprocess.run(["oxipng", "-q", "-o", "4", "--strip", "safe", *[p for p in taken if os.path.exists(p)]])
print(f"{len(taken)} screenshots in {args.out}; the GUI's log is in {base}/gui.log")
sys.exit(1 if failed else 0)
