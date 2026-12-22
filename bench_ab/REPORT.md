# Steady-state throughput of the AVX2 & AVX-512 stripe loops (area 2/4)

Baseline: 9a1ebc7. Final state: branch `claude/xxh3-opt-inner-loop`.

**Machine:** Intel Xeon @ 2.1 GHz, CPUID family 6 model 207 stepping 2 (Sapphire/Emerald Rapids class), 48 KiB
L1d & 2 MiB L2 per core, 260 MiB L3, in a 4 vCPU KVM guest. All AVX-512 conclusions are for this CPU only.
Statements marked *inferred* were not measured.

## Result

Speedup of the final stack over the baseline ± half of the 95% CI, averaged over seeds 0 & 1 and
alignments +0, +1, +8 & +32 (16 MiB & 256 MiB: seed 1, hash64):

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB | 256 KiB | 1 MiB | 16 MiB | 256 MiB |
|---|---|---|---|---|---|---|---|---|---|---|---|
| AVX-512 hash64 | 1.577±0.001 | 1.835±0.004 | 1.666±0.003 | 1.479±0.019 | 1.579±0.004 | 1.622±0.001 | 1.710±0.001 | 1.747±0.001 | 1.768±0.001 | 1.19±0.03 | 1.06±0.06 |
| AVX-512 hash128 | 1.341±0.001 | 1.391±0.004 | 1.317±0.003 | 1.370±0.002 | 1.452±0.004 | 1.589±0.001 | 1.697±0.001 | 1.744±0.001 | 1.768±0.001 | – | – |
| AVX2 hash64 | 1.039±0.001 | 1.059±0.004 | 1.107±0.010 | 1.093±0.001 | 1.150±0.007 | 1.183±0.001 | 1.287±0.001 | 1.297±0.001 | 1.304±0.001 | 1.40±0.04 | 1.26±0.04 |
| AVX2 hash128 | 1.042±0.001 | 1.062±0.004 | 1.076±0.002 | 1.085±0.001 | 1.144±0.005 | 1.182±0.001 | 1.285±0.001 | 1.297±0.001 | 1.305±0.001 | – | – |

* Most of it comes from swapping neighboring lanes once per block instead of once per stripe. The sum of the
  swapped inputs is the swapped sum of the inputs. This wasn't on the original list.
* The baseline's AVX-512 backend is slower than its AVX2 backend at every length up to 1 MiB: it takes 1.03–1.44
  times as long. The final one takes 0.78–0.91 times as long.
* Three listed items did nothing as stated, because LLVM already does them (11, 12) or undoes them (13).
* The fastest AVX-512 loops need prefetching. Without it they lose 15% at 256 MiB.
* Keeping the secret in registers (item 6) only helps because the generated secret was just stored. If seed 0 used
  a static secret, it would gain nothing for that seed.

## Corrections to the first version of this report

The first version (commit f2b45c2) had these errors. All numbers here are new measurements, except where
the first round is mentioned.

* 4 of its 5 builds set `codegen-units = 16`, which isn't the same as Cargo's default. It adds 10–20
  instructions per call. The report wrongly said the code was the same as in the published crate. This overstated
  the final AVX-512 speedup for short inputs, for example 1.42x instead of 1.32x for hash128 at
  1 KiB, and made item 5 look much worse. The block loops of the baseline and the final stack were the same.
* The copies of the baseline for the A/A test always had the same address modulo 64, so the test couldn't show
  layout noise, and the CIs covered only 5 layouts.
* Item 4 alone isn't a small win for short inputs. With AVX-512 it is a small loss.

## Method

* `bench_ab/ab.py` links several git revisions of the crate into one binary, with Cargo's default release
  profile. The private backends are entered through a length check, like in the public functions. Without
  that, LLVM adds bounds checks the real crate doesn't have.
* A round times one burst (about 8 µs, or one call for large inputs) of every version, in random order.
  A launch's ratio for a cell is that of the two medians over its rounds.
* **Layouts:** every launch up to 1 MiB uses another binary, in which the linker shuffled all functions and
  constants (`--shuffle-sections` for `.text`, `.rodata` & `.data.rel.ro`): 96 layouts for the items and the final
  stack up to 1 MiB, 24 for 16 MiB & the other tables, 12 for 256 MiB. The stack position rotates as well.
* The reported ratio is the median over launches. The 95% CI is a bootstrap over launches, so over
  layouts, and over rounds within a launch.
* **Busy neighbors:** around each round, the harness times a loop which saturates the scalar ports, relative to a
  chain of multiplies. That ratio is 1.01–1.02 on a quiet core, and up to 3 when something else runs on it.
  The core clock cancels out. Rounds over 1.15 times the usual best were dropped, 7–45% depending on the run.
  This filter never looks at the measured times.
* Inputs are in huge pages, unless noted. Up to 1 MiB they are hot in the L1 or L2 cache. Pinned to one core,
  with nothing else running in this VM.
* Instructions were counted by single-stepping the CPU, which works for AVX-512. For AVX2, callgrind gives the
  same difference (−153 for a 4 KiB hash64).
* Every version passed `cargo test`, the no_std tests and a comparison of its backends to the generic one. The
  final code also passes clippy for all targets of the justfile, and Miri on x86_64, i686, aarch64 and
  aarch64_be.

### Noise floor (A/A, the baseline twice at independent addresses)

| cells | median over layouts, abs(ratio−1): median / 95th percentile / max | one layout: median / 95th / 99th percentile | CI half-width of a version: median / 90th percentile |
|---|---|---|---|
| up to 4 KiB | 0.02% / 0.07% / 0.15% | 0.10% / 0.67% / 4.3% | 0.19% / 0.59% |
| 16 KiB – 1 MiB | 0.02% / 0.09% / 0.13% | 0.19% / 1.6% / 9.1% | 0.15% / 0.28% |
| 16 MiB | about 0.1% on average | 1.6% / 7.9% / 10% | 2.5% / 3.0% |
| 256 MiB | 1–1.5% on average | not computed | 3–9% |

86% of the single cells up to 4 KiB and 98% of those from 16 KiB to 1 MiB reach the target of ±0.5%. Above
1 MiB I couldn't reach it, since the L3 cache and the memory bandwidth are shared with other VMs. At 256 MiB, only
differences over about 6% mean something.

One effect is larger than the noise, but isn't due to the ideas: any change can alter the register allocation of
the code before and after the loops. It can move results up to 1 KiB by a few percent. For example, prefetching
"gains" 4% with AVX-512 at 512 B, where the input is in the L1 cache.

### What limits the baseline

llvm-mca (`-mcpu=sapphirerapids`, *a model*) gives 3.1 cycles per stripe for the AVX-512 loop, and 2.8 for the final
one. At 16 KiB I measured about 4.4 and 3.3 cycles, after correcting for the lower clock below. For AVX2 the
model gives 5.3 and 3.4 cycles, and I measured about 5.5 and 4.6. Hand-written versions of the loops showed:

