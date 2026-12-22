//! The parts of the benchmark that depend on the target: timing, the canary, and, only on x86-64
//! Linux, counting instructions & hiding CPU features

#[cfg(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64"))]
use std::arch::asm;

#[cfg(target_arch = "x86")]
use std::arch::x86 as arch;
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64 as arch;

// Cheaper than std's black_box, which goes through memory
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
pub fn opaque(mut x: u64) -> u64 {
    // SAFETY: empty
    unsafe { asm!("/* {0} */", inout(reg) x, options(pure, nomem, nostack, preserves_flags)) };
    x
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
#[inline(always)]
pub fn opaque(x: u64) -> u64 {
    std::hint::black_box(x)
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[inline(always)]
pub fn start() -> u64 {
    // SAFETY: SSE2 is part of the target
    unsafe {
        arch::_mm_lfence();
        let t = arch::_rdtsc();
        arch::_mm_lfence();
        t
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[inline(always)]
pub fn stop() -> u64 {
    let mut aux = 0;
    // SAFETY: every CPU with SSE2 this is likely to run on has RDTSCP
    unsafe {
        let t = arch::__rdtscp(&mut aux);
        arch::_mm_lfence();
        t
    }
}

// In ns. Some clocks tick only every 40 ns or so: use a longer --sample-us there
#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
#[inline(always)]
pub fn start() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
#[inline(always)]
pub fn stop() -> u64 {
    start()
}

// The time of a fixed amount of scalar work that keeps every integer port busy. If it's slower than
// usual, something else is using this core (its other hyperthread, for example), which changes not
// only the time of the arms but also the ratios between them, as they compete for ports
#[inline(never)]
pub fn canary() -> u64 {
    let t0 = start();
    #[cfg(target_arch = "x86_64")]
    // SAFETY: only changes registers it declares
    unsafe {
        asm!(
            "2:",
            ".rept 50",
            "add {a}, 1", "add {b}, 1", "add {c}, 1", "add {d}, 1", "add {e}, 1",
            ".endr",
            "dec {n:e}",
            "jnz 2b",
            a = inout(reg) 0u64 => _, b = inout(reg) 0u64 => _, c = inout(reg) 0u64 => _,
            d = inout(reg) 0u64 => _, e = inout(reg) 0u64 => _, n = inout(reg) 60 => _,
            options(nomem, nostack),
        );
    }
    #[cfg(target_arch = "x86")]
    // SAFETY: only changes registers it declares
    unsafe {
        asm!(
            "2:",
            ".rept 50",
            "add {a}, 1", "add {b}, 1", "add {c}, 1", "add {d}, 1", "nop",
            ".endr",
            "dec {n}",
            "jnz 2b",
            a = inout(reg) 0u32 => _, b = inout(reg) 0u32 => _, c = inout(reg) 0u32 => _,
            d = inout(reg) 0u32 => _, n = inout(reg) 60 => _,
            options(nomem, nostack),
        );
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: only changes registers it declares
    unsafe {
        asm!(
            "2:",
            ".rept 50",
            "add {a}, {a}, #1", "add {b}, {b}, #1", "add {c}, {c}, #1", "add {d}, {d}, #1",
            ".endr",
            "subs {n:w}, {n:w}, #1",
            "b.ne 2b",
            a = inout(reg) 0u64 => _, b = inout(reg) 0u64 => _, c = inout(reg) 0u64 => _,
            d = inout(reg) 0u64 => _, n = inout(reg) 60 => _,
            options(nomem, nostack),
        );
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let mut x = [1u64, 2, 3, 4, 5];
        for i in 0..opaque(1500) {
            for x in &mut x {
                *x = x.rotate_left(1).wrapping_add(i);
            }
        }
        opaque(x.iter().sum());
    }
    stop() - t0
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub use linux::{mask_cpu, steps};

#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
pub fn mask_cpu(_: &str) {
    unimplemented!("only on x86-64 Linux")
}

#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
pub fn steps(_: impl FnOnce() -> u64) -> u64 {
    unimplemented!("only on x86-64 Linux")
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod linux {
    use super::{arch::__cpuid, opaque};
    use std::arch::asm;
    use std::sync::atomic::{AtomicU64, Ordering};

    // CPUID masking: makes the CPUID instruction fault, and emulates it with feature bits removed, so
    // that std's feature detection takes the path of a CPU without them
    static MASK_LEAF7_EBX: AtomicU64 = AtomicU64::new(0);
    const ARCH_SET_CPUID: i32 = 0x1012;

    unsafe fn set_cpuid(enabled: u64) -> i64 {
        unsafe { libc::syscall(libc::SYS_arch_prctl, ARCH_SET_CPUID, enabled) }
    }

    extern "C" fn on_segv(_: i32, _: *mut libc::siginfo_t, context: *mut libc::c_void) {
        unsafe {
            let regs = &mut (*context.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
            let rip = regs[libc::REG_RIP as usize] as *const [u8; 2];
            if *rip != [0x0f, 0xa2] {
                libc::_exit(99);
            }
            set_cpuid(1);
            let leaf = regs[libc::REG_RAX as usize] as u32;
            let sub = regs[libc::REG_RCX as usize] as u32;
            let mut r = super::arch::__cpuid_count(leaf, sub);
            if leaf == 7 && sub == 0 {
                r.ebx &= !(MASK_LEAF7_EBX.load(Ordering::Relaxed) as u32);
            }
            set_cpuid(0);
            regs[libc::REG_RAX as usize] = r.eax.into();
            regs[libc::REG_RBX as usize] = r.ebx.into();
            regs[libc::REG_RCX as usize] = r.ecx.into();
            regs[libc::REG_RDX as usize] = r.edx.into();
            regs[libc::REG_RIP as usize] += 2;
        }
    }

    pub fn mask_cpu(mask: &str) {
        let bits = match mask {
            // The AVX-512 subfeatures don't matter: the crate only tests avx512f
            "avx512" => 1 << 16,
            "avx2" => (1 << 16) | (1 << 5),
            _ => panic!("unknown --mask {mask}"),
        };
        MASK_LEAF7_EBX.store(bits, Ordering::Relaxed);
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_segv as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_NODEFER;
            assert_eq!(
                libc::sigaction(libc::SIGSEGV, &action, std::ptr::null_mut()),
                0
            );
            assert_eq!(set_cpuid(0), 0, "no CPUID faulting on this CPU");
            // Initializes std's cache of the features
            assert!(!is_x86_feature_detected!("avx512f"));
            assert_eq!(is_x86_feature_detected!("avx2"), mask == "avx512");
            __cpuid(0);
            assert_eq!(set_cpuid(1), 0);
        }
    }

    // Instruction counts, by single stepping. Unlike valgrind, this runs AVX-512 code
    static STEPS: AtomicU64 = AtomicU64::new(0);

    extern "C" fn on_trap(_: i32) {
        STEPS.store(STEPS.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
    }

    #[inline(never)]
    pub fn steps(f: impl FnOnce() -> u64) -> u64 {
        STEPS.store(0, Ordering::Relaxed);
        unsafe {
            libc::signal(libc::SIGTRAP, on_trap as extern "C" fn(i32) as usize);
            asm!("pushfq", "or qword ptr [rsp], 0x100", "popfq");
            let h = f();
            asm!("pushfq", "and qword ptr [rsp], ~0x100", "popfq");
            opaque(h);
        }
        STEPS.load(Ordering::Relaxed)
    }
}
