#!/usr/bin/env python3
"""Builds and runs the harness, and analyzes the results. See README.md"""

import argparse
import concurrent.futures
import itertools
import json
import os
import re
import shutil
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
TARGET = Path(os.environ.get("OVERHEAD_TARGET", HERE / "target"))
CELL = ["backend", "fn", "seed", "len", "align", "mode"]


def sh(*command, **kwargs):
    return subprocess.run([str(c) for c in command], check=True, text=True, **kwargs)


def source(revision, path):
    if revision == "WORKTREE":
        return (REPO / path).read_text()
    if "/" in revision and Path(revision).is_dir():
        return (Path(revision) / path).read_text()
    return sh("git", "-C", REPO, "show", f"{revision}:{path}", capture_output=True).stdout


def generate(directory, variants, cgu, lto, toolchain):
    """Writes the crates: two per variant, because the hooks affect how the public functions are
    compiled. h_* has them, and is for timing the backends, and p_* doesn't, and is for timing the
    public functions"""
    shutil.rmtree(directory, ignore_errors=True)
    dependencies, entries = [], []
    for name, revision in variants.items():
        xxh3, lib = source(revision, "src/xxh3.rs"), source(revision, "src/lib.rs")
        for kind, features in ("h", '"std", "__bench"'), ("p", '"std"'):
            crate = directory / f"{kind}_{name}"
            (crate / "src").mkdir(parents=True)
            (crate / "src/xxh3.rs").write_text(xxh3)
            (crate / "src/lib.rs").write_text(lib)
            (crate / "Cargo.toml").write_text(
                f'[package]\nname = "{kind}_{name}"\nversion = "0.0.0"\nedition = "2024"\n'
                f'[features]\ndefault = [{features}]\nstd = []\n__bench = []\n'
            )
            dependencies.append(f'{kind}_{name} = {{ path = "../{kind}_{name}" }}')
        entries.append(f"    hooked!(list, {json.dumps(name)}, h_{name});")
        for bits in 64, 128:
            entries.append(
                f"    public!(list, {json.dumps(name)}, H{bits}, u{bits}, false, "
                f"|d, s| p_{name}::hash{bits}_with_seed(d, s));"
            )
            if name == "base":
                entries.append(
                    f"    public!(list, {json.dumps(name + '.literal')}, H{bits}, u{bits}, true, "
                    f"|d, _s| p_{name}::hash{bits}_with_seed(d, 0));"
                )
            if f"pub fn hash{bits}(data" in xxh3:
                entries.append(
                    f"    public!(list, {json.dumps(name + '.unseeded')}, H{bits}, u{bits}, true, "
                    f"|d, _s| p_{name}::hash{bits}(d));"
                )
        if "pub struct Seeded" in xxh3:
            entries.append(f"    state!(list, {json.dumps(name + '.state')}, h_{name}, p_{name});")
    (directory / "harness/src").mkdir(parents=True)
    shutil.copy(HERE / "harness/src/main.rs", directory / "harness/src/main.rs")
    manifest = (HERE / "harness/Cargo.toml.in").read_text()
    # "default" isn't the same as 16. rustc merges small codegen units, unless it's told how many
    manifest = manifest.replace("@CGU@", "" if cgu == "default" else f"codegen-units = {cgu}")
    manifest = manifest.replace("@LTO@", lto if lto == "false" else json.dumps(lto))
    manifest = manifest.replace("@DEPENDENCIES@", "\n".join(dependencies))
    (directory / "harness/Cargo.toml").write_text(manifest)
    (directory / "harness/rust-toolchain").write_text(toolchain + "\n")
    (directory / "harness/src/variants.rs").write_text(
        """
macro_rules! hooked {
    ($list:ident, $name:expr, $crate_:ident) => {
        for (label, f) in $crate_::BENCH_ENTRIES {
            let func = match *f {
                $crate_::BenchFn::Hash64(f) => Func::H64(f),
                $crate_::BenchFn::Hash128(f) => Func::H128(f),
            };
            let (backend, kind) = label.split_once(':').unwrap_or((label, ""));
            if kind == "state" {
                continue;
            }
            let variant = if kind.is_empty() { $name.into() } else { format!("{}.{kind}", $name) };
            let unseeded = kind == "unseeded";
            $list.push(Entry { variant, backend, func, new_state: None, unseeded });
        }
    };
}
// Every public function gets a wrapper, so that ones with different parameters are comparable
macro_rules! public {
    ($list:ident, $name:expr, $func:ident, $output:ty, $unseeded:expr, |$d:ident, $s:ident| $call:expr) => {{
        fn wrapper($d: &[u8], $s: u64) -> $output {
            $call
        }
        $list.push(Entry {
            variant: $name.into(), backend: "public", func: Func::$func(wrapper),
            new_state: None, unseeded: $unseeded,
        });
    }};
}
#[allow(unused_macros)]
macro_rules! state {
    ($list:ident, $name:expr, $hooked:ident, $plain:ident) => {{
        fn new_hooked(_: &[u8], seed: u64) -> u64 {
            std::ptr::from_mut(Box::leak(Box::new($hooked::Seeded::new(seed)))) as u64
        }
        fn new_plain(_: &[u8], seed: u64) -> u64 {
            std::ptr::from_mut(Box::leak(Box::new($plain::Seeded::new(seed)))) as u64
        }
        fn hash64(d: &[u8], s: u64) -> u64 {
            unsafe { &*(s as *const $plain::Seeded) }.hash64(d)
        }
        fn hash128(d: &[u8], s: u64) -> u128 {
            unsafe { &*(s as *const $plain::Seeded) }.hash128(d)
        }
        for func in [Func::H64(hash64), Func::H128(hash128)] {
            $list.push(Entry {
                variant: $name.into(), backend: "public", func, new_state: Some(new_plain),
                unseeded: false,
            });
        }
        for (label, f) in $hooked::BENCH_ENTRIES {
            let func = match *f {
                $hooked::BenchFn::Hash64(f) => Func::H64(f),
                $hooked::BenchFn::Hash128(f) => Func::H128(f),
            };
            if let Some((backend, "state")) = label.split_once(':') {
                $list.push(Entry {
                    variant: $name.into(), backend, func, new_state: Some(new_hooked),
                    unseeded: false,
                });
            }
        }
    }};
}
fn entries() -> Vec<Entry> {
    let mut list = vec![];
"""
        + "\n".join(entries)
        + "\n    list\n}\n"
    )