* AVX-512 is partly bound by latency. A block's critical path is 32 cycles of dependent additions plus 10 for
  the scramble, close to its 48 cycles of port pressure. One dependent addition per stripe instead of two
  helped at once. Removing line-split secret loads didn't.
* Dense zmm multiplications lower the clock by 13–16% (about 3.6 to 3.1 GHz).
* AVX2 is bound by ports, not latency, so there only fewer instructions help.

## AVX-512 against AVX2

Below 1, AVX-512 is faster. Each backend runs in a steady stream of calls. This doesn't include any effect of the lower
clock on the code around the hash.

| AVX-512 time / AVX2 time | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB | 256 KiB | 1 MiB |
|---|---|---|---|---|---|---|---|---|---|
| hash64 baseline | 1.33 | 1.44 | 1.24 | 1.18 | 1.15 | 1.12 | 1.04 | 1.05 | 1.05 |
| hash64 item 6 | 1.46 | 1.54 | 1.31 | 0.96 | 0.88 | 0.81 | 0.73 | 0.73 | 0.73 |
| hash64 item 19 by 4 | 1.10 | 1.10 | 0.99 | 0.93 | 0.85 | 0.82 | 0.80 | 0.80 | 0.80 |
| hash64 item 24 | 1.12 | 1.08 | 0.95 | 0.90 | 0.80 | 0.78 | 0.72 | 0.72 | 0.72 |
| hash64 swap per block | 1.30 | 1.33 | 1.16 | 0.96 | 0.84 | 0.77 | 0.67 | 0.66 | 0.65 |
| hash64 stack step 3 | 0.91 | 0.84 | 0.83 | 0.88 | 0.83 | 0.79 | 0.78 | 0.78 | 0.78 |
| hash64 final | 0.87 | 0.82 | 0.82 | 0.87 | 0.84 | 0.82 | 0.78 | 0.78 | 0.78 |
| hash128 baseline | 1.10 | 1.17 | 1.06 | 1.15 | 1.10 | 1.11 | 1.03 | 1.04 | 1.05 |
| hash128 item 6 | 1.23 | 1.26 | 1.17 | 0.96 | 0.85 | 0.80 | 0.73 | 0.72 | 0.72 |
| hash128 item 19 by 4 | 1.15 | 1.16 | 1.00 | 0.99 | 0.86 | 0.82 | 0.80 | 0.80 | 0.80 |
| hash128 item 24 | 1.20 | 1.12 | 0.93 | 0.94 | 0.82 | 0.78 | 0.72 | 0.71 | 0.71 |
| hash128 swap per block | 1.13 | 1.15 | 1.01 | 0.94 | 0.82 | 0.76 | 0.67 | 0.65 | 0.65 |
| hash128 stack step 3 | 0.88 | 0.89 | 0.87 | 0.91 | 0.85 | 0.80 | 0.78 | 0.77 | 0.78 |
| hash128 final | 0.86 | 0.90 | 0.87 | 0.91 | 0.87 | 0.82 | 0.78 | 0.78 | 0.78 |

## Final stack

One commit per step. Averages over functions, seeds & alignments. The code of AVX2 doesn't change in step 3, nor that
of AVX-512 in step 6. Step 2 makes no difference for AVX-512, as LLVM already unrolls the loop after step 1. It
is there so that this doesn't depend on LLVM's heuristics. cbb3114 is a needed fix for targets without x86 SIMD.

| step | 241 B | 512 B | 1 KiB | 4 KiB | 16 KiB | 256 KiB | 16 MiB | 256 MiB |
|---|---|---|---|---|---|---|---|---|
| AVX-512 1. two sums, one swap per block (de4e795fc) | 0.969±0.002 | 1.071±0.003 | 1.150±0.002 | 1.417±0.001 | 1.623±0.001 | 1.736±0.001 | 1.14±0.02 | – |
| AVX-512 2. unroll (0c3e5ec47) | 0.969±0.002 | 1.071±0.003 | 1.150±0.002 | 1.417±0.002 | 1.623±0.001 | 1.736±0.001 | 1.14±0.02 | 0.85±0.03 |
| AVX-512 3. windows in registers (c6e9f108c) | 1.381±0.004 | 1.581±0.003 | 1.465±0.002 | 1.531±0.002 | 1.656±0.001 | 1.738±0.001 | 1.13±0.02 | 0.85±0.04 |
| AVX-512 4. prefetch (75b3582a3) | 1.383±0.004 | 1.581±0.003 | 1.466±0.002 | 1.487±0.003 | 1.600±0.001 | 1.744±0.001 | 1.19±0.02 | 1.07±0.07 |
| AVX-512 5. align the secret (8f072c823) | 1.454±0.001 | 1.598±0.003 | 1.482±0.002 | 1.515±0.003 | 1.606±0.001 | 1.745±0.001 | 1.18±0.02 | – |
| AVX2 1. two sums, one swap per block (de4e795fc) | 1.020±0.001 | 1.036±0.002 | 1.093±0.003 | 1.094±0.002 | 1.136±0.002 | 1.096±0.002 | 1.05±0.01 | – |
| AVX2 2. unroll (0c3e5ec47) | 1.023±0.002 | 1.044±0.001 | 1.089±0.004 | 1.139±0.002 | 1.182±0.001 | 1.290±0.001 | 1.24±0.02 | 1.13±0.05 |
| AVX2 4. prefetch (75b3582a3) | 1.023±0.002 | 1.044±0.001 | 1.091±0.004 | 1.118±0.006 | 1.141±0.001 | 1.255±0.001 | 1.41±0.04 | 1.25±0.04 |
| AVX2 5. align the secret (8f072c823) | 1.042±0.001 | 1.056±0.002 | 1.086±0.004 | 1.122±0.006 | 1.141±0.001 | 1.252±0.001 | 1.41±0.04 | – |
| AVX2 6. shift for AVX2 (ea6d4a4c6) | 1.041±0.001 | 1.060±0.003 | 1.092±0.005 | 1.147±0.004 | 1.182±0.001 | 1.297±0.001 | 1.40±0.04 | 1.26±0.04 |

Deterministic: AVX-512 11.9 → 7.9 instructions per stripe, 860 → 675 for a 4 KiB hash64, 1816 → 3368 bytes of code; AVX2 19.4 → 16.4 instructions per stripe, 1338 → 1185 for a 4 KiB hash64, 1973 → 2795 bytes of code.

