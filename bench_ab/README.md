# Interleaved A/B benchmarks

Compares any number of versions of this crate, of every SIMD backend, in one process.

* `ab.py OUT name=gitref ...` exports `src/` at each git revision (or `name=path:DIR`) as a crate of its
  own, links all of them into `OUT/bench`, and builds it. The versions must have the `__bench` feature.
  The version named `base` is the baseline. Add a second name for the same revision to get an A/A
  comparison, which shows the noise floor. `--layouts 1-24` links 24 binaries, `bench-1` to `bench-24`, with
  random orders of all functions & constants. Use one launch of each, as a single layout can be off by several
  percent. Leave `--cgu` alone: even 16, which is said to be the default, compiles to different code.
* `OUT/bench verify` checks that all versions return the same hashes as the baseline's generic backend.
* `OUT/bench time out=FILE key=value...` times every cell (backend, function, seed, length, alignment).
  A round times one short burst of calls of every version, in random order, so slow drift of the machine
  affects all versions alike. Run it pinned to a core with nothing else running, several times. It also times a
  canary, by which `analyze.py` drops rounds in which something else ran on the same physical core.
* `OUT/bench count` counts the instructions of one call exactly, by single-stepping the CPU. It works for
  AVX-512, unlike valgrind. `OUT/bench call` makes calls to one version, for callgrind.
* `backends=public` is the public API with its dispatch, instead of one backend.
* `analyze.py FILE...` prints time ratios to the baseline with bootstrap 95% confidence intervals.

Example:

    ./bench_ab/ab.py /tmp/ab base=HEAD base2=HEAD new=path:. --layouts 1-24
    /tmp/ab/bench-1 verify backends=avx512,avx2,generic
    for i in $(seq 24); do taskset -c 2 /tmp/ab/bench-$i time out=/tmp/ab/$i.csv; done
    ./bench_ab/analyze.py /tmp/ab/*.csv

`REPORT.md` has the results for the AVX2 & AVX-512 stripe loops, `results/` the data behind it, and `patches/`
the measured versions that aren't commits.
