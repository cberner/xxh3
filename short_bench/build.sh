#!/bin/bash
# usage: build.sh OUT_DIR N
# Build N binaries which differ only in layout: lld places the functions in a random order, and so
# at random offsets from 32 & 64 byte boundaries. Half of them use the default 16 codegen units,
# half use one, which also changes how the compiler splits & inlines the code
set -euo pipefail
cd "$(dirname "$0")"
out=$1; n=$2
mkdir -p "$out"
out=$(realpath "$out")
rm -f "$out"/b*
compile() { # codegen units, target dir. Compile everything once, and save the linker's arguments
    touch bench/src/main.rs
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$1 CARGO_TARGET_DIR=$2 cargo rustc -q --release -p bench -- \
        -C save-temps -C link-arg=-fuse-ld=lld --print link-args > "$2.link"
}
compile 16 target &
compile 1 target1 &
wait %1; wait %2
link() { # seed
    local cgu=16 dir=target
    if [ $(($1 % 2)) = 0 ]; then cgu=1 dir=target1; fi
    grep -F -- '-fuse-ld=lld' "$dir.link" |
        sed -E "s#\"-o\" \"[^\"]*\"#\"-o\" \"$out/b$1.cgu$cgu\" \"-Wl,--shuffle-sections=.text.*=$1\"#" | bash
}
export -f link; export out
seq 1 "$n" | xargs -P 4 -I{} bash -c 'link {}'
test "$(ls "$out" | wc -l)" = "$n"
