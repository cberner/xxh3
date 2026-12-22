#!/usr/bin/env python3
"""Two more kinds of comparison, of binaries that ab.py built with --public (x86-64 Linux only).

  ab/extra.py solo NAME LAUNCHES HARNESS_OPTIONS...   AVX-512 against AVX2, one of them per process
  ab/extra.py solo-report NAME
  ab/extra.py shuffle NAME N                          links it again with N random section orders (needs lld)
  ab/extra.py layouts NAME...                         ratios over the orders, after
                                                      ab.py run NAME --builds shuf1,shuf2,... --launches 2
"""
import json, os, random, shutil, subprocess, sys
from pathlib import Path
from types import SimpleNamespace

argv, sys.argv = sys.argv, sys.argv[:1]
HERE = Path(__file__).resolve().parent
exec(compile((HERE / "ab.py").read_text().rsplit("\nmain()\n", 1)[0], str(HERE / "ab.py"), "exec"))
MODES = {"avx512": [], "avx2": ["--mask", "avx512"]}


def solo(name, launches, *options):
    args = SimpleNamespace(name=name, runner=None)
    for mode in MODES:
        path = OUT / name / "results" / f"solo-{mode}"
        shutil.rmtree(path, ignore_errors=True)
        path.mkdir(parents=True)
        (path / "canary").write_text(canary_file(args).name)
    for launch in range(int(launches)):
        for b in BUILDS:
            core = canary(args, quiet_output=True)
            for mode in random.sample(list(MODES), 2):
                subprocess.run([*command(args, b, core), "--out", OUT / name / "results" / f"solo-{mode}" / f"{b}.{launch}",
                                "--quiet-ns", str(quiet_ns(canary_file(args)) * QUIET), *options, *MODES[mode]], check=True)


def launch_medians(results):
    """{(arm, bits, seed is set, len, offset): {launch: median ns of the quiet rounds}}"""
    import numpy as np
    limit, out = quiet_ns(OUT / (results / "canary").read_text()) * QUIET, {}
    for path in sorted(results.glob("*.json")):
        meta, at = json.loads(path.read_text()), 0
        data = np.fromfile(path.with_suffix(".f32"), dtype="<f4")
        for case in meta["cases"]:
            columns = len(case["arms"]) + 1
            samples = data[at:at + meta["rounds"] * columns].reshape(-1, columns)
            at += meta["rounds"] * columns
            samples = samples[samples[:, -1] <= limit]
            for arm in range(columns - 1) if len(samples) >= 30 else []:
                key = (arm, case["bits"], case["seed"] != 0, case["len"], case["offset"])
                out.setdefault(key, {})[path.stem] = float(np.median(samples[:, arm]))
    return out


def solo_report(name):
    import numpy as np
    rng = np.random.default_rng(1)
    x, y = (launch_medians(OUT / name / "results" / f"solo-{mode}") for mode in MODES)
    print("AVX-512 time / AVX2 time: median over pairs of processes [95% CI]")
    for arm, label in ((0, "base"), (2, "cand")):
        for bits in (64, 128):
            for seed in (False, True):
                for length in sorted({k[3] for k in x}):
                    pairs = {}
                    for k in x:
                        if k[:4] == (arm, bits, seed, length):
                            for launch in set(x[k]) & set(y.get(k, {})):
                                pairs.setdefault(launch, []).append(np.log(x[k][launch] / y[k][launch]))
                    v = np.array([np.mean(p) for p in pairs.values()])
                    if len(v) < 3:
                        continue
                    boot = np.exp(np.median(v[rng.integers(0, len(v), (4000, len(v)))], axis=1))
                    lo, hi = np.percentile(boot, [2.5, 97.5])
                    print(f"{label} hash{bits:<3} seed {'nz' if seed else '0 '} {length:6} {np.exp(np.median(v)):.3f} [{lo:.3f},{hi:.3f}] n={len(v)}")


def shuffle(name, count):
    for i in range(1, int(count) + 1):
        order = [f"-Clink-arg=-Wl,--shuffle-sections={section}*={i}" for section in (".text", ".rodata")]
        subprocess.run(["cargo", "rustc", "--release", "--quiet", "--target-dir", "target-shufbase", "--",
                        "-Clink-arg=-fuse-ld=lld", *order], cwd=OUT / name, check=True)
        to = OUT / name / f"target-shuf{i}/release"
        to.mkdir(parents=True, exist_ok=True)
        shutil.copy(OUT / name / "target-shufbase/release/ab", to)


def layouts(*names):
    import numpy as np
    rng = np.random.default_rng(1)
    print("geometric mean over the link orders [95% CI, bootstrap over them] (5th to 95th percentile of single orders)")
    for name in names:
        print(name)
        for key, builds in load(OUT / name / "results/default").items():
            case, text = dict(key), ""
            for arm, label in ((1, "A/A"), (2, "cand")):
                v = np.array([np.mean([np.median(np.log(x[:, arm] / x[:, 0])) for x in runs]) for runs in builds.values()])
                lo, hi = np.percentile(np.exp(v[rng.integers(0, len(v), (4000, len(v)))].mean(axis=1)), [2.5, 97.5])
                a, b = np.exp(np.percentile(v, [5, 95]))
                text += f"  {label} {np.exp(v.mean()):.3f} [{lo:.3f},{hi:.3f}] ({a:.2f}..{b:.2f})"
            print(f"hash{case['bits']:<3} {case['len']:>5} n={len(builds)}{text}")


if len(argv) < 3:
    sys.exit(__doc__)
{"solo": solo, "solo-report": solo_report, "shuffle": shuffle, "layouts": layouts}[argv[1]](*argv[2:])
