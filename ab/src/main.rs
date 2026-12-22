//! In-process A/B benchmark. `ab/ab.py` generates a workspace that links several copies of the
//! crate (two of the baseline, one of the candidate) into this binary, then runs it.
//!
//! Every round times one sample of every arm of a case, in a random order, so that the ratio of
//! two arms in a round cancels frequency changes & noisy neighbours. The raw samples are written
//! to a file, and `ab.py` does the statistics.

use std::fmt::Write as _;
use std::io::Write as _;
use std::time::{Duration, Instant};

mod machine;
use machine::{canary, opaque, start, stop};

type H64 = unsafe fn(&[u8], u64) -> u64;
type H128 = unsafe fn(&[u8], u64) -> u128;

#[derive(Clone)]
struct Arm {
    name: String,
    h64: H64,
    h128: H128,
}

macro_rules! arms_of {
    ($arms:ident, $krate:ident, $label:expr) => {
        $arms.push(Arm {
            name: format!("{}:public", $label),
            h64: $krate::hash64_with_seed,
            h128: $krate::hash128_with_seed,
        });
        #[cfg(feature = "backends")]
        for b in $krate::__bench::BACKENDS {
            $arms.push(Arm {
                name: format!("{}:{}", $label, b.name),
                h64: b.hash64,
                h128: b.hash128,
            });
        }
    };
}

#[inline(never)]
fn null64(data: &[u8], seed: u64) -> u64 {
    data.len() as u64 ^ seed
}

#[inline(never)]
fn null128(data: &[u8], seed: u64) -> u128 {
    (data.len() as u64 ^ seed).into()
}

fn all_arms() -> Vec<Arm> {
    let mut arms = vec![Arm {
        name: "null".into(),
        h64: null64,
        h128: null128,
    }];
    arms_of!(arms, xxh3_base, "base");
    arms_of!(arms, xxh3_base2, "base2");
    arms_of!(arms, xxh3_cand, "cand");
    arms
}

#[inline(always)]
fn opaque_slice(data: &[u8]) -> &[u8] {
    let ptr = opaque(data.as_ptr() as usize as u64) as usize as *const u8;
    let len = opaque(data.len() as u64) as usize;
    // SAFETY: opaque returns its argument
    unsafe { std::slice::from_raw_parts(ptr, len) }
}

macro_rules! timed_loops {
    ($fixed:ident, $mixed:ident, $f:ty, $fold:expr) => {
        // DEP: the seed of each call depends on the result of the previous one, so the calls can't
        // overlap: this measures latency. Otherwise it measures throughput
        #[inline(never)]
        fn $fixed<const DEP: bool>(f: $f, data: &[u8], seed: u64, n: u64) -> u64 {
            let zero = opaque(0);
            let mut h = 0u64;
            let t0 = start();
            for _ in 0..n {
                let s = if DEP { seed ^ (h & zero) } else { seed };
                h = opaque($fold(unsafe { f(opaque_slice(data), opaque(s)) }));
            }
            stop() - t0
        }

        #[inline(never)]
        fn $mixed<const DEP: bool>(
            f: $f,
            data: &[u8],
            lens: &[u16; 4096],
            first: usize,
            seed: u64,
            n: u64,
        ) -> u64 {
            let zero = opaque(0);
            let mut h = 0u64;
            let mut i = first;
            let t0 = start();
            for _ in 0..n {
                let s = if DEP { seed ^ (h & zero) } else { seed };
                i = (i + 1) % 4096;
                let d = &data[..lens[i] as usize];
                h = opaque($fold(unsafe { f(opaque_slice(d), opaque(s)) }));
            }
            stop() - t0
        }
    };
}

timed_loops!(fixed64, mixed64, H64, |x: u64| x);
timed_loops!(fixed128, mixed128, H128, |x: u128| (x as u64)
    ^ ((x >> 64) as u64));

struct Case {
    arms: Vec<Arm>,
    bits: u32,
    // None: random lengths, 0 to 240
    len: Option<usize>,
    seed: u64,
    offset: usize,
    dep: bool,
    n: u64,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, (self.next() % (i as u64 + 1)) as usize);
        }
    }
}

struct Input {
    buffer: Vec<u8>,
    aligned: usize,
    lens: Box<[u16; 4096]>,
}

impl Input {
    fn new(rng: &mut Rng, max: usize) -> Input {
        let buffer: Vec<u8> = (0..max + 8192).map(|_| rng.next() as u8).collect();
        let aligned = buffer.as_ptr().align_offset(4096);
        let mut lens = Box::new([0u16; 4096]);
        for len in lens.iter_mut() {
            *len = (rng.next() % 241) as u16;
        }
        Input {
            buffer,
            aligned,
            lens,
        }
    }

