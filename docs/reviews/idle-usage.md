# Idle usage: measurement (#378, #379)

How much CPU and memory the app itself uses when it is open and nobody touches it. Every change in #378 is measured before and after with these same steps, on each system it affects. Results go in the table below and in a comment on #378.

## Steps

1. Build the release binary: `cargo build --release`.
2. Close other heavy apps, then start `target/release/ultimate-pc-manager` (`.exe` on Windows) with the default settings.
3. Leave the window open on the start page, in the foreground and not minimized. Do not move the mouse over it or touch it until the script finishes.
4. Run the script for your system from the repo root. Without a PID, it finds the process named `ultimate-pc-manager`:
   - macOS and Linux: `sh scripts/measure-idle.sh` (or `sh scripts/measure-idle.sh <pid>`)
   - Windows: `powershell -ExecutionPolicy Bypass -File scripts\measure-idle.ps1` (or `... <pid>`)
5. The script waits 15 s of warm-up, takes 30 samples every 2 s (60 s), then prints CPU and RSS average/min/max and the footprint. Copy the figures into the table.

Options, for a quick check of the script itself: `--warmup`, `--interval`, `--count` (`-Warmup`, `-Interval`, `-Count` on Windows), or the environment variables `MEASURE_WARMUP`, `MEASURE_INTERVAL`, `MEASURE_COUNT`. Use the defaults for figures that go in the table.

## What is measured

