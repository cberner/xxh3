#!/usr/bin/env python3
"""Code size of every variant, in bytes: that of the crate itself, and what each call adds to the caller.

usage: size.py OUT.csv        after build.sh, which leaves the crates in target/release/deps

`crate` is all machine code in the compiled crate. The columns after it are the machine code of a
crate that calls hash64_with_seed or hash128_with_seed from 1 or 8 functions, with a length that is
unknown, or that is 8, 16 or 32 at compile time, divided by the number of calls.
"""
import glob, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
DEPS = HERE / "target/release/deps"


def text(path):
    out = subprocess.check_output(["size", "-A", path], text=True, stderr=subprocess.DEVNULL)
    return sum(int(l.split()[1]) for l in out.splitlines() if l.startswith(".text"))


def sites(crate, rlib, w, n, calls):
    ret = "u64" if w == 64 else "u128"
    arg = "d: &[u8]" if n is None else f"d: &[u8; {n}]"
    code = "".join(
        f"#[unsafe(no_mangle)] pub fn site{i}({arg}, s: u64) -> {ret} {{ {crate}::hash{w}_with_seed(d, s).rotate_left({i}) }}\n"
        for i in range(calls))
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / "x.rs").write_text(code)
        subprocess.check_output(["rustc", "--edition", "2024", "--crate-type", "lib", "--emit", "obj", "-C", "opt-level=3",
                                 "-C", "codegen-units=1", "-L", str(DEPS), "--extern", f"{crate}={rlib}", "-o", f"{d}/x.o", f"{d}/x.rs"])
        return text(f"{d}/x.o") / calls


kinds = [(w, n, c) for w in (64, 128) for n in (None, 8, 16, 32) for c in (1, 8)]
with open(sys.argv[1], "w") as f:
    print("variant,crate," + ",".join(f"h{w}_{n or 'unknown'}_x{c}" for w, n, c in kinds), file=f)
    for v in sorted(p.name for p in (HERE / "variants").iterdir()):
        rlib = max(glob.glob(f"{DEPS}/libv_{v}-*.rlib"), key=lambda p: pathlib.Path(p).stat().st_mtime)
        row = [v, text(rlib)] + [round(sites(f"v_{v}", rlib, *k)) for k in kinds]
        print(",".join(map(str, row)), file=f, flush=True)