hash64, seed 1, aligned:

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 17.9 | 13.4 | 1.570 [1.568, 1.573] | 1.33–1.58 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 19.1 | 26.8 | 1.912 [1.898, 1.923] | 1.36–1.91 (n=16) |
| avx512 | 1K | 45.9 | 22.3 | 26.4 | 38.8 | 1.737 [1.729, 1.746] | 1.29–1.74 (n=16) |
| avx512 | 2K | 73.4 | 27.9 | 46.5 | 44.0 | 1.569 [1.562, 1.588] | 1.36–1.57 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 77.6 | 52.8 | 1.604 [1.594, 1.620] | 1.44–1.62 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 272.2 | 60.2 | 1.704 [1.702, 1.706] | 1.56–1.70 (n=16) |
| avx512 | 64K | 1846.1 | 35.5 | 1087.1 | 60.3 | 1.697 [1.694, 1.700] | 1.68–1.72 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 4273.9 | 61.3 | 1.717 [1.716, 1.719] | 1.71–1.76 (n=16) |
| avx512 | 1M | 31402.6 | 33.4 | 18139.4 | 57.8 | 1.734 [1.732, 1.738] | 1.73–1.78 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 679245.0 | 24.7 | 1.168 [1.116, 1.215] | 1.17–1.20 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 16720692.4 | 16.1 | 1.064 [0.991, 1.105] | 1.06–1.06 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 20.5 | 11.7 | 1.034 [1.032, 1.034] | 1.03–1.05 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 23.6 | 21.7 | 1.051 [1.048, 1.065] | 1.05–1.07 (n=16) |
| avx2 | 1K | 35.7 | 28.7 | 33.3 | 30.7 | 1.123 [1.069, 1.137] | 1.06–1.13 (n=16) |
| avx2 | 2K | 61.9 | 33.1 | 54.8 | 37.4 | 1.123 [1.121, 1.125] | 1.05–1.12 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 96.4 | 42.5 | 1.155 [1.154, 1.156] | 1.14–1.16 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 332.7 | 49.2 | 1.185 [1.184, 1.187] | 1.18–1.19 (n=16) |
| avx2 | 64K | 1816.2 | 36.1 | 1473.2 | 44.5 | 1.234 [1.233, 1.235] | 1.21–1.36 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 5826.5 | 45.0 | 1.235 [1.234, 1.236] | 1.22–1.38 (n=16) |
| avx2 | 1M | 28575.1 | 36.7 | 23050.2 | 45.5 | 1.239 [1.239, 1.240] | 1.22–1.39 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 678329.5 | 24.7 | 1.372 [1.317, 1.406] | 1.37–1.44 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 16676412.2 | 16.1 | 1.258 [1.213, 1.302] | 1.26–1.26 (n=1) |

hash128, seed 1, aligned:

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 27.1 | 8.9 | 19.8 | 12.2 | 1.358 [1.355, 1.364] | 1.33–1.58 (n=16) |
| avx512 | 512 | 32.0 | 16.0 | 21.9 | 23.4 | 1.470 [1.451, 1.477] | 1.36–1.91 (n=16) |
| avx512 | 1K | 42.6 | 24.0 | 30.6 | 33.5 | 1.395 [1.386, 1.403] | 1.29–1.74 (n=16) |
| avx512 | 2K | 70.0 | 29.3 | 51.4 | 39.8 | 1.357 [1.348, 1.366] | 1.36–1.57 (n=16) |
| avx512 | 4K | 121.3 | 33.8 | 82.5 | 49.7 | 1.473 [1.461, 1.485] | 1.44–1.62 (n=16) |
| avx512 | 16K | 461.6 | 35.5 | 277.2 | 59.1 | 1.663 [1.659, 1.666] | 1.56–1.70 (n=16) |
| avx512 | 64K | 1791.7 | 36.6 | 1061.6 | 61.7 | 1.682 [1.679, 1.684] | 1.68–1.72 (n=16) |
| avx512 | 256K | 7336.8 | 35.7 | 4274.3 | 61.3 | 1.715 [1.713, 1.717] | 1.71–1.76 (n=16) |
| avx512 | 1M | 31394.4 | 33.4 | 18144.7 | 57.8 | 1.733 [1.731, 1.734] | 1.73–1.78 (n=16) |
| avx2 | 241 | 24.3 | 9.9 | 23.3 | 10.3 | 1.042 [1.039, 1.044] | 1.03–1.05 (n=16) |
| avx2 | 512 | 27.7 | 18.5 | 26.0 | 19.7 | 1.056 [1.052, 1.067] | 1.05–1.07 (n=16) |
| avx2 | 1K | 38.2 | 26.8 | 36.2 | 28.3 | 1.055 [1.054, 1.057] | 1.06–1.13 (n=16) |
| avx2 | 2K | 64.7 | 31.6 | 58.0 | 35.3 | 1.119 [1.116, 1.120] | 1.05–1.12 (n=16) |
| avx2 | 4K | 114.2 | 35.9 | 99.4 | 41.2 | 1.148 [1.146, 1.150] | 1.14–1.16 (n=16) |
| avx2 | 16K | 396.2 | 41.4 | 334.4 | 49.0 | 1.183 [1.182, 1.185] | 1.18–1.19 (n=16) |
| avx2 | 64K | 1803.0 | 36.3 | 1478.9 | 44.3 | 1.231 [1.230, 1.232] | 1.21–1.36 (n=16) |
| avx2 | 256K | 7202.3 | 36.4 | 5829.9 | 45.0 | 1.235 [1.234, 1.236] | 1.22–1.38 (n=16) |
| avx2 | 1M | 28573.5 | 36.7 | 22531.1 | 46.5 | 1.239 [1.239, 1.240] | 1.22–1.39 (n=16) |

### Other conditions

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB |
|---|---|---|---|---|---|---|
| latency mode, AVX-512 | 1.045±0.006 | 1.068±0.002 | 1.107±0.001 | 1.185±0.002 | 1.378±0.001 | 1.538±0.004 |
| latency mode, AVX2 | 1.008±0.003 | 1.032±0.004 | 1.072±0.011 | 1.082±0.009 | 1.108±0.005 | 1.181±0.001 |

In latency mode, each call depends on the result of the previous one.

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB | 1 MiB |
|---|---|---|---|---|---|---|---|---|
| public API, hash64 | 1.624±0.010 | 1.862±0.034 | 1.756±0.056 | 1.617±0.041 | 1.595±0.021 | 1.632±0.018 | 1.702±0.021 | 1.753±0.002 |
| public API, hash128 | 1.338±0.005 | 1.504±0.012 | 1.446±0.024 | 1.371±0.038 | 1.486±0.018 | 1.591±0.020 | 1.696±0.009 | 1.754±0.002 |

|  | 64 KiB | 1 MiB | 16 MiB |
|---|---|---|---|
| 4 KiB pages, AVX-512 | 1.678±0.015 | 1.754±0.002 | 1.214±0.017 |
| 4 KiB pages, AVX2 | 1.333±0.017 | 1.314±0.003 | 1.471±0.049 |

|  | 1 KiB | 4 KiB | 16 KiB | 64 KiB |
|---|---|---|---|---|
| cold random blocks, AVX-512 | 1.162±0.025 | 1.097±0.018 | 1.403±0.031 | 1.447±0.034 |
| cold random blocks, AVX2 | 1.131±0.024 | 1.120±0.016 | 1.563±0.033 | 1.652±0.029 |

The generic backend is within 0.991–1.006x. Only the alignment of its secret changed.

### Rust 1.97

