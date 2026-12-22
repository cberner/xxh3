# Steady-state throughput of the AVX2 & AVX-512 stripe loops (area 2/4)

Baseline: 9a1ebc7. Final state: branch `claude/xxh3-opt-inner-loop`. Every number was measured on one
machine type, an Intel Xeon with CPUID family 6 model 207 (Raptor Cove class) in a 4 vCPU KVM guest.
Statements marked *inferred* were not measured.

## Result

Speedup of the final stack over the baseline ± half of the 95% CI, averaged over seeds 0 & 1 and
alignments +0, +1, +8 & +32:

| | 256 B | 512 B | 1 KiB | 2 KiB | 4 KiB | 16 KiB | 64 KiB | 256 KiB | 1 MiB | 16 MiB | 256 MiB |
|---|---|---|---|---|---|---|---|---|---|---|---|
| AVX-512 hash64 | 1.631±.005 | 1.870±.013 | 1.747±.026 | 1.594±.020 | 1.606±.005 | 1.609±.002 | 1.712±.002 | 1.746±.001 | 1.767±.002 | 1.22±.03 | 1.03–1.07±.03 |
| AVX-512 hash128 | 1.357±.005 | 1.445±.007 | 1.417±.006 | 1.410±.008 | 1.479±.005 | 1.567±.002 | 1.698±.003 | 1.742±.001 | 1.765±.002 | 1.23±.03 | not measured |
| AVX2 hash64 | 1.035±.001 | 1.063±.002 | 1.086±.005 | 1.091±.003 | 1.143±.001 | 1.182±.001 | 1.299±.008 | 1.304±.005 | 1.319±.008 | 1.41±.04 | 1.34–1.42±.05 |
| AVX2 hash128 | 1.037±.003 | 1.073±.002 | 1.076±.007 | 1.081±.003 | 1.144±.001 | 1.181±.001 | 1.302±.010 | 1.304±.005 | 1.321±.005 | 1.43±.03 | not measured |

* Most of it comes from an idea that wasn't on the list: swap neighboring lanes once per block instead
  of once per stripe. The sum of the swapped inputs is the swapped sum of the inputs.
* Three listed items did nothing as stated, because LLVM already does them (11, 12) or undoes them (13).
* Faster AVX-512 loops need prefetching. Without it they lose 3–18% at 256 MiB.
* `hash64_with_seed` itself, with dispatch, measures 1.66x at 256 B, 1.90x at 512 B, 1.55x at 4 KiB,
  1.65x at 16 KiB and 1.75x at 1 MiB.

## Method

* `bench_ab/ab.py` exports `src/` at several git revisions as separate crates and links them into one
  binary. The private backends are entered through a `__bench` feature. A length check in the entry
  points makes the SIMD backends compile to exactly the instructions of the published crate. A first
  version without it added bounds checks, and was discarded.
* A round times one burst (about 8 µs, or one call for large inputs) of every version, in random order,
  with `rdtsc`. A launch's ratio for a cell is the ratio of the two medians over its rounds.
* The reported ratio is the median over launches. The 95% CI is a two level bootstrap, over launches and
  over rounds within a launch, so it covers launch to launch and build to build variation.
* 5 builds: code moved by 0, 16, 32 and 48 bytes, and `codegen-units=1`. The stack was moved by
  0/16/32/48 bytes between launches, as the secret lives there. Items: 85 launches up to 1 MiB, 10
  above. Final stack: 100 launches up to 1 MiB, 15 at 16 MiB, 20 at 256 MiB. Pinned to one core, with
  nothing else running in this VM.
* The aggregation was changed from the mean to the median over launches after seeing the first final
  grid, in which at least 2 of 15 launches ran next to a busy neighbor (baseline 779 instead of 420 ns). No
  launch was removed. The ns columns are medians on their own, so they don't divide exactly to the
  paired speedup.
* Inputs are in huge pages, unless noted. Up to 1 MiB they are hot in the L1 or L2 cache.
* Instructions were counted by single-stepping the CPU, which works for AVX-512. For AVX2, callgrind
  gives the same difference (−157 for a 4 KiB hash64).
* Every version passed `cargo test`, the no_std tests and a comparison of all its backends to the generic
  one. The final code also passes clippy for all targets of the justfile, and Miri on x86_64, i686,
  aarch64 and aarch64_be.

### Noise floor (A/A, identical code twice in each binary)

| cells | median of abs(ratio−1) | 95th percentile | maximum | median CI half-width |
|---|---|---|---|---|
| up to 16 KiB | 0.01–0.02% | 0.02–0.08% | 0.13% | 0.03–0.06% |
| 64 KiB – 1 MiB | 0.02–0.03% | 0.08–0.12% | 0.21% | 0.11–0.14% |
| 16 MiB | 0.2–0.4% | 0.6–1.2% | 1.3% | 2.0–2.5% |
| 256 MiB | 0.4–1.4% | 1.4–2.6% | 2.7% | 3–4.5% |

The target CI half-width of 0.5% was reached for 80% of the single cells of the item grid up to 1 MiB
(median 0.22%, 94% are within 1%), and for 54% of those of the final stack (median 0.43%). The wide ones
are mostly the final stack at 512 B – 4 KiB, where the speedup really differs between launches, partly
with the position of the baseline's secret on the stack. Averages over cells are much tighter, as in the
table above. Above 1 MiB I couldn't reach the target, since the L3 cache and the memory bandwidth are
shared with other VMs, and calls take milliseconds.

One effect is larger than the noise but isn't due to the ideas. Any change can alter the register
allocation of the merge step. That moved AVX-512 results up to 1 KiB by 2–7% for items 9, 10 & 11, whose
loops are the same as the baseline's there. So for inputs up to 1 KiB, differences below about 7% say
little about an idea.

### What limits the baseline

llvm-mca (*a model*) gives 3.1 cycles per stripe for the AVX-512 loop, and 2.8 for the final one. At
16 KiB I measured about 4.4 and 3.3 cycles, after correcting for the lower clock below. For AVX2 the
model gives 5.3 and 3.4 cycles, and I measured about 5.5 and 4.6. For AVX-512, hand-written versions of
the loop showed:

