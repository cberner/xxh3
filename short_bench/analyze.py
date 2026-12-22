#!/usr/bin/env python3
"""Ratios of candidate / baseline time, with confidence intervals.

usage: analyze.py RESULT_DIR [--group] [--var NAME,...] [--mode ...] [--width ...] [--seed ...] [--csv]

Each launch is a separate process, and a separate binary with its own random code layout. Its
estimate for one configuration is the median over rounds of the paired ratio candidate / baseline,
the two being measured microseconds apart. Those are averaged (geometric mean) over launches, and
the 95% interval is a bootstrap over launches: it includes the noise of the timing, and that of the
code layout, so an effect whose interval excludes 1 isn't an artifact of where the linker happened
to put the functions.
"""
import argparse, glob, json, sys
import numpy as np

GROUPS = [("0", 0, 0), ("1-3", 1, 3), ("4-8", 4, 8), ("9-16", 9, 16), ("17-32", 17, 32), ("33-64", 33, 64),
          ("65-96", 65, 96), ("97-128", 97, 128), ("129-240", 129, 240), ("241", 241, 241)]


def load(d):
    runs = []
    for p in sorted(glob.glob(d + "/*.bin")):
        with open(p, "rb") as f:
            h = json.loads(f.readline())
            x = np.frombuffer(f.read(), "<f4")
        runs.append((h, x.reshape(len(h["configs"]), len(h["variants"]), h["rounds"])))
    names, cfg = runs[0][0]["variants"], [tuple(c[:4]) for c in runs[0][0]["configs"]]
    assert all(r[0]["variants"] == names and [tuple(c[:4]) for c in r[0]["configs"]] == cfg for r in runs)
    # launch, config, variant
    med = np.stack([np.median(x, axis=2) / h["ghz"] for h, x in runs])
    ratio = np.stack([np.median(x / x[:, :1, :], axis=2) for h, x in runs])
    cyc = np.array([h["ticks_per_cycle"] * h["ghz"] ** -1 for h, _ in runs])  # ns per cycle
    return names, cfg, med, np.log(ratio), cyc


def boot(logr, n=4000, seed=1):
    """logr: launches x k. Returns point estimates & interval, as ratios"""
    rng = np.random.default_rng(seed)
    L = logr.shape[0]
    idx = rng.integers(0, L, (n, L))
    m = logr.mean(axis=0)
    b = logr[idx].mean(axis=1) - m
    b *= np.sqrt(L / max(L - 1, 1))  # the bootstrap underestimates the variance of small samples
    lo, hi = np.percentile(b, [2.5, 97.5], axis=0)
    return np.exp(m), np.exp(m + lo), np.exp(m + hi)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("dir")
    a.add_argument("--group", action="store_true", help="average the ratios of lengths that share a path")
    for k in ["var", "mode", "width", "seed", "len"]:
        a.add_argument("--" + k)
    a.add_argument("--csv", action="store_true")
    a = a.parse_args()
    names, cfg, med, logr, cyc = load(a.dir)
    pick = lambda v, s: s is None or str(v) in s.split(",")
    rows = {}
    for i, (w, mode, ln, seed) in enumerate(cfg):
        if not (pick(w, a.width) and pick(mode, a.mode) and pick(seed, a.seed) and pick(ln, a.len)):
            continue
        key = ln
        if a.group and ln.isdigit() and mode in ("thr", "latd", "lats"):
            key = next(g[0] for g in GROUPS if g[1] <= int(ln) <= g[2])
        rows.setdefault((w, mode, seed, key), []).append(i)
    print(f"# {logr.shape[0]} launches, core {1 / np.median(cyc):.2f} GHz ({1 / cyc.max():.2f}-{1 / cyc.min():.2f})")
    if a.csv:
        print("func,mode,seed,len,variant,base_ns,cand_ns,ratio,lo,hi,layout_p5,layout_p95")
    else:
        print(f"{'func':4} {'mode':5} {'seed':4} {'len':>7} {'base ns':>8}", end="")
        vs = [n for n in names[1:] if pick(n, a.var)]
        print("".join(f" | {n[:26]:^26}" for n in vs))
    for (w, mode, seed, key), idx in rows.items():
        base = np.median(med[:, idx, 0])
        out = []
        for vi, n in enumerate(names):
            if vi == 0 or not pick(n, a.var):
                continue
            x = logr[:, idx, vi].mean(axis=1)
            r, lo, hi = (float(v[0]) for v in boot(x[:, None]))
            p5, p95 = np.exp(np.percentile(x, [5, 95]))
            ns = np.exp(np.log(np.median(med[:, idx, vi], axis=0)).mean())
            if a.csv:
                b = np.exp(np.log(np.median(med[:, idx, 0], axis=0)).mean())
                print(f"{w},{mode},{seed},{key},{n},{b:.3f},{ns:.3f},{r:.4f},{lo:.4f},{hi:.4f},{p5:.4f},{p95:.4f}")
            out.append(f" | {ns:6.2f} {r:.3f} [{lo:.3f},{hi:.3f}]")
        if not a.csv:
            print(f"{w:<4} {mode:5} {seed:4} {key:>7} {base:8.2f}" + "".join(out))


main()
