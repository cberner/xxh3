#!/bin/bash
# usage: run.sh BIN_DIR OUT_DIR [bench args...]
# Launch each binary once, one after another, pinned to a core
set -euo pipefail
bins=$1; out=$2; shift 2
rm -rf "$out"; mkdir -p "$out"
for b in "$bins"/b*; do
    n=$(basename "$b"); s=${n#b}; s=${s%%.*}
    taskset -c "${CORE:-2}" "$b" --out "$out/$n.bin" --rng "$s" "$@" 2>> "$out/log"
done
