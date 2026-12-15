# Scheduled tasks on macOS: manual check (#344)

Check, on a real Mac, of the Scheduled tab of Startup apps (PRD #185, ticket #344).

- **Date:** 2026-12-16
- **System:** macOS (Darwin 25.6.0), Apple silicon, user `gui/501`
- **Build:** `cargo build --release` at `b9ec3bf` (develop, release 0.9.1)
- **Method:** the app was started with `--page "Startup apps" --startup-tab scheduled --screenshot <file>` to see what the tab reads. The on/off and Run now steps ran the exact `launchctl` commands the source sends (pinned by the tests in `src/scheduled_tasks/launchd_jobs.rs`), then the tab was read again. The window's switch and Run now button were not clicked: that step was done by the owner (see "Owner check").

## Results

| # | Step | Result |
|---|------|--------|
| 1 | The tab lists the calendar and interval jobs | OK: 3 jobs, "3 of 3 tasks are on": `com.alienator88.Pearcleaner.homebrew-autoupdate` (user, `StartCalendarInterval`), `com.google.GoogleUpdater.wake` (user, `StartInterval` 3600), `com.google.GoogleUpdater.wake.system` (Mac-wide LaunchDaemon). These are exactly the plists with a calendar or interval key in `~/Library/LaunchAgents`, `/Library/LaunchAgents` and `/Library/LaunchDaemons`. |
| 2 | Apple's own jobs are not listed | OK: no `com.apple.*` job on the tab. |
| 3 | Turn a user job off | OK: `launchctl disable gui/501/com.google.GoogleUpdater.wake` exit 0, `print-disabled` shows `disabled`; the tab reads "2 of 3 tasks are on" and the row shows **Off**. |
| 4 | Turn it back on | OK: `launchctl enable gui/501/com.google.GoogleUpdater.wake` exit 0; the row shows **On** again. The property list was not edited. |
| 5 | Run now on a user job | OK: `launchctl kickstart gui/501/com.google.GoogleUpdater.wake` exit 0 with no prompt; `runs` went from 8 to 9, state `running`, last exit code 0. |
| 6 | Run now refused | OK: `kickstart` on an unknown label exits 113 with `Could not find service "…" in domain for user gui: 501`, the first line the source shows (same text as the test `a_refused_run_says_why`). |
| 7 | A job with run-at-load and a calendar | OK: a temporary `~/Library/LaunchAgents/com.upcm.check344.overlap.plist` (`/usr/bin/true`, `RunAtLoad` + `StartCalendarInterval`, never loaded) appeared only on the Apps tab ("User LaunchAgent"), not on the Scheduled tab. The file was removed right after. |
| 8 | Last run, Next run | Empty for every job: launchd does not report them, and the tab invents nothing. |

## Assumption answered

- **How `launchctl kickstart` behaves for user agents (PRD #185, Further Notes):** it starts the job at once, needs no administrator prompt, and returns 0. It also starts a job that is turned **off** (disable + kickstart returned 0): the override stops launchd from starting the job on its own, not a manual start.

## Findings (fixed)

1. **"Unit started" column on macOS.** `PROGRAM_LABEL` in `src/scheduled_tasks.rs` was `columns.unitStarted` on every system but Windows; "unit" is systemd's word. macOS now uses "Program", as Windows does; Linux keeps "Unit started". Pinned by `on_macos_the_column_names_the_program_a_job_starts` and `on_linux_the_column_names_the_unit_a_timer_starts`.
2. **The "Next run" column was out of view.** With the side panel, the last column (a resizable `remainder`) got almost no width at the default window size. The program column is now the non-resizable `remainder` (egui sizes it again each frame) and the two time columns are fixed, so all five headings stay in view. Pinned by `every_scheduled_heading_is_in_view_at_the_default_window_size` (page width 1120 points, the share of the 1335-point default window).

## Owner check

- 2026-12-16: the owner confirmed in the window that the tab works (switch and Run now).
- Not recorded separately: a Mac-wide job (`com.google.GoogleUpdater.wake.system`) through the administrator prompt, including Cancel at the prompt.
