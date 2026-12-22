//! Interleaved A/B benchmark of several versions of the xxh3 crate linked into one binary.
//!
//! See ../README.md. `../ab.py` generates `variants.rs`, `pad.rs` and `Cargo.toml`.

use std::arch::asm;
use std::arch::x86_64::{__rdtscp, _mm_clflush, _mm_lfence, _mm_mfence, _rdtsc};
use std::collections::HashMap;
use std::ffi::c_void;
use std::hint::black_box;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

mod pad;
mod variants;

pub type H64 = unsafe fn(&[u8], u64) -> u64;
pub type H128 = unsafe fn(&[u8], u64) -> u128;

pub struct Variant {
    pub name: &'static str,
    pub h64: [H64; 4],
    pub h128: [H128; 4],
}

/// public is the public API, including the dispatch
const BACKENDS: [&str; 4] = ["avx512", "avx2", "generic", "public"];

#[derive(Clone, Copy)]
enum Func {
    H64(H64),
    H128(H128),
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn shuffle<T>(&mut self, xs: &mut [T]) {
        for i in (1..xs.len()).rev() {
            xs.swap(i, self.below(i + 1));
        }
    }
}

/// A page aligned mapping, optionally of transparent huge pages
struct Buffer {
    ptr: *mut u8,
    len: usize,
}

impl Buffer {
    fn new(len: usize, huge: bool) -> Self {
        const HUGE: usize = 2 << 20;
        let map_len = len + 2 * HUGE;
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                map_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(raw, libc::MAP_FAILED);
        let ptr = raw.cast::<u8>();
        let ptr = unsafe { ptr.add(ptr.align_offset(HUGE)) };
        let advice = if huge {
            libc::MADV_HUGEPAGE
        } else {
            libc::MADV_NOHUGEPAGE
        };
        unsafe { libc::madvise(ptr.cast(), len, advice) };
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for i in 0..len / 8 {
            unsafe { ptr.cast::<u64>().add(i).write(rng.next()) };
        }
        Buffer { ptr, len }
    }

    fn slice(&self, offset: usize, len: usize) -> &[u8] {
        assert!(offset + len <= self.len);
        unsafe { std::slice::from_raw_parts(self.ptr.add(offset), len) }
    }
}

struct Sample<'a> {
    f: Func,
    /// One input, or for the cold mode, many
    inputs: &'a [&'a [u8]],
    seed: u64,
    warm: usize,
    reps: usize,
    /// Make every call depend on the result of the previous one
    latency: bool,
    ticks: u64,
}

fn start() -> u64 {
    unsafe {
        _mm_mfence();
        _mm_lfence();
        let t = _rdtsc();
        _mm_lfence();
        t
    }
}

fn stop() -> u64 {
    unsafe {
        let mut aux = 0;
        let t = __rdtscp(&mut aux);
        _mm_lfence();
        t
    }
}

macro_rules! run_calls {
    ($s:expr, $f:expr, $n:expr) => {{
        let zero: u64 = black_box(0);
        let mut chain: u64 = 0;
        if $s.latency {
            for _ in 0..$n {
                let seed = $s.seed ^ (chain & zero);
                #[allow(clippy::unnecessary_cast)]
                {
                    chain = unsafe { $f(black_box($s.inputs[0]), black_box(seed)) } as u64;
                }
            }
        } else if let [input] = $s.inputs {
            for _ in 0..$n {
                black_box(unsafe { $f(black_box(input), black_box($s.seed)) });
            }
        } else {
            for input in &$s.inputs[..$n] {
                black_box(unsafe { $f(black_box(input), black_box($s.seed)) });
            }
        }
        black_box(chain);
    }};
}

#[inline(never)]
extern "C" fn run_sample(arg: *mut c_void) {
    let s = unsafe { &mut *arg.cast::<Sample>() };
    match s.f {
        Func::H64(f) => {
            run_calls!(s, f, s.warm);
            let t = start();
            run_calls!(s, f, s.reps);
            s.ticks = stop() - t;
        }
        Func::H128(f) => {
            run_calls!(s, f, s.warm);
            let t = start();
            run_calls!(s, f, s.reps);
            s.ticks = stop() - t;
        }
    }
}

