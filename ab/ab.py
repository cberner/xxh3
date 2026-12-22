#!/usr/bin/env python3
"""In-process A/B benchmarks of two versions of the crate.

  ab.py build NAME --cand REF [--base REF] [--public] [--no-std]
  ab.py run NAME [--launches N] [--builds a,b,c] [--tag TAG] [-- harness options]
  ab.py report NAME [--tag TAG] [--by len,bits,...]
  ab.py table NAME,NAME... [--tag TAG] [--by bits,mode,len]   one row per group, one column per run
  ab.py count NAME [-- harness options]     instruction counts, by single stepping
  ab.py canary NAME                         calibrates the detection of a busy core; run it first
  ab.py size NAME [--grep REGEX]            code size of each function

Rounds during which something else used the core are dropped. Set AB_ALL=1 to keep them.

REF is a git revision, a directory holding a checkout, or a file in ab/experiments: a patch of the
baseline. For example, to repeat an experiment on another machine:

  ab.py build sse2 --cand ab/experiments/21-sse2.patch && ab.py canary sse2
  ab.py run sse2 -- --groups base:generic,base2:generic,cand:sse2 --lens 241,1024,16384
  ab.py report sse2

Everything is written to target/ab/NAME.
The binary links the baseline twice (base & base2) and the candidate (cand) once. base2/base is an
A/A comparison, run at the same time as the A/B one. Ratios are time ratios: below 1 is faster.
"""
import argparse, json, os, re, shutil, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = Path(os.environ.get("AB_OUT", ROOT / "target/ab"))
CRATES = ["base", "base2", "cand"]
# cgu16 is what a user of the crate gets by default. The others have a different code layout
BUILDS = {
    "cgu16": {},
    "cgu1": {"CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1"},
    "align": {"RUSTFLAGS": "-Cllvm-args=-align-all-nofallthru-blocks=5 -Cllvm-args=-align-all-functions=6"},
}


# How much slower than its best time the canary may be in a round that counts. AVX-512, and sustained
# AVX2, lower the frequency of the core, which slows the canary by up to 1.27. All the arms of a round
# share that, unlike the effect of a busy hyperthread, which starts at 1.4 or so
QUIET = 1.28
ALL = bool(os.environ.get("AB_ALL"))


def export(ref, base, crate, to):
    shutil.rmtree(to, ignore_errors=True)
    to.mkdir(parents=True)
    if os.path.isdir(ref):
        shutil.copytree(Path(ref) / "src", to / "src")
    else:
        patch = ref if str(ref).endswith(".patch") else None
        tar = subprocess.run(["git", "-C", ROOT, "archive", base if patch else ref, "src"], check=True, capture_output=True)
        subprocess.run(["tar", "-x", "-C", to], input=tar.stdout, check=True)
        if patch:
            subprocess.run(["patch", "-s", "-p1", "-d", to, "-i", Path(patch).resolve()], check=True)
    # cargo goes by the modification time, which an old commit's files would keep
    for path in to.rglob("*.rs"):
        path.touch()
    (to / "Cargo.toml").write_text(
        f'[package]\nname = "xxh3_{crate}"\nversion = "0.0.0"\nedition = "2024"\n'
        '[features]\ndefault = ["std"]\nstd = []\n__bench = []\n'
    )


def build(args):
    out = OUT / args.name
    # The commit that added this script is the unmodified crate, plus the __bench feature
    base = args.base or subprocess.run(
        ["git", "-C", ROOT, "log", "--diff-filter=A", "--format=%H", "--", "ab/ab.py"],
        check=True, capture_output=True, text=True).stdout.split()[-1]
    for crate in CRATES:
        export(args.cand if crate == "cand" else base, base, crate, out / crate)
    deps = "".join(
        f'xxh3_{c} = {{ path = "{c}", default-features = false'
        + ("" if args.no_std else ', features = ["std"]') + " }\n" for c in CRATES)
    features = "" if args.public else ", ".join(f'"xxh3_{c}/__bench"' for c in CRATES)
    default = "" if args.public else 'default = ["backends"]\n'
    (out / "target").write_text((args.target or "host") + args.rustflags.replace("/", "_"))
    (out / "Cargo.toml").write_text(
        f'[package]\nname = "ab"\nversion = "0.0.0"\nedition = "2024"\n'
        f'[[bin]]\nname = "ab"\npath = "{ROOT}/ab/src/main.rs"\n'
        f"[features]\n{default}backends = [{features}]\n"
        f"[dependencies]\n{deps}"
        f"[target.'cfg(target_os = \"linux\")'.dependencies]\nlibc = \"0.2\"\n[workspace]\n")

    def one(item):
        name, env = item
        r = subprocess.run(
            ["cargo", "build", "--release", "--quiet", "--target-dir", f"target-{name}",
             *(["--target", args.target] if args.target else [])],
            cwd=out, env={**os.environ, **env, "RUSTFLAGS": f"{env.get('RUSTFLAGS', '')} {args.rustflags}"},
            capture_output=True, text=True)
        if r.returncode:
            sys.exit(r.stderr)
    # Resolves the dependencies once, before the parallel builds
    subprocess.run(["cargo", "generate-lockfile", "--quiet"], cwd=out, check=True)
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(one, BUILDS.items()))