The crate pins 1.89. With 1.97, both compiled by it, the final stack over the baseline (24 layouts):

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 256 KiB | 1 MiB |
|---|---|---|---|---|---|---|---|---|
| AVX-512 | 1.438±0.006 | 1.596±0.013 | 1.530±0.014 | 1.471±0.016 | 1.526±0.006 | 1.578±0.007 | 1.727±0.004 | 1.743±0.006 |
| AVX2 | 0.987±0.002 | 1.011±0.004 | 1.069±0.007 | 1.065±0.003 | 1.130±0.007 | 1.178±0.001 | 1.308±0.001 | 1.315±0.003 |

So the gains hold, except for AVX2 at 241 B, which becomes 1.3% slower.

### Seed 0 with a static secret

Session 1/4 keeps a change that uses a static secret for seed 0, instead of generating one on the stack. I measured my
own version of that. These are for seed 0 only, over the unmodified baseline, which does generate it:

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB |
|---|---|---|---|---|---|---|---|
| AVX-512: static secret only | 1.769±0.006 | 1.728±0.019 | 1.538±0.022 | 1.374±0.027 | 1.226±0.003 | 1.053±0.002 | 1.007±0.002 |
| + item 5, table | 1.768±0.005 | 1.712±0.015 | 1.515±0.006 | 1.428±0.005 | 1.237±0.004 | 1.054±0.001 | 1.011±0.001 |
| + item 19 by 16 | 1.769±0.006 | 1.730±0.013 | 1.538±0.016 | 1.454±0.021 | 1.446±0.008 | 1.432±0.003 | 1.426±0.004 |
| + item 6 (and unrolled by 16) | 1.733±0.005 | 1.706±0.013 | 1.505±0.022 | 1.358±0.008 | 1.388±0.004 | 1.414±0.003 | 1.422±0.004 |
| + swap per block | 1.840±0.005 | 1.846±0.019 | 1.686±0.027 | 1.628±0.042 | 1.665±0.011 | 1.718±0.005 | 1.712±0.003 |
| final stack, no static secret | 1.462±0.003 | 1.621±0.026 | 1.569±0.038 | 1.485±0.025 | 1.543±0.007 | 1.592±0.009 | 1.690±0.009 |
| final stack + static secret | 1.749±0.007 | 1.820±0.020 | 1.661±0.025 | 1.528±0.009 | 1.554±0.007 | 1.623±0.006 | 1.690±0.009 |
| the same without registers | 1.889±0.006 | 1.859±0.017 | 1.657±0.038 | 1.528±0.052 | 1.570±0.017 | 1.618±0.012 | 1.684±0.009 |

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB |
|---|---|---|---|---|---|---|---|
| AVX2: static secret only | 1.546±0.004 | 1.313±0.006 | 1.208±0.002 | 1.145±0.002 | 1.078±0.002 | 1.021±0.001 | 1.004±0.002 |
| + item 5, table | 1.652±0.004 | 1.383±0.007 | 1.228±0.004 | 1.156±0.004 | 1.091±0.003 | 1.027±0.001 | 1.045±0.002 |
| + item 19 by 16 | 1.481±0.004 | 1.266±0.010 | 1.175±0.005 | 1.055±0.012 | 1.041±0.003 | 1.031±0.001 | 1.127±0.003 |
| + swap per block | 1.677±0.005 | 1.441±0.009 | 1.362±0.007 | 1.271±0.009 | 1.211±0.006 | 1.155±0.009 | 1.089±0.003 |
| final stack, no static secret | 1.040±0.003 | 1.060±0.006 | 1.115±0.011 | 1.114±0.008 | 1.146±0.002 | 1.181±0.001 | 1.296±0.002 |
| final stack + static secret | 1.676±0.004 | 1.436±0.019 | 1.350±0.010 | 1.291±0.019 | 1.245±0.006 | 1.208±0.001 | 1.300±0.002 |

* Aligning the static secret to 64 instead of 8 bytes changes nothing.
* Registers (item 6) don't help once the secret is static. They cost 1–7% up to 16 KiB alone, and 7% at 241 B in the
  final stack. So their gain is from not reading back a secret that was just stored. That supports the explanation by
  failed store forwarding, which is otherwise *inferred*, as this VM has no hardware counters.
* The static secret is worth adding to the final stack: +20% at 241 B, +12% at 512 B and +6% at 1 KiB for AVX-512,
  and +61%, +35% and +21% for AVX2. The registers are still needed for all other seeds.

## Items

Tables show hash64, seed 1, aligned input. The last column is the range over all combinations of
function, seed & alignment for that length. All cells are in `results/items_and_final.csv`. Everything is relative to the
unmodified baseline, which generates the secret for every seed.

### Item 4. Align the secret to 64 bytes

**Neutral in steady state. Alone a small loss for short AVX-512 inputs, but a small win in the final stack, where it is kept.** Commit 6330484b7.

The baseline's secret sits at a multiple of 8 by the luck of the stack layout. For the block loop, every multiple of 8 is
equally good: 14 of 16 zmm loads and 12 of 32 ymm loads split a line at any of them. In the first round, forced offsets of
1, 8 and 32 bytes changed 16 KiB by at most 0.5%. The worst case was AVX2 at 256 KiB with an odd offset, −2.2%. In the
stack, alignment gives AVX-512 5% at 241 B and 1–2% up to 4 KiB, since storing the three registers of the secret and
loading them back no longer splits lines. In the asm, only stack offsets change.

Deterministic: AVX-512 11.9 → 11.9 instructions per stripe, 860 → 865 for a 4 KiB hash64, 1816 → 1844 bytes of code; AVX2 19.4 → 19.4 instructions per stripe, 1338 → 1343 for a 4 KiB hash64, 1973 → 2083 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 29.4 | 8.2 | 0.958 [0.957, 0.960] | 0.96–0.97 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 36.3 | 14.1 | 1.004 [1.001, 1.005] | 0.98–1.01 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 123.7 | 33.1 | 1.001 [1.000, 1.003] | 1.00–1.00 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 464.2 | 35.3 | 1.001 [0.999, 1.002] | 1.00–1.00 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 7368.4 | 35.6 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 784887.7 | 21.4 | 0.998 [0.979, 1.027] | 1.00–1.00 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 17272628.6 | 15.5 | 1.030 [0.949, 1.105] | 1.03–1.03 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 21.3 | 11.3 | 0.997 [0.996, 0.998] | 1.00–1.01 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 25.0 | 20.5 | 0.994 [0.993, 1.008] | 0.99–1.01 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 110.7 | 37.0 | 1.008 [1.007, 1.008] | 1.00–1.01 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 393.0 | 41.7 | 1.001 [1.001, 1.002] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 7197.2 | 36.4 | 1.000 [0.999, 1.000] | 1.00–1.01 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 946958.4 | 17.7 | 0.998 [0.982, 1.029] | 1.00–1.00 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 21613753.3 | 12.4 | 0.988 [0.947, 1.016] | 0.99–0.99 (n=1) |

