//! Measures many versions of the xxh3 crate, for inputs of 0-240 bytes, in one process.
//! See ../README.md for what each mode means
#![allow(unused_variables)]
use std::arch::asm;
use std::arch::x86_64::{__cpuid, _mm_lfence, _rdtsc};
use std::hint::black_box;
use std::io::Write;

type F64 = fn(&[u8], u64) -> u64;
type F128 = fn(&[u8], u64) -> u128;
/// (data, len, seed, calls)
type Loop = fn(*const u8, usize, u64, usize) -> u64;
/// (data, lens, seed)
type RLoop = fn(*const u8, &[u8], u64) -> u64;

const CONST_LENS: [usize; 6] = [4, 8, 12, 16, 32, 64];

pub struct Variant {
    name: &'static str,
    /// The public function itself, called through a pointer
    direct: (F64, F128),
    /// An #[inline(never)] wrapper in this crate, which passes a literal 0 as the seed
    lit0: (F64, F128),
    /// Wrappers with a compile time length: seed passed through, and literal 0
    cnst: [(F64, F128, F64, F128); 6],
    /// Loops around a direct (so inlinable) call, with a compile time length
    inl: [[Loop; 8]; 6],
    /// Loops around a direct (so inlinable) call, with a run time length: throughput, seed nz & lit0
    irnd: [RLoop; 4],
}

fn fold(x: u128) -> u64 {
    x as u64 ^ (x >> 64) as u64
}

macro_rules! call {
    (slice, $k:ident, 64, $n:expr, $p:expr, $seed:expr) => {
        $k::hash64_with_seed(unsafe { &*$p.cast::<[u8; $n]>() }, $seed)
    };
    (slice, $k:ident, 128, $n:expr, $p:expr, $seed:expr) => {
        $k::hash128_with_seed(unsafe { &*$p.cast::<[u8; $n]>() }, $seed)
    };
    (fixed, $k:ident, 64, $n:expr, $p:expr, $seed:expr) => {
        $k::hash64_fixed::<$n>(unsafe { &*$p.cast::<[u8; $n]>() }, $seed)
    };
    (fixed, $k:ident, 128, $n:expr, $p:expr, $seed:expr) => {
        $k::hash128_fixed::<$n>(unsafe { &*$p.cast::<[u8; $n]>() }, $seed)
    };
}

macro_rules! inline_loops {
    ($how:ident, $k:ident, $w:tt, $n:expr, $fold:expr, $seed:ident, $s:expr) => {{
        #[inline(never)]
        fn thr(p: *const u8, _: usize, $seed: u64, calls: usize) -> u64 {
            let mut acc = 0;
            for _ in 0..calls {
                acc ^= $fold(call!($how, $k, $w, $n, black_box(p), $s));
            }
            acc
        }
        #[inline(never)]
        fn lat(p: *const u8, zero: usize, $seed: u64, calls: usize) -> u64 {
            let mut h = 0u64;
            for _ in 0..calls {
                h = $fold(call!($how, $k, $w, $n, p.add(h as usize & zero), $s));
            }
            h
        }
        (thr as Loop, lat as Loop)
    }};
}

macro_rules! rnd_loop {
    ($f:path, $fold:expr, $seed:ident, $s:expr) => {{
        #[inline(never)]
        fn thr(p: *const u8, lens: &[u8], $seed: u64) -> u64 {
            let mut acc = 0;
            for &l in lens {
                acc ^= $fold($f(unsafe { std::slice::from_raw_parts(p, l.into()) }, $s));
            }
            acc
        }
        thr as RLoop
    }};
}

