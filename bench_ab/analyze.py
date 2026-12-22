#!/usr/bin/env python3
"""Summarises the output of the benchmark: time ratios with bootstrap confidence intervals.

Each file is one process launch. For every cell and launch, a variant's ratio is its median time over
the baseline's median time, both from the same interleaved rounds. The reported ratio is the geometric
mean over launches, and its interval comes from a two level bootstrap: launches are resampled first
and then rounds within each launch, so the interval covers the variation between launches and between
builds as well as the timer noise."""

import argparse
import sys
from collections import defaultdict

import numpy as np

KEYS = ["backend", "bits", "seed", "len", "align", "stack"]


def load(paths, by_stack=False):
    """Launches with different stack positions count as repetitions, unless by_stack is set"""
    cells, names, info = defaultdict(list), None, []
    for path in paths:
        for line in open(path):
            if line.startswith("#variants"):
                fields = dict(x.split("=") for x in line[1:].split())
                here = fields["variants"].split(",")
                assert names in (None, here), "files have different variants"
                names = here
                info.append(float(fields["core_ghz"]))
            elif not line.startswith("#"):
                head, *cols = line.rstrip("\n").split(";")
                b, w, seed, ln, align, shift, _ = head.split(",")
                key = (b, int(w), int(seed), int(ln), int(align), int(shift) if by_stack else 0)
                cells[key].append((path, np.array([np.fromstring(c, sep=" ") for c in cols])))
    return cells, names, info


def boot(launches, i, base, n, rng):
    """Bootstrap samples of the log ratio of variant i to the baseline"""
    per = []
    for xs in launches:
        idx = rng.integers(0, xs.shape[1], (n, xs.shape[1]))
        per.append(np.log(np.median(xs[i][idx], 1)) - np.log(np.median(xs[base][idx], 1)))
    per = np.array(per)
    pick = rng.integers(0, len(per), (n, len(per)))
    return per[pick, np.arange(n)[:, None]].mean(1), per


def summarise(cells, names, base="base", n=1000, group=None, seed=1):
    """Yields (group key, variant, ns, base ns, ratio, low, high, per launch ratios)"""
    rng = np.random.default_rng(seed)
    b = names.index(base)
    groups = defaultdict(list)
    for key, runs in cells.items():
        groups[tuple(k if group is None or KEYS[i] in group else "*" for i, k in enumerate(key))].append(runs)
    order = {"avx512": 0, "avx2": 1, "generic": 2}
    for g in sorted(groups, key=lambda k: tuple(order.get(x, x) if x != "*" else -1 for x in k)):
        for i, name in enumerate(names):
            samples, points, ns, base_ns = [], [], [], []
            for runs in groups[g]:
                launches = [x for _, x in runs]
                s, _ = boot(launches, i, b, n, rng)
                samples.append(s)
                points.append([np.log(np.median(x[i]) / np.median(x[b])) for x in launches])
                ns.append(np.mean([np.log(np.median(x[i])) for x in launches]))
                base_ns.append(np.mean([np.log(np.median(x[b])) for x in launches]))
            mean = np.mean([np.mean(p) for p in points])
            lo, hi = np.percentile(np.mean(samples, 0), [2.5, 97.5])
            m = min(map(len, points))
            per = np.exp(np.mean([p[:m] for p in points], 0))
            yield g, name, np.exp(np.mean(ns)), np.exp(np.mean(base_ns)), *np.exp([mean, lo, hi]), per


def main():
    p = argparse.ArgumentParser()
    p.add_argument("files", nargs="+")
    p.add_argument("--base", default="base")
    p.add_argument("--group", help="comma separated keys to keep; the others are averaged over")
    p.add_argument("--only", help="comma separated variants to show")
    p.add_argument("--launches", action="store_true", help="show the ratio of every launch")
    p.add_argument("--by-stack", action="store_true", help="separate the stack positions")
    a = p.parse_args()
    cells, names, ghz = load(a.files, a.by_stack)
    print(f"# {len(a.files)} launches, core clock {min(ghz):.2f}-{max(ghz):.2f} GHz", file=sys.stderr)
    group = a.group.split(",") if a.group else None
    only = a.only.split(",") if a.only else None
    print(f"{'cell':44} {'variant':16} {'base ns':>12} {'ns':>12} {'base GB/s':>9} {'GB/s':>7}"
          f" {'time ratio [95% CI]':>24} {'speedup':>8}")
    for g, name, ns, base_ns, r, lo, hi, per in summarise(cells, names, a.base, group=group):
        if only and name not in only:
            continue
        ln = g[3]
        gb = (lambda t: f"{ln / t:.1f}") if ln != "*" else (lambda t: "-")
        cell = " ".join(f"{k}={v}" if k not in ("backend",) else str(v) for k, v in zip(KEYS, g)
                        if v != "*" and (k != "stack" or a.by_stack))
        extra = "  " + " ".join(f"{x:.3f}" for x in per) if a.launches else ""
        print(f"{cell:44} {name:16} {base_ns:12.2f} {ns:12.2f} {gb(base_ns):>9} {gb(ns):>7}"
              f" {r:8.4f} [{lo:.4f},{hi:.4f}] {1 / r:7.3f}x{extra}")


if __name__ == "__main__":
    main()