* It is partly bound by latency. A block's critical path is 32 cycles of dependent additions plus 10 for
  the scramble, close to its 48 cycles of port pressure. Reducing the additions from two to one per stripe
  helped at once, and removing line-split secret loads didn't.
* Dense zmm multiplications lower the clock by 13–16% (about 3.6 to 3.1 GHz). That is why the AVX-512
  baseline was no faster than AVX2.

AVX2 is bound by ports, not latency, so there only fewer instructions help.

## Items

Tables show hash64, seed 1, aligned input. The last column is the range of the speedups of all
combinations of function, seed & alignment for that length. All cells are in `results/items.csv`.

### Item 4. Align the secret to 64 bytes

**Neutral alone in steady state, a small win for short inputs, kept in the final stack.** Commit 6330484b7.

The baseline's secret sits at a multiple of 8 by the luck of the stack layout: 16 byte aligned in the AVX-512 hash64, 8 bytes off that in the other three functions. For the block loop, every multiple of 8 is equally good. As the windows advance by 8 bytes, 14 of 16 zmm loads and 12 of 32 ymm loads split a line at any of them. Only an offset that isn't a multiple of 8 is worse. Forced placements bound the effect: at 16 KiB, an offset of 1, 8 or 32 bytes from a line changes AVX-512 by at most 0.2% and AVX2 by at most 0.5%. The worst case is AVX2 at 256 KiB with an odd offset, −2.2%. On top of the final stack's other changes, alignment is worth +5% at 256 B with AVX-512, and about +1% up to 4 KiB, since storing the three registers of the secret and loading them back no longer splits lines. In the asm, only stack offsets change.

Deterministic: avx512 11.9 → 11.9 instructions per stripe, 869 → 873 for a 4 KiB hash64, code 2011 → 1987 bytes; avx2 19.4 → 19.4 instructions per stripe, 1348 → 1352 for a 4 KiB hash64, code 2173 → 2182 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 36.2 | 14.2 | 1.023 [1.018, 1.028] | 1.02–1.05 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 124.6 | 32.9 | 1.013 [1.011, 1.014] | 1.00–1.01 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 434.0 | 37.8 | 1.001 [1.000, 1.003] | 1.00–1.00 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7541.4 | 34.8 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 709121.5 | 23.7 | 1.003 [0.985, 1.031] | 0.99–1.02 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19104369.0 | 14.1 | 1.000 [0.981, 1.028] | 1.00–1.00 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 25.2 | 20.3 | 1.008 [0.994, 1.010] | 1.00–1.01 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 110.2 | 37.2 | 1.006 [1.005, 1.006] | 1.00–1.01 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 402.3 | 40.7 | 1.001 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7194.8 | 36.4 | 1.000 [0.999, 1.000] | 1.00–1.01 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 944545.6 | 17.8 | 1.006 [0.988, 1.028] | 0.98–1.01 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 22649381.6 | 11.9 | 0.992 [0.944, 1.062] | 0.99–1.03 (n=2) |


### Item 5. Table of all 16 windows

**Loss, except for seed 0.** Commit a140928b2.

The table is static for seed 0 and built per call otherwise. The build costs about 17 ns with AVX-512 and 20 ns with AVX2: each of the 16 copies reads the just stored secret across two stores, which can't be forwarded. By length (`results/window_sources_by_length.csv`), with AVX-512: seed 1 gives 0.63x at 256 B, 0.72x at 1 KiB, 0.87x at 4 KiB and 0.99x at 64 KiB, and it doesn't break even at any larger length either. With AVX2 it breaks even between 32 and 64 KiB. Seed 0 gives 1.23x at 512 B, 1.54x at 1 KiB, 1.23x at 4 KiB and 1.01x at 64 KiB with AVX-512, but with AVX2 0.84x at 256 B and 1.03–1.05x from 1 KiB on. That gain is from not reading back a fresh secret, not from fewer line splits. The final stack gets it for all seeds from registers.

Deterministic: avx512 11.9 → 10.9 instructions per stripe, 869 → 1016 for a 4 KiB hash64, code 2011 → 5144 bytes; avx2 19.4 → 18.6 instructions per stripe, 1348 → 1516 for a 4 KiB hash64, code 2173 → 5339 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 53.2 | 9.6 | 0.698 [0.696, 0.699] | 0.58–1.24 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 142.3 | 28.8 | 0.872 [0.870, 0.874] | 0.81–1.24 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 455.3 | 36.0 | 0.956 [0.954, 0.957] | 0.93–1.05 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7448.1 | 35.2 | 0.989 [0.988, 0.990] | 0.99–1.02 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 726072.4 | 23.1 | 0.968 [0.949, 0.991] | 0.96–1.00 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19753861.7 | 13.6 | 0.975 [0.902, 0.998] | 0.97–0.97 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 45.8 | 11.2 | 0.542 [0.537, 0.543] | 0.52–1.00 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 133.6 | 30.7 | 0.829 [0.829, 0.830] | 0.81–1.04 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 410.9 | 39.9 | 0.952 [0.951, 0.953] | 0.95–1.02 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7042.9 | 37.2 | 1.017 [1.015, 1.022] | 1.02–1.09 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 928217.1 | 18.1 | 1.011 [0.976, 1.025] | 0.99–1.01 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 21097853.7 | 12.7 | 1.050 [0.994, 1.098] | 1.03–1.05 (n=2) |


### Item 6. Windows in AVX-512 registers

**Win, above all for inputs up to 8 KiB.** Commit 73a4c5048.

Written as a loop over an array, LLVM spills the windows and loads them from the stack, so the stripes must be expanded by hand. The isolated version is therefore also unrolled, and its control is item 19 by 16. Against that control it gains 21% at 1025 B, 10% at 2 KiB, 5% at 4 KiB, 3% at 8 KiB and nothing from 64 KiB. This version leaves inputs up to 1 KiB alone. In the stack, where the last partial block uses the registers too, the gain is 1.52x against 1.02x at 256 B, 1.86x against 1.09x at 512 B and 1.55x against 1.27x at 2 KiB (stack steps 3 and 2, seed 1). No length threshold is needed: step 3 was at least as fast as step 2 at every length from 256 B. The setup is 14 `valignq`.