macro_rules! variant {
    ($name:ident, $k:ident, $how:ident) => {
        mod $name {
            use super::*;
            macro_rules! per_len {
                ($n:expr) => {{
                    #[inline(never)]
                    fn a(d: &[u8], seed: u64) -> u64 {
                        call!($how, $k, 64, $n, d.as_ptr(), seed)
                    }
                    #[inline(never)]
                    fn b(d: &[u8], seed: u64) -> u128 {
                        call!($how, $k, 128, $n, d.as_ptr(), seed)
                    }
                    #[inline(never)]
                    fn c(d: &[u8], _: u64) -> u64 {
                        call!($how, $k, 64, $n, d.as_ptr(), 0)
                    }
                    #[inline(never)]
                    fn e(d: &[u8], _: u64) -> u128 {
                        call!($how, $k, 128, $n, d.as_ptr(), 0)
                    }
                    (a as F64, b as F128, c as F64, e as F128)
                }};
            }
            macro_rules! per_len_inline {
                ($n:expr) => {{
                    let a = inline_loops!($how, $k, 64, $n, std::convert::identity, seed, seed);
                    let b = inline_loops!($how, $k, 64, $n, std::convert::identity, _seed, 0);
                    let c = inline_loops!($how, $k, 128, $n, fold, seed, seed);
                    let d = inline_loops!($how, $k, 128, $n, fold, _seed, 0);
                    [a.0, a.1, b.0, b.1, c.0, c.1, d.0, d.1]
                }};
            }
            #[inline(never)]
            fn lit0_64(d: &[u8], _: u64) -> u64 {
                $k::hash64_with_seed(d, 0)
            }
            #[inline(never)]
            fn lit0_128(d: &[u8], _: u64) -> u128 {
                $k::hash128_with_seed(d, 0)
            }
            pub fn variant() -> Variant {
                Variant {
                    name: stringify!($name),
                    direct: ($k::hash64_with_seed, $k::hash128_with_seed),
                    lit0: (lit0_64, lit0_128),
                    cnst: [
                        per_len!(4),
                        per_len!(8),
                        per_len!(12),
                        per_len!(16),
                        per_len!(32),
                        per_len!(64),
                    ],
                    inl: [
                        per_len_inline!(4),
                        per_len_inline!(8),
                        per_len_inline!(12),
                        per_len_inline!(16),
                        per_len_inline!(32),
                        per_len_inline!(64),
                    ],
                    irnd: [
                        rnd_loop!($k::hash64_with_seed, std::convert::identity, seed, seed),
                        rnd_loop!($k::hash64_with_seed, std::convert::identity, _seed, 0),
                        rnd_loop!($k::hash128_with_seed, fold, seed, seed),
                        rnd_loop!($k::hash128_with_seed, fold, _seed, 0),
                    ],
                }
            }
        }
    };
}
include!("variants.rs");

// The loops below are shared by all variants, so the code around the call, and its alignment, are
// the same for all of them. Only the callee differs

#[inline(never)]
fn thr64(f: F64, d: &[u8], seed: u64, calls: usize) -> u64 {
    let mut acc = 0;
    for _ in 0..calls {
        acc ^= f(d, seed);
    }
    acc
}
#[inline(never)]
fn thr128(f: F128, d: &[u8], seed: u64, calls: usize) -> u64 {
    let mut acc = 0;
    for _ in 0..calls {
        acc ^= fold(f(d, seed));
    }
    acc
}

/// zero is 0, but the optimizer doesn't know, so the input's address depends on the last result
#[inline(never)]
fn latd64(f: F64, d: &[u8], seed: u64, calls: usize, zero: usize) -> u64 {
    let mut h = 0u64;
    for _ in 0..calls {
        h = f(
            unsafe { std::slice::from_raw_parts(d.as_ptr().add(h as usize & zero), d.len()) },
            seed,
        );
    }
    h
}
#[inline(never)]
fn latd128(f: F128, d: &[u8], seed: u64, calls: usize, zero: usize) -> u64 {
    let mut h = 0u64;
    for _ in 0..calls {
        h = fold(f(
            unsafe { std::slice::from_raw_parts(d.as_ptr().add(h as usize & zero), d.len()) },
            seed,
        ));
    }
    h
}

/// The same, but the seed depends on the last result
#[inline(never)]
fn lats64(f: F64, d: &[u8], seed: u64, calls: usize, zero: usize) -> u64 {
    let mut h = 0u64;
    for _ in 0..calls {
        h = f(d, seed ^ (h & zero as u64));
    }
    h
}
#[inline(never)]
fn lats128(f: F128, d: &[u8], seed: u64, calls: usize, zero: usize) -> u64 {
    let mut h = 0u64;
    for _ in 0..calls {
        h = fold(f(d, seed ^ (h & zero as u64)));
    }
    h
}