def binary(name, build):
    paths = [*(OUT / name / f"target-{build}").glob("release/ab"), *(OUT / name / f"target-{build}").glob("*/release/ab"),
             *(OUT / name / f"target-{build}").glob("*/release/ab.wasm")]
    return paths[0]


def cores():
    """macOS has no way to pin a process to a core. """
    return sorted(os.sched_getaffinity(0)) if shutil.which("taskset") else [None]


def command(args, build, core):
    pin = [] if core is None else ["taskset", "-c", str(core)]
    return [*pin, *(args.runner or "").split(), binary(args.name, build)]


def canary_file(args):
    """The canary differs between targets & wasm engines"""
    runner = Path(args.runner.split()[-1]).name if args.runner else ""
    return OUT / f"canary-{(OUT / args.name / 'target').read_text()}{runner}"


def quiet_ns(path):
    """The canary's time on an undisturbed core: the least ever seen here"""
    return float(path.read_text()) if path.exists() else float("inf")


def canary(args, quiet_output=False):
    """Prints the 5th, 25th, 50th & 95th percentile of the canary on each core, in ns. Returns the
    core that was the quietest"""
    medians = {}
    for core in cores():
        text = subprocess.run([*command(args, "cgu16", core), "--mode", "canary"],
                              check=True, capture_output=True, text=True).stdout
        times = [float(t) for t in text.split()]
        canary_file(args).write_text(str(min(quiet_ns(canary_file(args)), times[0])))
        medians[core] = times[2]
        if not quiet_output:
            print(f"core {core}: {text.strip()}")
    if not quiet_output:
        print("best", quiet_ns(canary_file(args)))
    return min(medians, key=medians.get)


def run(args):
    results = OUT / args.name / "results" / args.tag
    shutil.rmtree(results, ignore_errors=True)
    results.mkdir(parents=True)
    # Relative, as a wasm runtime maps the current directory only
    results = os.path.relpath(results)
    (Path(results) / "canary").write_text(canary_file(args).name)
    for launch in range(args.launches):
        for b in args.builds.split(","):
            core = args.core if args.core is not None else canary(args, quiet_output=True)
            subprocess.run(
                [*command(args, b, core), "--out", f"{results}/{b}.{launch}",
                 "--quiet-ns", str(quiet_ns(canary_file(args)) * QUIET), *args.harness], check=True)


def load(results, dropped=None):
    """{case key: {build: [samples array (rounds, arms) per launch]}}, of the rounds on a quiet core"""
    import numpy as np
    cases = {}
    limit = quiet_ns(OUT / (results / "canary").read_text()) * QUIET
    for path in sorted(results.glob("*.json")):
        meta = json.loads(path.read_text())
        data = np.fromfile(path.with_suffix(".f32"), dtype="<f4")
        at = 0
        for case in meta["cases"]:
            n = meta["rounds"] * (len(case["arms"]) + 1)
            key = tuple((k, tuple(v) if isinstance(v, list) else v) for k, v in case.items() if k != "n")
            samples = data[at:at + n].reshape(meta["rounds"], -1).astype(float)
            at += n
            keep = samples[:, -1] <= limit
            if dropped is not None:
                dropped.append(1 - keep.mean())
            # Too few quiet rounds for a median: drop the launch
            if keep.sum() >= 30 or ALL:
                cases.setdefault(key, {}).setdefault(path.name.split(".")[0], []).append(
                    samples[:, :-1] if ALL else samples[keep, :-1])
    if not cases:
        sys.exit("Every round was dropped because the core was busy. Run it again on an idle machine, or set"
                 " AB_ALL=1 to keep all the rounds")
    return cases


