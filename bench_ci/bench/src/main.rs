//! Temporary benchmark for the CI runners: times the public functions of several revisions of
//! the crate against each other, in one process.
//!
//! `bench run OUT.csv LABEL` times every revision on every configuration and writes one line per
//! (configuration, revision). `bench table FILE...` prints the tables of several such files, which
//! come from binaries that differ in where the linker put the code.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

mod variants;

pub struct Variant {
    pub name: &'static str,
    pub seeded64: fn(&[u8], u64) -> u64,
    pub seeded128: fn(&[u8], u64) -> u128,
    pub unseeded64: fn(&[u8]) -> u64,
    pub unseeded128: fn(&[u8]) -> u128,
}

const LENS: [usize; 34] = [
    0, 1, 3, 4, 8, 9, 16, 17, 32, 33, 64, 65, 96, 97, 128, 129, 192, 240, 241, 256, 320, 384, 385,
    448, 512, 513, 640, 768, 896, 1024, 2048, 4096, 8192, 16384,
];
// Lengths that share a code path are averaged in the tables
const GROUPS: [(&str, usize, usize); 15] = [
    ("0", 0, 0),
    ("1-3", 1, 3),
    ("4-8", 4, 8),
    ("9-16", 9, 16),
    ("17-32", 17, 32),
    ("33-64", 33, 64),
    ("65-96", 65, 96),
    ("97-128", 97, 128),
    ("129-240", 129, 240),
    ("241-256", 241, 256),
    ("320-384", 257, 384),
    ("385-512", 385, 512),
    ("513-1024", 513, 1024),
    ("2K-4K", 1025, 4096),
    ("8K-16K", 4097, 16384),
];
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const BUFFER: usize = 1 << 15;
// Nanoseconds per timed batch
const BATCH: f64 = 100_000.0;

#[derive(Clone, Copy)]
enum Function {
    Seeded64(fn(&[u8], u64) -> u64),
    Seeded128(fn(&[u8], u64) -> u128),
    Unseeded64(fn(&[u8]) -> u64),
    Unseeded128(fn(&[u8]) -> u128),
}

fn fold(x: u128) -> u64 {
    x as u64 ^ (x >> 64) as u64
}

// Throughput: the calls don't depend on each other
macro_rules! throughput {
    ($name:ident, $f:ty, $call:expr) => {
        #[inline(never)]
        fn $name(f: $f, data: &[u8], len: usize, seed: u64, calls: u64) -> u64 {
            let mut acc = 0;
            for _ in 0..calls {
                let data = black_box(data);
                acc ^= $call(f, &data[..len], seed);
            }
            acc
        }
    };
}
// Latency: each call's input starts where the hash before it says, which is always offset 0
macro_rules! latency {
    ($name:ident, $f:ty, $call:expr) => {
        #[inline(never)]
        fn $name(f: $f, data: &[u8], len: usize, seed: u64, calls: u64) -> u64 {
            let zero = black_box(0u64);
            let mut hash = 0u64;
            for _ in 0..calls {
                let offset = (hash & zero) as usize;
                hash = $call(f, &data[offset..offset + len], seed);
            }
            hash
        }
    };
}
throughput!(thr_s64, fn(&[u8], u64) -> u64, |f: fn(&[u8], u64) -> u64, d, s| f(d, s));
throughput!(thr_s128, fn(&[u8], u64) -> u128, |f: fn(&[u8], u64) -> u128, d, s| fold(f(d, s)));
throughput!(thr_u64, fn(&[u8]) -> u64, |f: fn(&[u8]) -> u64, d, _s| f(d));
throughput!(thr_u128, fn(&[u8]) -> u128, |f: fn(&[u8]) -> u128, d, _s| fold(f(d)));
latency!(lat_s64, fn(&[u8], u64) -> u64, |f: fn(&[u8], u64) -> u64, d, s| f(d, s));
latency!(lat_s128, fn(&[u8], u64) -> u128, |f: fn(&[u8], u64) -> u128, d, s| fold(f(d, s)));
latency!(lat_u64, fn(&[u8]) -> u64, |f: fn(&[u8]) -> u64, d, _s| f(d));
latency!(lat_u128, fn(&[u8]) -> u128, |f: fn(&[u8]) -> u128, d, _s| fold(f(d)));