/// Throughput (zero = 0 is ignored) of random lengths
#[inline(never)]
fn rthr64(f: F64, p: *const u8, lens: &[u8], seed: u64) -> u64 {
    let mut acc = 0;
    for &l in lens {
        acc ^= f(unsafe { std::slice::from_raw_parts(p, l.into()) }, seed);
    }
    acc
}
#[inline(never)]
fn rthr128(f: F128, p: *const u8, lens: &[u8], seed: u64) -> u64 {
    let mut acc = 0;
    for &l in lens {
        acc ^= fold(f(unsafe { std::slice::from_raw_parts(p, l.into()) }, seed));
    }
    acc
}
#[inline(never)]
fn rlat64(f: F64, p: *const u8, lens: &[u8], seed: u64, zero: usize) -> u64 {
    let mut h = 0u64;
    for &l in lens {
        h = f(
            unsafe { std::slice::from_raw_parts(p.add(h as usize & zero), l.into()) },
            seed,
        );
    }
    h
}
#[inline(never)]
fn rlat128(f: F128, p: *const u8, lens: &[u8], seed: u64, zero: usize) -> u64 {
    let mut h = 0u64;
    for &l in lens {
        h = fold(f(
            unsafe { std::slice::from_raw_parts(p.add(h as usize & zero), l.into()) },
            seed,
        ));
    }
    h
}

fn now() -> u64 {
    unsafe {
        _mm_lfence();
        let t = _rdtsc();
        _mm_lfence();
        t
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        ((u128::from(self.next()) * u128::from(n)) >> 64) as u64
    }
    fn range(&mut self, lo: u64, hi: u64) -> u8 {
        (lo + self.below(hi - lo + 1)) as u8
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i as u64 + 1) as usize);
        }
    }
}

