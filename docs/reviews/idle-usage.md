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
| Footprint | `footprint <pid>` (what Activity Monitor shows) | `Pss` and `Private_*` of `/proc/<pid>/smaps_rollup` | private working set |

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
| | Linux | release | baseline | not measured yet | | |
| | Windows | release | baseline | not measured yet | | |
