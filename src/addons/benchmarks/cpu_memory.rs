//! The CPU and memory tests.

use super::*;

/// How long each CPU phase runs.
pub(super) const CPU_SECONDS: f64 = 2.0;
/// The memory test copies a block of this size this many times.
pub(super) const MEMORY_BLOCK: usize = 256 * 1024 * 1024;
pub(super) const MEMORY_ROUNDS: usize = 8;

/// One unit of CPU work: mixed integer and floating-point math.
fn cpu_work(iters: u64) -> f64 {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut f = 1.0f64;
    for i in 0..iters {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        f = (f * 1.000_000_1 + (x & 0xff) as f64 * 1e-9).sqrt() + (i & 3) as f64 * 1e-12;
    }
    f + (x & 1) as f64
}

/// Work steps between two looks at the clock and the cancel.
const CPU_STEP: u64 = 200_000;

/// Runs CPU work for `seconds` (or until cancelled): the work steps done.
fn cpu_steps(probe: &Probe, seconds: f64, progress: impl Fn(f32)) -> u64 {
    let t = Instant::now();
    let mut n = 0u64;
    let mut sink = 0.0;
    while t.elapsed().as_secs_f64() < seconds && !probe.cancelled() {
        sink += cpu_work(CPU_STEP);
        n += CPU_STEP;
        progress((t.elapsed().as_secs_f64() / seconds).min(1.0) as f32);
    }
    std::hint::black_box(sink);
    n
}

/// "Testing one CPU core" for `seconds` (Single core, Mops/sec), then
/// "Testing all CPU cores" for `seconds` (Multi core, Gop/sec).
pub(super) fn cpu(probe: &Probe, seconds: f64) -> Result<(), String> {
    probe.phase("benchmarks.phase.oneCore");
    let t = Instant::now();
    let n = cpu_steps(probe, seconds, |p| probe.progress(p * 0.5));
    if probe.cancelled() {
        return Ok(());
    }
    probe.figure(SINGLE_CORE, n as f64 / t.elapsed().as_secs_f64() / 1e6, MOPS);

    probe.phase("benchmarks.phase.allCores");
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let t = Instant::now();
    let total: u64 = std::thread::scope(|s| {
        let workers: Vec<_> = (1..threads).map(|_| s.spawn(|| cpu_steps(probe, seconds, |_| ()))).collect();
        let own = cpu_steps(probe, seconds, |p| probe.progress(0.5 + p * 0.5));
        own + workers.into_iter().map(|w| w.join().unwrap_or(0)).sum::<u64>()
    });
    if probe.cancelled() {
        return Ok(());
    }
    probe.figure(MULTI_CORE, total as f64 / t.elapsed().as_secs_f64() / 1e9, GOPS);
    Ok(())
}

/// "Testing memory": copies a `size`-byte block `rounds` times; Copy speed
/// in GB/s.
pub(super) fn memory(probe: &Probe, size: usize, rounds: usize) -> Result<(), String> {
    probe.phase("benchmarks.phase.memory");
    let src = vec![1u8; size];
    let mut dst = vec![0u8; size];
    let t = Instant::now();
    for r in 0..rounds {
        if probe.cancelled() {
            return Ok(());
        }
        dst.copy_from_slice(&src);
        std::hint::black_box(&dst);
        probe.progress((r + 1) as f32 / rounds as f32);
    }
    probe.figure(COPY_SPEED, (size * rounds) as f64 / t.elapsed().as_secs_f64() / 1e9, GBS);
    Ok(())
}