const DISTS: [&str; 5] = ["u0_16", "u1_32", "u0_128", "u0_240", "mix"];
fn draw(dist: usize, r: &mut Rng) -> u8 {
    match dist {
        0 => r.range(0, 16),
        1 => r.range(1, 32),
        2 => r.range(0, 128),
        3 => r.range(0, 240),
        // Keys of hash tables: mostly integers & short strings, with a tail of longer strings
        _ => match r.below(100) {
            0..30 => 8,
            30..42 => 4,
            42..54 => 16,
            54..58 => r.range(1, 3),
            58..80 => r.range(5, 24),
            80..92 => r.range(25, 64),
            92..97 => r.range(65, 128),
            _ => r.range(129, 240),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Seed {
    Lit0,
    Bb0,
    Nz,
}
const NZ: u64 = 0x1234_5678_9ABC_DEF1;

#[derive(Clone, Copy)]
struct Config {
    wide: bool,
    mode: &'static str,
    /// The length, or the index of the distribution of the r* modes
    len: usize,
    seed: Seed,
}

const LENS: [usize; 40] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 24, 31, 32, 33, 48, 63, 64, 65,
    96, 97, 127, 128, 129, 144, 160, 176, 192, 208, 224, 239, 240, 241,
];

struct Ctx {
    data: *const u8,
    lens: Vec<Vec<u8>>,
    zero: usize,
}

/// Run one sample: some calls to warm up, then the timed ones. Returns ticks
#[inline(never)]
fn sample(v: &Variant, c: &Config, ctx: &Ctx, calls: usize, rng: &mut Rng) -> u64 {
    let d = unsafe { std::slice::from_raw_parts(ctx.data, black_box(c.len)) };
    let seed = black_box(if c.seed == Seed::Nz { NZ } else { 0 });
    let fs = if c.seed == Seed::Lit0 {
        v.lit0
    } else {
        v.direct
    };
    let zero = black_box(ctx.zero);
    macro_rules! time {
        ($n:ident, $e:expr) => {{
            let $n = calls / 4 + 16;
            black_box($e);
            let $n = calls;
            let t = now();
            black_box($e);
            now() - t
        }};
    }
    macro_rules! time_rnd {
        ($l:ident, $e:expr) => {{
            let all = &ctx.lens[c.len];
            // Two unrelated segments, so that the timed one was not just used to train the predictor
            let s = rng.below((all.len() - calls) as u64) as usize;
            let $l = &all[s..s + calls / 4];
            black_box($e);
            let s = rng.below((all.len() - calls) as u64) as usize;
            let $l = &all[s..s + calls];
            // Bring it into the cache
            black_box($l.iter().map(|x| u64::from(*x)).sum::<u64>());
            let t = now();
            black_box($e);
            now() - t
        }};
    }
    let ci = CONST_LENS.iter().position(|x| *x == c.len).unwrap_or(0);
    let lit = usize::from(c.seed == Seed::Lit0);
    match (c.mode, c.wide) {
        ("thr", false) => time!(n, thr64(fs.0, d, seed, n)),
        ("thr", true) => time!(n, thr128(fs.1, d, seed, n)),
        ("latd", false) => time!(n, latd64(fs.0, d, seed, n, zero)),
        ("latd", true) => time!(n, latd128(fs.1, d, seed, n, zero)),
        ("lats", false) => time!(n, lats64(fs.0, d, seed, n, zero)),
        ("lats", true) => time!(n, lats128(fs.1, d, seed, n, zero)),
        ("rthr", false) => time_rnd!(l, rthr64(fs.0, ctx.data, l, seed)),
        ("rthr", true) => time_rnd!(l, rthr128(fs.1, ctx.data, l, seed)),
        ("rlat", false) => time_rnd!(l, rlat64(fs.0, ctx.data, l, seed, zero)),
        ("rlat", true) => time_rnd!(l, rlat128(fs.1, ctx.data, l, seed, zero)),
        ("cthr", false) => {
            let f = if lit == 1 { v.cnst[ci].2 } else { v.cnst[ci].0 };
            time!(n, thr64(f, d, seed, n))
        }
        ("cthr", true) => {
            let f = if lit == 1 { v.cnst[ci].3 } else { v.cnst[ci].1 };
            time!(n, thr128(f, d, seed, n))
        }
        ("clat", false) => {
            let f = if lit == 1 { v.cnst[ci].2 } else { v.cnst[ci].0 };
            time!(n, latd64(f, d, seed, n, zero))
        }
        ("clat", true) => {
            let f = if lit == 1 { v.cnst[ci].3 } else { v.cnst[ci].1 };
            time!(n, latd128(f, d, seed, n, zero))
        }
        ("ithr", _) => {
            let f = v.inl[ci][usize::from(c.wide) * 4 + lit * 2];
            time!(n, f(ctx.data, 0, seed, n))
        }
        ("ilat", _) => {
            let f = v.inl[ci][usize::from(c.wide) * 4 + lit * 2 + 1];
            time!(n, f(ctx.data, zero, seed, n))
        }
        ("irnd", _) => {
            let f = v.irnd[usize::from(c.wide) * 2 + lit];
            time_rnd!(l, f(ctx.data, l, seed))
        }
        _ => unreachable!(),
    }
}

/// Ticks per cycle, from a chain of dependent multiplies, which take 3 cycles each on every recent
/// x86. Additions won't do: since Golden Cove, the renamer executes some of them in 0 cycles
#[inline(never)]
fn ticks_per_cycle() -> f64 {
    let n = 4000u64;
    let t = now();
    unsafe {
        asm!(
            "2:",
            "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
            "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
            "dec {n}",
            "jnz 2b",
            x = inout(reg) t => _, n = inout(reg) n => _,
        );
    }
    (now() - t) as f64 / (24 * n) as f64
}

// Valgrind client requests, to get the counts of each configuration out of one callgrind run
fn valgrind(request: usize, arg: *const u8) {
    let args = [request, arg as usize, 0, 0, 0, 0];
    unsafe {
        asm!("rol rdi, 3", "rol rdi, 13", "rol rdi, 61", "rol rdi, 51", "xchg rbx, rbx",
            inout("rdx") 0usize => _, in("rax") args.as_ptr());
    }
}
const ZERO_STATS: usize = 0x4354_0001;
const DUMP_STATS_AT: usize = 0x4354_0003;

#[inline(never)]
fn nop64(_: &[u8], seed: u64) -> u64 {
    seed
}
#[inline(never)]
fn nop128(_: &[u8], seed: u64) -> u128 {
    seed.into()
}
/// nop has no loops with inlined calls. Its results for those modes mean nothing
fn unavailable(_: *const u8, _: usize, _: u64, _: usize) -> u64 {
    0
}
/// An empty function, to know what the harness itself costs
fn nop() -> Variant {
    Variant {
        name: "nop",
        direct: (nop64, nop128),
        lit0: (nop64, nop128),
        cnst: [(nop64, nop128, nop64, nop128); 6],
        inl: [[unavailable; 8]; 6],
        irnd: [rnd_loop!(nop64, std::convert::identity, seed, seed); 4],
    }
}

fn count(variants: &[Variant], ctx: &Ctx, modes: &[String]) {
    let calls = 64;
    for wide in [false, true] {
        for v in variants.iter().chain([&nop()]) {
            let run = |label: String, f: &dyn Fn() -> u64| {
                black_box(f());
                let label = std::ffi::CString::new(label).unwrap();
                valgrind(ZERO_STATS, std::ptr::null());
                black_box(f());
                valgrind(DUMP_STATS_AT, label.as_ptr().cast());
            };
            let w = if wide { 128 } else { 64 };
            for len in LENS {
                let d = unsafe { std::slice::from_raw_parts(ctx.data, black_box(len)) };
                if modes.iter().any(|m| m == "thr") {
                    run(
                        format!("@{} {w} thr {len} {calls}", v.name),
                        &|| match wide {
                            false => thr64(v.direct.0, d, NZ, calls),
                            true => thr128(v.direct.1, d, NZ, calls),
                        },
                    );
                }
                if let Some(i) = CONST_LENS.iter().position(|x| *x == len)
                    && modes.iter().any(|m| m == "cthr")
                {
                    let f = v.cnst[i];
                    run(
                        format!("@{} {w} cthr_nz {len} {calls}", v.name),
                        &|| match wide {
                            false => thr64(f.0, d, NZ, calls),
                            true => thr128(f.1, d, NZ, calls),
                        },
                    );
                    run(
                        format!("@{} {w} cthr_lit0 {len} {calls}", v.name),
                        &|| match wide {
                            false => thr64(f.2, d, 0, calls),
                            true => thr128(f.3, d, 0, calls),
                        },
                    );
                }
            }
            for (i, dist) in DISTS.iter().enumerate() {
                if modes.iter().any(|m| m == "rthr") {
                    let lens = &ctx.lens[i][..4096];
                    run(
                        format!("@{} {w} rthr {dist} {}", v.name, lens.len()),
                        &|| match wide {
                            false => rthr64(v.direct.0, ctx.data, lens, NZ),
                            true => rthr128(v.direct.1, ctx.data, lens, NZ),
                        },
                    );
                }
            }
        }
    }
}

fn arg(name: &str, default: &str) -> String {
    let mut it = std::env::args();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().expect("missing value");
        }
    }
    default.into()
}

