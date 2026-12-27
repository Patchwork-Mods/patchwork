#!/usr/bin/env python3
"""Runs the GUI's hover or drag bench and reports CPU per thread for each phase.

usage: hoverbench.py <binary> <PATCHWORK_BENCH value>

e.g. hoverbench.py target/debug/patchwork-gui "hover|<profile id>|notheme"
     hoverbench.py target/debug/patchwork-gui "drag|<profile id>|cards"
See the hover and drag benches in ui/zzbench.js for the variants. The app's stderr
goes to bench/app.log.
"""
import os, subprocess, sys, time, collections, signal

HZ = os.sysconf("SC_CLK_TCK")


def tree(root):
    pids, todo = [], [root]
    while todo:
        p = todo.pop()
        pids.append(p)
        try:
            for t in os.listdir(f"/proc/{p}/task"):
                with open(f"/proc/{p}/task/{t}/children") as f:
                    todo += [int(c) for c in f.read().split()]
        except OSError:
            pass
    return pids


def snap(root):
    out = collections.Counter()
    for p in tree(root):
        try:
            with open(f"/proc/{p}/comm") as f:
                pcomm = f.read().strip()
            for t in os.listdir(f"/proc/{p}/task"):
                with open(f"/proc/{p}/task/{t}/stat") as f:
                    s = f.read()
                tcomm = s[s.index("(") + 1 : s.rindex(")")]
                rest = s[s.rindex(")") + 2 :].split()
                # utime, stime are fields 14, 15 (rest starts at field 3)
                out[(pcomm, tcomm)] += int(rest[11]) + int(rest[12])
        except OSError:
            pass
    return out, time.monotonic()


def report(name, a, b):
    (ca, ta), (cb, tb) = a, b
    secs = tb - ta
    by = collections.Counter()
    for k in cb:
        d = cb[k] - ca.get(k, 0)
        if d:
            by[k] = d * 1000 / HZ / secs
    total = sum(by.values())
    print(f"  {name}: total {total:.0f} ms/s over {secs:.1f}s")
    for (p, t), v in by.most_common(8):
        if v >= 5:
            print(f"    {v:6.0f}  {p} / {t}")


binary, mode = sys.argv[1], sys.argv[2]
env = dict(os.environ, PATCHWORK_BENCH=mode)
proc = subprocess.Popen([binary], env=env, stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
marks = {}
deadline = time.monotonic() + float(os.environ.get("BENCH_TIMEOUT", 120))
try:
    log = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "app.log"), "w")
    for line in proc.stderr:
        log.write(line); log.flush()
        if time.monotonic() > deadline:
            break
        if "HOVER" not in line:
            continue
        if line.startswith("HOVER-START"):
            marks[line.split()[1]] = snap(proc.pid)
        elif line.startswith("HOVER-END"):
            name = line.split()[1]
            print(line.strip())
            report(name, marks[name], snap(proc.pid))
        elif line.startswith("HOVER-DONE"):
            pss = 0
            for p in tree(proc.pid):
                try:
                    with open(f"/proc/{p}/smaps_rollup") as f:
                        pss += sum(int(l.split()[1]) for l in f if l.startswith("Pss:"))
                except OSError:
                    pass
            print(f"PSS (app + webview processes): {pss / 1024:.0f} MB")
            break
        elif line.startswith("HOVER failed"):
            print(line.strip())
            sys.exit(1)
        else:
            print(line.strip())
finally:
    proc.send_signal(signal.SIGTERM)
    try:
        proc.wait(5)
    except subprocess.TimeoutExpired:
        proc.kill()