/// Calls `f` with the stack pointer at a chosen offset (a multiple of 16) from a 64 byte boundary.
/// The secret is a local of the hash functions, so this decides its alignment
fn on_shifted_stack(shift: usize, f: extern "C" fn(*mut c_void), arg: *mut c_void) {
    assert!(shift < 64 && shift % 16 == 0);
    unsafe {
        asm!(
            "mov r12, rsp",
            "and rsp, -64",
            "sub rsp, r13",
            "call {f}",
            "mov rsp, r12",
            f = in(reg) f,
            in("r13") shift,
            in("rdi") arg,
            out("r12") _,
            clobber_abi("C"),
        );
    }
}

fn sample(s: &mut Sample, stack_shift: usize) -> u64 {
    on_shifted_stack(stack_shift, run_sample, std::ptr::from_mut(s).cast());
    s.ticks
}

// Instruction counting: with the trap flag set, the CPU raises SIGTRAP after every instruction. Unlike
// valgrind this works for AVX-512 too

static STEPS: AtomicU64 = AtomicU64::new(0);

extern "C" fn on_trap(_: libc::c_int) {
    STEPS.fetch_add(1, Ordering::Relaxed);
}

fn count_instructions(f: impl FnOnce()) -> u64 {
    STEPS.store(0, Ordering::Relaxed);
    unsafe {
        asm!("pushfq", "or qword ptr [rsp], 0x100", "popfq");
        f();
        asm!("pushfq", "and qword ptr [rsp], ~0x100", "popfq");
    }
    STEPS.load(Ordering::Relaxed)
}

unsafe fn nop64(_: &[u8], _: u64) -> u64 {
    0
}

unsafe fn nop128(_: &[u8], _: u64) -> u128 {
    0
}

#[inline(never)]
fn call_once(f: Func, data: &[u8], seed: u64) {
    match f {
        Func::H64(f) => {
            black_box(unsafe { f(black_box(data), black_box(seed)) });
        }
        Func::H128(f) => {
            black_box(unsafe { f(black_box(data), black_box(seed)) });
        }
    }
}

struct Args(HashMap<String, String>);

impl Args {
    fn get<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.0.get(key).map_or(default, String::as_str)
    }

    fn list(&self, key: &str, default: &str) -> Vec<String> {
        self.get(key, default)
            .split(',')
            .map(str::to_owned)
            .collect()
    }

    fn nums(&self, key: &str, default: &str) -> Vec<usize> {
        self.list(key, default)
            .iter()
            .map(|x| x.parse().unwrap())
            .collect()
    }

    fn num(&self, key: &str, default: &str) -> usize {
        self.get(key, default).parse().unwrap()
    }
}

fn func(v: &Variant, backend: usize, bits: usize) -> Func {
    if bits == 64 {
        Func::H64(v.h64[backend])
    } else {
        Func::H128(v.h128[backend])
    }
}

/// A chain of dependent 3-cycle multiplies, to find the core clock. The ratio to the TSC changes with
/// turbo
fn core_ghz(tsc_ghz: f64) -> f64 {
    const N: u64 = 200_000;
    let mut best = u64::MAX;
    for _ in 0..20 {
        let t = start();
        unsafe {
            asm!(
                "2:",
                "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
                "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
                "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
                "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
                "dec {n}",
                "jnz 2b",
                x = inout(reg) 3u64 => _,
                n = inout(reg) N / 16 => _,
            );
        }
        best = best.min(stop() - t);
    }
    3.0 * N as f64 / (best as f64 / tsc_ghz)
}

