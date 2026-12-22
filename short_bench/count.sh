#!/bin/bash
# usage: count.sh BINARY OUT.csv
# Instructions & conditional branches per call of every variant, counted by callgrind. The costs of
# the harness' loop, measured with an empty function, are subtracted. Mispredictions are those of
# callgrind's simple simulated predictor, which is much worse than a real one
set -euo pipefail
bin=$1; out=$2
tmp=$(mktemp -d)
names=$(strings "$bin" > /dev/null; sed -nE 's/^variant!\(([^,]*),.*/\1/p' "$(dirname "$0")/bench/src/variants.rs")
one() {
    mkdir "$tmp/$1"
    valgrind -q --tool=callgrind --branch-sim=yes --callgrind-out-file="$tmp/$1/cg" "$bin" count --variants "$1" --modes thr,cthr,rthr 2> "$tmp/$1.err"
}
export -f one; export tmp bin
echo "$names" | xargs -P 4 -I{} bash -c 'one {}'
python3 - "$tmp" > "$out" <<'P'
import glob, re, sys
rows, nop = {}, {}
for p in glob.glob(sys.argv[1] + "/*/cg.*"):
    t = open(p).read()
    m = re.search(r"Client Request: @(\S+) (\d+) (\S+) (\S+) (\d+)", t)
    if not m: continue
    name, w, mode, ln, n = m.groups()
    ev = re.search(r"^events: (.*)", t, re.M)[1].split()
    tot = dict(zip(ev, map(int, re.search(r"^totals: (.*)", t, re.M)[1].split())))
    v = [tot.get("Ir", 0) / int(n), tot.get("Bc", 0) / int(n), tot.get("Bcm", 0) / int(n)]
    (nop if name == "nop" else rows)[(name, w, mode, ln)] = v
print("variant,func,mode,len,instructions,branches,simulated_mispredicts")
key = lambda k: (k[0], int(k[1]), k[2], int(k[3]) if k[3].isdigit() else -1, k[3])
for k in sorted(rows, key=key):
    z = nop[("nop",) + k[1:]]
    # The empty function is one move and a return, which any function must have too
    print(",".join(k) + "," + ",".join(f"{a - b:.2f}" for a, b in zip(rows[k], z)))
P
rm -r "$tmp"
