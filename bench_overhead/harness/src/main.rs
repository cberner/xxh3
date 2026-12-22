// Times several versions of the crate against each other in one process. See ../README.md
//
// Every version ("variant") is linked in as crates of its own, and every call goes through a
// function pointer from the same few loops, so the variants share all of the code around the
// function being measured

use std::arch::asm;
use std::arch::x86_64::{__rdtscp, _mm_lfence, _rdtsc};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

type F64 = unsafe fn(&[u8], u64) -> u64;
type F128 = unsafe fn(&[u8], u64) -> u128;

#[derive(Clone, Copy)]
enum Func {
    H64(F64),
    H128(F128),
    // Calls both, one after the other
    Both(F64, F128),
}

struct Entry {
    variant: String,
    backend: &'static str,
    func: Func,
    // Set if the function takes the address of a state created by this function, not a seed
    new_state: Option<F64>,
    // Set if the function ignores the seed, and always uses 0
    unseeded: bool,
}

include!("variants.rs");

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    // Back to back calls, which the CPU overlaps as much as it can
    Tput,
    // An lfence after each call, so it finishes before the next one starts
    Serial,
    // Like Tput, with a new random length for each call
    Mix,
    // Like Tput, but executes 48KiB of nops before each call, to evict the function from the L1i
    Icache,
}

// 48KiB, 1.5x the L1i
core::arch::global_asm!(
    ".globl overhead_icache_filler",
    ".p2align 6",
    "overhead_icache_filler:",
    ".rept 6144",
    ".byte 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0",
    ".endr",
    "ret",
);
unsafe extern "C" {
    fn overhead_icache_filler();
}

macro_rules! call_loop {
    ($n:expr, $after:expr, $data:expr, $seed:expr, $($f:expr),+) => {
        for _ in 0..$n {
            $( black_box(unsafe { $f(black_box($data), black_box($seed)) }); )+
            $after;
        }
    };
}

#[inline(never)]
fn run_tput(f: Func, data: &[u8], seed: u64, n: usize) {
    match f {
        Func::H64(f) => call_loop!(n, (), data, seed, f),
        Func::H128(f) => call_loop!(n, (), data, seed, f),
        Func::Both(f, g) => call_loop!(n, (), data, seed, f, g),
    }
}

#[inline(never)]
fn run_serial(f: Func, data: &[u8], seed: u64, n: usize) {
    match f {
        Func::H64(f) => call_loop!(n, unsafe { _mm_lfence() }, data, seed, f),
        Func::H128(f) => call_loop!(n, unsafe { _mm_lfence() }, data, seed, f),
        Func::Both(f, g) => call_loop!(n, unsafe { _mm_lfence() }, data, seed, f, g),
    }
}

#[inline(never)]
fn run_icache(f: Func, data: &[u8], seed: u64, n: usize) {
    match f {
        Func::H64(f) => call_loop!(n, unsafe { overhead_icache_filler() }, data, seed, f),
        Func::H128(f) => call_loop!(n, unsafe { overhead_icache_filler() }, data, seed, f),
        Func::Both(f, g) => call_loop!(n, unsafe { overhead_icache_filler() }, data, seed, f, g),
    }
}

#[inline(never)]
fn run_mix(f: Func, data: &[u8], seed: u64, lens: &[u32]) {
    macro_rules! mix {
        ($($f:expr),+) => {
            for &len in lens {
                let data = &data[..len as usize];
                $( black_box(unsafe { $f(black_box(data), black_box(seed)) }); )+
            }
        };
    }
    match f {
        Func::H64(f) => mix!(f),
        Func::H128(f) => mix!(f),
        Func::Both(f, g) => mix!(f, g),
    }
}

// Runs f with the stack 16 * index bytes lower than usual. The generated secret is on the stack,
// and whether it straddles cache lines depends on the alignment of the stack
fn with_stack_offset(index: usize, f: &mut dyn FnMut()) {
    #[inline(never)]
    fn pad<const N: usize>(f: &mut dyn FnMut()) {
        let mut space = [0u8; N];
        black_box(&mut space);
        f();
        black_box(&mut space);
    }
    match index {
        0 => pad::<16>(f),
        1 => pad::<32>(f),
        2 => pad::<48>(f),
        _ => pad::<64>(f),
    }
}