/// The time of a loop which saturates the scalar ports, relative to that of a chain of multiplies. Only the
/// first gets slower when another hardware thread of the same core is busy, and the core clock cancels
/// out. A busy neighbor changes the ratios between versions, not only their times
fn canary() -> f64 {
    let t = start();
    unsafe {
        asm!(
            "2:",
            "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]",
            "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]",
            "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]",
            "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]",
            "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]", "lea {r}, [{b} + {b}]",
            "dec {n}",
            "jnz 2b",
            r = out(reg) _, b = in(reg) 3u64, n = inout(reg) 600u64 => _,
        );
    }
    let ports = stop() - t;
    let t = start();
    unsafe {
        asm!(
            "2:",
            "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}", "imul {x}, {x}",
            "dec {n}",
            "jnz 2b",
            x = inout(reg) 3u64 => _, n = inout(reg) 200u64 => _,
        );
    }
    ports as f64 / (stop() - t) as f64
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "time".into());
    let args = Args(
        args.map(|a| {
            let (k, v) = a.split_once('=').expect("arguments are key=value");
            (k.to_owned(), v.to_owned())
        })
        .collect(),
    );
    assert!(is_x86_feature_detected!("avx2"));
    pad::touch();

    let only = args.list("variants", "");
    let variants: Vec<&Variant> = variants::VARIANTS
        .iter()
        .filter(|v| only[0].is_empty() || only.iter().any(|x| x == v.name))
        .collect();
    let backends: Vec<usize> = args
        .list("backends", "avx512,avx2")
        .iter()
        .map(|b| BACKENDS.iter().position(|x| x == b).unwrap())
        .collect();
    let bits = args.nums("bits", "64,128");
    let seeds = args.nums("seeds", "0,1");
    let lens = args.nums("lens", "512,1000,1024,4096,16384");
    let aligns = args.nums("aligns", "0,1,8,32");
    let max_len = *lens.iter().max().unwrap();

    match mode.as_str() {
        "verify" => verify(&variants, &backends),
        "count" => {
            let buffer = Buffer::new(max_len + 4096, false);
            unsafe {
                libc::signal(
                    libc::SIGTRAP,
                    on_trap as extern "C" fn(libc::c_int) as usize,
                )
            };
            println!("backend,bits,seed,len,variant,instructions");
            for &b in &backends {
                for &w in &bits {
                    for &seed in &seeds {
                        for &len in &lens {
                            let data = buffer.slice(0, len);
                            let nop = if w == 64 {
                                Func::H64(nop64)
                            } else {
                                Func::H128(nop128)
                            };
                            let empty = count_instructions(|| call_once(nop, data, seed as u64));
                            for v in &variants {
                                let f = func(v, b, w);
                                let n = count_instructions(|| call_once(f, data, seed as u64));
                                let n = n - empty;
                                println!("{},{w},{seed},{len},{},{n}", BACKENDS[b], v.name);
                            }
                        }
                    }
                }
            }
        }
        // One variant, for callgrind
        "call" => {
            let buffer = Buffer::new(max_len + 4096, false);
            let n = args.num("n", "10");
            for _ in 0..n {
                let f = func(variants[0], backends[0], bits[0]);
                call_once(f, buffer.slice(0, lens[0]), seeds[0] as u64);
            }
        }
        "time" => {
            time(&args, &variants, &backends, &bits, &seeds, &lens, &aligns);
        }
        _ => panic!("unknown mode {mode}"),
    }
}

fn verify(variants: &[&Variant], backends: &[usize]) {
    let buffer = Buffer::new(1 << 20, false);
    let base = variants::VARIANTS
        .iter()
        .find(|v| v.name == "base")
        .unwrap();
    let mut lens: Vec<usize> = (241..4400).collect();
    lens.extend([16384, 65535, 65536, 65537, 262_144, 1_000_000]);
    let mut checks = 0;
    for &len in &lens {
        for (offset, seed) in [(0, 0), (1, 1), (8, u64::MAX), (13, 0x0123_4567_89AB_CDEF)] {
            let data = buffer.slice(offset, len);
            let expected = unsafe { (base.h64[2](data, seed), base.h128[2](data, seed)) };
            for v in variants {
                for &b in backends {
                    let actual = unsafe { (v.h64[b](data, seed), v.h128[b](data, seed)) };
                    assert_eq!(actual, expected, "{} {} {len} {seed}", v.name, BACKENDS[b]);
                    checks += 1;
                }
            }
        }
    }
    println!("verified {} variants, {checks} checks", variants.len());
}

