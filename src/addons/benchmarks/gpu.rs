//! The GPU test: wgpu on the video card the user chose, through the native
//! backend of the system (Direct3D 12, Vulkan or Metal). The compute part
//! runs our own WGSL shader, eight independent multiply-add chains per
//! thread, and reports Compute in GFLOPS; the graphics part then draws
//! full-target triangles with a vertex + fragment shader pair whose
//! fragment shader runs a 64-step loop, and reports Graphics in
//! Gpixels/sec. Both are run in batches timed with GPU timestamps, or with
//! the CPU clock (waiting for each batch) when the device has none.

use std::time::Instant;

use super::engine::{Cancel, Measure, Probe, Unit};

/// Billion floating-point operations per second (GPU compute).
pub const GFLOPS: Measure = Measure { label: "GFLOPS", decimals: 0 };
/// Billion shaded pixels per second (GPU graphics).
pub const GPIXELS: Measure = Measure { label: "Gpixels/sec", decimals: 2 };
/// The compute figure (its saved name; shown translated).
pub const COMPUTE: &str = "Compute";
/// The graphics figure (its saved name; shown translated).
pub const GRAPHICS: &str = "Graphics";
/// The compute phase (a catalog key).
pub const TESTING_COMPUTE: &str = "benchmarks.phase.gpuCompute";
/// The graphics phase (a catalog key).
pub const TESTING_GRAPHICS: &str = "benchmarks.phase.gpuGraphics";

/// The GPU test's error messages, as catalog keys (`NO_GPU` and `NO_CARD`
/// say it per system).
pub const SHADERS_NOT_COMPILED: &str = "benchmarks.errors.gpu.shaders";
pub const PIPELINES_NOT_CREATED: &str = "benchmarks.errors.gpu.pipelines";
pub const RESOURCES_NOT_ALLOCATED: &str = "benchmarks.errors.gpu.resources";
pub const COMPUTE_FAILED: &str = "benchmarks.errors.gpu.compute";
/// Failed drawing: the compute message, said of graphics.
pub const GRAPHICS_FAILED: &str = "benchmarks.errors.gpu.graphics";

/// The compute shader's entry point.
pub const COMPUTE_ENTRY: &str = "MeasureFma";
/// Threads in one compute thread group.
pub const GROUP_THREADS: u32 = 128;
/// Thread groups in one dispatch.
pub const DISPATCH_GROUPS: u32 = 8192;
/// Threads in one dispatch: 1,048,576.
pub const DISPATCH_THREADS: u64 = DISPATCH_GROUPS as u64 * GROUP_THREADS as u64;
/// Independent multiply-add chains per thread (two float4 registers).
pub const CHAINS: u32 = 8;
/// Multiply-adds in each chain.
pub const STEPS: u32 = 160;