### Item 5. Table of all 16 windows

**Loss for seeds other than 0 below 64 KiB. For seed 0, better done with a static secret.** Commit a140928b2.

The table is static for seed 0 and built per call otherwise. By seed, averaged over functions & alignments:

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB | 256 KiB | 1 MiB |
|---|---|---|---|---|---|---|---|---|---|
| AVX-512, seed 1 | 0.856±0.001 | 0.927±0.002 | 0.946±0.001 | 0.967±0.001 | 0.979±0.001 | 0.991±0.001 | 1.006±0.001 | 1.011±0.001 | 1.013±0.001 |
| AVX-512, seed 0 | 1.044±0.001 | 1.287±0.002 | 1.338±0.003 | 1.340±0.001 | 1.200±0.001 | 1.045±0.001 | 1.014±0.001 | 1.013±0.001 | 1.014±0.001 |
| AVX2, seed 1 | 0.864±0.004 | 0.783±0.005 | 0.865±0.008 | 0.914±0.001 | 0.954±0.001 | 0.993±0.001 | 1.036±0.001 | 1.043±0.001 | 1.045±0.001 |
| AVX2, seed 0 | 1.118±0.001 | 1.225±0.003 | 1.203±0.004 | 1.133±0.001 | 1.076±0.001 | 1.025±0.001 | 1.043±0.001 | 1.044±0.001 | 1.045±0.001 |

So for other seeds it breaks even near 64 KiB with AVX-512, and between 16 and 64 KiB with AVX2. The gain for seed 0 is
mostly that of any static secret, see above. Compared to that, the table itself gives AVX-512 −2 to +4%, and AVX2 1–7%.
On top of the final stack, the AVX2 table loses up to 64 KiB for seed 1, and gains 0.6% at 1 MiB
(`results/avx2_table_on_final.csv`).

Deterministic: AVX-512 11.9 → 10.8 instructions per stripe, 860 → 827 for a 4 KiB hash64, 1816 → 2462 bytes of code; AVX2 19.4 → 18.3 instructions per stripe, 1338 → 1337 for a 4 KiB hash64, 1973 → 3332 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 32.5 | 7.4 | 0.867 [0.867, 0.869] | 0.84–1.05 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 38.7 | 13.2 | 0.942 [0.940, 0.944] | 0.91–1.34 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 125.8 | 32.6 | 0.980 [0.979, 0.981] | 0.97–1.25 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 467.5 | 35.0 | 0.992 [0.991, 0.993] | 0.99–1.06 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 7406.7 | 35.4 | 0.991 [0.990, 0.993] | 0.99–1.02 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 839122.1 | 20.0 | 0.962 [0.942, 0.998] | 0.96–0.97 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 17684528.2 | 15.2 | 1.006 [0.961, 1.077] | 1.01–1.01 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 23.8 | 10.1 | 0.890 [0.889, 0.891] | 0.82–1.14 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 31.7 | 16.2 | 0.790 [0.788, 0.795] | 0.77–1.30 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 116.1 | 35.3 | 0.956 [0.955, 0.956] | 0.95–1.09 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 395.5 | 41.4 | 0.993 [0.992, 0.993] | 0.99–1.03 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 7096.7 | 36.9 | 1.011 [1.010, 1.012] | 1.01–1.08 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 945924.0 | 17.7 | 1.001 [0.980, 1.021] | 1.00–1.00 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 20531590.8 | 13.1 | 1.024 [0.985, 1.056] | 1.02–1.02 (n=1) |

### Item 6. Windows in AVX-512 registers

**Win for all seeds with a generated secret, above all up to 4 KiB.** Commit 73a4c5048.

Written as a loop over an array, LLVM spills the windows and loads them from the stack, so the stripes must be expanded by
hand. The isolated version is therefore also unrolled, and its control is item 19 by 16. Against that control it gains 7%
at 2 KiB, 3.5% at 4 KiB, 1% at 16 KiB and nothing from 64 KiB. It doesn't use the registers up to 1 KiB, and loses 7–10%
there. In the stack, where the last partial block uses them too, step 3 against step 2 gains 43% at 241 B, 48% at 512 B, 27% at
1 KiB, 8% at 4 KiB and 2% at 16 KiB. No length threshold is needed. The setup is 14 `valignq`.

Deterministic: AVX-512 11.9 → 7.6 instructions per stripe, 860 → 699 for a 4 KiB hash64, 1816 → 2672 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 31.2 | 7.7 | 0.912 [0.902, 0.913] | 0.89–0.91 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 38.7 | 13.2 | 0.937 [0.928, 0.938] | 0.92–0.94 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 92.7 | 44.2 | 1.326 [1.324, 1.330] | 1.29–1.33 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 331.8 | 49.4 | 1.399 [1.397, 1.402] | 1.38–1.40 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 5199.1 | 50.4 | 1.414 [1.409, 1.424] | 1.41–1.45 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 741766.9 | 22.6 | 1.074 [1.038, 1.100] | 1.07–1.13 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 18275767.5 | 14.7 | 0.974 [0.875, 1.032] | 0.97–0.97 (n=1) |

### Item 9. Constant block shape

**Already done by LLVM.** Commit e0e5ed6bb.

The baseline's loops have no bounds checks or panic branches, and the trip count is already the constant 16. The inner
loops are the same afterwards, and LLVM still doesn't unroll. The differences are within 1%. The final stack uses the
constant shape, since unrolling by hand needs it.

Deterministic: AVX-512 11.9 → 11.8 instructions per stripe, 860 → 855 for a 4 KiB hash64, 1816 → 1819 bytes of code; AVX2 19.4 → 19.4 instructions per stripe, 1338 → 1336 for a 4 KiB hash64, 1973 → 1960 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.3 | 8.5 | 0.999 [0.999, 1.000] | 1.00–1.01 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 36.0 | 14.2 | 1.000 [0.999, 1.001] | 1.00–1.01 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 123.0 | 33.3 | 1.012 [1.012, 1.014] | 1.00–1.01 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 461.6 | 35.5 | 1.007 [1.005, 1.007] | 1.01–1.01 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 7397.7 | 35.4 | 1.000 [0.994, 1.004] | 1.00–1.01 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 784945.0 | 21.4 | 0.988 [0.971, 1.030] | 0.99–1.01 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 17291028.9 | 15.5 | 1.029 [0.982, 1.102] | 1.03–1.03 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 21.3 | 11.3 | 0.994 [0.993, 0.996] | 0.99–1.01 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 24.9 | 20.6 | 0.995 [0.994, 0.996] | 0.99–1.01 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 111.1 | 36.9 | 1.003 [1.003, 1.004] | 1.00–1.00 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 391.3 | 41.9 | 1.003 [1.003, 1.004] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 7191.0 | 36.5 | 1.001 [1.001, 1.002] | 1.00–1.00 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 951660.5 | 17.6 | 1.004 [0.980, 1.025] | 1.00–1.00 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 21488261.8 | 12.5 | 0.989 [0.944, 1.020] | 0.99–0.99 (n=1) |

