#!/usr/bin/env python3
"""Memory of an editor's whole process tree, measured from outside (as VSRustium's port/tools/bench does).

    measure_linux.py --label NAME --wait 30 --runs 3 -- CMD ARGS...

Starts CMD, waits, then sums PSS and RSS over CMD and every descendant, from /proc.
PSS splits shared pages between the processes that map them, so the sum is the
tree's real footprint; RSS counts shared pages once per process (an upper bound).
Prints one TSV row per run and the median. Needs a display (run under Xvfb).
"""
import argparse, os, signal, statistics, subprocess, sys, time

def children(pid):
    out = []
    try:
        for tid in os.listdir(f"/proc/{pid}/task"):
            with open(f"/proc/{pid}/task/{tid}/children") as f:
                out += [int(x) for x in f.read().split()]
    except OSError:
        pass
    return out

def tree(pid):
    seen, todo = [], [pid]
    while todo:
        p = todo.pop()
        if p in seen:
            continue
        seen.append(p)
        todo += children(p)
    return seen

def rollup(pid):
    pss = rss = 0
    try:
        with open(f"/proc/{pid}/smaps_rollup") as f:
            for line in f:
                k, v = line.split(":", 1)
                if k == "Pss":
                    pss = int(v.split()[0])
                elif k == "Rss":
                    rss = int(v.split()[0])
    except OSError:
        pass
    return pss, rss

def one_run(cmd, wait, sample_every=1.0):
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    peak_pss = 0
    t0 = time.time()
    while time.time() - t0 < wait:
        time.sleep(sample_every)
        pids = tree(proc.pid)
        pss = sum(rollup(p)[0] for p in pids)
        peak_pss = max(peak_pss, pss)
    pids = tree(proc.pid)
    vals = [rollup(p) for p in pids]
    pss, rss = sum(v[0] for v in vals), sum(v[1] for v in vals)
    os.killpg(proc.pid, signal.SIGTERM)
    try:
        proc.wait(10)
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, signal.SIGKILL)
    return len(pids), pss / 1024, rss / 1024, peak_pss / 1024

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--label", required=True)
    ap.add_argument("--wait", type=float, default=30)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--before", help="shell command run before each launch (clean state)")
    ap.add_argument("cmd", nargs=argparse.REMAINDER)
    a = ap.parse_args()
    cmd = a.cmd[1:] if a.cmd and a.cmd[0] == "--" else a.cmd
    rows = []
    print("label\trun\tprocesses\tpss_mib\trss_mib\tpeak_pss_mib")
    for i in range(a.runs):
        if a.before:
            subprocess.run(a.before, shell=True)
        n, pss, rss, peak = one_run(cmd, a.wait)
        rows.append((n, pss, rss, peak))
        print(f"{a.label}\t{i+1}\t{n}\t{pss:.1f}\t{rss:.1f}\t{peak:.1f}", flush=True)
        time.sleep(2)
    med = [statistics.median(r[k] for r in rows) for k in range(4)]
    print(f"{a.label}\tmedian\t{med[0]:.0f}\t{med[1]:.1f}\t{med[2]:.1f}\t{med[3]:.1f}")

if __name__ == "__main__":
    main()