/// The compute shader (this app's own, WGSL): each thread runs eight
/// independent multiply-add chains, as two vec4 registers, for `STEPS`
/// unrolled steps, so the GPU can overlap them and the arithmetic units
/// stay busy. The multiplier comes from the thread id, so the compiler
/// cannot fold the chains; their sum is written out so it cannot drop them
/// either.
pub fn compute_shader() -> String {
    let mut steps = String::new();
    for _ in 0..STEPS {
        steps.push_str("  left = fma(left, factor, vec4<f32>(0.0031, 0.0047, 0.0059, 0.0071));
");
        steps.push_str("  right = fma(right, factor, vec4<f32>(0.0083, 0.0097, 0.0109, 0.0127));
");
    }
    format!(
        r#"@group(0) @binding(0) var<storage, read_write> results: array<f32>;

@compute @workgroup_size({GROUP_THREADS}, 1, 1)
fn {COMPUTE_ENTRY}(@builtin(global_invocation_id) thread: vec3<u32>) {{
  // Below 1, so every chain settles instead of growing without bound.
  let scale = 0.998 + f32(thread.x % 251u) * 0.0000075;
  let factor = vec4<f32>(scale);
  var left = vec4<f32>(scale);
  var right = vec4<f32>(scale);
{steps}  let total = left + right;
  results[thread.x] = (total.x + total.y) + (total.z + total.w);
}}
"#
    )
}

/// The vertex shader's entry point.
pub const VERTEX_ENTRY: &str = "CoverTarget";
/// The fragment (pixel) shader's entry point.
pub const PIXEL_ENTRY: &str = "ShadePixel";
/// Steps of the fragment shader's loop.
pub const PIXEL_STEPS: u32 = 64;

/// The graphics shaders (this app's own, WGSL): the vertex shader makes one
/// triangle that covers the whole target from the vertex index alone (no
/// vertex buffer); the fragment shader runs 64 steps of colour arithmetic.
pub fn graphics_shaders() -> String {
    format!(
        r#"struct Interpolants {{
  @builtin(position) position: vec4<f32>,
  @location(0) uv: vec2<f32>,
}}

@vertex
fn {VERTEX_ENTRY}(@builtin(vertex_index) id: u32) -> Interpolants {{
  // Vertices (0,0), (2,0), (0,2) in uv: a triangle twice the target's size.
  let uv = vec2<f32>(f32(id == 1u) * 2.0, f32(id == 2u) * 2.0);
  var o: Interpolants;
  o.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
  o.uv = uv;
  return o;
}}

@fragment
fn {PIXEL_ENTRY}(i: Interpolants) -> @location(0) vec4<f32> {{
  var tint = vec3<f32>(i.uv, 0.5);
  for (var step = 0u; step < {PIXEL_STEPS}u; step++) {{
    tint = fma(tint, vec3<f32>(0.9993, 0.9995, 0.9997), tint.zxy * 0.0004);
  }}
  return vec4<f32>(tint, 1.0);
}}
"#
    )
}

/// Floating-point operations counted for one shader thread: its chains'
/// multiply-adds, two FLOPs each (a multiply and an add). The setup and the
/// final sum (under 0.5% more) are not counted.
pub const FLOPS_PER_THREAD: f64 = CHAINS as f64 * STEPS as f64 * 2.0;

/// How long each part (compute, graphics) measures, in GPU time.
pub const PART_SECONDS: f64 = 2.0;
/// The GPU time each batch aims at (short enough to cancel quickly and to
/// stay far from the driver's timeout).
const BATCH_SECONDS: f64 = 0.05;
/// The most dispatches or draws in one batch.
const MAX_BATCH: u32 = 10_000;
/// A part stops measuring after this many times its GPU time in wall time.
const WALL_FACTOR: f64 = 5.0;

/// A video card wgpu lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// "NVIDIA GeForce RTX 4080".
    pub name: String,
    /// Tells two equal cards apart (made from the card's name and ids).
    pub id: i64,
}

/// What kind of device an adapter is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Discrete,
    Integrated,
    Virtual,
    /// A software renderer (llvmpipe, lavapipe, WARP...): never listed.
    Software,
    Other,
}

/// An adapter as the backend reports it, before filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub vendor: u32,
    pub device: u32,
    pub kind: Kind,
}

/// Software renderers some drivers report as ordinary devices.
const SOFTWARE_NAMES: [&str; 4] = ["llvmpipe", "lavapipe", "swiftshader", "basic render driver"];

fn is_software(found: &Found) -> bool {
    let name = found.name.to_lowercase();
    found.kind == Kind::Software || SOFTWARE_NAMES.iter().any(|s| name.contains(s))
}

