# Per-process GPU memory

Idea I-11 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #190.

## Problem Statement

The Processes page has a GPU column that shows each process's engine load, but nothing shows which process fills video memory. Gamers and people running local AI models hit "out of video memory" errors or slowdowns and cannot tell which program holds the memory. Performance › GPU shows the card's dedicated and shared memory in use, only as a total.

## Solution

- Processes gains a **GPU memory** column with the video memory each process uses, sortable like any other column.
- Where the system separates them, the figure distinguishes dedicated memory (on the card) from shared memory (system memory the card uses).
- The column exists on Windows and Linux. On macOS the app has no per-process GPU use today (README, "Not shown"), so the column is hidden there, as the GPU column already is (ADR 0001: a feature with nothing to show is hidden, never greyed out).
- No administrator rights are needed (Linux: own processes' files, as the GPU column today; Windows: assumption to verify).

## User Stories

1. As a gamer, I want a GPU memory column in Processes, so that I can see which program fills video memory.
2. As a user running local AI models, I want to see how much video memory each model process holds, so that I know what to close before loading another.
3. As a user, I want to sort Processes by GPU memory, so that the biggest user is at the top.
4. As a user, I want the figure in the memory units of the rest of the app, so that it reads like the Memory column.
5. As a user, I want dedicated and shared memory told apart where the system separates them, so that I know whether the card's own memory is full.
6. As a user, I want the column hidden until I choose to show it from the column menu, so that the default table does not get wider.
7. As a user, I want the column's visibility, width and position saved with the table layout, so that it stays as I left it.
8. As a user, I want the column to update at the app's update speed and stay still while paused, so that it behaves like the GPU column.
9. As a user, I want a process that uses no video memory to show zero, so that I can tell "none" from "unknown".
10. As a user, I want an exited process to show "Unavailable" in this column, as in the GPU column, so that a stale figure does not mislead me.
11. As a user, I want the tree view's parent row to show the sum of its children, as it does for the GPU column, so that the columns behave alike.
12. As a user, I want the process details (which list the GPU load under Processor) to show the same GPU memory figure, so that the two places agree.
13. As a user on a PC with two cards, I want a process's memory on both cards counted, so that the figure is the process's whole use.
14. As a Linux user, I want a process whose figures the kernel does not report to show nothing rather than a wrong number, so that the column is trustworthy.
15. As a Linux user, I want a process that opened the card several times to be counted once, so that its memory is not doubled.
16. As a macOS user, I want no GPU memory column, so that the app does not show an empty or greyed-out column.
17. As a Windows user, I want the column to work without administrator rights, so that I do not need to restart the app elevated.
18. As a user, I want the column to cost nothing noticeable when it is hidden, so that the table stays fast.
19. As a maintainer, I want the column's figures tested from recorded system data, so that the tests do not depend on a real card.

## Implementation Decisions

1. **Data comes with the GPU counters the sampler already reads.** The GPU counters provider gains per-process memory alongside per-process engine load. The sampler merges it into each process row next to the existing GPU figure (as `merge_gpu` does), so the page reads it from the snapshot like any other column.
2. **Linux: the same DRM fdinfo files.** The Linux GPU counters already walk each process's `fdinfo` entries for `drm-engine-*` and group descriptors by client id. The same walk reads the memory keys documented by the kernel (`drm-total-<region>`, `drm-resident-<region>`, and the older `drm-memory-<region>`). The client id de-duplicates descriptors of one client. A process's figure is the sum over its clients and cards.
3. **Region mapping on Linux (assumption to verify per driver).** A region naming card memory (for example `vram` or `local`) counts as dedicated; a region naming system memory (for example `system` or `gtt`) counts as shared. A region the app does not recognise is not counted.
4. **Buffers shared between processes.** A buffer imported by several processes appears in each process's figure, as shared memory pages do in per-process memory figures. The sum of the column can therefore exceed the card's total; the column's tooltip says so. Alternative kept in reserve: count only `drm-resident` minus `drm-shared`, if the kernel reports `drm-shared` on the target drivers.
5. **Linux instances shaped like Windows ones.** The Linux provider already names its instances like the Windows counters (`pid_<pid>_luid_..._phys_<n>`). Per-process memory follows the same naming, so one pure function turns the instances into a figure per PID for both systems, as `gpu_by_pid` does for engine load.
6. **Windows: the "GPU Process Memory" performance counters (assumption, not verified).** Dedicated and shared usage per process instance, read in the same PDH query as the engine and adapter memory counters, without administrator rights.
7. **Availability.** A new feature in the availability list, present on Windows and Linux, absent on macOS. The column is tied to it as the GPU column is tied to `ProcessGpuUsage`, so on macOS the column does not exist.
8. **Shape of the column (open).** One column with the total and a dedicated/shared split in the tooltip, or two columns. The data model keeps both figures either way, so the choice only changes the page.

## Testing Decisions

A good test checks behaviour visible from outside: which figure a process gets from given system data, what the column shows and in which order. It does not check how the provider walks files.

**Seam: the GPU counters provider over recorded data, and the Processes page drawn headless from a snapshot.** Both exist today; no new seam is needed.

1. **Linux provider over a fixture tree** (`FsRoot` fixtures under `tests/fixtures/linux`): a new fixture with `fdinfo` entries carrying memory keys gives the expected per-process dedicated and shared figures; two descriptors of one client count once; two cards add up; an unknown region is not counted; a process without memory keys gets no figure. Prior art: the existing Linux GPU counters tests over the `gpu-amd-intel` fixture.
2. **Pure instance-to-figure function:** Windows-shaped and Linux-shaped instances give the same figure per PID; a process with no instance gets zero. Prior art: `gpu_by_pid` and the sampler's "each process gets its GPU and one without engines gets zero" test.
3. **Processes page, headless:** the column shows each process's figure in the app's units, sorts biggest first and turns round, a tree parent shows its children's sum, the details list the figure, and an exited process reads "Unavailable". Prior art: the GPU column tests in the Processes page (`Shown::headless` with a sample snapshot).
4. **Availability per system:** the per-system feature-list tests gain the new feature on Windows and Linux; on macOS the column is absent from the column menu. Prior art: the Windows-only columns test in the Processes page.
5. **Manual check,** recorded under `docs/reviews/`: on Windows and on Linux (AMD and Intel at least), a game or model process shows a figure close to what the card's total rises by when it starts.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- macOS per-process GPU memory (hidden; the README records that figures needing root or private interfaces are not shown on macOS).
- GPU memory history or charts per process.
- Freeing or limiting a process's video memory.
- Per-engine memory or per-buffer details.
- Alerts on GPU memory (I-17 may reuse the figure later).

## Further Notes

- Evidence: kernel DRM client usage stats, https://docs.kernel.org/gpu/drm-usage-stats.html ; existing GPU column and its Linux reader (`docs/product/ideas.md` I-11).
- Assumptions to verify before building:
  - the Windows per-process GPU memory counters exist and answer without administrator rights;
  - which memory region names the amdgpu, i915, xe and nouveau drivers report, and whether they report `drm-shared`.
- Depends on: nothing.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

1. Show dedicated and shared as two columns or one? (open in `docs/product/ideas.md`)