### Item 10. Prefetch

**Win outside the L1 cache, and necessary for the fastest AVX-512 loops.** Commit fe2d16b08.

The table is for a fixed distance of 1024 bytes with the T0 hint. From the sweep of the first round
(`results/first_round/prefetch_sweep.csv`, 5 builds, CIs of ±3–10% at 16 MiB): distances of 256–2048 are the same in L2.
Beyond, longer is better: AVX2 at 16 MiB 1.10x with 256, 1.21x with 512, 1.30x with 1024 and 1.34x with 2048. The T1 hint
loses 2.5% (AVX2) to 10% (AVX-512) in L2. NTA is 4–5 times slower at 16 MiB. The final stack prefetches the block
3 blocks ahead, only if there is one, as a fixed distance wastes bandwidth past the end of short cold inputs. In the
stack it costs about 2–3.5% for hot inputs of 2–16 KiB, and AVX2 also 3% up to 1 MiB (before step 6). This is the only item which needs new
unsafe code, one call to `_mm_prefetch`. There is no safe alternative to measure.

Deterministic: AVX-512 11.9 → 12.8 instructions per stripe, 860 → 922 for a 4 KiB hash64, 1816 → 1896 bytes of code; AVX2 19.4 → 21.4 instructions per stripe, 1338 → 1438 for a 4 KiB hash64, 1973 → 2030 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.1 | 8.6 | 0.984 [0.976, 0.985] | 0.98–0.99 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 34.4 | 14.9 | 1.035 [1.035, 1.037] | 1.04–1.04 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 121.9 | 33.6 | 1.021 [1.020, 1.022] | 1.01–1.02 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 459.7 | 35.6 | 1.009 [1.008, 1.010] | 1.01–1.01 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 7438.5 | 35.2 | 1.001 [0.999, 1.003] | 1.00–1.04 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 700323.8 | 24.0 | 1.132 [1.095, 1.164] | 1.13–1.17 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 16965717.6 | 15.8 | 1.049 [0.999, 1.120] | 1.05–1.05 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 21.2 | 11.3 | 0.997 [0.993, 0.997] | 0.99–1.00 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 24.7 | 20.7 | 1.003 [1.002, 1.006] | 1.00–1.01 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 111.1 | 36.9 | 1.002 [1.002, 1.003] | 1.00–1.00 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 402.7 | 40.7 | 1.001 [0.999, 1.002] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 6889.6 | 38.0 | 1.045 [1.044, 1.045] | 1.03–1.19 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 704240.8 | 23.8 | 1.314 [1.269, 1.370] | 1.31–1.37 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 17905633.1 | 15.0 | 1.166 [1.111, 1.218] | 1.17–1.17 (n=1) |

### Item 11. Accumulators by value

**Already done by LLVM.** Commit 3a3dce455.

The accumulators already stay in registers across both loops of the baseline. The loops have the same instructions
afterwards.

Deterministic: AVX-512 11.9 → 11.9 instructions per stripe, 860 → 860 for a 4 KiB hash64, 1816 → 1823 bytes of code; AVX2 19.4 → 19.4 instructions per stripe, 1338 → 1341 for a 4 KiB hash64, 1973 → 1989 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.2 | 8.5 | 1.000 [0.999, 1.000] | 1.00–1.01 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 36.0 | 14.2 | 1.000 [0.999, 1.001] | 1.00–1.01 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 124.6 | 32.9 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 464.3 | 35.3 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 7362.7 | 35.6 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 800524.8 | 21.0 | 0.998 [0.971, 1.024] | 1.00–1.00 (n=2) |
| avx2 | 241 | 21.2 | 11.4 | 21.0 | 11.5 | 1.004 [1.003, 1.011] | 0.99–1.01 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 24.6 | 20.8 | 1.012 [1.010, 1.013] | 1.01–1.01 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 110.6 | 37.0 | 1.007 [1.007, 1.007] | 1.00–1.01 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 392.9 | 41.7 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 7196.6 | 36.4 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 951374.4 | 17.6 | 1.002 [0.980, 1.026] | 1.00–1.00 (n=2) |

### Item 12. Inlining

**Already done by LLVM.** Commit f9510b101.

The machine code is identical, and there are no calls to these functions at `opt-level` 2 or 3. At `s` only the generic
functions are called, and `#[inline]` does inline those. At `z` the SIMD ones are called too, and `#[inline]` doesn't change
that. `#[inline(always)]` wasn't needed, so I didn't try it.

### Item 13. Shorter dependency chain

**As stated: no change, LLVM undoes it** (commit 0295f7fdf, identical machine code). **With two separate sums: a win for AVX-512 up to 1 MiB, nearly neutral for AVX2** (commit 9129f3041).

LLVM reassociates `acc + (shuffled + product)` back into the old order. With one sum for the products and one for the
swapped inputs, both from zero for each block, each adds once per stripe.

Deterministic: AVX-512 11.9 → 11.0 instructions per stripe, 860 → 806 for a 4 KiB hash64, 1816 → 1883 bytes of code; AVX2 19.4 → 18.8 instructions per stripe, 1338 → 1290 for a 4 KiB hash64, 1973 → 2185 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.5 | 8.5 | 0.988 [0.987, 0.989] | 0.99–1.01 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 33.9 | 15.1 | 1.064 [1.063, 1.065] | 1.06–1.06 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 100.4 | 40.8 | 1.243 [1.240, 1.245] | 1.15–1.24 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 356.6 | 45.9 | 1.317 [1.312, 1.321] | 1.13–1.32 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 6021.8 | 43.5 | 1.270 [1.220, 1.304] | 1.08–1.27 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 822930.0 | 20.4 | 0.981 [0.955, 1.007] | 0.98–0.98 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 19093944.7 | 14.1 | 0.932 [0.855, 1.029] | 0.93–0.93 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 20.9 | 11.5 | 1.010 [1.009, 1.012] | 1.01–1.03 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 24.1 | 21.2 | 1.033 [1.029, 1.038] | 1.02–1.03 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 109.7 | 37.4 | 1.012 [1.011, 1.013] | 1.00–1.01 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 390.9 | 41.9 | 1.007 [1.006, 1.009] | 1.00–1.01 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 7027.1 | 37.3 | 1.023 [1.023, 1.024] | 0.99–1.02 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 952475.9 | 17.6 | 1.000 [0.973, 1.020] | 1.00–1.00 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 19914292.3 | 13.5 | 1.051 [1.018, 1.079] | 1.05–1.05 (n=1) |

### Extra. Swap lanes once per block

**The largest win.** Commit 47a3d8040.

Sum the inputs as they are, and swap neighboring lanes once in that sum at the end of the block. That removes one of six
vector operations per register and stripe, and leaves one dependent addition per stripe. LLVM then unrolls the
AVX-512 loop fully by itself. Session 3/4 found the same idea, with smaller gains (1.19x with AVX-512 at 16 KiB), and a
loss of 5–17% when the last partial block uses it too. I use it there as well. At 241 & 512 B, this version is at 1.01x &
1.09x with AVX-512, and 1.02x & 1.04x with AVX2, so I can't confirm that loss. I didn't compare the two implementations.

