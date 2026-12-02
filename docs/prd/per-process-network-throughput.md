# Per-process network throughput

Idea I-10 (`docs/product/ideas.md`), Next list in `docs/product/priorities.md`. Published as issue #189.

## Problem Statement

When the connection is saturated, the user wants to know which program is downloading or uploading. Today the app cannot say. Connections lists which processes hold sockets open and lends Processes a "Connections" column with the number of connections per process, but neither shows how many bytes each process moves. Performance › Network shows only the whole system's traffic.

On all three systems, reading traffic per process continuously needs administrator rights (Windows and macOS: assumption to verify; Linux: packet capture needs `cap_net_admin` and `cap_net_raw`, or root). The app does not run as administrator, and its current elevated route runs one job per prompt, which does not fit a stream of samples.

## Solution

- Processes gains a **Network** column: bytes per second received and sent by each process, sortable like any other column.
- The column is lent by the Connections add-on through its existing Processes column capability, so it exists only while Connections is on.
- The measurement runs in the per-session elevated helper (I-20), as one of its closed list of read-only requests ("per-process network throughput"). The first time the user shows the column in an app session, the app asks for administrator rights once; after that the column fills without further prompts until the app quits.
- If the user declines the prompt, the column stays empty and says why, and nothing else in the app changes.
- Figures are per process only, never per connection (Connections PRD, Out of Scope: "traffic per individual connection").

## User Stories

1. As a user whose connection is slow, I want a Network column in Processes, so that I can see which program is using the bandwidth.
2. As a user, I want the column to show received and sent bytes per second, so that I can tell a download from an upload.
3. As a user, I want to sort Processes by the Network column, so that the busiest process is at the top.
4. As a user, I want the figures in the units chosen in Settings, so that they read like the rest of the app.
5. As a user, I want the column to update at the app's update speed (Fast, Normal, Slow, Paused), so that it behaves like the other columns.
6. As a user, I want the column to stay still while updates are paused, so that I can examine a moment without it changing.
7. As a user, I want to be asked for administrator rights only the first time I show the column in an app session, so that I am not prompted again and again.
8. As a user, I want the prompt to say why administrator rights are needed, so that I can decide with knowledge.
9. As a user who declines the prompt, I want the column to say "Administrator rights are needed to measure network traffic per process." and stay empty, so that I know why it shows nothing.
10. As a user who declined, I want a way to ask again later in the same session, so that one refusal is not final.
11. As a user, I want to see in the app that the elevated helper is running, so that I know something runs with administrator rights.
12. As a user, I want the measurement to stop when I hide the column or turn Connections off, so that it costs nothing when I do not look at it.
13. As a user, I want the measurement and the helper to stop when the app quits, so that nothing elevated is left running.
14. As a user, I want processes with no traffic to show zero, not a blank, once the measurement runs, so that I can tell "nothing" from "not measured".
15. As a user, I want a process that has exited to show its row as exited, without a figure, so that a stale number does not mislead me.
16. As a user, I want "Go to connections" on a process to keep working as today, so that I can see which sockets cause the traffic.
17. As a user of the Connections page, I want the page to work as today whether or not the Network column is shown, so that the new column changes nothing there.
18. As a user with Connections off, I want no Network column and no measurement, so that a turned-off add-on consumes nothing.
19. As a user, I want the Add-ons page to say that Connections can ask for administrator rights for one optional column, so that I know before turning it on.
20. As a Windows user, I want the column on Windows, so that I get the same concept as on the other systems (ADR 0001).
21. As a Linux user, I want the column on Linux, so that I get the same concept.
22. As a macOS user, I want the column on macOS, so that I get the same concept.
23. As a user, I want the measurement not to slow the PC noticeably, so that watching traffic does not cause the problem I am chasing.
24. As a maintainer, I want tests that run without administrator rights and without network traffic, so that the suite stays deterministic.

## Implementation Decisions