    fn slice(&self, offset: usize, len: usize) -> &[u8] {
        &self.buffer[self.aligned + offset..][..len]
    }
}

impl Case {
    fn sample(&self, arm: usize, input: &Input, rng: &mut Rng, n: u64) -> u64 {
        let arm = &self.arms[arm];
        let seed = self.seed;
        if let Some(len) = self.len {
            let data = input.slice(self.offset, len);
            match (self.bits, self.dep) {
                (64, false) => fixed64::<false>(arm.h64, data, seed, n),
                (64, true) => fixed64::<true>(arm.h64, data, seed, n),
                (_, false) => fixed128::<false>(arm.h128, data, seed, n),
                (_, true) => fixed128::<true>(arm.h128, data, seed, n),
            }
        } else {
            let data = input.slice(self.offset, 240);
            let lens = &input.lens;
            // The arms of a round start at different places, so none benefits from the branch
            // predictor having just seen the same lengths
            let i = (rng.next() % 4096) as usize;
            match (self.bits, self.dep) {
                (64, false) => mixed64::<false>(arm.h64, data, lens, i, seed, n),
                (64, true) => mixed64::<true>(arm.h64, data, lens, i, seed, n),
                (_, false) => mixed128::<false>(arm.h128, data, lens, i, seed, n),
                (_, true) => mixed128::<true>(arm.h128, data, lens, i, seed, n),
            }
        }
    }

    fn calibrate(&mut self, input: &Input, rng: &mut Rng, target: u64) {
        let mut n = 1;
        loop {
            let ticks = (0..3).map(|_| self.sample(0, input, rng, n)).min().unwrap();
            if ticks >= target / 2 {
                self.n = (n * target / ticks.max(1)).max(1);
                return;
            }
            n *= 2;
        }
    }

    fn json(&self) -> String {
        let mut s = String::new();
        let arms: Vec<String> = self.arms.iter().map(|a| format!("{:?}", a.name)).collect();
        write!(
            s,
            r#"{{"arms":[{}],"bits":{},"len":{},"seed":{},"offset":{},"mode":"{}","n":{}}}"#,
            arms.join(","),
            self.bits,
            self.len.map_or("\"mixed\"".into(), |l| l.to_string()),
            self.seed,
            self.offset,
            if self.dep { "lat" } else { "tput" },
            self.n,
        )
        .unwrap();
        s
    }
}

fn count(cases: &[Case], input: &Input, out: &mut impl std::io::Write) {
    for case in cases {
        let Some(len) = case.len else { continue };
        let data = input.slice(case.offset, len);
        let counts: Vec<String> = case
            .arms
            .iter()
            .map(|arm| {
                let (steps, overhead) = if case.bits == 64 {
                    // Once for the runtime detection to initialize
                    unsafe { (arm.h64)(data, case.seed) };
                    let null = machine::steps(|| null64(opaque_slice(data), opaque(case.seed)));
                    let steps = machine::steps(|| unsafe {
                        (arm.h64)(opaque_slice(data), opaque(case.seed))
                    });
                    (steps, null)
                } else {
                    unsafe { (arm.h128)(data, case.seed) };
                    let null =
                        machine::steps(|| null128(opaque_slice(data), opaque(case.seed)) as u64);
                    let steps = machine::steps(|| unsafe {
                        (arm.h128)(opaque_slice(data), opaque(case.seed)) as u64
                    });
                    (steps, null)
                };
                // The null function is 4 or so instructions; report the count around the call
                (steps - overhead).to_string()
            })
            .collect();
        writeln!(
            out,
            "{{\"case\":{},\"steps\":[{}]}}",
            case.json(),
            counts.join(",")
        )
        .unwrap();
    }
}

// A single call, after running something else for a while
fn isolated(cases: &[Case], input: &Input, rng: &mut Rng, rounds: usize, gap: &str, w: &mut Raw) {
    let mut order: Vec<usize> = (0..cases.len()).collect();
    let (kind, us) = gap.split_once(':').unwrap();
    let us: u64 = us.parse().unwrap();
    let ticks = (us as f64 * w.ticks_per_ns * 1000.0) as u64;
    for round in 0..rounds {
        rng.shuffle(&mut order);
        for &c in &order {
            let case = &cases[c];
            let mut arms: Vec<usize> = (0..case.arms.len()).collect();
            rng.shuffle(&mut arms);
            w.set(c, round, arms.len(), canary() as f64);
            for arm in arms {
                match kind {
                    "sleep" => std::thread::sleep(Duration::from_micros(us)),
                    "spin" => {
                        let t = start();
                        while start() - t < ticks {
                            // Scalar integer work
                            opaque(rng.next());
                        }
                    }
                    _ => panic!("unknown --gap {gap}"),
                }
                // Only the warm-up of the vector units should differ, not cache misses
                let data = input.slice(case.offset, case.len.unwrap());
                opaque(data.iter().step_by(8).map(|&x| u64::from(x)).sum());
                let t = case.sample(arm, input, rng, case.n);
                w.set(c, round, arm, t as f64 / case.n as f64);
            }
        }
    }
}

