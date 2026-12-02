# Scheduled tasks in Startup apps

Idea I-06 (`docs/product/ideas.md`), Now list in `docs/product/priorities.md`. Published as issue #185.

## Problem Statement

Many programs start themselves through scheduled tasks (updaters, telemetry, helpers) rather than through login entries. On Windows the Startup apps page reads only the Run keys and the Startup folder, so these tasks stay invisible. On Linux the page reads the XDG autostart folders and the user's systemd units, but not systemd timers or cron tables. On macOS the page lists launchd jobs that run at load or are kept alive, and deliberately skips jobs that run on a calendar or an interval. A user who wants to know what runs on this machine without being asked cannot see a whole category of it.

## Solution

- Startup apps gains a second tab, "Scheduled", beside the current list (owner decision 2026-12-02: a tab of Startup apps, not a new page or add-on).
- The tab lists tasks that run on a schedule or at logon/boot, with name, program, trigger, last run, next run, last result and publisher, where the system reports each.
- The user can turn a task off or on, and run it now. Nothing else: triggers are not edited (scope fixed by the owner on 2026-12-02).
- System tasks are hidden by default, as Microsoft-signed processes are hidden in Processes, and can be shown.
- Delivery order follows `docs/product/priorities.md`: Windows first, then Linux timers, then macOS.

## User Stories

1. As a Windows user, I want a "Scheduled" tab in Startup apps, so that I can see the tasks that start programs on a schedule or at logon.
2. As a Windows user, I want each task to show its name, program, trigger, last run, next run and last result, so that I can tell what it does and whether it works.
3. As a Windows user, I want each task to show the publisher of its program, so that I can tell a known vendor's updater from something unknown.
4. As a Windows user, I want the system's own tasks hidden by default, so that the list shows what installed programs added.
5. As a Windows user, I want to show the system's tasks when I ask, so that I can still inspect them.
6. As a Windows user, I want to turn a task off, so that an updater or helper I do not want stops starting itself.
7. As a Windows user, I want to turn a task I turned off back on, so that a mistake is easy to undo.
8. As a Windows user, I want to run a task now, so that I can check what it does without waiting for its trigger.
9. As a Windows user, I want a task the app cannot change with my rights to say why, so that I know an administrator is needed.
10. As a Windows user, I want tasks I cannot read with my rights to be reported as not shown, so that I do not think the list is complete when it is not.
11. As a Linux user, I want my user systemd timers and the system's timers in the tab, so that I see what systemd runs on a schedule.
12. As a Linux user, I want each timer to show the unit it starts, its last and next run, so that I can tell when it acts.
13. As a Linux user, I want to turn a timer off or on and run its unit now, so that I control it from the same place as my login apps.
14. As a Linux user, I want a change to a system timer to ask for administrator permission the same way the Services page does, so that the flow is familiar.
15. As a Linux user, I want my own cron table and the system cron files listed, so that jobs started by cron are not hidden.
16. As a Linux user on a system without systemd, I want the tab to show the cron jobs alone and say that no timers can be read, so that a missing source is not a silent gap.
17. As a macOS user, I want launchd jobs that run on a calendar or an interval in the tab, so that the jobs the Startup list skips are visible.
18. As a macOS user, I want to turn such a job off or on with the same launchd override the Startup list uses, so that its property list is never edited.
19. As a macOS user, I want Apple's own jobs in the system folder not listed, as in the Startup list, so that the tab shows only what was added.
20. As a user, I want a source that cannot be read to be named on the tab while the other sources still show, as the Startup list does today, so that one failure does not empty the tab.
21. As a user, I want a band at the top of the tab that names where the list comes from and how many tasks are on, so that the tab reads like the Startup list.
22. As a user, I want to open the location of a task's program, so that I can inspect the file.
23. As a user, I want a missing last or next run to show as empty, never invented, so that the tab stays honest, as the Startup list has no invented impact column.
24. As a user, I want Refresh to reread the tab, so that a change made outside the app shows.
25. As a user, I want the chosen task to stay chosen while I switch tabs, so that I do not lose my place.
26. As a user, I want Run now to tell me it started, or why it did not, so that I know the click did something.
27. As a user on a system where the feature is not available, I want the tab to show the unavailable state and read nothing, as the Startup list does, so that the app does not pretend.
28. As a maintainer, I want tests that never start, stop or change real tasks, so that the suite is safe to run anywhere.

## Implementation Decisions