/// The id of the `nth` adapter with this name and device ids.
fn adapter_id(found: &Found, nth: u32) -> i64 {
    // FNV-1a, kept positive.
    let mut h: u64 = 0xcbf29ce484222325;
    let mut put = |bytes: &[u8]| {
        for b in bytes {
            h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    };
    put(found.name.as_bytes());
    put(&found.vendor.to_le_bytes());
    put(&found.device.to_le_bytes());
    ((h >> 1) as i64).wrapping_add(nth as i64) & i64::MAX
}

/// The hardware cards among `found`, the high-performance one first (a
/// discrete card before an integrated one; equal kinds keep the backend's
/// order), each with its index in `found`. Software renderers are dropped.
pub fn listed(found: &[Found]) -> Vec<(Adapter, usize)> {
    let mut cards: Vec<(usize, &Found)> = found.iter().enumerate().filter(|(_, f)| !is_software(f)).collect();
    let rank = |k: Kind| match k {
        Kind::Discrete => 0,
        Kind::Integrated => 1,
        Kind::Virtual => 2,
        _ => 3,
    };
    cards.sort_by_key(|(_, f)| rank(f.kind));
    let mut seen: Vec<(&str, u32, u32)> = Vec::new();
    cards
        .into_iter()
        .map(|(index, f)| {
            let key = (f.name.as_str(), f.vendor, f.device);
            let nth = seen.iter().filter(|k| **k == key).count() as u32;
            seen.push(key);
            (Adapter { name: f.name.clone(), id: adapter_id(f, nth) }, index)
        })
        .collect()
}

/// The card to test: the one chosen (by its id) if it is still listed,
/// else the first listed (the high-performance one), else none.
pub fn chosen(adapters: &[Adapter], choice: Option<i64>) -> Option<&Adapter> {
    adapters.iter().find(|a| Some(a.id) == choice).or(adapters.first())
}

/// How a batch is timed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Timing {
    /// GPU timestamp queries, a tick lasting this many nanoseconds.
    Timestamps(f32),
    /// The CPU clock, waiting for each batch to finish.
    CpuClock,
}

/// GPU timestamps when the device has them (and says how long a tick is),
/// else the CPU clock.
pub fn timing_for(has_timestamps: bool, tick_nanos: f32) -> Timing {
    if has_timestamps && tick_nanos.is_finite() && tick_nanos > 0.0 {
        Timing::Timestamps(tick_nanos)
    } else {
        Timing::CpuClock
    }
}

/// The seconds between two timestamps, or none when they are not valid.
pub fn timestamp_seconds(begin: u64, end: u64, tick_nanos: f32) -> Option<f64> {
    (end > begin).then(|| (end - begin) as f64 * tick_nanos as f64 / 1e9)
}

/// The compute shader ready to run on one card.
pub trait Compute {
    /// Shader threads in one dispatch.
    fn threads(&self) -> u64;
    /// Runs `dispatches` dispatches and waits for them: the GPU seconds
    /// they took, or none when the timing is not valid (disjoint).
    fn run(&mut self, dispatches: u32) -> Result<Option<f64>, String>;
}

/// The graphics shaders ready to draw on one card.
pub trait Graphics {
    /// Pixels shaded by one draw.
    fn pixels(&self) -> u64;
    /// Makes `draws` draws and waits for them: the GPU seconds they took,
    /// or none when the timing is not valid (disjoint).
    fn draw(&mut self, draws: u32) -> Result<Option<f64>, String>;
}

/// A card ready for both parts of the test.
pub trait Gpu: Compute + Graphics {}

impl<T: Compute + Graphics> Gpu for T {}

/// One timed part of the test.
struct Part {
    phase: &'static str,
    figure: &'static str,
    unit: Measure,
    failed: &'static str,
    /// Where its progress runs within the test's (from, to).
    span: (f32, f32),
}

/// Runs batches with `run` until they took `seconds` of GPU time (or the
/// run is cancelled), then reports `work` units (per batch item) per GPU
/// second, in billions. The first batch warms up and is not counted.
fn measure(
    probe: &Probe,
    part: &Part,
    seconds: f64,
    work: f64,
    mut run: impl FnMut(u32) -> Result<Option<f64>, String>,
) -> Result<(), String> {
    probe.phase(part.phase);
    let start = Instant::now();
    let (mut gpu_seconds, mut done) = (0.0, 0.0);
    let mut batch = 1u32;
    let mut warm = false;
    while gpu_seconds < seconds && start.elapsed().as_secs_f64() < seconds * WALL_FACTOR {
        if probe.cancelled() {
            return Ok(());
        }
        let took = run(batch)?;
        if let Some(t) = took.filter(|t| *t > 0.0) {
            if warm {
                gpu_seconds += t;
                done += work * batch as f64;
            }
            warm = true;
        }
        batch = next_batch(batch, took);
        let (from, to) = part.span;
        probe.progress(from + (to - from) * (gpu_seconds / seconds).min(1.0) as f32);
    }
    if probe.cancelled() {
        return Ok(());
    }
    if gpu_seconds <= 0.0 {
        return Err(part.failed.into());
    }
    probe.figure(part.figure, done / gpu_seconds / 1e9, part.unit);
    Ok(())
}