Deterministic: AVX-512 11.9 → 6.7 instructions per stripe, 860 → 577 for a 4 KiB hash64, 1816 → 3047 bytes of code; AVX2 19.4 → 16.7 instructions per stripe, 1338 → 1156 for a 4 KiB hash64, 1973 → 2095 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 27.4 | 8.8 | 1.028 [1.026, 1.030] | 0.98–1.03 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 32.0 | 16.0 | 1.127 [1.126, 1.128] | 1.05–1.13 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 80.0 | 51.2 | 1.539 [1.538, 1.541] | 1.46–1.54 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 278.0 | 58.9 | 1.668 [1.663, 1.669] | 1.64–1.67 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 4281.2 | 61.2 | 1.717 [1.715, 1.718] | 1.72–1.75 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 729565.5 | 23.0 | 1.108 [1.072, 1.138] | 1.11–1.16 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 20903918.3 | 12.8 | 0.851 [0.792, 0.906] | 0.85–0.85 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 21.0 | 11.5 | 1.007 [1.006, 1.009] | 1.01–1.02 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 24.0 | 21.3 | 1.034 [1.032, 1.044] | 1.03–1.04 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 100.5 | 40.8 | 1.102 [1.101, 1.103] | 1.08–1.10 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 353.1 | 46.4 | 1.140 [1.130, 1.143] | 1.13–1.15 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 6476.7 | 40.5 | 1.107 [1.105, 1.109] | 1.05–1.16 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 899686.2 | 18.6 | 1.048 [1.034, 1.071] | 1.05–1.06 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 19556027.8 | 13.7 | 1.069 [1.026, 1.098] | 1.07–1.07 (n=1) |

### Item 14. Shift instead of shuffle

**AVX2: neutral alone, +1.5–3.6% in the final stack from 2 KiB, kept. AVX-512: a loss of 1–3%.** Commit a4a20c1b3.

LLVM keeps what the source says: `vpsrlq $32` instead of `vpshufd $245`.

Deterministic: AVX-512 11.9 → 11.9 instructions per stripe, 860 → 860 for a 4 KiB hash64, 1816 → 1816 bytes of code; AVX2 19.4 → 19.4 instructions per stripe, 1338 → 1338 for a 4 KiB hash64, 1973 → 2001 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.3 | 8.5 | 0.996 [0.995, 0.998] | 0.98–1.00 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 36.1 | 14.2 | 0.998 [0.998, 0.999] | 0.98–1.00 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 125.7 | 32.6 | 0.993 [0.992, 0.994] | 0.98–0.99 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 475.8 | 34.4 | 0.976 [0.974, 0.976] | 0.98–0.98 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 7551.0 | 34.7 | 0.974 [0.972, 0.974] | 0.96–0.97 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 802665.4 | 20.9 | 0.995 [0.973, 1.018] | 0.99–1.00 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 17334811.7 | 15.5 | 1.027 [0.967, 1.101] | 1.03–1.03 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 21.2 | 11.4 | 1.001 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 25.0 | 20.4 | 0.995 [0.994, 0.996] | 0.99–1.00 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 110.0 | 37.2 | 1.013 [1.012, 1.013] | 1.01–1.01 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 386.0 | 42.4 | 1.021 [1.020, 1.022] | 1.02–1.02 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 7103.4 | 36.9 | 1.013 [1.013, 1.014] | 0.98–1.02 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 950786.3 | 17.6 | 1.001 [0.986, 1.030] | 1.00–1.00 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 21085727.7 | 12.7 | 0.999 [0.953, 1.031] | 1.00–1.00 (n=1) |

### Item 19. Unroll

**A win for AVX-512, from 512 B by 2 or 4 and from 2 KiB by 16. Small for AVX2 from 2 KiB by 2 or 4, and a loss for short inputs by 4 or 16.** Commits f5b2f7adf, 3c0d9eaa7, 99f40d95a.

For AVX-512, all three lead to the same code for full blocks, as LLVM then unrolls the rest. The gain is mostly item 13:
across a longer stretch of code, LLVM reassociates the additions into short chains. AVX2 loses 7–10% up to 512 B with 4 or 16, and
14–17% at 256 MiB with 2 or 4. The final stack unrolls AVX2 by 8. By 16 together with prefetching, LLVM ran out of
registers and spilled, which made it slower than the baseline in a preliminary run (0.79–0.86x from 2 KiB to 256 KiB).

By 2: Deterministic: AVX-512 11.9 → 7.6 instructions per stripe, 860 → 615 for a 4 KiB hash64, 1816 → 4822 bytes of code; AVX2 19.4 → 17.4 instructions per stripe, 1338 → 1211 for a 4 KiB hash64, 1973 → 2561 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.9 | 8.4 | 0.978 [0.977, 0.978] | 0.93–0.98 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 33.0 | 15.5 | 1.094 [1.093, 1.096] | 1.00–1.09 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 90.3 | 45.4 | 1.364 [1.362, 1.367] | 1.33–1.36 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 328.8 | 49.8 | 1.413 [1.411, 1.415] | 1.39–1.41 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 5198.4 | 50.4 | 1.418 [1.413, 1.425] | 1.41–1.45 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 745763.2 | 22.5 | 1.072 [1.044, 1.122] | 1.07–1.14 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 18378911.5 | 14.6 | 0.968 [0.925, 1.026] | 0.97–0.97 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 21.0 | 11.5 | 1.003 [1.002, 1.005] | 1.00–1.02 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 24.6 | 20.8 | 1.013 [1.010, 1.017] | 1.01–1.02 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 109.9 | 37.3 | 1.015 [1.014, 1.015] | 1.01–1.01 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 385.6 | 42.5 | 1.020 [1.019, 1.020] | 1.02–1.02 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 6967.2 | 37.6 | 1.032 [1.031, 1.033] | 1.02–1.07 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 935185.1 | 17.9 | 1.028 [1.006, 1.057] | 1.02–1.03 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 24335506.6 | 11.0 | 0.862 [0.813, 0.900] | 0.86–0.86 (n=1) |

