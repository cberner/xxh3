#!/usr/bin/env bash
# usage: run.sh [LAYOUTS] [ROUNDS]
# For each toolchain, build LAYOUTS binaries that differ in where the code lands, time the
# revisions in each of them and print the tables.
set -euo pipefail
cd "$(dirname "$0")"
layouts=${1:-8}; rounds=${2:-200}
rm -rf bins out; mkdir -p bins out
exe=""
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) exe=.exe ;; esac
pin=""
command -v taskset > /dev/null && pin="taskset -c 1"
for toolchain in ${TOOLCHAINS:-1.89 stable}; do
    for layout in $(seq 1 "$layouts"); do
        ./gen.sh "$layout"
        cargo "+$toolchain" build --release --quiet --manifest-path bench/Cargo.toml
        cp "bench/target/release/bench$exe" "bins/$toolchain-$layout$exe"
    done
done
for toolchain in ${TOOLCHAINS:-1.89 stable}; do
    version=$(rustc "+$toolchain" --version | cut -d' ' -f2)
    for layout in $(seq 1 "$layouts"); do
        $pin "bins/$toolchain-$layout$exe" run "out/$toolchain-$layout.csv" "rust-$version" "$rounds"
    done
    "bins/$toolchain-1$exe" table out/"$toolchain"-*.csv
done