def build_profile(variants, toolchain, cgu, lto, layouts):
    """One compilation, linked once per layout: lld shuffles the functions & constants, so each of
    them ends up at a different address & alignment"""
    profile = f"{toolchain}-cgu{cgu}" + (f"-lto_{lto}" if lto != "false" else "")
    directory = TARGET / "gen" / profile
    generate(directory, variants, cgu, lto, toolchain)
    binaries = []
    environment = {**os.environ, "CARGO_TARGET_DIR": str(TARGET / "build" / profile)}
    environment.pop("RUSTUP_TOOLCHAIN", None)
    for layout in range(1, layouts + 1):
        sh(
            *["cargo", "rustc", "--quiet", "--release", "--bin", "overhead", "--"],
            *["-C", "link-arg=-fuse-ld=lld"],
            *["-C", f"link-arg=-Wl,--shuffle-sections=.text*={layout}"],
            *["-C", f"link-arg=-Wl,--shuffle-sections=.rodata*={layout}"],
            cwd=directory / "harness",
            env=environment,
        )
        binary = TARGET / "bin" / f"{profile}-layout{layout}"
        binary.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(TARGET / "build" / profile / "release/overhead", binary)
        binaries.append(binary)
    return binaries


def build(args):
    variants = dict(v.split("=", 1) for v in args.variants.split(","))
    assert next(iter(variants)) == "base"
    shutil.rmtree(TARGET / "bin", ignore_errors=True)
    profiles = [
        (variants, t, c, args.lto, args.layouts)
        for t in args.toolchains.split(",")
        for c in args.cgus.split(",")
    ]
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for binaries in pool.map(lambda p: build_profile(*p), profiles):
            print("\n".join(b.name for b in binaries), file=sys.stderr)
    checks = ["fn=64,128", "len=1", "align=0"]
    binaries = sorted((TARGET / "bin").iterdir())
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        first = [b for b in binaries if b.name.endswith("layout1")]
        for r in pool.map(lambda b: sh(b, "verify", *checks, capture_output=True), first):
            print(r.stdout.strip(), file=sys.stderr)
    (TARGET / "bin/variants.json").write_text(json.dumps(variants))