def summarize(builds, arm, rng, boot=4000):
    """Time ratio of an arm to arm 0. Each launch gives one estimate, the median over its rounds of
    the ratio within a round. The result is the geometric mean over launches, with a bootstrap over
    launches (stratified by build), as launches vary more than the rounds within one do"""
    import numpy as np
    logs = {b: np.array([np.median(np.log(x[:, arm] / x[:, 0])) for x in runs]) for b, runs in builds.items()}
    means = np.mean([v[rng.integers(0, len(v), (boot, len(v)))].mean(axis=1) for v in logs.values()], axis=0)
    lo, hi = np.exp(np.percentile(means, [2.5, 97.5]))
    per_build = {b: float(np.exp(v.mean())) for b, v in logs.items()}
    ns = float(np.median([np.median(x[:, arm]) for runs in builds.values() for x in runs]))
    return {"ratio": float(np.exp(np.mean([v.mean() for v in logs.values()]))), "lo": float(lo), "hi": float(hi),
            "ns": ns, "builds": per_build}


def report(args):
    import numpy as np
    rng = np.random.default_rng(1)
    dropped = []
    cases = load(OUT / args.name / "results" / args.tag, dropped)
    rows = []
    for key, builds in cases.items():
        case = dict(key)
        rows.append((case, [summarize(builds, a, rng) for a in range(len(case["arms"]))]))
    print(f"{'backend(s)':34} fn  seed off mode    len | {'ref ns':>10} {'GB/s':>6} | "
          "per arm: ns, GB/s, time ratio [95% CI] (per build)")
    for case, arms in rows:
        gbs = lambda a: f"{case['len'] / a['ns']:6.2f}" if case["len"] != "mixed" else "     -"
        text = " | ".join(
            f"{a['ns']:10.2f} {gbs(a)} {a['ratio']:.4f} [{a['lo']:.4f},{a['hi']:.4f}] ("
            + " ".join(f"{v:.3f}" for v in a["builds"].values()) + ")" for a in arms[1:])
        print(f"{','.join(case['arms']):34} {case['bits']:3} {'0' if case['seed'] == 0 else 'nz':>4} {case['offset']:3} "
              f"{case['mode']:4} {case['len']:>6} | {arms[0]['ns']:10.2f} {gbs(arms[0])} | {text}")
    launches = [sum(len(runs) for runs in builds.values()) for builds in cases.values()]
    print(f"\nrounds dropped because of a busy core: {np.mean(dropped) * 100:.1f}%; launches left per case: "
          f"{min(launches)} to {max(launches)}")
    by = args.by.split(",")
    print(f"\ngeometric means by {args.by}; spread is the range over the cases in the group")
    groups = {}
    for case, arms in rows:
        groups.setdefault(tuple(str(case[k]) for k in ["arms", *by]), []).append(arms)
    for key, members in groups.items():
        text = ""
        for a in range(1, len(members[0])):
            r = np.array([m[a]["ratio"] for m in members])
            text += f" | {np.exp(np.log(r).mean()):.4f} spread {r.min():.4f}..{r.max():.4f}"
        print(f"{' '.join(key):60} n={len(members):3}{text}")
    halves = {a: np.array([(m[a]["hi"] - m[a]["lo"]) / 2 for _, m in rows if len(m) > a]) for a in range(1, max(len(m) for _, m in rows))}
    for a, h in halves.items():
        print(f"arm {a}: CI half-width median {np.median(h) * 100:.2f}%, max {h.max() * 100:.2f}%")
    aa = [(c, m[1]) for c, m in rows if c["arms"][1].startswith("base2")]
    if aa:
        d = np.array([abs(np.log(m["ratio"])) for _, m in aa])
        pb = np.array([abs(np.log(v)) for _, m in aa for v in m["builds"].values()])
        print(f"A/A |deviation|: median {np.median(d) * 100:.2f}%, 95th pct {np.percentile(d, 95) * 100:.2f}%, max {d.max() * 100:.2f}%"
              f"; within a single build: 95th pct {np.percentile(pb, 95) * 100:.2f}%, max {pb.max() * 100:.2f}%")