#[allow(clippy::too_many_arguments)]
fn time(
    args: &Args,
    variants: &[&Variant],
    backends: &[usize],
    bits: &[usize],
    seeds: &[usize],
    lens: &[usize],
    aligns: &[usize],
) {
    let rounds = args.num("rounds", "100");
    let min_rounds = args.num("min_rounds", "8");
    let sample_us = args.num("sample_us", "8") as f64;
    // Upper bound on the time for one variant in one cell
    let cell_ms = args.num("cell_ms", "2000") as f64;
    let latency = args.get("latency", "0") == "1";
    let huge = args.get("huge", "1") == "1";
    let shifts = args.nums("stack_shifts", "0");
    // Hash this many distinct blocks at random positions of the buffer, after flushing them
    let cold = args.num("cold", "0");
    let cold_buffer = args.num("cold_buffer", "268435456");
    let mut out =
        std::io::BufWriter::new(std::fs::File::create(args.get("out", "/dev/stdout")).unwrap());

    let wall = Instant::now();
    let t = unsafe { _rdtsc() };
    std::thread::sleep(std::time::Duration::from_millis(50));
    let tsc_ghz = (unsafe { _rdtsc() } - t) as f64 / wall.elapsed().as_nanos() as f64;

    let max_len = *lens.iter().max().unwrap();
    let max_align = *aligns.iter().max().unwrap();
    let buffer_len = if cold > 0 {
        cold_buffer
    } else {
        max_len + max_align + 64
    };
    let buffer = Buffer::new(buffer_len, huge);
    let mut rng = Rng(u64::from(std::process::id()) << 32 | (t & 0xFFFF_FFFF) | 1);

    let names: Vec<&str> = variants.iter().map(|v| v.name).collect();
    writeln!(
        out,
        "#variants={},canary tsc_ghz={tsc_ghz:.4} core_ghz={:.3}",
        names.join(","),
        core_ghz(tsc_ghz)
    )
    .unwrap();

    let mut cells = vec![];
    for &b in backends {
        for &w in bits {
            for &seed in seeds {
                for &len in lens {
                    for &align in aligns {
                        for &shift in &shifts {
                            cells.push((b, w, seed as u64, len, align, shift));
                        }
                    }
                }
            }
        }
    }
    rng.shuffle(&mut cells);

    for (b, w, seed, len, align, shift) in cells {
        let fixed = [buffer.slice(align, len)];
        let mut s = Sample {
            f: func(variants[0], b, w),
            inputs: &fixed,
            seed,
            warm: 2,
            reps: 1,
            latency,
            ticks: 0,
        };
        if cold == 0 {
            sample(&mut s, shift);
            s.reps = 4;
            let ns = sample(&mut s, shift) as f64 / 4.0 / tsc_ghz;
            s.reps = ((sample_us * 1000.0 / ns) as usize).max(1);
            s.warm = (s.reps / 8).max(1);
        } else {
            s.reps = cold;
            s.warm = 0;
        }

        let started = Instant::now();
        let mut rows: Vec<Vec<f64>> = vec![];
        let mut order: Vec<usize> = (0..variants.len()).collect();
        let stride = (len + 4096 + max_align).next_multiple_of(4096);
        let mut picks: Vec<usize> =
            (0..if cold > 0 { buffer.len / stride - 1 } else { 0 }).collect();
        for round in 0..rounds {
            if round >= min_rounds
                && started.elapsed().as_secs_f64() * 1000.0 > cell_ms * variants.len() as f64
            {
                break;
            }
            rng.shuffle(&mut order);
            // The last column is the canary: the slower one of before and after the round
            let mut row = vec![0.0; variants.len() + 1];
            let before = canary();
            for &i in &order {
                s.f = func(variants[i], b, w);
                let ticks = if cold > 0 {
                    // A fresh random set of blocks for every sample. The buffer is much larger than L2, and
                    // the blocks are flushed, so they come from memory
                    let mut chosen = vec![];
                    for k in 0..cold {
                        let j = k + rng.below(picks.len() - k);
                        picks.swap(k, j);
                        chosen.push(buffer.slice(picks[k] * stride + align, len));
                    }
                    if args.get("flush", "1") == "1" {
                        for c in &chosen {
                            for line in (0..len).step_by(64) {
                                unsafe { _mm_clflush(c.as_ptr().add(line)) };
                            }
                        }
                    }
                    let mut cs = Sample {
                        f: s.f,
                        inputs: &chosen,
                        seed,
                        warm: 0,
                        reps: cold,
                        latency: false,
                        ticks: 0,
                    };
                    sample(&mut cs, shift)
                } else {
                    sample(&mut s, shift)
                };
                row[i] = ticks as f64 / tsc_ghz / s.reps as f64;
            }
            row[variants.len()] = before.max(canary());
            rows.push(row);
        }
        write!(
            out,
            "{},{w},{seed},{len},{align},{shift},{}",
            BACKENDS[b], s.reps
        )
        .unwrap();
        for i in 0..=variants.len() {
            let xs: Vec<String> = rows.iter().map(|r| format!("{:.5}", r[i])).collect();
            write!(out, ";{}", xs.join(" ")).unwrap();
        }
        writeln!(out).unwrap();
    }
    writeln!(
        out,
        "#end core_ghz={:.3} wall_s={:.1}",
        core_ghz(tsc_ghz),
        wall.elapsed().as_secs_f64()
    )
    .unwrap();
}