def binaries(pattern):
    return [b for b in sorted((TARGET / "bin").iterdir()) if re.search(pattern, b.name) and b.suffix != ".json"]


def measure(args):
    """Launches the binaries in turn, one at a time, all on one core"""
    out = TARGET / "results" / args.name
    out.mkdir(parents=True, exist_ok=True)
    launch = len(list(out.iterdir()))
    for _, binary in itertools.product(range(args.launches), binaries(args.binaries)):
        launch += 1
        path = out / f"{binary.name}@{launch}.tsv"
        # setarch-style address randomization is on by default. The padding also moves the stack
        environment = {**os.environ, "OVERHEAD_PADDING": "x" * (launch * 37 % 512)}
        sh(
            *["taskset", "-c", args.cpu, binary, "measure", f"rng={launch * 7919}"],
            *[f"out={path}", *args.options],
            env=environment,
        )


def count(args):
    """Instruction counts: from single stepping, and from callgrind"""
    out = TARGET / "counts" / args.name
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)

    def single_step(binary):
        return sh(binary, "count", *args.options, capture_output=True).stdout

    # Valgrind doesn't support AVX-512, and the public functions use AVX2 under it
    options = [o for o in args.options if not o.startswith("backend=")]
    options.append("backend=avx2,generic")

    def callgrind(binary):
        directory = out / f"callgrind-{binary.name}"
        directory.mkdir()
        sh(
            *["valgrind", "--tool=callgrind", "--compress-strings=no", "--compress-pos=no"],
            *[f"--callgrind-out-file={directory}/out", binary, "callgrind", *options],
            capture_output=True,
        )
        counts = {}
        for path in directory.iterdir():
            text = path.read_text()
            name = re.search(r"^desc: Trigger: Client Request: (.*)$", text, re.M)
            total = re.search(r"^(?:totals|summary): (\d+)", text, re.M)
            if name and total:
                counts[name.group(1)] = int(total.group(1))
        shutil.rmtree(directory)
        # The harness's own instructions, less the xor(s) & ret of the empty function
        overhead = {"64": counts.pop("nothing\t64") - 2, "128": counts.pop("nothing\t128") - 3}
        rows = ((k, v - overhead[k.split("\t")[1]]) for k, v in sorted(counts.items()))
        return "".join(f"{k}\t{v}\n" for k, v in rows)

    jobs = []
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for binary in binaries(args.binaries):
            jobs.append((out / f"step-{binary.name}.tsv", pool.submit(single_step, binary)))
            if not args.no_callgrind:
                jobs.append((out / f"callgrind-{binary.name}.tsv", pool.submit(callgrind, binary)))
        for path, job in jobs:
            path.write_text(job.result())


def sizes(args):
    """Bytes of code of each variant's crates"""
    for binary in binaries(args.binaries):
        output = sh("nm", "-S", "-C", binary, capture_output=True).stdout
        table = defaultdict(dict)
        for line in output.splitlines():
            m = re.match(r"^[0-9a-f]+ ([0-9a-f]+) [tT] ([hp])_(\w+?)::xxh3::(.*)$", line)
            if m and not m.group(4).startswith("bench_"):
                table[(m.group(3), m.group(2))][m.group(4)] = int(m.group(1), 16)
        for (variant, kind), functions in sorted(table.items()):
            for function, size in sorted(functions.items()):
                print(binary.name, variant, kind, function, size, sep="\t")
            print(binary.name, variant, kind, "TOTAL", sum(functions.values()), sep="\t")


def load(name, state="all", tolerance=1.1):
    """{(cell, variant): {layout: [(ns, ratio, delta) per launch]}}

    When something else is using the physical core, everything is slower, and by different factors,
    so those launches have to be analyzed separately. They're the ones in which base2 was slower
    than in the fastest launch of the same cell by more than the tolerance. It's not based on the
    times of base or the candidate, because then it would bias their ratio"""
    data = defaultdict(lambda: defaultdict(list))
    paths = sorted((TARGET / "results" / name).iterdir())
    launches, fastest = [], {}
    for path in paths:
        layout = path.name.split("@")[0]
        profile = layout.rsplit("-", 1)[0]
        rows = [line.split("\t") for line in path.read_text().splitlines()]
        reference = {tuple(r[:6]): float(r[7]) for r in rows if r[6] == "base2"}
        for cell, ns in reference.items():
            fastest[profile, cell] = min(ns, fastest.get((profile, cell), ns))
        launches.append((layout, profile, rows, reference))
    for layout, profile, rows, reference in launches:
        for *cell, variant, ns, ratio, delta in rows:
            cell = tuple(cell)
            quiet = reference[cell] <= tolerance * fastest[profile, cell]
            if state == "all" or (state == "quiet") == quiet:
                data[cell, variant][layout].append((float(ns), float(ratio), float(delta)))
    return data