fn main() {
    let list = |s: String| {
        s.split(',')
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let mut variants = variants::all_named(&list(arg("--variants", "")));
    let modes = list(arg("--modes", "thr,latd,lats,rthr,rlat"));
    let seeds = list(arg("--seeds", "lit0,bb0,nz"));
    let widths = list(arg("--widths", "64,128"));
    let only: Vec<usize> = list(arg("--lens", ""))
        .iter()
        .map(|x| x.parse().unwrap())
        .collect();
    let passes: usize = arg("--passes", "4").parse().unwrap();
    let rounds: usize = arg("--rounds", "10").parse().unwrap();
    let target: f64 = arg("--ticks", "12000").parse().unwrap();
    let rng_seed = arg("--rng", "0").parse::<u64>().unwrap();
    let mut rng = Rng(rng_seed.wrapping_mul(0xD6E8FEB86659FD93) ^ 0x5DEECE66D);
    let _ = unsafe { __cpuid(0) };

    // Page aligned, and only read
    let mut buf = vec![0u8; 8192];
    for x in &mut buf {
        *x = rng.next() as u8;
    }
    let offset: usize = arg("--offset", "64").parse().unwrap();
    let data = unsafe { buf.as_ptr().add(buf.as_ptr().align_offset(4096) + offset) };
    let lens = (0..DISTS.len())
        .map(|i| (0..1 << 20).map(|_| draw(i, &mut rng)).collect())
        .collect();
    let ctx = Ctx {
        data,
        lens,
        zero: black_box(0),
    };

    if std::env::args().any(|a| a == "count") {
        return count(&variants, &ctx, &modes);
    }

    // The same function pointer as the baseline, measured as if it were another variant
    if std::env::args().any(|a| a == "--same") {
        let mut same = variants::all_named(&[]).swap_remove(0);
        same.name = "same";
        variants.insert(1, same);
    }
    if std::env::args().any(|a| a == "--nop") {
        variants.push(nop());
    }

    let mut configs = vec![];
    for wide in [false, true] {
        for m in [
            "thr", "latd", "lats", "rthr", "rlat", "cthr", "clat", "ithr", "ilat", "irnd",
        ] {
            for seed in [Seed::Lit0, Seed::Bb0, Seed::Nz] {
                let inapplicable = match m {
                    // The seed can't be both a literal and depend on the last result
                    "lats" => seed == Seed::Lit0,
                    "cthr" | "clat" | "ithr" | "ilat" | "irnd" => seed == Seed::Bb0,
                    _ => false,
                };
                if inapplicable
                    || !modes.iter().any(|x| x == m)
                    || !seeds.contains(&format!("{seed:?}").to_lowercase())
                    || !widths.contains(&if wide { "128" } else { "64" }.to_string())
                {
                    continue;
                }
                let lens: Vec<usize> = match m {
                    "rthr" | "rlat" | "irnd" => (0..DISTS.len()).collect(),
                    "cthr" | "clat" | "ithr" | "ilat" => CONST_LENS.into(),
                    _ => LENS
                        .iter()
                        .copied()
                        .filter(|x| only.is_empty() || only.contains(x))
                        .collect(),
                };
                configs.extend(lens.into_iter().map(|len| Config {
                    wide,
                    mode: m,
                    len,
                    seed,
                }));
            }
        }
    }

    // What an empty sample costs
    let mut empty: Vec<u64> = (0..10001)
        .map(|_| {
            let t = now();
            now() - t
        })
        .collect();
    empty.sort_unstable();
    let overhead = empty[5000];
    eprintln!(
        "timer overhead: min {} median {} p99 {} ticks",
        empty[0], overhead, empty[9900]
    );

    let calls: Vec<usize> = configs
        .iter()
        .map(|c| {
            let t = (0..5)
                .map(|_| sample(&variants[0], c, &ctx, 256, &mut rng))
                .min()
                .unwrap();
            ((target / (t as f64 / 256.0)) as usize).clamp(64, 4096)
        })
        .collect();

    let nv = variants.len();
    let nr = passes * rounds;
    let mut out = vec![0f32; configs.len() * nv * nr];
    let mut tpc = vec![];
    let start = std::time::Instant::now();
    let start_ticks = now();
    let mut order: Vec<usize> = (0..configs.len()).collect();
    let mut vs: Vec<usize> = (0..nv).collect();
    for pass in 0..passes {
        rng.shuffle(&mut order);
        for (k, &ci) in order.iter().enumerate() {
            if k % 16 == 0 {
                tpc.push(ticks_per_cycle());
            }
            for r in 0..rounds {
                rng.shuffle(&mut vs);
                for &vi in &vs {
                    let t = sample(&variants[vi], &configs[ci], &ctx, calls[ci], &mut rng);
                    out[(ci * nv + vi) * nr + pass * rounds + r] =
                        (t.saturating_sub(overhead) as f64 / calls[ci] as f64) as f32;
                }
            }
        }
    }
    let ghz = (now() - start_ticks) as f64 / start.elapsed().as_nanos() as f64;
    tpc.sort_by(f64::total_cmp);
    let tpc_mid = tpc[tpc.len() / 2];
    eprintln!(
        "{:?}, TSC {ghz:.4} GHz, core {:.3} GHz (p5 {:.3}, p95 {:.3})",
        start.elapsed(),
        ghz / tpc_mid,
        ghz / tpc[tpc.len() * 95 / 100],
        ghz / tpc[tpc.len() / 20]
    );

    let path = arg("--out", "/dev/null");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let names: Vec<String> = variants.iter().map(|v| format!("\"{}\"", v.name)).collect();
    let cfgs: Vec<String> = configs
        .iter()
        .zip(&calls)
        .map(|(c, n)| {
            let len = if c.mode.starts_with('r') || c.mode == "irnd" {
                DISTS[c.len].to_string()
            } else {
                c.len.to_string()
            };
            format!(
                "[{},\"{}\",\"{len}\",\"{}\",{n}]",
                if c.wide { 128 } else { 64 },
                c.mode,
                format!("{:?}", c.seed).to_lowercase()
            )
        })
        .collect();
    writeln!(f, "{{\"variants\":[{}],\"rounds\":{nr},\"ghz\":{ghz},\"ticks_per_cycle\":{tpc_mid},\"overhead\":{overhead},\"configs\":[{}]}}",
        names.join(","), cfgs.join(",")).unwrap();
    for x in &out {
        f.write_all(&x.to_le_bytes()).unwrap();
    }
}

mod variants {
    use super::Variant;
    pub fn all_named(names: &[String]) -> Vec<Variant> {
        let mut all = super::all();
        if !names.is_empty() {
            all.retain(|v| names.iter().any(|n| n == v.name));
        }
        all
    }
}