By 4: Deterministic: AVX-512 11.9 → 7.6 instructions per stripe, 860 → 610 for a 4 KiB hash64, 1816 → 4768 bytes of code; AVX2 19.4 → 16.4 instructions per stripe, 1338 → 1148 for a 4 KiB hash64, 1973 → 3279 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 28.6 | 8.4 | 0.985 [0.984, 0.986] | 0.93–0.99 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 32.4 | 15.8 | 1.111 [1.110, 1.112] | 1.03–1.11 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 90.5 | 45.3 | 1.359 [1.358, 1.362] | 1.32–1.36 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 328.9 | 49.8 | 1.412 [1.409, 1.416] | 1.39–1.41 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 5194.4 | 50.5 | 1.417 [1.411, 1.424] | 1.41–1.45 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 735929.3 | 22.8 | 1.092 [1.059, 1.119] | 1.09–1.14 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 18410794.8 | 14.6 | 0.967 [0.919, 1.026] | 0.97–0.97 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 25.9 | 9.3 | 0.818 [0.817, 0.819] | 0.82–0.98 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 29.5 | 17.4 | 0.848 [0.846, 0.850] | 0.85–1.03 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 111.7 | 36.7 | 0.996 [0.996, 0.997] | 0.99–1.04 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 384.2 | 42.6 | 1.019 [1.018, 1.019] | 1.02–1.03 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 6827.6 | 38.4 | 1.053 [1.052, 1.054] | 1.04–1.18 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 867192.3 | 19.3 | 1.095 [1.064, 1.114] | 1.08–1.09 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 24667993.0 | 10.9 | 0.833 [0.759, 0.929] | 0.83–0.83 (n=1) |

By 16: Deterministic: AVX-512 11.9 → 7.6 instructions per stripe, 860 → 649 for a 4 KiB hash64, 1816 → 3252 bytes of code; AVX2 19.4 → 16.3 instructions per stripe, 1338 → 1218 for a 4 KiB hash64, 1973 → 4711 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 27.8 | 8.7 | 1.016 [1.014, 1.017] | 0.93–1.02 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 33.7 | 15.2 | 1.067 [1.066, 1.067] | 0.95–1.07 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 97.4 | 42.0 | 1.264 [1.262, 1.270] | 1.25–1.27 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 335.8 | 48.8 | 1.382 [1.381, 1.385] | 1.37–1.39 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 5187.5 | 50.5 | 1.419 [1.412, 1.426] | 1.42–1.45 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 715804.8 | 23.4 | 1.080 [1.040, 1.109] | 1.08–1.13 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 18371187.5 | 14.6 | 0.969 [0.931, 1.026] | 0.97–0.97 (n=1) |
| avx2 | 241 | 21.2 | 11.4 | 25.1 | 9.6 | 0.843 [0.840, 0.844] | 0.84–1.02 (n=16) |
| avx2 | 512 | 24.8 | 20.6 | 29.4 | 17.4 | 0.852 [0.844, 0.858] | 0.85–1.02 (n=16) |
| avx2 | 4K | 111.5 | 36.7 | 113.5 | 36.1 | 0.981 [0.980, 0.982] | 0.98–1.01 (n=16) |
| avx2 | 16K | 396.0 | 41.4 | 396.6 | 41.3 | 1.015 [1.014, 1.016] | 1.01–1.03 (n=16) |
| avx2 | 256K | 7198.5 | 36.4 | 6777.1 | 38.7 | 1.061 [1.059, 1.061] | 1.05–1.22 (n=16) |
| avx2 | 16M | 957727.7 | 17.5 | 750824.3 | 22.3 | 1.260 [1.222, 1.284] | 1.26–1.29 (n=2) |
| avx2 | 256M | 21280498.8 | 12.6 | 20284219.1 | 13.2 | 1.034 [0.984, 1.072] | 1.03–1.03 (n=1) |

### Item 24. `vpmullq` in the scramble

**2–3% alone from 4 KiB to 1 MiB, neutral in the final stack, not kept.** Commit 827acf09a, on top of the final stack 1ce68de43.

Merely enabling AVX-512DQ makes LLVM unroll the loop, so the fair comparison is to a control which only does that (commit
c462127d6):

|  | 241 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB | 256 KiB | 1 MiB |
|---|---|---|---|---|---|---|---|---|---|
| DQ enabled only | 1.046±0.002 | 1.181±0.001 | 1.220±0.001 | 1.261±0.006 | 1.364±0.001 | 1.376±0.001 | 1.399±0.001 | 1.423±0.001 | 1.434±0.001 |
| with `vpmullq` | 1.035±0.001 | 1.183±0.001 | 1.221±0.001 | 1.271±0.007 | 1.393±0.001 | 1.422±0.001 | 1.438±0.001 | 1.462±0.001 | 1.472±0.001 |

On top of the final stack the difference is between −0.6% and +0.3%, so it isn't worth requiring AVX-512DQ. AMD could
differ: `vpmullq` is fast on Zen 4 & 5 (*inferred* from published instruction tables).

Deterministic: AVX-512 11.9 → 7.4 instructions per stripe, 860 → 595 for a 4 KiB hash64, 1816 → 4849 bytes of code.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 241 | 28.2 | 8.5 | 23.8 | 10.1 | 1.166 [1.165, 1.167] | 0.91–1.18 (n=16) |
| avx512 | 512 | 36.0 | 14.2 | 26.8 | 19.1 | 1.345 [1.344, 1.347] | 1.04–1.35 (n=16) |
| avx512 | 4K | 124.7 | 32.9 | 84.3 | 48.6 | 1.464 [1.461, 1.466] | 1.34–1.46 (n=16) |
| avx512 | 16K | 464.5 | 35.3 | 321.5 | 51.0 | 1.445 [1.443, 1.449] | 1.41–1.45 (n=16) |
| avx512 | 256K | 7359.8 | 35.6 | 5133.2 | 51.1 | 1.433 [1.430, 1.438] | 1.43–1.48 (n=16) |
| avx512 | 16M | 800679.5 | 21.0 | 741356.2 | 22.6 | 1.070 [1.046, 1.118] | 1.07–1.14 (n=2) |
| avx512 | 256M | 17798696.3 | 15.1 | 18155484.9 | 14.8 | 0.980 [0.924, 1.021] | 0.98–0.98 (n=1) |

## Not kept, but maybe useful

* **AVX2 windows from the default secret plus the seed**, for inputs without a full block (commit 051959bba). It avoids
  reading back the fresh secret for any seed. On top of the final stack: +4% at 241 B, +6% at 512 B, −4% at 1 KiB. It
  would need a threshold.
* Prefetching only above some length would win back 2–3.5% for hot inputs of 2–16 KiB, at the price of a second
  copy of the loop. I didn't measure that.

## Caveats

* Only one CPU model was measured. *Inferred:* fewer operations per stripe should also help AMD and older Intel, but the
  sizes will differ, and so may the best prefetch distance.
* NEON wasn't measured. Its source is the same except for the secret's alignment, and it passes Miri. The swap per
  block should carry over to it (*inferred*).
* I don't know why the fastest AVX-512 loops lose at 256 MiB without prefetching.
* AVX2 unrolling is sensitive to register pressure, so check for spills after changing that loop.
* 16 MiB and 256 MiB were only measured for hash64 with seed 1.
* The prefetch sweep, the choice of 3 blocks and the forced secret offsets are from the first round, with 5 builds.
* Expect merge conflicts with other work on `hash64_large_impl!`, `hash128_large_impl!` and their helper.
* `patches/` has the versions that aren't commits. Two of them don't pass clippy's pedantic lints.