// Nanoseconds per call
fn time(function: Function, latency: bool, data: &[u8], len: usize, calls: u64) -> f64 {
    let seed = black_box(SEED);
    let start = Instant::now();
    let result = match (function, latency) {
        (Function::Seeded64(f), false) => thr_s64(f, data, len, seed, calls),
        (Function::Seeded128(f), false) => thr_s128(f, data, len, seed, calls),
        (Function::Unseeded64(f), false) => thr_u64(f, data, len, seed, calls),
        (Function::Unseeded128(f), false) => thr_u128(f, data, len, seed, calls),
        (Function::Seeded64(f), true) => lat_s64(f, data, len, seed, calls),
        (Function::Seeded128(f), true) => lat_s128(f, data, len, seed, calls),
        (Function::Unseeded64(f), true) => lat_u64(f, data, len, seed, calls),
        (Function::Unseeded128(f), true) => lat_u128(f, data, len, seed, calls),
    };
    let elapsed = start.elapsed().as_nanos() as f64;
    black_box(result);
    elapsed / calls as f64
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    }
}

fn functions(variant: &Variant) -> [(&'static str, Function); 4] {
    [
        ("hash64_with_seed", Function::Seeded64(variant.seeded64)),
        ("hash128_with_seed", Function::Seeded128(variant.seeded128)),
        ("hash64", Function::Unseeded64(variant.unseeded64)),
        ("hash128", Function::Unseeded128(variant.unseeded128)),
    ]
}

// Every revision has to return the same hashes on this CPU
fn verify(variants: &[Variant], data: &[u8]) {
    let mut checks = 0u64;
    for len in (0..=1100).chain([2047, 2048, 2049, 4096, 8191, 8192, 16383, 16384]) {
        for offset in [0, 1, 7] {
            let input = &data[offset..offset + len];
            let first = &variants[0];
            for variant in variants {
                for seed in [0, 1, SEED, u64::MAX] {
                    assert_eq!(
                        (variant.seeded64)(input, seed),
                        (first.seeded64)(input, seed),
                        "{} 64 len={len}",
                        variant.name
                    );
                    assert_eq!(
                        (variant.seeded128)(input, seed),
                        (first.seeded128)(input, seed),
                        "{} 128 len={len}",
                        variant.name
                    );
                    checks += 2;
                }
                assert_eq!((variant.unseeded64)(input), (first.seeded64)(input, 0));
                assert_eq!((variant.unseeded128)(input), (first.seeded128)(input, 0));
                checks += 2;
            }
        }
    }
    eprintln!("verified: {checks} hashes agree across {} revisions", variants.len());
}

fn run(out: &str, label: &str, rounds: usize) {
    let variants = variants::all();
    let mut state = SEED;
    let data: Vec<u8> = (0..BUFFER + 64)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect();
    let data = &data[..];
    verify(&variants, data);
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    eprintln!(
        "cpu features: avx2={} avx512f={}",
        std::arch::is_x86_feature_detected!("avx2"),
        std::arch::is_x86_feature_detected!("avx512f")
    );

    let mut csv = String::new();
    let mut ns = vec![vec![0.0f64; rounds]; variants.len()];
    for function in 0..4 {
        for latency in [false, true] {
            for len in LENS {
                let all: Vec<(&str, Function)> =
                    variants.iter().map(|v| functions(v)[function]).collect();
                // Size the batch with the first revision
                let estimate = time(all[0].1, latency, data, len, 2000)
                    .min(time(all[0].1, latency, data, len, 2000));
                let calls = ((BATCH / estimate.max(0.5)) as u64).clamp(16, 200_000);
                for round in 0..rounds {
                    for i in 0..variants.len() {
                        // Rotate the order, so that no revision always runs after the same one
                        let v = (i + round) % variants.len();
                        ns[v][round] = time(all[v].1, latency, data, len, calls);
                    }
                }
                let mode = if latency { "latency" } else { "throughput" };
                let name = all[0].0;
                let mut base = ns[0].clone();
                let base_ns = median(&mut base);
                for (v, variant) in variants.iter().enumerate() {
                    // Each round's ratio compares two batches that ran right after each other
                    let mut ratios: Vec<f64> =
                        (0..rounds).map(|r| ns[v][r] / ns[0][r]).collect();
                    let ratio = median(&mut ratios);
                    writeln!(
                        csv,
                        "{label},{name},{mode},{len},{},{base_ns:.3},{ratio:.5}",
                        variant.name
                    )
                    .unwrap();
                }
            }
        }
    }
    std::fs::write(out, csv).unwrap();
}

// Speed of each revision relative to the first one: above 1.00 is faster. The value is the
// geometric mean over the binaries and over the lengths of a group, and the range is over the
// binaries
fn table(files: &[String]) {
    // (label, function, mode, group) -> variant -> file -> log ratios
    type Key = (String, String, String, usize);
    let mut cells: BTreeMap<Key, BTreeMap<String, BTreeMap<usize, Vec<f64>>>> = BTreeMap::new();
    let mut base_ns: BTreeMap<Key, Vec<f64>> = BTreeMap::new();
    let mut order: Vec<String> = vec![];
    for (file, path) in files.iter().enumerate() {
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let f: Vec<&str> = line.split(',').collect();
            let len: usize = f[3].parse().unwrap();
            let group = GROUPS.iter().position(|g| g.1 <= len && len <= g.2).unwrap();
            let key = (f[0].to_string(), f[1].to_string(), f[2].to_string(), group);
            if !order.iter().any(|n| n == f[4]) {
                order.push(f[4].to_string());
            }
            if f[4] == order[0] {
                base_ns.entry(key.clone()).or_default().push(f[5].parse().unwrap());
            }
            cells
                .entry(key)
                .or_default()
                .entry(f[4].to_string())
                .or_default()
                .entry(file)
                .or_default()
                .push(f[6].parse::<f64>().unwrap().ln());
        }
    }
    let mut last = (String::new(), String::new(), String::new());
    for (key, by_variant) in &cells {
        let head = (key.0.clone(), key.1.clone(), key.2.clone());
        if head != last {
            println!();
            println!("## {} {} {}: speed against {}, {} binaries", key.0, key.1, key.2, order[0], files.len());
            print!("{:>9} {:>8}", "bytes", "base ns");
            for name in &order[1..] {
                print!(" | {name:^16}");
            }
            println!();
            last = head;
        }
        let mut ns = base_ns[key].clone();
        print!("{:>9} {:>8.2}", GROUPS[key.3].0, median(&mut ns));
        for name in &order[1..] {
            let per_file: Vec<f64> = by_variant[name]
                .values()
                .map(|logs| (-logs.iter().sum::<f64>() / logs.len() as f64).exp())
                .collect();
            let mean = (per_file.iter().map(|x| x.ln()).sum::<f64>() / per_file.len() as f64).exp();
            let low = per_file.iter().copied().fold(f64::INFINITY, f64::min);
            let high = per_file.iter().copied().fold(0.0, f64::max);
            print!(" | {mean:.3} {low:.2}-{high:.2}");
        }
        println!();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("run") => {
            let rounds = args.get(4).map_or(60, |r| r.parse().unwrap());
            run(&args[2], &args[3], rounds);
        }
        Some("table") => table(&args[2..]),
        _ => panic!("usage: bench run OUT.csv LABEL [ROUNDS] | bench table FILE..."),
    }
}