// Alternates one call with a lot of scalar work, and reports the time of both together. Unlike the
// other modes, this includes the cost of a lower frequency to the code around the call. Compare with
// the null arm, which is the scalar work only
fn sparse(cases: &[Case], input: &Input, rng: &mut Rng, rounds: usize, work: usize, w: &mut Raw) {
    // Longer than it takes the CPU to change its frequency
    let settle = (w.ticks_per_ns * 1e6) as u64;
    let mut order: Vec<usize> = (0..cases.len()).collect();
    for round in 0..rounds {
        rng.shuffle(&mut order);
        for &c in &order {
            let case = &cases[c];
            let mut arms: Vec<usize> = (0..case.arms.len()).collect();
            rng.shuffle(&mut arms);
            for arm in arms {
                let mut iterations = 0u64;
                let mut least = u64::MAX;
                let begin = start();
                let mut measured = 0;
                loop {
                    let now = start();
                    if measured == 0 && now - begin >= settle {
                        measured = now;
                        iterations = 0;
                    }
                    if measured != 0 && now - measured >= settle {
                        let ticks = (now - measured) as f64 / iterations as f64;
                        w.set(c, round, arm, ticks);
                        break;
                    }
                    case.sample(arm, input, rng, 1);
                    for _ in 0..work {
                        least = least.min(canary());
                    }
                    iterations += 1;
                }
                if case.arms[arm].name == "null" {
                    w.set(c, round, case.arms.len(), least as f64);
                }
            }
        }
    }
}

struct Raw {
    ticks_per_ns: f64,
    rounds: usize,
    starts: Vec<usize>,
    arms: Vec<usize>,
    data: Vec<f32>,
}

impl Raw {
    fn new(cases: &[Case], rounds: usize, ticks_per_ns: f64) -> Raw {
        let mut starts = vec![];
        let mut total = 0;
        for case in cases {
            starts.push(total);
            total += rounds * (case.arms.len() + 1);
        }
        // The last column is the canary
        let arms = cases.iter().map(|c| c.arms.len() + 1).collect();
        Raw {
            ticks_per_ns,
            rounds,
            starts,
            arms,
            data: vec![0.0; total],
        }
    }

    fn set(&mut self, case: usize, round: usize, arm: usize, ticks: f64) {
        let i = self.starts[case] + round * self.arms[case] + arm;
        self.data[i] = (ticks / self.ticks_per_ns) as f32;
    }

    fn write(&self, path: &str, cases: &[Case]) {
        let json: Vec<String> = cases.iter().map(Case::json).collect();
        std::fs::write(
            format!("{path}.json"),
            format!(
                "{{\"rounds\":{},\"cases\":[{}]}}",
                self.rounds,
                json.join(",\n")
            ),
        )
        .unwrap();
        let bytes: Vec<u8> = self.data.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(format!("{path}.f32"), bytes).unwrap();
    }
}

fn ticks_per_ns() -> f64 {
    let (t, i) = (start(), Instant::now());
    while i.elapsed() < Duration::from_millis(50) {}
    let (t1, d) = (stop(), i.elapsed());
    (t1 - t) as f64 / d.as_nanos() as f64
}