/// "Testing GPU compute": the first half of the test, Compute in GFLOPS.
pub fn compute<G: Compute + ?Sized>(probe: &Probe, gpu: &mut G, seconds: f64) -> Result<(), String> {
    let part = Part { phase: TESTING_COMPUTE, figure: COMPUTE, unit: GFLOPS, failed: COMPUTE_FAILED, span: (0.0, 0.5) };
    let work = gpu.threads() as f64 * FLOPS_PER_THREAD;
    measure(probe, &part, seconds, work, |n| gpu.run(n))
}

/// "Testing GPU graphics": the second half of the test, Graphics in
/// Gpixels/sec.
pub fn graphics<G: Graphics + ?Sized>(probe: &Probe, gpu: &mut G, seconds: f64) -> Result<(), String> {
    let part = Part { phase: TESTING_GRAPHICS, figure: GRAPHICS, unit: GPIXELS, failed: GRAPHICS_FAILED, span: (0.5, 1.0) };
    let work = gpu.pixels() as f64;
    measure(probe, &part, seconds, work, |n| gpu.draw(n))
}

/// The dispatches or draws of the next batch, after `batch` took `took`
/// GPU seconds: aimed at a batch of [`BATCH_SECONDS`], growing at most 4
/// times.
fn next_batch(batch: u32, took: Option<f64>) -> u32 {
    let grown = match took {
        Some(t) if t > 0.0 => (batch as f64 * BATCH_SECONDS / t).min(batch as f64 * 4.0),
        _ => batch as f64 * 2.0,
    };
    (grown as u32).clamp(1, MAX_BATCH)
}

/// The engine unit of the GPU test on `adapter`, opened with `open` (which
/// gets the run's cancel flag): compute, then graphics.
pub fn unit_with(
    adapter: Option<Adapter>,
    open: impl FnOnce(&Adapter, Cancel) -> Result<Box<dyn Gpu>, String> + Send + 'static,
) -> Unit {
    unit_with_seconds(adapter, PART_SECONDS, open)
}

/// [`unit_with`], measuring each part for `seconds`.
fn unit_with_seconds(
    adapter: Option<Adapter>,
    seconds: f64,
    open: impl FnOnce(&Adapter, Cancel) -> Result<Box<dyn Gpu>, String> + Send + 'static,
) -> Unit {
    Unit::new(NAME, move |probe| {
        let adapter = adapter.ok_or(NO_GPU)?;
        let mut gpu = open(&adapter, probe.cancel_flag())?;
        compute(probe, gpu.as_mut(), seconds)?;
        if probe.cancelled() {
            return Ok(());
        }
        graphics(probe, gpu.as_mut(), seconds)
    })
}

/// The test's name, as in "%1 test failed: %2".
pub const NAME: &str = "GPU";

/// The engine unit of the GPU test on `adapter`, with wgpu.
pub fn unit(adapter: Option<Adapter>) -> Unit {
    unit_with(adapter, open)
}

/// The hardware video cards, the high-performance one first (none when the
/// system has no driver for the backend).
pub fn adapters() -> Vec<Adapter> {
    listed(&device::found()).into_iter().map(|(a, _)| a).collect()
}

/// Both parts' shaders on `adapter`.
fn open(adapter: &Adapter, cancel: Cancel) -> Result<Box<dyn Gpu>, String> {
    Ok(Box::new(device::Device::open(adapter, cancel, false)?))
}

mod device;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

pub use system::{NO_CARD, NO_GPU};

#[cfg(test)]
mod tests;
