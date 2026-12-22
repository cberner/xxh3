# Overhead harness

Compares versions of the crate ("variants") against each other in one process, to measure changes
of a few cycles per call. x86_64 Linux only.

```
./run.py build base=82193cb,base2=82193cb,idea=WORKTREE   # any git revisions that have the hooks
./run.py measure NAME len=241,1024 seed=0,1 align=0,1,8 mode=tput,serial backend=avx512,avx2
./run.py analyze NAME --state quiet
./run.py count NAME len=241 && ./run.py sizes
```

A variant is linked in as two crates, since the `__bench` hooks in `src/xxh3.rs` change how the
public functions compile (LLVM no longer inlines the generic implementation into them). The one
with the hooks is for timing a single backend, and the one without is for the `public` backend.
The hooks don't change the code of the AVX2 & AVX-512 functions.

How it deals with noise:

* All variants run in one process, interleaved in a random order, for ~8us each. Only ratios of
  samples from the same round are used, so drift that is slower than that cancels out
* Each round has a random stack alignment and data address, the same for all variants
* Every compilation is linked several times, with the functions & constants in a different random
  order (lld `--shuffle-sections`), and by default there are 4: two toolchains, with the default codegen units and with 1
* Each binary is launched several times. The unit of the statistics is the median of a launch. The
  confidence interval is from a bootstrap that resamples the layouts, and the launches within them
* `base2` is a second copy of `base`. How far it is from 1 is the noise floor
* `analyze --state quiet` only uses launches in which `base2` was within 10% of its fastest time. In
  the others, something else was competing for the core, which changes the ratios too

`mode` is `tput` for back to back calls, `serial` for calls separated by `lfence`, `mix` for random
lengths (`len=241-1024`), and `icache` for evicting the L1i before each call. `fn=both` alternates
hash64 & hash128.

`count` single steps through a call to count its instructions, which works for AVX-512 too, and
checks the other backends with callgrind. It also counts the 64 byte lines of code executed.

[RESULTS.md](RESULTS.md) has the results of the experiments in this branch. Each one is a commit,
followed by its revert.