fn main() {
    let mut options = std::collections::HashMap::new();
    let args: Vec<String> = std::env::args().skip(1).collect();
    for pair in args.chunks_exact(2) {
        options.insert(
            pair[0].trim_start_matches("--").to_string(),
            pair[1].clone(),
        );
    }
    let get = |name: &str, default: &str| options.get(name).cloned().unwrap_or(default.into());
    if let Some(mask) = options.get("mask") {
        machine::mask_cpu(mask);
    }

    let available = all_arms();
    let mode = get("mode", "time");
    let mut cases = vec![];
    for group in get("groups", "base:public,base2:public,cand:public").split(';') {
        let arms: Vec<Arm> = group
            .split(',')
            .map(|name| {
                let arm = available.iter().find(|a| a.name == name);
                arm.unwrap_or_else(|| panic!("no arm {name}")).clone()
            })
            .collect();
        for len in get("lens", "241").split(',') {
            for bits in get("bits", "64,128").split(',') {
                for seed in get("seeds", "0,11400714819323198485").split(',') {
                    for offset in get("offsets", "0,3").split(',') {
                        for dep in get("deps", "tput").split(',') {
                            cases.push(Case {
                                arms: arms.clone(),
                                bits: bits.parse().unwrap(),
                                len: (len != "mixed").then(|| len.parse().unwrap()),
                                seed: seed.parse().unwrap(),
                                offset: offset.parse().unwrap(),
                                dep: dep == "lat",
                                n: 1,
                            });
                        }
                    }
                }
            }
        }
    }

    let mut rng = Rng(std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos() as u64 | 1);
    let max = cases
        .iter()
        .filter_map(|c| c.len)
        .max()
        .unwrap_or(0)
        .max(240);
    let input = Input::new(&mut rng, max + 64);

    // Every implementation must give the same hash, whatever is being measured
    for case in &cases {
        let data = input.slice(case.offset, case.len.unwrap_or(239));
        let mut hashes = vec![];
        for arm in case.arms.iter().filter(|a| a.name != "null") {
            // SAFETY: --groups lists only implementations the CPU supports
            hashes.push(unsafe { ((arm.h64)(data, case.seed), (arm.h128)(data, case.seed)) });
        }
        assert!(hashes.iter().all(|h| *h == hashes[0]), "{}", case.json());
    }

    if mode == "canary" {
        let ticks_per_ns = ticks_per_ns();
        let mut t: Vec<u64> = (0..30_000).map(|_| canary()).collect();
        t.sort_unstable();
        let at = |q: f64| t[(q * (t.len() - 1) as f64) as usize] as f64 / ticks_per_ns;
        println!(
            "{:.1} {:.1} {:.1} {:.1}",
            at(0.05),
            at(0.25),
            at(0.5),
            at(0.95)
        );
        return;
    }
    if mode == "count" {
        count(&cases, &input, &mut std::io::stdout().lock());
        return;
    }

    let out = get("out", "/dev/null");
    let ticks_per_ns = ticks_per_ns();
    let target = (get("sample-us", "10").parse::<f64>().unwrap() * 1000.0 * ticks_per_ns) as u64;
    let rounds: usize = get("rounds", "500").parse().unwrap();
    let mut raw = Raw::new(&cases, rounds, ticks_per_ns);

    if mode == "isolated" {
        let n = get("calls", "1").parse().unwrap();
        cases.iter_mut().for_each(|c| c.n = n);
        isolated(
            &cases,
            &input,
            &mut rng,
            rounds,
            &get("gap", "spin:100"),
            &mut raw,
        );
        raw.write(&out, &cases);
        return;
    }

    if mode == "sparse" {
        let work = get("work", "10").parse().unwrap();
        sparse(&cases, &input, &mut rng, rounds, work, &mut raw);
        raw.write(&out, &cases);
        return;
    }

    for case in &mut cases {
        case.calibrate(&input, &mut rng, target);
    }
    // Each case is measured in many short passes spread over the whole run, so that a slow period
    // of the machine doesn't hit all the samples of one case
    let per_pass = 25;
    let quiet = get("quiet-ns", "inf").parse::<f64>().unwrap() * ticks_per_ns;
    let mut retries = get("retries", "8").parse::<usize>().unwrap() * rounds * cases.len();
    let mut order: Vec<usize> = (0..cases.len()).collect();
    let mut round = 0;
    while round < rounds {
        rng.shuffle(&mut order);
        let end = (round + per_pass).min(rounds);
        for &c in &order {
            let case = &cases[c];
            let mut arms: Vec<usize> = (0..case.arms.len()).collect();
            // Warm up the caches & branch predictors
            for &arm in &arms {
                case.sample(arm, &input, &mut rng, case.n);
            }
            let mut before = canary();
            for r in round..end {
                loop {
                    rng.shuffle(&mut arms);
                    for &arm in &arms {
                        let ticks = case.sample(arm, &input, &mut rng, case.n);
                        raw.set(c, r, arm, ticks as f64 / case.n as f64);
                    }
                    let after = canary();
                    let slowest = before.max(after);
                    before = after;
                    raw.set(c, r, case.arms.len(), slowest as f64);
                    // ab.py drops the slow rounds that are left once the retries run out
                    if slowest as f64 <= quiet || retries == 0 {
                        break;
                    }
                    retries -= 1;
                }
            }
        }
        round = end;
    }
    raw.write(&out, &cases);
    std::io::stdout().flush().unwrap();
}
