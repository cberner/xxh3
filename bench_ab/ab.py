#!/usr/bin/env python3
"""Builds one benchmark binary out of many versions of the xxh3 crate. See README.md"""

import argparse
import os
import re
import shutil
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent

PAD = """// Shifts everything the linker places after this, to vary the alignment of the hot loops
core::arch::global_asm!(
    ".section .text.000_pad,\\"ax\\",@progbits",
    ".p2align 4",
    ".globl xxh3_ab_pad",
    "xxh3_ab_pad:",
    "ret",
    ".p2align 4",
    ".skip {shift}, 0xcc",
    ".text",
);

unsafe extern "C" {{
    fn xxh3_ab_pad();
}}

pub fn touch() {{
    unsafe {{ xxh3_ab_pad() }}
}}
"""


# Links with a random order of all functions and constants, if AB_LAYOUT is a seed
BUILD_RS = """fn main() {
    println!("cargo:rerun-if-env-changed=AB_LAYOUT");
    if let Ok(seed) = std::env::var("AB_LAYOUT") {
        println!("cargo:rustc-link-arg-bins=-fuse-ld=lld");
        for section in [".text*", ".rodata*", ".data.rel.ro*"] {
            println!("cargo:rustc-link-arg-bins=-Wl,--shuffle-sections={section}={seed}");
        }
    }
}
"""


def read(ref, path):
    if ref.startswith("path:"):
        return (Path(ref[5:]) / path).read_text()
    return subprocess.check_output(["git", "show", f"{ref}:{path}"], cwd=REPO, text=True)


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists() or path.read_text() != text:
        path.write_text(text)


def generate(out, variants, shift, cgu):
    deps, rows = [], []
    for name, ref in variants:
        crate = out / "variants" / name
        write(
            crate / "Cargo.toml",
            f'[package]\nname = "xxh3_{name}"\nversion = "0.0.0"\nedition = "2024"\n\n'
            '[lib]\ntest = false\ndoctest = false\n\n'
            '[features]\ndefault = ["std", "__bench"]\nstd = []\n__bench = []\n',
        )
        write(crate / "src/lib.rs", read(ref, "src/lib.rs"))
        write(crate / "src/xxh3.rs", read(ref, "src/xxh3.rs"))
        deps.append(f'xxh3_{name} = {{ path = "../variants/{name}" }}\n')
        b = f"xxh3_{name}::__bench"
        rows.append(
            f'    Variant {{ name: "{name}", '
            f"h64: [{b}::hash64_avx512, {b}::hash64_avx2, {b}::hash64_generic, xxh3_{name}::hash64_with_seed], "
            f"h128: [{b}::hash128_avx512, {b}::hash128_avx2, {b}::hash128_generic, xxh3_{name}::hash128_with_seed] }},\n"
        )
    write(
        out / "harness/Cargo.toml",
        '[package]\nname = "harness"\nversion = "0.0.0"\nedition = "2024"\n\n[workspace]\n\n'
        + (f"[profile.release]\ncodegen-units = {cgu}\n\n" if cgu else "")
        + '[dependencies]\nlibc = "0.2"\n' + "".join(deps),
    )
    write(out / "harness/build.rs", BUILD_RS)
    write(out / "harness/src/main.rs", (HERE / "harness/src/main.rs").read_text())
    write(out / "harness/src/pad.rs", PAD.format(shift=shift))
    write(
        out / "harness/src/variants.rs",
        "use crate::Variant;\n\npub static VARIANTS: &[Variant] = &[\n" + "".join(rows) + "];\n",
    )


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out", type=Path, help="directory to build in")
    p.add_argument("variants", nargs="+", help="name=gitref or name=path:directory")
    p.add_argument("--shift", type=int, default=0, help="bytes to move the code by")
    p.add_argument("--cgu", type=int, default=0, help="0 is Cargo's default, which isn't the same as 16")
    p.add_argument("--rustflags", default="")
    p.add_argument("--layouts", default="", metavar="FIRST-LAST",
                   help="link binaries bench-FIRST to bench-LAST with random orders of functions & constants")
    a = p.parse_args()
    variants = [v.split("=", 1) for v in a.variants]
    assert all(re.fullmatch(r"[a-z0-9_]+", n) for n, _ in variants)
    out = a.out.resolve()
    if (out / "variants").exists():
        shutil.rmtree(out / "variants")
    generate(out, variants, a.shift, a.cgu)
    env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"), RUSTFLAGS=a.rustflags)
    first, last = map(int, a.layouts.split("-")) if a.layouts else (0, -1)
    for seed in range(first, last + 1) or [None]:
        layout = {"AB_LAYOUT": str(seed)} if seed else {}
        subprocess.check_call(["cargo", "build", "--release", "-q"], cwd=out / "harness", env=env | layout)
        bench = out / (f"bench-{seed}" if seed else "bench")
        shutil.copy(out / "target/release/harness", bench)
    print(bench)


if __name__ == "__main__":
    main()
