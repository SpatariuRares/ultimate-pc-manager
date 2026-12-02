# Find what is using a file or folder

Idea I-09 (`docs/product/ideas.md`), Now list in `docs/product/priorities.md`. Published as issue #188.

## Problem Statement

"The file is in use" blocks deleting, moving or ejecting, and the system rarely says which program holds it. The Process Inspector already shows the files one process holds open (from the system-wide handle list on Windows, `/proc/<pid>/fd` on Linux, libproc on macOS), but the user has to guess the process first. The reverse question, "who holds this file?", has no answer in the app.

## Solution

- The user picks a file, folder or drive and sees the processes that hold it open, with "Go to process" and "End process" on each.
- The search is offered from Disk Space items, from a File menu entry and from the command line.
- A search runs off the window's thread, shows progress and has a Stop button.
- This slice covers the processes the user can read with their own rights. Other users' and system processes are an optional elevated rescan through the per-session read-only helper (I-20, request "find who uses a file among system processes"), which joins when I-20 exists (owner decision 2026-12-02; priorities: ship without elevation first).

## User Stories

1. As a user who cannot delete a file, I want to see which processes hold it open, so that I can close the right program.
2. As a user, I want to pick a folder and see which processes hold files inside it, so that I can move or delete the folder.
3. As a user who cannot eject a drive, I want to see which processes hold files on it, so that I can eject it safely.
4. As a user, I want each result to show the process name, process id, user and the path it holds, so that I can tell which file blocks me.
5. As a user, I want "Go to process" on a result, so that I can see the process in Processes.
6. As a user, I want "End process" on a result, with the same confirmation the app uses elsewhere, so that I can free the file in one step.
7. As a user, I want the list rechecked after I end a process, so that I see whether the file is free now.
8. As a user, I want to start the search from a Disk Space item's actions, so that I can free a large item I am cleaning up.
9. As a user, I want a File menu entry that opens a picker for a file or folder, so that I can search for anything on the machine.
10. As a user, I want to start the app from the command line with a path to search, so that I can use it from a terminal or a script.
11. As a user, I want a folder or drive search to show progress and a Stop button, so that a slow search never traps me.
12. As a user, I want the window to stay responsive while a search runs, so that I can keep working.
13. As a user, I want "No process holds this open" when the search found nothing, so that I know the search finished.
14. As a user, I want the result to say that processes of other users and the system were not searched, so that I know a result may be incomplete.
15. As a user, I want, once I-20 exists, a "Search system processes too" action that asks for administrator permission once per session, so that I can find a service that holds the file.
16. As a user who declines that prompt, I want my own results kept, so that declining costs nothing.
17. As a user, I want a path that no longer exists to say so plainly, so that I do not wait for nothing.
18. As a user, I want paths with spaces, non-ASCII characters or long Windows paths to work, so that real file names are found.
19. As a user, I want a process that exits during the search to disappear from the results, not to fail the search, so that the result is current.
20. As a Windows user, I want the search to find programs holding a file the way the system's own "in use" check does, so that the answer matches the error I saw.
21. As a Linux user, I want the search to read each process's open files from `/proc`, so that it works without extra tools.
22. As a macOS user, I want the search to read each process's open files through the same source the Inspector uses, so that results agree with the Inspector.
23. As a user on a system where the open-files feature is not available, I want the entries hidden or shown as unavailable, as the Inspector does, so that the app does not pretend.
24. As a maintainer, I want tests that never end real processes, so that the suite is safe.

## Implementation Decisions

1. **Core feature, not an add-on.** It reuses the Inspector's readers and the Processes actions; `ideas.md` types it as an improvement. Availability follows the existing open-files feature.
2. **One query, per-system readers.** A query takes a path and a scope (file, folder, drive) and returns matches (pid, name, user, held path). It is built on the same per-process open-resource readers the Inspector uses, run over every process the user can read, filtered by path.
   - Linux: walk `/proc/<pid>/fd` through the file-system root, as the Inspector's Linux reader does.
   - macOS: libproc file descriptors, as the Inspector.
   - Windows, file: Restart Manager (`RmGetList`), which returns the processes using a registered file without administrator rights for the user's own processes. Windows, folder or drive: Restart Manager needs each file registered, so the scan uses the Inspector's handle list instead (assumption: the handle list is the better route for folders; it is slow, hence the worker thread and Stop).
3. **Path matching is one pure function.** Given a target and a held path, it decides a match (exact file; prefix within the folder or drive, on component boundaries; case rules per system; Windows device-path to drive-letter mapping through the existing path conversion). The folder depth (subtree or folder only) is an open question.
4. **Worker thread and Stop.** The search runs on a worker with a stop flag, as other long reads do; results stream in as processes are read; Stop keeps what was found.
5. **Actions.** "Go to process" uses the app's existing go-to-process action; "End process" uses the existing process actions and their confirmation.
6. **Entry points.**
   - Disk Space: an item action on files and folders.
   - File menu: an entry that opens the open dialog or folder picker the platform already offers.
   - Command line: a new flag that takes a path and opens the result window on start (name to be chosen; the only flag today is `--screenshot`).
7. **Elevated rescan through I-20 only.** When the helper exists, "Search system processes too" sends request (1) of its closed read-only list and merges the answers. No one-shot elevated job is added for this.

## Testing Decisions

A good test checks what the user sees: which processes are listed for a given path, which action runs. It does not check internals.

**Seam: the file-system root over a fake `/proc` tree**, the highest existing seam where the whole query runs for real (process walk, open-file read, path matching, results). Prior art: the Linux `proc_info` tests and the `counts_in` / `hosted_units_in` readers built over a root. Windows and macOS readers sit behind the same query interface; their system calls are checked by manual checks, as the Inspector's are.

Tests:
1. A file held by one process is found; a file held by none gives "No process holds this open".
2. A folder search finds files inside it and does not match a sibling whose name shares a prefix.
3. Path matching (pure): Windows case-insensitive, Linux and macOS case-sensitive (assumption for macOS volumes), device paths mapped to drive letters, long paths.
4. A process that vanishes mid-search is skipped.
5. Stop ends the search and keeps the found results.
6. "End process" goes through the existing confirmation and process action, with the recording runner, and the list is rechecked.
7. The command-line flag opens the search on the given path; a missing path shows the plain error.
8. Unavailable feature: entries hidden or unavailable, nothing read.
9. Manual check on each system, recorded under `docs/reviews/`: a file held by a test program, a folder, a USB drive.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Closing a single handle inside another process (only ending the process is offered).
- The elevated helper itself (I-20), and the elevated rescan until it exists.
- Unlocking files automatically on delete in Disk Space.
- Watching a file over time.

## Further Notes

- Evidence: Restart Manager `RmGetList`: https://learn.microsoft.com/en-us/windows/win32/api/restartmanager/nf-restartmanager-rmgetlist ; open-files readers in `src/inspector.rs` and `src/proc_info/`; `Feature::OpenHandles` availability in `src/availability.rs`.
- Assumptions to verify: Restart Manager is reachable through the `windows-sys` features the app enables (a feature flag may need adding); handle-list speed for a drive-wide search.
- Depends on: nothing for this slice; I-20 for the elevated rescan (soft).
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Folder search: the whole subtree of a folder, or only the folder itself? (Open in `ideas.md`.)
- The command-line flag's name and whether it opens the full app or only the result window.