Deterministic: avx512 11.9 → 7.6 instructions per stripe, 869 → 707 for a 4 KiB hash64, code 2011 → 2815 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 37.3 | 13.7 | 0.983 [0.975, 0.990] | 0.98–1.01 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 93.6 | 43.8 | 1.334 [1.331, 1.337] | 1.30–1.33 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 315.3 | 52.0 | 1.401 [1.399, 1.403] | 1.38–1.40 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5258.4 | 49.9 | 1.417 [1.410, 1.433] | 1.42–1.45 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 646492.4 | 26.0 | 1.092 [1.068, 1.120] | 1.08–1.18 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 20543139.1 | 13.1 | 0.932 [0.904, 0.972] | 0.93–0.95 (n=2) |


### Item 9. Constant block shape

**Already done by LLVM.** Commit e0e5ed6bb.

The baseline's loops have no bounds checks or panic branches, and the trip count is already the constant 16. The inner loops are the same afterwards, the outer one is one instruction shorter, and LLVM still doesn't unroll. The 2–5% at 512 B and 1 KiB with AVX-512 is the merge step effect described above. The constant shape is used in the final stack, since unrolling by hand needs it.

Deterministic: avx512 11.9 → 11.8 instructions per stripe, 869 → 864 for a 4 KiB hash64, code 2011 → 1992 bytes; avx2 19.4 → 19.4 instructions per stripe, 1348 → 1345 for a 4 KiB hash64, code 2173 → 2168 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 36.2 | 14.1 | 1.020 [1.019, 1.021] | 1.02–1.03 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 124.4 | 32.9 | 1.013 [1.012, 1.014] | 1.01–1.02 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 432.3 | 37.9 | 1.007 [1.006, 1.008] | 1.01–1.01 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7444.7 | 35.2 | 1.000 [0.997, 1.002] | 1.00–1.01 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 701344.9 | 23.9 | 0.995 [0.980, 1.023] | 0.99–1.01 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19253069.5 | 13.9 | 0.995 [0.965, 1.015] | 0.99–1.00 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 25.1 | 20.4 | 0.998 [0.997, 0.999] | 1.00–1.01 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 110.2 | 37.2 | 1.006 [1.005, 1.006] | 1.00–1.01 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 402.7 | 40.7 | 0.999 [0.999, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7194.4 | 36.4 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 955497.0 | 17.6 | 0.996 [0.972, 1.019] | 0.99–1.01 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 22346324.0 | 12.0 | 1.003 [0.952, 1.047] | 1.00–1.01 (n=2) |


### Item 10. Prefetch

**Win outside the L1 cache, necessary for the faster AVX-512 loops.** Commit fe2d16b08.

The table is for a fixed distance of 1024 bytes with the T0 hint. Sweep on the baseline's loops (`results/prefetch_sweep.csv`): distances of 256–2048 are the same in L2 (AVX2 1.10x, AVX-512 1.03x), longer is better beyond (16 MiB: AVX2 1.10x at 256, 1.21x at 512, 1.30x at 1024, 1.34x at 2048; AVX-512 1.07x, 1.13x, 1.17x, 1.20x). T1 loses 2.5% (AVX2) to 10% (AVX-512) in L2. NTA is 4–5 times slower at 16 MiB. The final stack prefetches the block 3 blocks ahead, only if there is one. A fixed distance runs past the end of the input, which wasted memory bandwidth on short cold blocks. Cost in the stack when the input is in the L1 or L2 cache: 5% at 16 KiB with AVX-512, up to 4% with AVX2 (measured before stack step 6). With cold input in random 4 KiB pages, the final stack gains 1.44x (AVX-512) and 1.60x (AVX2) at 16 KiB. This is the only item which needs new unsafe code, one call to `_mm_prefetch`. There is no safe alternative to measure.

Deterministic: avx512 11.9 → 12.8 instructions per stripe, 869 → 932 for a 4 KiB hash64, code 2011 → 2073 bytes; avx2 19.4 → 21.4 instructions per stripe, 1348 → 1448 for a 4 KiB hash64, code 2173 → 2227 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 35.9 | 14.3 | 1.032 [1.027, 1.033] | 1.03–1.06 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 123.7 | 33.1 | 1.015 [1.015, 1.017] | 1.01–1.02 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 437.5 | 37.4 | 1.005 [1.004, 1.006] | 1.00–1.01 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7385.3 | 35.5 | 1.000 [0.998, 1.002] | 1.00–1.03 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 621368.6 | 27.0 | 1.156 [1.100, 1.205] | 1.15–1.21 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 18976336.9 | 14.1 | 1.016 [0.994, 1.038] | 1.02–1.06 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 25.1 | 20.4 | 0.995 [0.991, 1.000] | 0.99–1.00 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 111.1 | 36.9 | 0.999 [0.998, 0.999] | 0.98–1.00 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 402.5 | 40.7 | 0.999 [0.998, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 6886.6 | 38.1 | 1.045 [1.045, 1.046] | 1.03–1.19 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 703133.3 | 23.9 | 1.344 [1.303, 1.374] | 1.30–1.37 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 18602790.5 | 14.4 | 1.188 [1.122, 1.251] | 1.19–1.32 (n=2) |


### Item 11. Accumulators by value

**Already done by LLVM.** Commit 3a3dce455.

The accumulators already stay in registers across both loops of the baseline. The loops have the same instructions afterwards.

Deterministic: avx512 11.9 → 11.9 instructions per stripe, 869 → 869 for a 4 KiB hash64, code 2011 → 1997 bytes; avx2 19.4 → 19.4 instructions per stripe, 1348 → 1350 for a 4 KiB hash64, code 2173 → 2203 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 36.9 | 13.9 | 1.000 [0.999, 1.000] | 1.00–1.02 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 126.0 | 32.5 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 435.8 | 37.6 | 0.997 [0.997, 1.000] | 1.00–1.00 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7467.3 | 35.1 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 705212.2 | 23.8 | 0.991 [0.970, 1.022] | 0.99–1.01 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19284982.9 | 13.9 | 0.983 [0.967, 1.032] | 0.98–1.01 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 24.8 | 20.6 | 1.013 [1.011, 1.014] | 1.00–1.01 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 110.5 | 37.1 | 1.004 [1.003, 1.004] | 1.00–1.00 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 402.5 | 40.7 | 1.000 [0.998, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7199.1 | 36.4 | 0.999 [0.999, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 944646.8 | 17.8 | 0.997 [0.979, 1.018] | 0.99–1.01 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 22498367.1 | 11.9 | 0.994 [0.953, 1.034] | 0.99–1.02 (n=2) |


### Item 12. Inlining

**Already done by LLVM.** Commit f9510b101.

The machine code is identical, and there are no calls to these functions at `opt-level` 2 or 3. At `s` only the generic functions are called, and `#[inline]` does inline those. At `z` the SIMD ones are called too, and `#[inline]` doesn't change that. `#[inline(always)]` wasn't needed, so I didn't try it.

Deterministic: avx512 11.9 → 11.9 instructions per stripe, 869 → 869 for a 4 KiB hash64, code 2011 → 2011 bytes; avx2 19.4 → 19.4 instructions per stripe, 1348 → 1348 for a 4 KiB hash64, code 2173 → 2173 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 36.9 | 13.9 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 125.9 | 32.5 | 1.000 [0.999, 1.000] | 1.00–1.00 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 435.2 | 37.7 | 0.998 [0.997, 1.000] | 1.00–1.00 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7372.4 | 35.6 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 704274.7 | 23.8 | 1.000 [0.976, 1.029] | 0.98–1.01 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19274624.9 | 13.9 | 1.002 [0.965, 1.025] | 1.00–1.01 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 25.0 | 20.5 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 110.9 | 36.9 | 1.000 [1.000, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 402.1 | 40.7 | 1.001 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7196.1 | 36.4 | 1.000 [1.000, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 948905.3 | 17.7 | 1.001 [0.982, 1.020] | 0.99–1.01 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 22644609.3 | 11.9 | 0.983 [0.939, 1.037] | 0.98–1.02 (n=2) |


### Item 13 as stated. Add the product and the swapped input first

**No change, LLVM undoes it.** Commit 0295f7fdf.

The machine code is identical: LLVM reassociates the additions back into the old order. The idea itself is right, as the next two show.

Deterministic: avx512 11.9 → 11.9 instructions per stripe, 869 → 869 for a 4 KiB hash64, code 2011 → 2011 bytes; avx2 19.4 → 19.4 instructions per stripe, 1348 → 1348 for a 4 KiB hash64, code 2173 → 2173 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 36.9 | 13.9 | 1.000 [0.999, 1.000] | 1.00–1.00 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 125.9 | 32.5 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 436.5 | 37.5 | 0.997 [0.997, 1.000] | 1.00–1.00 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7510.9 | 34.9 | 1.000 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 709109.1 | 23.7 | 0.995 [0.973, 1.023] | 0.99–1.02 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19260732.6 | 13.9 | 0.995 [0.977, 1.023] | 1.00–1.00 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 25.0 | 20.5 | 1.000 [1.000, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 111.0 | 36.9 | 1.000 [1.000, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 402.6 | 40.7 | 1.001 [0.999, 1.001] | 1.00–1.00 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7197.6 | 36.4 | 1.000 [1.000, 1.000] | 1.00–1.00 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 949226.7 | 17.7 | 0.995 [0.980, 1.023] | 0.99–1.00 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 22407426.4 | 12.0 | 0.982 [0.948, 1.046] | 0.98–1.01 (n=2) |


### Item 13, in a form LLVM keeps. Two separate sums

**Win for AVX-512 up to 1 MiB, neutral for AVX2.** Commit 9129f3041.

One sum for the products and one for the swapped inputs, both starting from zero for each block. Each adds once per stripe.

Deterministic: avx512 11.9 → 11.0 instructions per stripe, 869 → 811 for a 4 KiB hash64, code 2011 → 2086 bytes; avx2 19.4 → 18.8 instructions per stripe, 1348 → 1296 for a 4 KiB hash64, code 2173 → 2340 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 34.2 | 15.0 | 1.084 [1.082, 1.085] | 1.07–1.08 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 100.8 | 40.6 | 1.251 [1.245, 1.255] | 1.14–1.25 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 365.1 | 44.9 | 1.216 [1.183, 1.297] | 1.13–1.28 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5906.1 | 44.4 | 1.224 [1.219, 1.289] | 1.08–1.23 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 714611.1 | 23.5 | 0.983 [0.965, 1.013] | 0.97–0.99 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 20851021.4 | 12.9 | 0.910 [0.869, 0.931] | 0.91–0.91 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 24.4 | 21.0 | 1.037 [1.028, 1.039] | 1.02–1.04 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 110.3 | 37.1 | 1.003 [1.002, 1.004] | 0.99–1.00 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 400.1 | 40.9 | 1.001 [1.000, 1.002] | 1.00–1.01 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7042.4 | 37.2 | 1.017 [1.016, 1.019] | 0.99–1.02 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 950039.7 | 17.7 | 0.995 [0.974, 1.019] | 0.99–1.00 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 20848353.4 | 12.9 | 1.071 [1.031, 1.138] | 1.02–1.07 (n=2) |


### Extra. Swap lanes once per block

**The largest win.** Commit 47a3d8040.

Sum the inputs as they are, and swap neighboring lanes once in that sum at the end of the block. That removes one of six vector operations per register and stripe, and leaves one dependent addition per stripe. With this, LLVM unrolls the AVX-512 loop fully by itself. AVX-512 at 256 MiB loses 15% without prefetching. This isolated commit also adds 11% more instructions to the generic backend at 16 KiB. The final stack avoids that by leaving that backend's code alone.

Deterministic: avx512 11.9 → 6.7 instructions per stripe, 869 → 584 for a 4 KiB hash64, code 2011 → 3253 bytes; avx2 19.4 → 16.7 instructions per stripe, 1348 → 1162 for a 4 KiB hash64, code 2173 → 2232 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 32.8 | 15.6 | 1.128 [1.127, 1.129] | 1.10–1.13 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 80.9 | 50.6 | 1.544 [1.535, 1.548] | 1.43–1.54 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 264.2 | 62.0 | 1.664 [1.663, 1.668] | 1.63–1.67 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 4295.5 | 61.0 | 1.714 [1.712, 1.719] | 1.71–1.74 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 643884.2 | 26.1 | 1.107 [1.073, 1.147] | 1.11–1.23 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 23423229.1 | 11.5 | 0.820 [0.801, 0.854] | 0.82–0.87 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 24.3 | 21.1 | 1.033 [1.032, 1.038] | 1.03–1.05 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 101.3 | 40.4 | 1.093 [1.092, 1.094] | 1.04–1.09 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 353.3 | 46.4 | 1.122 [1.096, 1.137] | 1.11–1.14 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 6472.8 | 40.5 | 1.106 [1.105, 1.110] | 1.06–1.15 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 895988.7 | 18.7 | 1.044 [1.021, 1.064] | 1.04–1.06 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 20486823.2 | 13.1 | 1.090 [1.051, 1.150] | 1.05–1.09 (n=2) |


### Item 14. Shift instead of shuffle

**AVX2: neutral alone, a win in the final stack. AVX-512: a small loss.** Commit a4a20c1b3.

LLVM keeps what the source says: `vpsrlq $32` instead of `vpshufd $245`. Alone it costs AVX-512 2–3% from 16 KiB to 1 MiB. In the stack it is neutral for AVX-512, and adds 2–3% at 4–16 KiB and 4–5% at 64 KiB – 1 MiB for AVX2, so the final stack uses it for AVX2 only.

Deterministic: avx512 11.9 → 11.9 instructions per stripe, 869 → 869 for a 4 KiB hash64, code 2011 → 1995 bytes; avx2 19.4 → 19.4 instructions per stripe, 1348 → 1348 for a 4 KiB hash64, code 2173 → 2190 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 37.1 | 13.8 | 0.995 [0.994, 0.996] | 0.99–1.01 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 125.9 | 32.5 | 1.002 [1.001, 1.003] | 0.98–1.00 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 444.8 | 36.8 | 0.977 [0.976, 0.978] | 0.97–0.98 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 7560.5 | 34.7 | 0.973 [0.973, 0.975] | 0.96–0.97 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 709903.0 | 23.6 | 0.993 [0.974, 1.017] | 0.99–1.01 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19369580.5 | 13.9 | 0.990 [0.963, 1.027] | 0.99–1.00 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 24.9 | 20.5 | 1.003 [1.001, 1.003] | 0.99–1.00 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 109.6 | 37.4 | 1.013 [1.012, 1.013] | 1.00–1.01 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 394.2 | 41.6 | 1.020 [1.019, 1.021] | 1.02–1.02 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 7100.9 | 36.9 | 1.013 [1.013, 1.014] | 0.98–1.02 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 943268.6 | 17.8 | 1.001 [0.971, 1.024] | 1.00–1.01 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 22507698.1 | 11.9 | 0.990 [0.950, 1.034] | 0.99–1.00 (n=2) |


### Item 19. Unroll by 2

**Win for AVX-512, small for AVX2.** Commit f5b2f7adf.

For AVX-512, unrolling by 2, 4 or 16 all lead to the same code for full blocks, as LLVM then unrolls the rest. The gain is mostly item 13: across a longer stretch of code, LLVM reassociates the additions into short chains. At 256 MiB, without prefetching, AVX-512 loses 6% and AVX2 14%.

Deterministic: avx512 11.9 → 7.6 instructions per stripe, 869 → 613 for a 4 KiB hash64, code 2011 → 4879 bytes; avx2 19.4 → 17.4 instructions per stripe, 1348 → 1224 for a 4 KiB hash64, code 2173 → 2696 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 31.5 | 16.3 | 1.177 [1.173, 1.178] | 1.12–1.18 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 90.3 | 45.4 | 1.389 [1.385, 1.392] | 1.30–1.39 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 306.6 | 53.4 | 1.420 [1.417, 1.423] | 1.39–1.42 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5231.3 | 50.1 | 1.418 [1.411, 1.436] | 1.42–1.45 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 653230.3 | 25.7 | 1.089 [1.063, 1.132] | 1.09–1.18 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 20672232.9 | 13.0 | 0.917 [0.903, 0.960] | 0.92–0.96 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 24.0 | 21.3 | 1.041 [1.038, 1.042] | 1.03–1.04 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 109.6 | 37.4 | 1.012 [1.011, 1.013] | 1.01–1.01 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 394.6 | 41.5 | 1.020 [1.019, 1.020] | 1.02–1.02 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 6918.0 | 37.9 | 1.038 [1.037, 1.040] | 1.03–1.07 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 920934.3 | 18.2 | 1.018 [0.993, 1.041] | 1.02–1.05 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 26117868.2 | 10.3 | 0.843 [0.805, 0.882] | 0.84–0.87 (n=2) |


### Item 19. Unroll by 4

**Win for AVX-512, 1.02–1.10x for AVX2 from 4 KiB, a loss for AVX2 at 512 B.** Commit 3c0d9eaa7.

See above. At 256 MiB, without prefetching, AVX2 loses 11%.

Deterministic: avx512 11.9 → 7.6 instructions per stripe, 869 → 610 for a 4 KiB hash64, code 2011 → 4839 bytes; avx2 19.4 → 16.4 instructions per stripe, 1348 → 1159 for a 4 KiB hash64, code 2173 → 3510 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 31.7 | 16.1 | 1.170 [1.164, 1.171] | 1.12–1.17 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 90.1 | 45.5 | 1.390 [1.387, 1.392] | 1.31–1.39 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 306.5 | 53.5 | 1.421 [1.418, 1.423] | 1.39–1.42 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5188.9 | 50.5 | 1.422 [1.418, 1.438] | 1.42–1.45 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 642560.3 | 26.1 | 1.095 [1.060, 1.124] | 1.08–1.17 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 20720249.3 | 13.0 | 0.928 [0.904, 0.960] | 0.93–0.95 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 29.0 | 17.7 | 0.868 [0.865, 0.870] | 0.87–1.06 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 111.6 | 36.7 | 0.993 [0.993, 0.994] | 0.99–1.04 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 396.0 | 41.4 | 1.015 [1.013, 1.016] | 1.01–1.03 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 6825.1 | 38.4 | 1.054 [1.054, 1.055] | 1.04–1.18 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 860400.1 | 19.5 | 1.100 [1.073, 1.118] | 1.07–1.11 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 26483053.8 | 10.1 | 0.857 [0.781, 0.969] | 0.86–0.92 (n=2) |


### Item 19. Unroll by 16

**Win for AVX-512, up to 1.27x for AVX2 at 16 MiB, a loss for AVX2 at 512 B.** Commit 99f40d95a.

In the final stack AVX2 is unrolled by 8. By 16 together with prefetching, LLVM ran out of registers and spilled, which made it slower than the baseline (0.79–0.86x from 2 KiB to 256 KiB in a preliminary run).

Deterministic: avx512 11.9 → 7.6 instructions per stripe, 869 → 656 for a 4 KiB hash64, code 2011 → 3373 bytes; avx2 19.4 → 15.8 instructions per stripe, 1348 → 1204 for a 4 KiB hash64, code 2173 → 4843 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 35.7 | 14.3 | 1.033 [1.032, 1.033] | 0.99–1.04 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 98.7 | 41.5 | 1.265 [1.260, 1.269] | 1.25–1.27 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 315.4 | 51.9 | 1.380 [1.379, 1.385] | 1.36–1.38 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5196.5 | 50.4 | 1.427 [1.418, 1.436] | 1.42–1.45 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 660547.8 | 25.4 | 1.090 [1.066, 1.118] | 1.09–1.18 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 20769976.0 | 12.9 | 0.927 [0.908, 0.962] | 0.93–0.96 (n=2) |
| avx2 | 512 | 25.0 | 20.5 | 29.7 | 17.2 | 0.846 [0.843, 0.856] | 0.85–1.03 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 113.3 | 36.2 | 0.978 [0.977, 0.981] | 0.98–1.02 (n=16) |
| avx2 | 16K | 402.3 | 40.7 | 396.6 | 41.3 | 1.013 [1.011, 1.015] | 1.01–1.03 (n=16) |
| avx2 | 256K | 7194.2 | 36.4 | 6781.8 | 38.7 | 1.061 [1.059, 1.062] | 1.04–1.21 (n=16) |
| avx2 | 16M | 940519.0 | 17.8 | 727494.5 | 23.1 | 1.272 [1.219, 1.306] | 1.24–1.29 (n=16) |
| avx2 | 256M | 21955640.4 | 12.2 | 20957981.4 | 12.8 | 1.061 [1.023, 1.115] | 1.06–1.15 (n=2) |


### Item 24, control. Enable AVX-512DQ only

**Not an idea of its own.** Commit c462127d6.

Merely enabling the feature makes LLVM unroll the loop. Item 24 has to be compared to this, not to the baseline.

Deterministic: avx512 11.9 → 7.6 instructions per stripe, 869 → 619 for a 4 KiB hash64, code 2011 → 4973 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 31.7 | 16.1 | 1.170 [1.168, 1.171] | 1.11–1.17 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 91.6 | 44.7 | 1.356 [1.351, 1.368] | 1.29–1.36 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 317.2 | 51.6 | 1.378 [1.374, 1.386] | 1.35–1.39 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5302.2 | 49.4 | 1.389 [1.386, 1.406] | 1.39–1.43 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 651131.1 | 25.8 | 1.091 [1.060, 1.118] | 1.07–1.18 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 19798267.2 | 13.6 | 0.969 [0.935, 0.988] | 0.97–0.98 (n=2) |


### Item 24. `vpmullq` in the scramble

**A small win alone, neutral in the final stack, not kept.** Commit 827acf09a.

Against its control, 1.6–3.5% from 4 KiB to 1 MiB. On top of the final stack the difference is between −0.8% and +0.3%, so it isn't worth requiring AVX-512DQ. AMD could differ: `vpmullq` is fast on Zen 4 & 5 (*inferred* from published instruction tables).

Deterministic: avx512 11.9 → 7.4 instructions per stripe, 869 → 608 for a 4 KiB hash64, code 2011 → 4903 bytes.

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 512 | 36.9 | 13.9 | 31.7 | 16.2 | 1.169 [1.166, 1.171] | 1.10–1.17 (n=16) |
| avx512 | 4K | 125.9 | 32.5 | 89.3 | 45.9 | 1.393 [1.384, 1.402] | 1.31–1.39 (n=16) |
| avx512 | 16K | 435.4 | 37.6 | 306.3 | 53.5 | 1.430 [1.423, 1.439] | 1.40–1.44 (n=16) |
| avx512 | 256K | 7374.7 | 35.5 | 5171.4 | 50.7 | 1.431 [1.428, 1.442] | 1.43–1.47 (n=16) |
| avx512 | 16M | 709566.6 | 23.6 | 651697.7 | 25.7 | 1.089 [1.063, 1.125] | 1.08–1.17 (n=16) |
| avx512 | 256M | 19205811.9 | 14.0 | 20052707.6 | 13.4 | 0.952 [0.934, 0.986] | 0.95–0.98 (n=2) |


## Final stack

Speedups over the baseline, over all functions, seeds & alignments. Steps 1–5 are from the item grid, step 6 is
from the final grid.

| step | commit | AVX-512 at 512 B / 4 KiB / 16 KiB / 256 KiB / 16 MiB / 256 MiB | AVX2 at the same lengths |
|---|---|---|---|
| 1. two sums, one swap per block | de4e795fc | 1.12 / 1.46 / 1.65 / 1.73 / 1.17 / 0.84 | 1.05 / 1.07 / 1.14 / 1.10 / 1.05 / 1.09 |
| 2. unroll by 16 & 8 | 0c3e5ec47 | 1.09 / 1.41 / 1.62 / 1.74 / 1.17 / 0.85 | 1.06 / 1.12 / 1.18 / 1.29 / 1.23 / 1.20 |
| 3. windows in registers | c6e9f108c | 1.62 / 1.51 / 1.66 / 1.74 / 1.17 / 0.84 | same code |
| 4. prefetch 3 blocks ahead | 75b3582a3 | 1.62 / 1.46 / 1.59 / 1.74 / 1.24 / 1.04 | 1.06 / 1.07 / 1.14 / 1.26 / 1.42 / 1.37 |
| 5. align the secret | 8f072c823 | 1.63 / 1.48 / 1.59 / 1.75 / 1.24 / 1.04 | 1.07 / 1.07 / 1.14 / 1.25 / 1.42 / 1.35 |
| 6. shift for AVX2 | ea6d4a4c6 | same code | 1.07 / 1.14 / 1.18 / 1.30 / 1.42 / 1.38 |

Deterministic: avx512 11.9 → 7.9 instructions per stripe, 869 → 683 for a 4 KiB hash64, code 2011 → 3514 bytes; avx2 19.4 → 16.4 instructions per stripe, 1348 → 1191 for a 4 KiB hash64, code 2173 → 2905 bytes.

hash64, seed 1, aligned:

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 256 | 29.3 | 8.7 | 18.0 | 14.3 | 1.623 [1.617, 1.626] | 1.35–1.64 (n=16) |
| avx512 | 512 | 37.2 | 13.8 | 19.1 | 26.8 | 1.970 [1.936, 1.982] | 1.41–1.97 (n=16) |
| avx512 | 1000 | 48.8 | 20.5 | 27.2 | 36.8 | 1.790 [1.770, 1.853] | 1.38–1.80 (n=16) |
| avx512 | 1K | 48.2 | 21.3 | 26.9 | 38.0 | 1.791 [1.781, 1.802] | 1.38–1.79 (n=16) |
| avx512 | 2K | 74.7 | 27.4 | 46.3 | 44.2 | 1.602 [1.593, 1.612] | 1.40–1.61 (n=16) |
| avx512 | 4K | 130.1 | 31.5 | 80.0 | 51.2 | 1.633 [1.621, 1.643] | 1.47–1.64 (n=16) |
| avx512 | 16K | 435.6 | 37.6 | 268.2 | 61.1 | 1.626 [1.622, 1.631] | 1.56–1.63 (n=16) |
| avx512 | 64K | 1922.6 | 34.1 | 1127.5 | 58.1 | 1.697 [1.672, 1.700] | 1.67–1.72 (n=16) |
| avx512 | 256K | 7344.6 | 35.7 | 4270.6 | 61.4 | 1.717 [1.715, 1.718] | 1.71–1.76 (n=16) |
| avx512 | 1M | 29129.3 | 36.0 | 16798.1 | 62.4 | 1.734 [1.731, 1.736] | 1.73–1.78 (n=16) |
| avx512 | 16M | 822698.1 | 20.4 | 668472.2 | 25.1 | 1.175 [1.149, 1.216] | 1.17–1.26 (n=8) |
| avx2 | 256 | 22.7 | 11.3 | 21.8 | 11.7 | 1.032 [1.030, 1.034] | 1.03–1.04 (n=16) |
| avx2 | 512 | 26.7 | 19.2 | 25.0 | 20.5 | 1.064 [1.062, 1.066] | 1.06–1.08 (n=16) |
| avx2 | 1000 | 37.1 | 27.0 | 33.5 | 29.8 | 1.077 [1.062, 1.103] | 1.07–1.10 (n=16) |
| avx2 | 1K | 37.9 | 27.0 | 33.6 | 30.5 | 1.091 [1.072, 1.104] | 1.07–1.10 (n=16) |
| avx2 | 2K | 62.9 | 32.5 | 56.2 | 36.4 | 1.119 [1.117, 1.122] | 1.05–1.12 (n=16) |
| avx2 | 4K | 110.9 | 36.9 | 96.3 | 42.5 | 1.148 [1.147, 1.149] | 1.14–1.15 (n=16) |
| avx2 | 16K | 402.5 | 40.7 | 339.9 | 48.2 | 1.184 [1.183, 1.185] | 1.18–1.18 (n=16) |
| avx2 | 64K | 1757.6 | 37.3 | 1420.7 | 46.1 | 1.245 [1.235, 1.287] | 1.24–1.36 (n=16) |
| avx2 | 256K | 7002.5 | 37.4 | 5624.9 | 46.6 | 1.244 [1.237, 1.269] | 1.23–1.39 (n=16) |
| avx2 | 1M | 28582.1 | 36.7 | 23075.1 | 45.4 | 1.240 [1.239, 1.248] | 1.24–1.40 (n=16) |
| avx2 | 16M | 913345.3 | 18.4 | 645415.6 | 26.0 | 1.355 [1.280, 1.434] | 1.35–1.47 (n=8) |


hash128, seed 1, aligned:

| backend | len | base ns | base GB/s | new ns | new GB/s | speedup [95% CI] | all fn/seed/align cells |
|---|---|---|---|---|---|---|---|
| avx512 | 256 | 28.0 | 9.1 | 20.1 | 12.7 | 1.377 [1.366, 1.386] | 1.35–1.64 (n=16) |
| avx512 | 512 | 34.8 | 14.7 | 22.7 | 22.5 | 1.543 [1.524, 1.548] | 1.41–1.97 (n=16) |
| avx512 | 1000 | 46.0 | 21.7 | 30.3 | 33.0 | 1.509 [1.503, 1.518] | 1.38–1.80 (n=16) |
| avx512 | 1K | 47.3 | 21.7 | 30.6 | 33.5 | 1.513 [1.500, 1.521] | 1.38–1.79 (n=16) |
| avx512 | 2K | 72.5 | 28.2 | 51.3 | 39.9 | 1.417 [1.406, 1.425] | 1.40–1.61 (n=16) |
| avx512 | 4K | 123.7 | 33.1 | 83.6 | 49.0 | 1.505 [1.495, 1.513] | 1.47–1.64 (n=16) |
| avx512 | 16K | 431.2 | 38.0 | 272.8 | 60.1 | 1.581 [1.577, 1.585] | 1.56–1.63 (n=16) |
| avx512 | 64K | 1854.3 | 35.3 | 1097.1 | 59.7 | 1.678 [1.659, 1.685] | 1.67–1.72 (n=16) |
| avx512 | 256K | 7341.6 | 35.7 | 4272.6 | 61.4 | 1.715 [1.711, 1.716] | 1.71–1.76 (n=16) |
| avx512 | 1M | 28315.5 | 37.0 | 16523.7 | 63.5 | 1.731 [1.729, 1.734] | 1.73–1.78 (n=16) |
| avx512 | 16M | 854778.1 | 19.6 | 703653.6 | 23.8 | 1.188 [1.136, 1.241] | 1.17–1.26 (n=8) |
| avx2 | 256 | 24.7 | 10.4 | 23.8 | 10.7 | 1.035 [1.033, 1.041] | 1.03–1.04 (n=16) |
| avx2 | 512 | 28.7 | 17.9 | 26.3 | 19.5 | 1.070 [1.068, 1.074] | 1.06–1.08 (n=16) |
| avx2 | 1000 | 41.1 | 24.3 | 37.3 | 26.8 | 1.073 [1.062, 1.094] | 1.07–1.10 (n=16) |
| avx2 | 1K | 41.3 | 24.8 | 37.5 | 27.3 | 1.087 [1.067, 1.094] | 1.07–1.10 (n=16) |
| avx2 | 2K | 66.7 | 30.7 | 60.1 | 34.1 | 1.110 [1.109, 1.113] | 1.05–1.12 (n=16) |
| avx2 | 4K | 114.7 | 35.7 | 100.0 | 41.0 | 1.148 [1.147, 1.149] | 1.14–1.15 (n=16) |
| avx2 | 16K | 406.7 | 40.3 | 343.5 | 47.7 | 1.184 [1.183, 1.184] | 1.18–1.18 (n=16) |
| avx2 | 64K | 1761.7 | 37.2 | 1428.4 | 45.9 | 1.241 [1.235, 1.286] | 1.24–1.36 (n=16) |
| avx2 | 256K | 7196.9 | 36.4 | 5824.1 | 45.0 | 1.238 [1.236, 1.244] | 1.23–1.39 (n=16) |
| avx2 | 1M | 28591.3 | 36.7 | 23083.4 | 45.4 | 1.241 [1.239, 1.246] | 1.24–1.40 (n=16) |
| avx2 | 16M | 960342.5 | 17.5 | 689613.3 | 24.3 | 1.404 [1.359, 1.447] | 1.35–1.47 (n=8) |


Other conditions:

| | |
|---|---|
| Latency (each call depends on the previous one), hash64 & hash128 | AVX-512 1.09x at 256 B, 1.11x at 512 B, 1.16x at 1 KiB, 1.21x at 2 KiB, 1.40x at 4 KiB, 1.58x at 16 KiB. AVX2 1.01x, 1.04x, 1.06x, 1.09x, 1.11x, 1.18x |
| 4 KiB pages | AVX-512 1.68x at 64 KiB, 1.76x at 1 MiB, 1.21x at 16 MiB. AVX2 1.34x, 1.32x, 1.46x |
| Cold random blocks, 4 KiB pages | AVX-512 1.18x at 1 KiB, 1.10x at 4 KiB, 1.44x at 16 KiB, 1.49x at 64 KiB. AVX2 1.12x, 1.14x, 1.60x, 1.66x. CI half-widths 2–3% |
| Generic backend | 0.994–1.005x. Only the secret's alignment changed |
| Each of the 5 builds alone, hash64 | 16 KiB: AVX-512 1.62–1.64x, AVX2 1.18–1.19x. 256 KiB: 1.71–1.72x and 1.24–1.27x. So the gains are far larger than layout effects |
| Criterion, `benchmark_64`, two sequential runs each | 512 B 37–40 → 21 ns, 1 KiB 51–55 → 30–31 ns, 4 KiB 128–133 → 81–83 ns, 64 KiB 1.65–1.80 → 1.03–1.10 µs, 1 MiB 34–35 → 17–22 µs. The C reference took 31–37 ns, 40–42 ns, 112–156 ns, 1.34–1.52 µs and 19–23 µs |

## Not kept, but maybe useful

* **AVX2 windows from the default secret plus the seed**, for inputs without a full block (commit
  051959bba). It avoids reading back the fresh secret. On top of the final stack: hash64 +6% at 256 B, +9%
  at 512 B, −5% at 1000 B. hash128 +6%, +2%, −3%. It would need a threshold near 700 B, and belongs with the
  work on per-call overhead.
* **For the work on per-call overhead (1/4):** reading the generated secret at offsets that overlap two of
  the stores which wrote it was the largest cost for AVX-512 inputs up to a few KiB. That applies to the
  merge step too. Measure a seed 0 fast path on top of this stack, since they gain from the same stall.
* Prefetching only above some length would win back up to 5% for hot 16 KiB inputs with AVX-512, at the
  price of a second copy of the loop. I didn't measure that.

## Caveats

* Only one CPU model was measured. *Inferred:* fewer operations per stripe should also help AMD and older
  Intel, but the sizes will differ, and so may the best prefetch distance. AVX2 was measured on a CPU
  which users would run the AVX-512 backend on.
* NEON wasn't measured. Its code is the same in the source except for the secret's alignment, and it passes
  Miri. The swap per block should carry over to it (*inferred*).
* Next to a busy neighbor, probably on the same physical core, the AVX-512 gain at 16 KiB dropped from
  1.62x to 1.37x in one launch.
* This VM has no hardware counters. That failed store forwarding explains items 5 & 6, that the merge step's
  register allocation explains the small differences up to 1 KiB, and that neighbors explain the slow
  launches is *inferred* from the code and from how the timings behave.
* I don't know why the faster AVX-512 loops lose at 256 MiB without prefetching. At first I blamed
  unrolling, as it spreads the loads over 16 instructions. But item 13 with two sums isn't unrolled, and
  loses 9% too.
* AVX2 unrolling is sensitive to register pressure, so check for spills after changing that loop. The loops
  compile to the same shape with Rust 1.97.
* 256 MiB was only measured for hash64 with seed 1, and the final stack at 16 MiB only with seed 1.
* Expect merge conflicts with other work on `hash64_large_impl!`, `hash128_large_impl!` and their helper.

