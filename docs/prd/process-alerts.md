# Alerts on processes

Idea I-17 (`docs/product/ideas.md`), Next list in `docs/product/priorities.md`. Published as issue #196.

## Problem Statement

Power & Freq alerts watch sensors (temperatures, clocks, power), but the everyday annoyances on a PC are often about one program: a process stuck at high CPU for minutes, or a process whose memory keeps growing until the whole system slows down. Today the app samples every process's CPU and memory all the time, yet nothing tells the user when one of them misbehaves. The user finds out only when the PC is already slow, and then has to open Processes and hunt for the culprit.

## Solution

- A new free add-on, "Process alerts", lets the user set alerts on one program or on "any process":
  - CPU above a value for N minutes;
  - memory above a value;
  - memory growing steadily over a period.
- When an alert triggers, the app shows a desktop notification naming the process and what it crossed, and the app keeps a link that opens Processes on that process.
- The alerts use the process data the app already samples; nothing new is read from the system.
- With the window open, the alerts work as soon as the add-on is on. With the resident background mode (I-19) turned on, they keep working while the window is closed (owner decision 2026-12-02).
- On Linux the notification depends on desktop notifications on Linux (I-02).

## User Stories

1. As a user, I want to be told when a program stays above a CPU value for several minutes, so that I can stop a runaway process before it drains my battery or heats the PC.
2. As a user, I want to be told when a program uses more memory than a value I choose, so that I notice a memory hog before the system starts swapping.
3. As a user, I want to be told when a program's memory keeps growing over a period, so that I can catch a leak early.
4. As a user, I want to set an alert on one named program, so that I watch only the program I distrust.
5. As a user, I want to set an alert on "any process", so that I do not need to know in advance which program will misbehave.
6. As a user, I want to choose the CPU value and the duration, so that short normal bursts do not alert me.
7. As a user, I want the notification to name the process and the value it crossed, so that I know what happened without opening the app.
8. As a user, I want a way from the alert to the process in Processes, so that I can end it, lower its priority or inspect it in one step.
9. As a user, I want an alert to trigger once per crossing and not again every sample, so that I am not flooded with notifications.
10. As a user, I want an alert to clear when the process goes back below the value for the same duration, so that a new crossing can alert me again.
11. As a user, I want an "any process" alert to tell me separately about two processes that cross at the same time, so that neither is hidden.
12. As a user, I want a process that ends to stop counting toward its alert, so that a closed program never alerts me later.
13. As a user, I want to see in the app which alerts are triggered now and when each last triggered, so that I can check what happened while I was away.
14. As a user, I want my alerts saved and restored when the app starts again, so that I set them once.
15. As a user, I want to edit and delete alerts, so that I can tune them when they are too noisy.
16. As a user, I want the alerts to keep working with the window minimized, so that I do not need to keep the window in front.
17. As a user with the background mode turned on, I want the alerts to keep working with the window closed, so that I am told even when I am not looking (I-19).
18. As a user, I want turning the add-on off to stop all its work, so that it costs nothing when I do not use it.
19. As a user, I want turning the add-on off and on again to keep my alerts, so that I lose nothing.
20. As a user, I want the add-on to be free, so that I can use it without buying anything (owner decision 2026-12-02).
21. As a Linux user, I want process alerts to reach me as desktop notifications, so that they behave as on the other systems (once I-02 is in).
22. As a macOS user, I want process alerts to reach me in the notification list, so that they behave as on the other systems.
23. As a user who paused updates (speed 0), I want to know that alerts do not evaluate while sampling is paused, so that I do not think they are broken. (Assumption: alerts follow the sampler; see Further Notes.)
24. As an add-on author, I want process alerts to use the same `notify` path as Power & Freq, so that notifications behave the same across add-ons.
25. As a maintainer, I want the alert logic tested without real processes and without real notifications, so that the suite stays fast and quiet.

## Implementation Decisions

