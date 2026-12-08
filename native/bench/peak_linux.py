#!/usr/bin/env python3
"""Peak memory of an editor's process tree while it is driven through a busy session.

    peak_linux.py --label NAME --runs 3 --workspace DIR -- CMD ARGS...

Starts CMD (which should open DIR and the files to edit, the last one large),
then drives the focused window with xdotool through the same steps for every
editor, sampling PSS over the whole process tree every 0.25 s:

    1. wait for start-up
    2. jump to the end of the large file and page through it
    3. Find in Files for a common word (thousands of hits)
    4. cycle through every open tab twice
    5. type into the editor (unsaved changes)
    6. settle

Prints one TSV row per run (peak and settled PSS) and the median peak.
Needs a display (run under Xvfb) and xdotool. Kill leftover instances first.
"""
import argparse, os, signal, statistics, subprocess, threading, time

from measure_linux import rollup, tree


def xdo(*args):
    subprocess.run(["xdotool", *args], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def window(pids, timeout=40):
    end = time.time() + timeout
    while time.time() < end:
        for pid in pids():
            args = ["xdotool", "search", "--onlyvisible", "--pid", str(pid)]
            found = subprocess.run(args, capture_output=True, text=True)
            out = found.stdout.split()
            if out:
                return out[-1]
        time.sleep(0.5)
    return None


def drive(wid, startup, tabs, query, shot=None):
    time.sleep(startup)
    xdo("windowactivate", "--sync", wid)
    xdo("windowmove", wid, "0", "0")
    xdo("windowsize", wid, "1600", "1000")
    time.sleep(1)
    xdo("mousemove", "900", "500", "click", "1")
    xdo("key", "ctrl+End"); time.sleep(1.5)
    xdo("key", "ctrl+Home"); time.sleep(0.5)
    for _ in range(40):
        xdo("key", "Page_Down")
    time.sleep(1.5)
    xdo("key", "ctrl+shift+f"); time.sleep(1)
    xdo("type", "--delay", "40", query)
    xdo("key", "Return"); time.sleep(8)
    xdo("key", "Escape")
    xdo("mousemove", "900", "500", "click", "1"); time.sleep(0.5)
    for _ in range(2 * tabs):
        xdo("key", "ctrl+Page_Down"); time.sleep(0.4)
    xdo("mousemove", "900", "500", "click", "1")
    for _ in range(20):
        xdo("type", "--delay", "5", "let peak = 1; ")
        xdo("key", "Return")
    time.sleep(5)
    if shot:
        subprocess.run(["import", "-window", "root", shot])


def one_run(cmd, startup, tabs, query, shot=None):
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    samples, stop = [], threading.Event()

    def sample():
        while not stop.is_set():
            samples.append(sum(rollup(p)[0] for p in tree(proc.pid)))
            time.sleep(0.25)

    t = threading.Thread(target=sample)
    t.start()
    wid = window(lambda: tree(proc.pid))
    if wid:
        drive(wid, startup, tabs, query, shot)
    stop.set(); t.join()
    n = len(tree(proc.pid))
    settled = samples[-1] if samples else 0
    os.killpg(proc.pid, signal.SIGTERM)
    try:
        proc.wait(10)
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, signal.SIGKILL)
    return wid is not None, n, max(samples or [0]) / 1024, settled / 1024


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--label", required=True)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--startup", type=float, default=12, help="seconds to wait after the window appears")
    ap.add_argument("--tabs", type=int, default=11, help="number of files the command opens")
    ap.add_argument("--query", default="function")
    ap.add_argument("--shot", help="screenshot path (ImageMagick import) taken at the end of each run")
    ap.add_argument("--before", help="shell command run before each launch (clean state)")
    ap.add_argument("cmd", nargs=argparse.REMAINDER)
    a = ap.parse_args()
    cmd = a.cmd[1:] if a.cmd and a.cmd[0] == "--" else a.cmd
    print("label\trun\tprocesses\tpeak_pss_mib\tsettled_pss_mib")
    peaks = []
    for i in range(a.runs):
        if a.before:
            subprocess.run(a.before, shell=True)
        ok, n, peak, settled = one_run(cmd, a.startup, a.tabs, a.query, a.shot)
        if not ok:
            print(f"{a.label}\t{i + 1}\tno window")
            continue
        peaks.append(peak)
        print(f"{a.label}\t{i + 1}\t{n}\t{peak:.0f}\t{settled:.0f}", flush=True)
    if peaks:
        print(f"{a.label}\tmedian\t\t{statistics.median(peaks):.0f}")


if __name__ == "__main__":
    main()