def table(args):
    """Pools the cases of a group within each launch, then bootstraps over launches"""
    import numpy as np
    rng = np.random.default_rng(1)
    names, by = args.name.split(","), args.by.split(",")
    rows, columns = {}, []
    for name in names:
        groups = {}
        dropped = []
        cases = load(OUT / name / "results" / args.tag, dropped)
        print(f"{name}: {np.mean(dropped) * 100:.1f}% of rounds dropped because of a busy core, "
              f"{min(sum(map(len, b.values())) for b in cases.values())}+ launches left per case")
        for key, builds in cases.items():
            case = dict(key)
            group = groups.setdefault(tuple("nz" if k == "seed" and case[k] else str(case[k]) for k in by), {})
            for b, runs in builds.items():
                for launch, x in enumerate(runs):
                    group.setdefault((b, launch), []).append(
                        (np.median(np.log(x / x[:, :1]), axis=0), np.median(x[:, 0])))
        for group, launches in groups.items():
            arms = len(next(iter(launches.values()))[0][0])
            for a in range(1, arms):
                column = f"{name}#{a}"
                if column not in columns:
                    columns.append(column)
                logs = {}
                for (b, _), values in launches.items():
                    logs.setdefault(b, []).append(np.mean([v[0][a] for v in values]))
                logs = {b: np.array(v) for b, v in logs.items()}
                boot = np.mean([v[rng.integers(0, len(v), (4000, len(v)))].mean(axis=1) for v in logs.values()], axis=0)
                lo, hi = np.exp(np.percentile(boot, [2.5, 97.5]))
                mean = np.exp(np.mean([v.mean() for v in logs.values()]))
                ns = np.median([np.exp(np.mean([np.log(v[1]) for v in values])) for values in launches.values()])
                rows.setdefault(group, {})[column] = (
                    f"{mean:.3f}±{(hi - lo) / 2:.3f} " + "/".join(f"{np.exp(v.mean()):.2f}" for v in logs.values()))
                rows[group].setdefault("ns", f"{ns:.2f}")
    print("time ratio to arm 0, ± the 95% CI half-width, then the ratio in each build")
    print(f"{args.by:20}{'ns':>10}  " + "".join(f"{c:30}" for c in columns))
    for group, row in rows.items():
        print(f"{' '.join(group):20}{row['ns']:>10}  " + "".join(f"{row.get(c, ''):30}" for c in columns))


def count(args):
    for b in args.builds.split(","):
        text = subprocess.run([*command(args, b, None), "--mode", "count", "--offsets", "0", *args.harness],
                              check=True, capture_output=True, text=True).stdout
        for line in text.splitlines():
            r = json.loads(line)
            c = r["case"]
            print(f"{b:6} {','.join(c['arms']):40} hash{c['bits']} seed={'0' if c['seed'] == 0 else 'nz'} len={c['len']:7} "
                  + " ".join(f"{s:8}" for s in r["steps"]))


def size(args):
    for b in args.builds.split(","):
        nm = subprocess.run(["nm", "-S", "--demangle", "--defined-only", binary(args.name, b)],
                            check=True, capture_output=True, text=True).stdout
        sizes = {}
        for line in nm.splitlines():
            m = re.match(r"\S+ (\S+) [tT] xxh3_(base2|base|cand)::(.*)", line)
            if m and re.search(args.grep, m[3]):
                sizes.setdefault(m[3], {})[m[2]] = int(m[1], 16)
        total = {c: sum(v.get(c, 0) for v in sizes.values()) for c in CRATES}
        for name, v in [*sorted(sizes.items()), ("TOTAL", total)]:
            print(f"{b:6} {name:50}" + "".join(f" {c}={v.get(c, 0):6}" for c in CRATES))


def main():
    argv = sys.argv[1:]
    harness = []
    if "--" in argv:
        i = argv.index("--")
        argv, harness = argv[:i], argv[i + 1:]
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("command", choices=["build", "run", "report", "table", "count", "size", "canary"])
    p.add_argument("name")
    p.add_argument("--cand", default=str(ROOT))
    p.add_argument("--base")
    p.add_argument("--public", action="store_true", help="only the public functions, without the __bench feature")
    p.add_argument("--no-std", action="store_true")
    p.add_argument("--target", help="cross compile")
    p.add_argument("--rustflags", default="", help="for example -Ctarget-feature=+simd128")
    p.add_argument("--runner", help="command that runs the binary, for example an emulator")
    p.add_argument("--launches", type=int, default=5)
    p.add_argument("--builds", default=",".join(BUILDS))
    p.add_argument("--core", type=int, help="default: the quietest one, chosen before each launch")
    p.add_argument("--tag", default="default")
    p.add_argument("--by", default="bits,mode")
    p.add_argument("--grep", default=".")
    args = p.parse_args(argv)
    args.harness = harness
    globals()[args.command](args)


main()