def summarize(layouts, rng, column=1, samples=2000):
    """The median over the launches, and a 95% confidence interval from a bootstrap that resamples
    the layouts, and then the launches of each one, because launches of one layout aren't
    independent"""
    import numpy as np

    values = [np.array([v[column] for v in launches]) for launches in layouts.values()]
    counts = np.array([len(v) for v in values])
    table = np.full((len(values), counts.max()), np.nan)
    for i, v in enumerate(values):
        table[i, : len(v)] = v
    picked = rng.integers(0, len(values), (samples, len(values)))
    n = counts[picked][:, :, None]
    launch = (rng.random((*picked.shape, counts.max())) * n).astype(int)
    draws = table[picked[:, :, None], launch]
    # A layout counts as much as it has launches
    draws[np.arange(counts.max()) >= n] = np.nan
    medians = np.nanmedian(draws.reshape(samples, -1), axis=1)
    low, high = np.percentile(medians, [2.5, 97.5])
    return float(np.nanmedian(table)), float(low), float(high)


def analyze(args):
    import numpy as np

    rng = np.random.default_rng(1)
    data = load(args.name, args.state)
    filters = [re.compile(f) for f in args.filter]
    print("\t".join([*CELL, "variant", "base_ns", "ns", "ratio", "low", "high", "delta_ns", "layout_min", "layout_max", "launches"]))
    for (cell, variant), all_layouts in sorted(data.items(), key=lambda x: (x[0][0][:3], int(x[0][0][3].split("-")[0]), x[0])):
        line = "\t".join([*cell, variant])
        layouts = {k: v for k, v in all_layouts.items() if re.search(args.binaries, k)}
        if variant == "base" or not layouts or not all(f.search(line) for f in filters):
            continue
        base = {k: v for k, v in data[(cell, "base")].items() if k in layouts}
        ratio, low, high = summarize(layouts, rng)
        per_layout = [np.median([v[1] for v in launches]) for launches in layouts.values()]
        ns = np.median([v[0] for l in layouts.values() for v in l])
        base_ns = np.median([v[0] for l in base.values() for v in l])
        delta = np.median([v[2] for l in layouts.values() for v in l])
        launches = sum(len(v) for v in layouts.values())
        print(line, *(f"{x:.2f}" for x in (base_ns, ns)), *(f"{x:.4f}" for x in (ratio, low, high)), f"{delta:.2f}", f"{min(per_layout):.3f}", f"{max(per_layout):.3f}", launches, sep="\t")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)
    p = commands.add_parser("build", help=build_profile.__doc__)
    p.add_argument("variants", help="base=REVISION,NAME=REVISION,... REVISION may be WORKTREE")
    p.add_argument("--toolchains", default="1.89,stable")
    p.add_argument("--cgus", default="default,1")
    p.add_argument("--lto", default="false", help="as in Cargo.toml. false is Cargo's default")
    p.add_argument("--layouts", type=int, default=5)
    p.set_defaults(run=build)
    for name, function in ("measure", measure), ("count", count), ("sizes", sizes), ("analyze", analyze):
        p = commands.add_parser(name, help=function.__doc__)
        if name != "sizes":
            p.add_argument("name", help="of the results")
        p.add_argument("--binaries", default=".", help="regex")
        if name == "measure":
            p.add_argument("--launches", type=int, default=2)
            p.add_argument("--cpu", default="2")
        if name == "count":
            p.add_argument("--no-callgrind", action="store_true")
        if name in ("measure", "count"):
            p.add_argument("options", nargs="*", help="for the harness: len=241,1024 align=0,1 ...")
        if name == "analyze":
            p.add_argument("--state", default="all", choices=["all", "quiet", "contended"])
            p.add_argument("filter", nargs="*", help="regexes that lines must match")
        p.set_defaults(run=function)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
