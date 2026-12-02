# Crash and reliability history

Idea I-08 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #187.

## Problem Statement

When an app crashes, hangs or the system restarts unexpectedly, the user has no single timeline of what failed and when. Each system keeps these records in a different, hard-to-find place: reliability records on Windows, crash report files on macOS, crashes captured by the journal on Linux. The app shows what runs now (Processes, Flight Recorder) but nothing about what failed before.

## Solution

- A free add-on, "Crash history" (owner decision 2026-12-02: add-on, free), with a page that shows a timeline of application crashes, hangs, unexpected shutdowns and failed updates.
- Events are grouped by app, with counts over time and the faulting module where the system records it.
- Each event links to the running process (if any), to its installed app (through the Installed Apps owner-of-paths capability) and to its report or log.
- By default the page shows what the user can read with their own rights. Other users' crashes are an optional elevated view served by the per-session read-only helper (I-20, request "crashes of all users"); without the helper the page works and says what is not shown.

## User Stories

1. As a user, I want one page that lists recent crashes, hangs and unexpected shutdowns, so that I do not search several system tools.
2. As a user, I want events grouped by app with a count, so that I see which program fails most.
3. As a user, I want counts over time (per day), so that I can tell whether a problem started recently.
4. As a user, I want each event's time, app, kind (crash, hang, unexpected shutdown, failed update) and faulting module where known, so that I can describe it to someone.
5. As a user, I want to open the report or log the event came from, so that I can read the full detail.
6. As a user, I want to jump to the running process of a crashed app, so that I can inspect it now.
7. As a user, I want to jump to the installed app a crashed program belongs to, so that I can update or uninstall it.
8. As a Windows user, I want reliability records (app crashes, hangs, unexpected shutdowns, failed updates) in the timeline, so that the page covers what the system recorded.
9. As a macOS user, I want my crash reports in the timeline, so that I see crashes of my apps.
10. As a macOS user, I want crash reports I cannot read to be counted as not shown, so that I know the list may be partial.
11. As a Linux user with systemd-coredump, I want my crashed programs in the timeline, so that I see what dumped core.
12. As a Linux user without systemd-coredump, I want the page to say that this system does not record crashes, so that an empty list is not mistaken for "no crashes".
13. As a user, I want the page to say when other users' crashes are not shown, so that I know the view is limited to my account.
14. As a user, I want to turn on an elevated view of all users' crashes once per session, so that I can see system services' crashes too.
15. As a user who declines the administrator prompt, I want the page to keep my own events, so that declining costs nothing.
16. As a user, I want the add-on to read nothing until I open its page, so that it does not cost anything in the background.
17. As a user, I want reading the history to run off the window's thread with a visible progress state, so that the window never freezes on a large history.
18. As a user, I want Refresh to reread the history, so that a crash that just happened shows.
19. As a user, I want a malformed report to be skipped and counted, so that one bad file does not empty the page.
20. As a user, I want to filter by app and by kind, so that I can focus on one problem.
21. As a user, I want the add-on to be turned on or off in Settings, Add-ons, with what it requires shown, so that it behaves like the other add-ons.
22. As a user of the System report (I-18), I want recent crashes available as a report section when this add-on is on, so that support sees them.
23. As a maintainer, I want parsers tested on recorded real samples, so that a format change shows as a failing test.

## Implementation Decisions

1. **Add-on.** Registered in the add-on registry, tier free, no network, `admin: false` (elevation is an optional part). It keeps the add-on contract (threads stop when off, late results dropped).
2. **One event record, three readers.** A common event (time, app name, program path, kind, faulting module, report path or log reference, user if known) produced by one reader per system. The add-on owns its reader, as Drivers owns its listing reader: the real reader in the app, a fake in tests.
3. **Windows reader.** Reliability records (`Win32_ReliabilityRecords`). The code base does not query WMI today (checked by code search; the note in `ideas.md` that WMI is "already reachable through the platform" is not confirmed). Proposed route: PowerShell `Get-CimInstance` through the process runner with JSON output, since PowerShell is already a platform feature on Windows (assumption; the alternative is a WMI crate or COM, a new dependency).
4. **macOS reader.** JSON `.ips` crash reports in the user's DiagnosticReports folder, read through the file-system root. A pure parser maps one report to an event. The system folder may need administrator rights (assumption).
5. **Linux reader.** `coredumpctl list --json=short` through the process runner. The JSON field names are not published; they must be recorded from a real system before the parser is written. If `coredumpctl` is missing, the page says the system does not record crashes. The fallback to kernel and journal messages mentioned in `ideas.md` is an assumption and is not part of this slice.
6. **Elevated view through I-20 only.** "Crashes of all users" is request (4) of the helper's closed, read-only list. The add-on asks for it; it never runs its own elevated job. Until I-20 exists, the option is not shown.
7. **Links.** "Go to process" uses the app's existing go-to-process action; "Show installed app" asks the owner-of-paths capability (Installed Apps) and is hidden when no add-on offers it; "Open report" opens the file or log in the system viewer.
8. **Read only.** The page never deletes reports (see open question).
9. **Report section for I-18.** If I-18 defines a report-section capability, this add-on offers the recent events through it.

## Testing Decisions

A good test checks what the user sees and what runs: which events appear, grouped how, which command runs, which message shows. It does not check internals.

**Seam: the add-on's own reader trait,** with a fake in tests, as the Drivers add-on's listing reader. Behind it:
- **pure parsers** for each system's raw data (Windows JSON, `.ips` JSON, `coredumpctl` JSON), tested on fixtures recorded from real systems (prior art: the fixtures folder under `tests/`, the systemd JSON parsers);
- **the recording runner** for the commands the Windows and Linux readers run (prior art: the systemd and launchd source tests);
- **the file-system root** for the macOS folder (prior art: the launchd job tests).

Tests:
1. Each parser turns a recorded sample into the expected events; a malformed entry is skipped and counted.
2. Grouping by app and counts per day.
3. A missing `coredumpctl` gives the "this system does not record crashes" state.
4. The page reads nothing until opened and stops its work when the add-on is turned off (add-on contract tests, which every registered add-on runs).
5. "Show installed app" is offered only when the owner-of-paths capability is present (prior art: Disk Space's link to Installed Apps).
6. The elevated option is hidden without I-20.
7. Manual check on each system, recorded under `docs/reviews/`: a deliberately crashed test program appears.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Deleting or clearing reports (open question).
- Sending reports anywhere.
- Driver crash attribution (Drivers is listed as related, not part of this slice).
- The elevated helper itself (I-20).
- Kernel and journal message fallback on Linux without systemd-coredump.

## Further Notes

- Evidence: Windows reliability records: https://learn.microsoft.com/en-us/previous-versions/windows/desktop/racwmiprov/win32-reliabilityrecords ; macOS `.ips` reports: https://developer.apple.com/forums/thread/693681 ; `coredumpctl`: https://man7.org/linux/man-pages/man1/coredumpctl.1.html ("an unprivileged user will normally only see information about crashing programs of this user").
- Assumptions to verify: the reliability provider is enabled on client Windows; PowerShell route speed on a large history; the macOS system folder's rights.
- Depends on: I-20 for the optional elevated view (soft). Feeds: I-18.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Does the app read reports only, or also offer to clear them? (Open in `ideas.md`; this PRD assumes read only.)
- Linux: the `coredumpctl --json` field names must be recorded from a real system before the parser is written.
- Windows: PowerShell `Get-CimInstance` or a direct WMI route?
- The add-on's display name ("Crash history" is a working name).