1. **Placement.** A tab inside the Startup apps core page; the current list becomes the first tab. The page keeps owning its lists and its selection, one per tab.
2. **One source shape, reused.** Each place tasks come from is a source with the same shape as the existing startup source (an id, a list that can fail alone, a change that goes back to the source that read the entry), extended with "run now". The tab shows the lists of all sources together, every task marked with its source, and names each source that failed. This reuses the "a source that fails does not hide the other" rule already proven for startup sources.
3. **Task record.** Name, program (command), trigger (as text the system gives), last run, next run, last result, publisher, enabled, source, key within the source, file where one exists, and whether it is a system task. Fields the system does not report stay empty.
4. **Windows source: Task Scheduler.** Enumerate tasks through the Task Scheduler 2.0 interface (folders, triggers, last/next run, last result, enabled). Turn off/on sets the task's enabled flag; Run now asks the task to run. Publisher comes from the existing signature module on the task's program. "System task" means the program carries the Microsoft Windows signature, the same rule the Processes "show Microsoft" toggle uses (assumption: this rule fits tasks well enough; tasks under the system's own task folders could be used instead or as well).
   - Reading through the COM interface is preferred over parsing the output of the command-line tool, whose column names follow the system language (assumption, to check).
   - Tasks created by other accounts may not be readable without administrator rights (unverified in `ideas.md`). They are not elevated for in this slice; the tab says how many could not be read, if the interface reports it.
5. **Linux sources.**
   - systemd timers, user and system: `systemctl [--user] list-timers --all`, JSON where this systemd has it, plain text otherwise, with the same fallback pattern the Services and startup readers already use. Turn off/on is `systemctl [--user] disable|enable <timer>`; Run now is `systemctl [--user] start <service it activates>`. System timers go through `pkexec`, as the Services page does; user timers need no elevation.
   - cron: the user's own table and the system cron files that the user can read. Reading other users' tables needs root and is not done. How cron jobs are turned off is an open question (see Further Notes); Run now for a cron line is not offered until that is decided (assumption).
6. **macOS source.** The existing launchd job reader, with the same property-list reader and the same override mechanism (`launchctl disable|enable`), listing jobs with a calendar or interval trigger, which the Startup list skips today. Run now is `launchctl kickstart` on the job (assumption: works for user agents without a prompt; Mac-wide jobs go through the administrator prompt the app already uses).
7. **Names are checked before anything runs.** As the systemd startup source already refuses a name that is not a unit, every source refuses a key that could be read as an option or that is not of its kind, without running anything.
8. **Availability.** A new feature entry for scheduled tasks, available on each system once its source ships. Until then the tab shows the unavailable state.
9. **No new elevated runner.** Elevation uses the existing one-shot routes (`pkexec`, the macOS administrator prompt). The per-session helper (I-20) is not used: its request list is read-only and does not include scheduled tasks.

## Testing Decisions

A good test checks what the user or the system sees: which rows appear, which command and arguments run, which message comes back. It does not check how the code is built inside.

**Seams (prefer existing):**
- **Process runner, with the recording runner**, for every source that runs a program (systemd timers, launchd, Run now). Prior art: the systemd user startup source tests and the launchd job tests, which record `systemctl` and `launchctl` calls and script their output.
- **File-system root (`FsRoot`)** for files read from disk (cron tables, launchd property lists, timer unit files). Prior art: the launchd and XDG autostart tests.
- **The system lists seam behind the page** (the fake that scripts the startup list) extended with the scheduled list, for page tests. Prior art: the Startup apps page tests ("a startup source that could not be read is told on the page", "no impact column", "refresh rereads the list").
- **Windows Task Scheduler:** a reader trait with the real COM reader in the app and a fake in tests, as the Drivers add-on does with its listing reader. This is the one new seam; it is needed because the COM interface does not go through the process runner.

Tests:
1. Each source lists its tasks with the fields the system gives, leaves missing fields empty, and marks system tasks.
2. JSON and plain-text `list-timers` output read the same.
3. Turn off, turn on and Run now run exactly the expected command; system timers go through `pkexec`; a refused change says why.
4. A key that is not a unit or job is refused without running anything.
5. A failing source is named on the tab and does not hide the others.
6. System tasks are hidden by default and shown when asked.
7. The tab shows no invented field and reads nothing when unavailable.
8. Windows and macOS manual checks on a real system, recorded under `docs/reviews/`: list, turn off and on, run now, a task owned by another account.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Editing triggers, creating or deleting tasks (owner decision 2026-12-02: on/off and run now only).
- Reading other users' cron tables or other accounts' Windows tasks with elevation.
- Any impact or "slows startup" figure.
- The elevated helper (I-20).
- Boot time analysis (I-07).

## Further Notes

- Evidence: `src/startup_entries/windows.rs` header ("the Run keys and the Startup folder"); Task Scheduler enumeration: https://learn.microsoft.com/en-us/windows/win32/taskschd/enumerating-tasks-example ; `GetRunningTasks` returns only tasks at or below the caller's security context: https://learn.microsoft.com/en-us/windows/win32/api/taskschd/nf-taskschd-itaskservice-getrunningtasks .
- Assumptions to verify before building:
  - which Windows tasks a standard user can read and change;
  - the `windows-sys` features needed for the Task Scheduler interface (the crate already enables COM);
  - the systemd version where `list-timers` gained JSON output;
  - `launchctl kickstart` behaviour for user agents.
- Use the `ui-page-workflow` skill for the tab: functional draft, prototype for review, then the final style.
- Depends on: Startup apps and the signature module. Unblocks: nothing.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Linux cron: how is a cron job "turned off"? Commenting its line in the user's table changes a file the user owns; offering only Run now and read-only listing for cron is the alternative. (Blocks the cron part only.)
- macOS: a launchd job that both runs at load and has a calendar trigger, does it show in both tabs or only in the Startup list?
- Editing triggers: recorded as still undecided in `ideas.md`; this PRD treats it as out of scope.
