#!/usr/bin/env python3
"""Summarises the output of the benchmark: time ratios with bootstrap confidence intervals.

Each file is one process launch. For every cell and launch, a variant's ratio is its median time over
the baseline's median time, both from the same interleaved rounds. The reported ratio is the median
over launches, so that a few launches next to a busy neighbor on the same host don't matter. When
cells are grouped, it's the geometric mean of theirs. The interval comes from a two level bootstrap: launches are resampled first
and then rounds within each launch, so the interval covers the variation between launches and between
builds as well as the timer noise."""

import argparse
import sys
from collections import defaultdict
from concurrent.futures import ProcessPoolExecutor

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
                cells[key].append((path, np.array([c.split() for c in cols], dtype=float)))
    if names[-1] == "canary":
        names = names[:-1]
        cells = drop_busy_rounds(cells)
    return cells, names, info


def drop_busy_rounds(cells, limit=1.15, least=6):
    """Drops the rounds in which the canary, the last row, was well above its usual best value, and launches
    of a cell with few rounds left. This doesn't look at the measured times"""
    best = np.percentile(np.concatenate([x[-1] for runs in cells.values() for _, x in runs]), 5)
    total = kept = 0
    result = {}
    for key, runs in cells.items():
        good = [(path, x[:-1, x[-1] <= limit * best]) for path, x in runs]
        total += sum(x.shape[1] for _, x in runs)
        kept += sum(x.shape[1] for _, x in good)
        good = [(path, x) for path, x in good if x.shape[1] >= least]
        if good:
            result[key] = good
    print(f"# the canary dropped {1 - kept / total:.1%} of the rounds", file=sys.stderr)
    return result


def boot(args):
    """Bootstraps one cell. Returns, per variant, the log time of every launch, the log ratio to the
    baseline of every launch, and the bootstrap samples of the median log ratio"""
    launches, b, n, seed = args
    rng = np.random.default_rng(seed)
    times = np.array([np.log(np.median(x, 1)) for x in launches])
    per = []
    for xs in launches:
        # The same rounds for all variants, since a round's times are correlated
        idx = rng.integers(0, xs.shape[1], (n, xs.shape[1]))
        medians = np.log(np.median(xs[:, idx].astype(np.float32), axis=2))
        per.append(medians - medians[b])
    # The same launches for all cells: what a launch has in common, like the code layout, doesn't average
    # out over cells
    pick = np.random.default_rng(0).integers(0, len(per), (n, len(per)))
    samples = np.median(np.array(per)[pick, :, np.arange(n)[:, None]], axis=1).T
    return times, times - times[:, [b]], samples


def summarise(cells, names, base="base", n=1000, group=None, seed=1):
    """Yields (group key, variant, ns, base ns, ratio, low, high, per launch ratios)"""
    b = names.index(base)
    keys = list(cells)
    jobs = [([x for _, x in cells[k]], b, n, seed + i) for i, k in enumerate(keys)]
    with ProcessPoolExecutor() as pool:
        results = list(pool.map(boot, jobs, chunksize=4))
    groups = defaultdict(list)
    for key, result in zip(keys, results):
        g = tuple(k if group is None or KEYS[i] in group else "*" for i, k in enumerate(key))
        groups[g].append(result)
    order = {"avx512": 0, "avx2": 1, "generic": 2, "public": 3}
    for g in sorted(groups, key=lambda k: tuple(order.get(x, x) if x != "*" else -1 for x in k)):
        members = groups[g]
        launches = min(len(ratios) for _, ratios, _ in members)
        for i, name in enumerate(names):
            ns = np.exp(np.mean([np.median(t[:, i]) for t, _, _ in members]))
            base_ns = np.exp(np.mean([np.median(t[:, b]) for t, _, _ in members]))
            ratio = np.exp(np.mean([np.median(r[:, i]) for _, r, _ in members]))
            lo, hi = np.exp(np.percentile(np.mean([s[i] for _, _, s in members], 0), [2.5, 97.5]))
            per = np.exp(np.mean([r[:launches, i] for _, r, _ in members], 0))
            yield g, name, ns, base_ns, ratio, lo, hi, per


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