1. **A new free add-on in the registry** with its own id, its settings under that id, `start` and `stop` that follow the add-on lifecycle in `docs/addons.md`, and a Settings section listing the alerts. Its tier is Free.
2. **Data source: the sampler's process rows.** The add-on receives every sample through the add-on `on_sample` hook (the host hands each sample to the add-ons that are on, page open or not). It reads per-process CPU and memory from the sample's process rows. No new system reader, no new thread for reading.
3. **A pure evaluator**, in the shape of the Power & Freq alert evaluator: rules, the latest sample and its instant go in; per-rule statuses and transitions come out. It keeps per-process state (since when above, memory history window) keyed by process id plus start time, so a reused PID is not confused with the old process (assumption: the sample row carries enough to tell them apart; `run_time` is present today).
   - "Above for N minutes" triggers once the value stays past the threshold for the duration, and clears once it stays back for the same duration (the hysteresis rule Power & Freq uses).
   - "Memory growing steadily" needs a precise definition (see open questions); the evaluator owns it, so it is tested in one place.
   - "Any process" produces one transition per process.
4. **Notifications through `AddonContext::notify`**, one per transition to triggered, with the process name and the crossed value in the text. No retry; the in-app list keeps the state and last-triggered time whether or not the notification appeared.
5. **Link to the process.** The add-on asks the app to open Processes on the process id. Whether this happens from the notification itself (clickable notifications are not supported today: the Windows toast and the macOS route post text only) or only from the add-on's alert list is an open question; the list link is the baseline.
6. **Window closed.** The add-on does no extra work for this: with the resident mode (I-19) on, the background owner keeps delivering samples to the add-ons. Until I-19 exists, alerts work with the window open or minimized.
7. **Storage**: the add-on's own settings section, written only while an alert exists, as Power & Freq does. Whether it shares the alert editor and storage with Power & Freq is an open question; this PRD assumes separate storage so the two add-ons can be turned on and off apart.
8. **Units**: memory shown with the app's existing size formatting; CPU as percent of the whole machine, as in Processes.

## Testing Decisions

A good test checks behaviour visible from outside: which notifications are raised for a series of samples, which state the alert list shows. It does not check internal fields.

**Seam: the recording add-on context, one seam.** The add-on is built with `AddonContext::recording()`, fed made-up samples through its `on_sample` hook, and its notifications are read from the recording runner's `Notify` launches. No real process, no real notification.

1. **Evaluator (pure):** above-for-duration triggers once and clears with hysteresis; short bursts do not trigger; memory above a value; memory growth by the agreed definition; a process that ends drops its state; a reused PID is a new process; "any process" gives one transition per process.
2. **Add-on through the seam:** a triggered alert shows exactly one notification with the process name and value; no notification while no rule exists; turning the add-on off leaves no thread and no notification; saved alerts survive off and on.
3. **Shared add-on contract tests** from the add-on platform PRD (registry entry, off means not in the menu, settings kept).

Prior art: `a_triggered_alert_shows_one_notification` and `saved_alerts_watch_from_the_start_and_stop_when_it_is_turned_off` in the Power & Freq add-on; the Power & Freq evaluator tests.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Acting on the process automatically (ending it, lowering its priority): that is closer to per-program rules (I-16).
- Alerts on disk, GPU or network use per process.
- Notification buttons or actions.
- Keeping alerts running with the window closed before I-19 exists.
- Linux notifications themselves: they come from I-02.

## Further Notes

- Depends on: I-02 for Linux notifications; I-19 for the window-closed case. Works window-open without either.
- Assumptions to verify:
  - Samples reach add-ons only from the UI frame loop today (the app pulls samples in its update step and hands them to the add-ons). With speed 0 (paused) no new sample arrives, so alerts do not evaluate; confirm this is acceptable.
  - Demand is an assumption (no user research), as `docs/product/ideas.md` and `priorities.md` note.
- Open questions (must be answered before implementation):
  - Should it share the alert editor and storage with Power & Freq alerts? (from `ideas.md`)
  - What exactly is "memory growing steadily over a period": a minimum growth per minute, a fraction of growth, or growth in every sub-interval?
  - Does "a program" mean one process or all processes of the same executable (several processes of one browser-like program)?
  - Should a notification open Processes on the process when clicked, or is the link in the add-on's list enough?
  - Default values for a new alert (CPU value, duration, memory value).
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.