1. **Depends on I-20, hard.** No work starts before the helper's spike and ADR are accepted (`docs/product/priorities.md`). This PRD uses the helper only through its request "per-process network throughput"; the helper's start, caller verification, channel and shutdown belong to I-20.
2. **Owner decisions respected.** An admin-only or optionally elevated column is acceptable (decided 2026-12-02). The helper is per session, read-only, with a closed list of requests (decided 2026-12-02). The app itself still never runs as administrator.
3. **Placement: the Connections add-on.** Connections offers the column through `Capability::ProcessColumn`. Connections already lends the "Connections" count column, and the host's lookup returns one column per add-on with a whole-number figure per PID. The capability is extended so that one add-on can lend more than one column and each column states how its figure is shown (a count, or a rate in bytes per second with a received/sent pair). Sorting, layout saving and hiding keep the per-column key; the existing "Connections" column keeps its key and behaviour.
4. **One column, total for sorting.** The cell shows received and sent rates; the sort uses their sum. Alternative kept in reserve: two columns (received, sent), if the single cell proves too wide.
5. **Measurement lifetime follows the column.** As today for the Connections column: the add-on starts reading when the host first asks for the column's figures and drops the reading when `process_column_hidden` is called. Stopping the reading tells the helper to stop measuring; the helper itself stays up for the session as I-20 decides.
6. **Reading through a reader the add-on owns.** Connections talks to the helper through a small throughput reader trait (the real one asks the helper, a fake in tests), following "Readers owned by an add-on" in `docs/addons.md`.
7. **Rates computed in the app.** The helper answers cumulative bytes per process; the add-on turns two answers into bytes per second. A process missing from the newer answer has exited; a counter that goes down is treated as restarted (no negative rate).
8. **Per-system measurement inside the helper (to be confirmed by the I-20 spike):** Windows: kernel network events (ETW) or per-connection statistics summed per process; Linux: per-process accounting with the capabilities above or root; macOS: the system's per-process network statistics tool. Each one is a candidate; the spike picks one per system.
9. **States in the column.** Not started (prompt not yet answered), declined (the sentence of story 9), helper failed (the helper's error text), measuring (figures). Only "measuring" shows numbers.
10. **Requirements.** Connections' `Requirements` gains `admin: true` with a note that only the Network column needs it. Its `Consumption` text adds the helper while the column shows.
11. **No unprivileged fallback in this PRD.** Whether a total since process start is a useful fallback without administrator rights stays an open question.

## Testing Decisions

A good test checks behaviour visible from outside: what the Processes column shows and in which order, which requests reach the helper, which text a failure shows. It does not check how the add-on stores its state.

**Seam: the Connections add-on through the add-on host, with a fake throughput reader.** This is the same seam as the existing Connections column tests (`host.process_columns()`, `host.process_figures(...)`, `end_frame`, with a fake inventory reader). No new seam is needed beyond the fake reader the add-on owns.

1. **Column contract, through the host:**
   - with Connections on, the host lists both columns with their keys and titles;
   - nothing is asked of the helper before the Network column shows;
   - the first figures arrive after two answers of the fake reader, as rates;
   - a hidden column stops the measurement; showing it again starts a new one;
   - Connections off: no column, no request.
   Prior art: Connections' "its Processes column counts the connections of each process" and "a hidden Processes column drops the inventory read for it".
2. **Rate computation (pure):** two cumulative answers give bytes per second; an exited process has no figure; a counter that goes down gives no negative rate; a zero-traffic process gives zero.
3. **States, through the fake reader:** declined prompt gives the story 9 sentence; a helper error gives its text; no figures are shown in either case.
4. **Processes page, headless:** the Network column sorts by the sum of the two rates, busiest first, and turns round on a second click. Prior art: the GPU column sort test in the Processes page tests.
5. **Regression:** the existing Connections column tests and the add-on contract tests still pass unchanged.
6. **Manual check per system,** recorded under `docs/reviews/`: one prompt per session, figures roughly match a known download, the helper stops when the app quits.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Traffic per individual connection, packet capture, firewall rules (Connections PRD, Out of Scope; Rejected list in `docs/product/ideas.md`).
- The helper itself (I-20): start, caller verification, channel, shutdown.
- History of traffic beyond the session, charts per process, alerts on traffic (alerts belong to I-17).
- Limiting or blocking a process's bandwidth.
- Measurement with the window closed (I-19).

## Further Notes

- Evidence: `docs/product/ideas.md` I-10 links (macOS per-process tool and its CPU cost, Windows per-connection statistics API, the Linux capability list).
- Assumptions to verify in the I-20 spike: which route works on each system, its CPU cost, and whether any route works without administrator rights on Windows or macOS.
- Depends on: I-20 (hard). Related: Connections (`docs/prd/connections.md`), Performance › Network.
- Risk: this change touches a security boundary through I-20 and changes the internal add-on capability shape (`ProcessColumnProvider`); both deserve an independent check when implemented.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

1. Is a per-process total since start a useful unprivileged fallback? (open in `docs/product/ideas.md`)
2. Which measurement route per system, and does any work without administrator rights? (I-20 spike)
3. One Network column (received and sent in one cell) or two columns? (decision 4 proposes one)
