#!/bin/bash
# Run the tests of every variant, with and without std, and check the formatting & lints
set -euo pipefail
cd "$(dirname "$0")"
bins() { # target dir, cargo args...
    local dir=$1; shift
    CARGO_TARGET_DIR=$dir cargo test --workspace --exclude bench --lib --no-run "$@" 2>&1 |
        tee "$dir.log" | sed -nE 's/.*Executable .*\((.*)\)$/\1/p'
}
export RUSTFLAGS="-C debuginfo=0"
bins target-std > target-std.bins &
bins target-nostd --no-default-features > target-nostd.bins &
wait %1 || { tail -40 target-std.log; exit 1; }
wait %2 || { tail -40 target-nostd.log; exit 1; }
one() {
    if o=$("$1" -q 2>&1); then echo "ok"; else echo "FAILED $1"; echo "$o" | tail -20; fi
}
export -f one
results=$(cat target-std.bins target-nostd.bins | xargs -P 4 -I{} bash -c 'one {}')
want=$(($(ls variants | wc -l) * 2))
if [ "$(grep -c '^ok$' <<< "$results")" != "$want" ]; then
    echo "$results"; exit 1
fi
echo "tests pass: $want binaries, half of them without std"
for v in variants/*; do cargo fmt --check -p "v_$(basename "$v")" > /dev/null || echo "not formatted: $v"; done
CARGO_TARGET_DIR=target-clippy cargo clippy -q --workspace --exclude bench --lib 2>&1 | grep -E '^(error|warning)|-->' | sort | uniq -c | head -40 || true