| Figure | macOS | Linux | Windows |
|---|---|---|---|
| CPU, % of one core | `ps -o %cpu=` (decaying average) | utime + stime delta of `/proc/<pid>/stat` over each interval | `TotalProcessorTime` delta over each interval |
| RSS | `ps -o rss=` | `VmRSS` of `/proc/<pid>/status` | working set |
| Footprint | `footprint <pid>` (macOS's physical footprint figure) | `Pss` and `Private_*` of `/proc/<pid>/smaps_rollup` | private working set |

CPU can exceed 100% when the app uses more than one core. Linux `ps` is not used for CPU because it reports the average since the process started.

## Checking the arithmetic

`--stats` (`-Stats` on Windows) reads `<cpu %> <rss KB>` lines and prints only the summary:

```sh
printf '1.0 102400\n3.0 204800\n8.0 153600\n' | sh scripts/measure-idle.sh --stats
# Samples: 3
# CPU (% of one core): avg 4.0, min 1.0, max 8.0
# RSS (MB): avg 150.0, min 100.0, peak 200.0
```

## Results

| Date | System | Build | Change | CPU avg / min / max | RSS avg / peak | Footprint |
|---|---|---|---|---|---|---|
| 2026-12-13 | macOS, Apple Silicon | release | baseline | 4.9% / 0.9% / 13.8% | 108 MB / 132 MB | 246 MB (about 54 MB graphics) |
| 2026-12-13 | macOS, Apple Silicon | release | after (#380-#383 and review fixes, `3fb2f05`), window open | 4.2% / 0.3% / 18.1% | 83.8 MB / 105.1 MB | 206 MB |
| 2026-12-13 | macOS, Apple Silicon | release | after #386 (minimized window detected), window open | 4.0% / 0.4% / 17.0% | 105.4 MB / 107.3 MB | 210 MB |
| 2026-12-13 | macOS, Apple Silicon | release | after #386, window minimized | 3.7% / 0.3% / 15.8% | 96.1 MB / 98.5 MB | 215 MB |
| 2026-12-13 | macOS, Apple Silicon | release | before #387 (`origin/feat/idle-usage-378` at `53bd2b0`), window open on Summary | 5.0% / 0.4% / 17.1% | 105.1 MB / 105.8 MB | 210 MB |
| 2026-12-13 | macOS, Apple Silicon | release | before #387 (`53bd2b0`), window minimized | 3.7% / 0.6% / 15.0% | 94.5 MB / 95.5 MB | 213 MB |
| 2026-12-13 | macOS, Apple Silicon | release | after #387 and its review fixes (`785bd25`), window open on Summary | 3.1% / 0.4% / 14.6% | 102.9 MB / 103.8 MB | 204 MB |
| 2026-12-13 | macOS, Apple Silicon | release | after #387 (`785bd25`), window minimized, process list every 5 s (default) | 0.9% / 0.0% / 2.9% | 95.9 MB / 96.5 MB | 203 MB |
| | Linux | release | baseline | not measured yet | | |
| | Windows | release | baseline | not measured yet | | |

The earlier "window minimized" row (`3fb2f05`, 3.5% / 0.1% / 15.8%) was measured while macOS minimization was not detected: every frame was still drawn. It is replaced by the two #386 rows, measured back to back on the same process.

The four #387 rows were measured back to back, one process per build: each build started with a scratch `HOME` (default settings, update speed Normal, Summary as the start page) and was brought to the front; `sh scripts/measure-idle.sh <pid>` with the defaults ran with the window open, then again after minimizing it through `osascript` (`AXMinimized` to `true`, read back as `true`). With the window open, nothing on Summary reads the `proc_info` facts, the services or the drives, so the sampler skips them; minimized, the process list is refreshed every 5 s instead of every second.

### Minimized on macOS (#386)

egui-winit 0.33.3 reads the minimized flag on macOS only when the window is created (emilk/egui#3494), so the app asks the `NSWindow` itself (`src/window_state.rs`): minimized (`isMiniaturized`) or not visible (occlusion state without `Visible`) means hidden.

How it was checked, release build, scratch `HOME` with the Summary start page, update speed Normal (1 s):

1. A temporary, uncommitted build printed one line per `update()` call: drawn or hidden, with egui's flag and the window's own answer.
2. The app was brought to the front, then minimized through the accessibility API (`osascript`: `set value of attribute "AXMinimized" of window 1 ... to true`); AX read it back as `true`.
3. Open, 30 s: 56 frames, all drawn. Minimized, 90 s: 84 frames (one per sample), all hidden, 0 drawn; egui's flag stayed `Some(false)` the whole time, the window's answer was `Some(true)`.
4. Restored through AX (`AXMinimized` to `false`): the first frame after it was drawn, 850 ms after the `osascript` call began (the call and the restore animation), followed by two more within 40 ms.
5. CPU and memory: an uninstrumented build of the same code, `sh scripts/measure-idle.sh <pid>` with the defaults, open then minimized (rows above).

Minimized saves about 0.3 points of one core: what is left is the sampler thread, which keeps sampling for the add-ons and the histories.

## Graphics and memory breakdown (#383)

Measured on 2026-12-13, macOS (Apple Silicon, 10 logical CPUs, Retina display at 2 pixels per point), release build of `origin/feat/idle-usage-378` at `ebf1abc`, default window (1335 x 812 points), start page, nothing touched, `sh scripts/measure-idle.sh <pid>` with the defaults. The textures held by egui were read from a temporary, uncommitted build that printed `ctx.fonts(|f| f.font_image_size())` and `ctx.tex_manager().read().allocated()` 10 s and 70 s after start (both readings were the same).

Whole process: CPU 4.2% / 0.1% / 17.0% (avg / min / max), RSS 105.5 MB avg / 106.4 MB peak, footprint 219 MB. The footprint varies between runs (246 MB in the baseline above), so compare runs made back to back.

### `footprint <pid>`, largest categories

| Category | Dirty | What it is |
|---|---|---|
| IOSurface (20 regions) | 83 MB | The window's drawable buffers: one buffer is 2670 x 1624 px x 4 B = 17.3 MB, so about 4.8 buffers (OpenGL swap chain and the compositor's copies). Scales with the window's pixel size. |
| Owned physical footprint (unmapped) (graphics) | 54 MB | Memory the OpenGL driver allocates for the process (the "about 54 MB graphics" of the baseline). |
| MALLOC_SMALL | 31 MB | The Rust heap (samples, process lists, egui state). |
| Owned physical footprint (unmapped) | 20 MB | Other driver and system allocations. |
| IOAccelerator (graphics) | 14 MB | GPU command and vertex buffers. |
| MALLOC_LARGE | 4 MB | The CPU copy of the font atlas (see below). |

### What the app itself holds

| Part | Size | Notes |
|---|---|---|
| Font atlas | 16384 x 64 px, RGBA: 4.0 MB on the CPU, the same again on the GPU | epaint makes the atlas as wide as the GPU allows (`max_texture_side` 16384 here) and doubles its height as glyphs are added (initial height 32). |
| Other textures | 21 textures, 0.8 MB | 19 page icons (96 x 96 px, mipmapped, dark set only: the light set is loaded only after a theme switch), the sidebar logo (360 x 53 px), and egui's own. Process icons (32 x 32 px, about 4 KB each) load only when Processes is opened. |
| Fonts loaded | Inter Regular 412 KB, Inter SemiBold 420 KB, Space Grotesk Medium 117 KB, plus egui's defaults | All bundled with `include_bytes!` and handed over with `FontData::from_static`: read-only pages of the binary (clean `__TEXT`, not counted in the footprint), no heap copy. |
| CJK font (`src/cjk_font.rs`) | 0 at idle in English; 23.5 MB on the heap with Chinese active (Hiragino Sans GB on this Mac; PingFang is not installed here, STHeiti files are about 56 MB) | Read whole with `std::fs::read` the first frame Chinese is active and kept for the session. |
| Performance history | about 35 series x 900 points x 4 B; a `VecDeque<f32>` grows to 1024 slots, so about 140 KB | `PERF_HISTORY` = 900, the span the Performance graphs draw (`plot` uses `PERF_HISTORY - 1` as its x range). |
| Short histories (`cpu_hist`, `mem_hist`) | 2 x 60 points, under 1 KB | `widgets::HISTORY` = 60, the span of the Summary sparklines. |
| App history | one entry per program name, a few KB | Totals only, no time series. |

### Findings

- About 151 MB of the 219 MB footprint is graphics (IOSurface, the driver's unmapped memory and IOAccelerator). The textures the app creates are about 5 MB of it (font atlas 4 MB, icons and logo 0.8 MB), counted twice (CPU and GPU), so roughly 10 MB. The rest belongs to the window's drawable buffers and the OpenGL driver, sized by the window and the renderer, not by what the app draws.
- No clear win was found that keeps the UI the same:
  - Font atlas: a narrower atlas (a lower `max_texture_side`) holds the same glyphs in the same number of pixels, only taller, so it saves nothing; and the atlas is already only as tall as the glyphs need, rounded up to a power of two.
  - Icons: each is loaded once, on first use, for the active theme only; nothing loaded is never shown. Smaller files (48 px) would save about 0.5 MB and could soften them at 18 pt on a 2x screen.
  - History buffers: each is as long as the graph that shows it, and together they are under 200 KB.
- Left open, outside this ticket's "same look, clear win" bar:
  - The renderer: eframe's default is OpenGL (glow), deprecated on macOS. The wgpu (Metal) renderer might hold fewer and smaller buffers, but it is a renderer change that needs its own visual check on all three systems.
  - The CJK font with Chinese active: 23.5 MB on the heap for a file of several faces; keeping only the face used, or mapping the file instead of reading it, would lower it.

No code changed for #383, so the footprint before and after is the same: 219 MB in the run above.
