# Benchmark of short inputs

The results for the ideas in patches/ are in REPORT.md.

Compares versions of this crate for inputs of 0-240 bytes. The calls take 1-20 ns, so where the
linker puts the code matters as much as most optimizations do. To see through that:

* all versions are linked into one binary, each as a separate crate, without LTO, as a downstream
  user would get them. They're measured microseconds apart, in random order, by the same loops
* that binary is linked many times, with the functions in a different random order each time. Each
  link is run once, and is one sample of the ratio candidate / baseline. Half of them are compiled
  with the default 16 codegen units, half with one

```
./gen.py base=9a1ebc7 base2=9a1ebc7 i42 new=HEAD   # which versions: patches/i42.patch, git revisions
./test.sh                                          # run the crate's tests on each of them
./build.sh /tmp/bins 96                            # 96 layouts
./run.sh /tmp/bins /tmp/results --same             # CORE=2 by default. Keep the machine idle
./analyze.py /tmp/results --group                  # geometric mean over layouts, & 95% bootstrap CI
./count.sh /tmp/bins/b1.cgu16 /tmp/counts.csv      # instructions & branches, from callgrind
```

`base2` is the baseline's source once more, and so shows the noise of the code layout. `--same`
measures the baseline's own functions twice, and so shows the noise of the timing alone.

`--modes`, of which all but the last five are timed by loops that call through a function pointer:

| mode   | length                             | what is measured                                             |
|--------|------------------------------------|--------------------------------------------------------------|
| `thr`  | fixed, hidden from the optimizer   | throughput: independent calls                                |
| `latd` | same                               | latency: the input's address depends on the last hash        |
| `lats` | same                               | latency: the seed depends on the last hash                   |
| `rthr` | random, from 5 distributions       | throughput, with the branch mispredictions that causes       |
| `rlat` | same                               | latency of the same                                          |
| `cthr`, `clat` | compile time constant      | through an `#[inline(never)]` wrapper with a `&[u8; N]`      |
| `ithr`, `ilat` | compile time constant      | the call is directly in the loop, so it can be inlined there |
| `irnd` | random                             | same                                                         |

`--seeds`: `lit0` is a literal 0, passed by a wrapper in the bench crate (so always one extra jump,
unless the function is inlined into it). `bb0` is a 0 the optimizer can't see, `nz` isn't 0.

Times are TSC ticks between two `lfence; rdtsc; lfence`, minus the median of an empty measurement,
over about 12000 ticks (6 us) of calls. They include the loop & the call: `--nop` adds an empty
function to show how much that is.