fn start() -> u64 {
    unsafe {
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

fn ticks_per_ns() -> f64 {
    let (i, t) = (Instant::now(), start());
    while i.elapsed().as_millis() < 100 {}
    let (ns, ticks) = (i.elapsed().as_nanos(), stop() - t);
    ticks as f64 / ns as f64
}

// Page aligned
struct Buffer {
    storage: Vec<u8>,
    start: usize,
}

impl Buffer {
    fn new(len: usize, rng: &mut Rng) -> Self {
        let storage: Vec<u8> = (0..len + 4096).map(|_| rng.next() as u8).collect();
        let start = storage.as_ptr().align_offset(4096);
        Self { storage, start }
    }
    fn slice(&self, offset: usize, len: usize) -> &[u8] {
        &self.storage[self.start + offset..][..len]
    }
}

#[derive(Clone)]
struct Cell {
    backend: String,
    function: String,
    seed: u64,
    // Lengths from min to max, which are the same except in Mode::Mix
    min: usize,
    max: usize,
    align: usize,
    mode: Mode,
}

impl Cell {
    fn label(&self) -> String {
        let len = if self.min == self.max {
            format!("{}", self.min)
        } else {
            format!("{}-{}", self.min, self.max)
        };
        let mode = format!("{:?}", self.mode).to_lowercase();
        let (backend, function, seed, align) =
            (&self.backend, &self.function, self.seed, self.align);
        format!("{backend}\t{function}\t{seed}\t{len}\t{align}\t{mode}")
    }
}

struct Candidate {
    variant: String,
    func: Func,
    seed: u64,
}

fn candidates(entries: &[Entry], cell: &Cell, only: Option<&Vec<String>>) -> Vec<Candidate> {
    let mut result: Vec<Candidate> = vec![];
    let matching = |e: &&Entry| {
        e.backend == cell.backend
            && (!e.unseeded || cell.seed == 0)
            && only.is_none_or(|o| o.contains(&e.variant))
    };
    for e in entries.iter().filter(matching) {
        let func = match (cell.function.as_str(), e.func) {
            ("64", Func::H64(_)) | ("128", Func::H128(_)) => e.func,
            ("both", Func::H64(f)) => {
                let other = entries.iter().filter(matching).find_map(|o| match o.func {
                    Func::H128(g) if o.variant == e.variant => Some(g),
                    _ => None,
                });
                Func::Both(f, other.unwrap())
            }
            _ => continue,
        };
        let seed = match e.new_state {
            Some(new_state) => unsafe { new_state(&[], cell.seed) },
            None => cell.seed,
        };
        result.push(Candidate {
            variant: e.variant.clone(),
            func,
            seed,
        });
    }
    result
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    f64::midpoint(values[(n - 1) / 2], values[n / 2])
}

struct Options(BTreeMap<String, Vec<String>>);

impl Options {
    fn list(&self, name: &str, default: &str) -> Vec<String> {
        let default = || default.split(',').map(String::from).collect();
        self.0.get(name).cloned().unwrap_or_else(default)
    }
    fn number(&self, name: &str, default: &str) -> usize {
        self.list(name, default)[0].parse().unwrap()
    }
}

fn cells(options: &Options) -> Vec<Cell> {
    let mut cells = vec![];
    for backend in options.list("backend", "avx512,avx2,generic,public") {
        for function in options.list("fn", "64,128") {
            for seed in options.list("seed", "0,1") {
                for len in options.list("len", "241,1024,4096") {
                    let (min, max) = len.split_once('-').unwrap_or((&len, &len));
                    for align in options.list("align", "0,1,8") {
                        for mode in options.list("mode", "tput") {
                            let mode = match mode.as_str() {
                                "tput" => Mode::Tput,
                                "serial" => Mode::Serial,
                                "mix" => Mode::Mix,
                                "icache" => Mode::Icache,
                                _ => panic!("unknown mode"),
                            };
                            assert!((min == max) == (mode != Mode::Mix));
                            cells.push(Cell {
                                backend: backend.clone(),
                                function: function.clone(),
                                seed: seed.parse().unwrap(),
                                min: min.parse().unwrap(),
                                max: max.parse().unwrap(),
                                align: align.parse().unwrap(),
                                mode,
                            });
                        }
                    }
                }
            }
        }
    }
    cells
}

const MIX_CALLS: usize = 256;

fn measure(entries: &[Entry], options: &Options, only: Option<&Vec<String>>) {
    let rounds = options.number("rounds", "40");
    let sample_ns = options.number("ns", "8000") as f64;
    let mut rng = Rng(options.number("rng", "1") as u64);
    let mut cells = cells(options);
    let max_len = cells.iter().map(|c| c.max).max().unwrap();
    let buffer = Buffer::new(max_len + 8192, &mut rng);
    let ticks_per_ns = ticks_per_ns();
    rng.shuffle(&mut cells);

    let mut out = String::new();
    for cell in &cells {
        let candidates = candidates(entries, cell, only);
        let Some(base) = candidates.iter().position(|c| c.variant == "base") else {
            continue;
        };
        let run = |c: &Candidate, data: &[u8], n: usize, lens: &[u32]| match cell.mode {
            Mode::Tput => run_tput(c.func, data, c.seed, n),
            Mode::Serial => run_serial(c.func, data, c.seed, n),
            Mode::Icache => run_icache(c.func, data, c.seed, n),
            Mode::Mix => run_mix(c.func, data, c.seed, &lens[..n]),
        };
        let random_lens = |rng: &mut Rng| -> Vec<u32> {
            let len = |_| (cell.min + rng.below(cell.max - cell.min + 1)) as u32;
            (0..MIX_CALLS).map(len).collect()
        };

        // How many calls take about sample_ns
        let data = buffer.slice(cell.align, cell.max);
        let lens = random_lens(&mut rng);
        run(&candidates[base], data, 32, &lens);
        let mut times: Vec<f64> = (0..5)
            .map(|_| {
                let t = start();
                run(&candidates[base], data, 4, &lens);
                (stop() - t) as f64 / 4.0 / ticks_per_ns
            })
            .collect();
        let call_ns = median(&mut times);
        let mut n = ((sample_ns / call_ns) as usize).max(1);
        let mut warm_up = if n > 1 { (n / 8).max(2) } else { 0 };
        if cell.mode == Mode::Mix {
            n = MIX_CALLS;
            warm_up = MIX_CALLS / 4;
        }

        let mut samples = vec![Vec::with_capacity(rounds); candidates.len()];
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        for _ in 0..rounds {
            // Everything random is the same for all of the variants in a round
            let offset = cell.align + 64 * rng.below(64);
            let data = buffer.slice(offset, cell.max);
            let (warm_up_lens, lens) = (random_lens(&mut rng), random_lens(&mut rng));
            let stack = rng.below(4);
            rng.shuffle(&mut order);
            for &i in &order {
                let mut ticks = 0;
                with_stack_offset(stack, &mut || {
                    run(&candidates[i], data, warm_up, &warm_up_lens);
                    let t = start();
                    run(&candidates[i], data, n, &lens);
                    ticks = stop() - t;
                });
                samples[i].push(ticks as f64 / n as f64 / ticks_per_ns);
            }
        }

        for (i, c) in candidates.iter().enumerate() {
            let paired = || samples[i].iter().zip(&samples[base]);
            let ns = median(&mut samples[i].clone());
            let ratio = median(&mut paired().map(|(c, b)| c / b).collect::<Vec<_>>());
            let delta = median(&mut paired().map(|(c, b)| c - b).collect::<Vec<_>>());
            let label = cell.label();
            writeln!(
                out,
                "{label}\t{}\t{ns:.4}\t{ratio:.6}\t{delta:.4}",
                c.variant
            )
            .unwrap();
        }
    }
    std::fs::write(&options.list("out", "/dev/stdout")[0], out).unwrap();
}

// Checks that every variant returns what base does
fn verify(entries: &[Entry], options: &Options) {
    let mut rng = Rng(7);
    let buffer = Buffer::new((1 << 20) + 8192, &mut rng);
    let mut lens: Vec<usize> = (0..=3 * 1024 + 130).collect();
    lens.extend([4095, 4096, 4097, 16384, 65536, 1 << 20, (1 << 20) + 1]);
    let mut checks = 0;
    for cell in cells(options) {
        for seed in [0, 1, 0x9e37_79b9_7f4a_7c15, u64::MAX] {
            let cell = Cell {
                seed,
                ..cell.clone()
            };
            let candidates = candidates(entries, &cell, None);
            let base = candidates.iter().find(|c| c.variant == "base").unwrap();
            for &len in lens
                .iter()
                .filter(|l| cell.backend == "public" || **l > 240)
            {
                for align in [0, 1, 8, 63] {
                    let data = buffer.slice(align, len);
                    let hash = |c: &Candidate| match c.func {
                        Func::H64(f) => u128::from(unsafe { f(data, c.seed) }),
                        Func::H128(f) => unsafe { f(data, c.seed) },
                        Func::Both(..) => unreachable!(),
                    };
                    for c in &candidates {
                        let context = format!("{} {} len={len}", c.variant, cell.label());
                        assert_eq!(hash(c), hash(base), "{context}");
                        checks += 1;
                    }
                }
            }
        }
    }
    println!("verified {checks} hashes");
}

// Counts the instructions a call executes, by single stepping through it. Unlike valgrind, that
// supports AVX-512
mod single_step {
    use super::*;

    static mut TARGET: usize = 0;
    static mut RETURN: usize = 0;
    // 0: not reached the function yet, 1: in the function, 2: returned
    static mut STATE: u8 = 0;
    static mut COUNT: usize = 0;
    static mut TRACE: [usize; 1 << 16] = [0; 1 << 16];

    extern "C" fn on_trap(_: i32, _: *mut libc::siginfo_t, context: *mut libc::c_void) {
        unsafe {
            let registers = &(*context.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
            let rip = registers[libc::REG_RIP as usize] as usize;
            if STATE == 0 && rip == TARGET {
                STATE = 1;
                RETURN = *(registers[libc::REG_RSP as usize] as *const usize);
            } else if STATE == 1 && rip == RETURN {
                STATE = 2;
            }
            if STATE == 1 {
                if COUNT < 1 << 16 {
                    TRACE[COUNT] = rip;
                }
                COUNT += 1;
            }
        }
    }

    pub fn install() {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_trap as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO;
            assert_eq!(
                libc::sigaction(libc::SIGTRAP, &action, std::ptr::null_mut()),
                0
            );
        }
    }

    // The number of instructions, and of distinct 64 byte lines of code they're in
    pub fn count(f: Func, data: &[u8], seed: u64) -> (usize, usize) {
        let target = match f {
            Func::H64(f) => f as usize,
            Func::H128(f) => f as usize,
            Func::Both(..) => unreachable!(),
        };
        unsafe {
            TARGET = target;
            STATE = 0;
            COUNT = 0;
            asm!("pushfq", "or qword ptr [rsp], 0x100", "popfq");
            run_tput(f, data, seed, 1);
            asm!("pushfq", "and qword ptr [rsp], -257", "popfq");
            let (state, count) = (STATE, COUNT);
            assert_eq!(state, 2);
            let mut lines: Vec<usize> = (0..count.min(1 << 16)).map(|i| TRACE[i] / 64).collect();
            lines.sort_unstable();
            lines.dedup();
            (count, lines.len())
        }
    }
}

// Valgrind's client requests. This does nothing when it isn't running under valgrind
fn callgrind_request(request: u64, argument: *const u8) {
    let arguments = [0x4354_0000 + request, argument as u64, 0, 0, 0, 0];
    unsafe {
        asm!(
            "rol rdi, 3", "rol rdi, 13", "rol rdi, 61", "rol rdi, 51", "xchg rbx, rbx",
            inout("rax") arguments.as_ptr() => _, inout("rdx") 0u64 => _,
        );
    }
}

#[inline(never)]
unsafe fn nothing64(_: &[u8], _: u64) -> u64 {
    0
}

#[inline(never)]
unsafe fn nothing128(_: &[u8], _: u64) -> u128 {
    0
}

// Not inlined, so that the instructions it adds to the count are always the same
#[inline(never)]
fn valgrind(f: Func, data: &[u8], seed: u64, name: &str) {
    let name = format!("{name}\0");
    callgrind_request(1, std::ptr::null()); // zero the counts
    run_tput(f, data, seed, 1);
    callgrind_request(3, name.as_ptr()); // write them to a file, with this name
}

fn count(entries: &[Entry], options: &Options, only: Option<&Vec<String>>, callgrind: bool) {
    let cells = cells(options);
    let max_len = cells.iter().map(|c| c.max).max().unwrap();
    let buffer = Buffer::new(max_len + 8192, &mut Rng(1));
    if !callgrind {
        single_step::install();
    }
    if callgrind {
        for _ in 0..2 {
            valgrind(Func::H64(black_box(nothing64)), &[], 0, "nothing\t64");
            valgrind(Func::H128(black_box(nothing128)), &[], 0, "nothing\t128");
        }
    }
    for cell in &cells {
        for c in candidates(entries, cell, only) {
            let data = buffer.slice(cell.align, cell.max);
            // The first call also initializes the detected CPU features and the PLT
            run_tput(c.func, data, c.seed, 1);
            let name = format!("{}\t{}", cell.label(), c.variant);
            if callgrind {
                valgrind(c.func, data, c.seed, &name);
            } else {
                let (instructions, lines) = single_step::count(c.func, data, c.seed);
                println!("{name}\t{instructions}\t{lines}");
            }
        }
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().expect("command");
    let options = Options(
        arguments
            .map(|a| {
                let (name, values) = a.split_once('=').expect("name=value,value");
                (
                    name.to_string(),
                    values.split(',').map(String::from).collect(),
                )
            })
            .collect(),
    );
    let entries = entries();
    let only = options.0.get("variants");
    match command.as_str() {
        "measure" => measure(&entries, &options, only),
        "verify" => verify(&entries, &options),
        "count" => count(&entries, &options, only, false),
        "callgrind" => count(&entries, &options, only, true),
        _ => panic!("unknown command"),
    }
}
