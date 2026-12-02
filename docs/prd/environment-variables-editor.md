# Environment variables editor

Idea I-12 (`docs/product/ideas.md`), Later in `docs/product/priorities.md`. Published as issue #191.

## Problem Statement

Editing PATH and other environment variables is error-prone. On Windows the built-in dialog is cramped: PATH is one long value or a small list, entries that no longer exist are not flagged, and a mistake has no undo. On Linux and macOS the values live in several shell and session files, and users do not know which file applies, in which order, or when a change takes effect. The app already shows one process's environment in the Inspector, but nothing explains or edits the variables new programs will get.

## Solution

- A new add-on page lists user and system environment variables.
- PATH (and other list-like variables) is shown as a list, one entry per row, with entries that do not exist on disk flagged.
- Each value says which file or store it comes from and when a change takes effect.
- On Windows the user edits variables, with undo; user scope needs no administrator rights, system scope asks through the existing elevated route.
- On Linux and macOS the first scope depends on an open question: read-only explanation, or editing too.

## User Stories

Reading, all systems:

1. As a user, I want to see my user environment variables and the system ones in separate groups, so that I know which apply only to me.
2. As a user, I want to see PATH as a list with one entry per row, so that I can read it.
3. As a user, I want PATH entries that do not exist on disk flagged, so that I can spot stale entries.
4. As a user, I want duplicate PATH entries flagged, so that I can tidy them.
5. As a user, I want each variable to say which file or store it comes from, so that I know where to change it.
6. As a user, I want each variable to say when a change would take effect (new programs, next login, new terminal), so that I am not surprised that a running program still sees the old value.
7. As a user, I want to search variables by name or value, so that I can find one quickly.
8. As a user, I want to copy a variable's name or value, so that I can paste it elsewhere.
9. As a user, I want values that reference other variables shown both as written and as expanded, so that I can see what a program will get.
10. As a user, I want very long values wrapped or opened in a larger view, so that nothing is cut off.

Editing, Windows:

11. As a Windows user, I want to add, edit and remove a user variable without administrator rights, so that I can fix my own settings.
12. As a Windows user, I want to add, edit and remove a system variable after an administrator prompt, so that the app itself does not need to run elevated.
13. As a Windows user who dismisses the administrator prompt, I want to be told that nothing was changed, so that I am not left guessing.
14. As a Windows user, I want to add, remove and reorder PATH entries as list rows, so that I never edit one long string by hand.
15. As a Windows user, I want to browse for a folder when adding a PATH entry, so that I do not mistype it.
16. As a Windows user, I want to undo my last changes, so that a mistake is easy to reverse.
17. As a Windows user, I want to review the changes before they are written, so that I apply them on purpose.
18. As a Windows user, I want variables that contain references (`%NAME%`) to keep them after an edit, so that dependent values still expand.
19. As a Windows user, I want other programs to be told that the environment changed when I apply, so that newly started programs see the new values.
20. As a Windows user, I want to be warned when a value is longer than the system allows, so that it is not cut silently (assumption: the limit to enforce must be verified).
21. As a Windows user, I want variable names that are invalid (empty, containing `=`) refused, so that I cannot write a broken entry.

Linux and macOS:

22. As a Linux user, I want to see which session files and shell files set each variable, and in which order they apply, so that I understand which one wins.
23. As a Linux user, I want the page to say which files apply to graphical apps and which only to terminals, so that I know why an app and a terminal disagree (assumption: depends on the session).
24. As a macOS user, I want to see which shell files set each variable, and that graphical apps do not read them, so that I know where a change will apply (assumption).
25. As a Linux or macOS user, I want to open the file that sets a variable in my editor, so that I can change it myself.
26. As a Linux or macOS user, I want lines the app cannot understand (conditions, command output) shown as "set by a script" rather than guessed, so that the page never misleads me.

Shared:

27. As a user, I want the page to load without slowing the rest of the app, so that opening it costs little.
28. As a user, I want the add-on's requirements to say what it reads and writes and when it asks for administrator rights, so that I know before turning it on.
29. As a maintainer, I want tests to run without touching the real registry or my shell files, so that the suite is safe.

## Implementation Decisions

1. **A new free add-on**, designed for all three systems (the default), registered with one registry line like the other add-ons. It owns its reader and writer, following the "Readers owned by an add-on" rule in `docs/addons.md` (as Drivers owns its listing reader): the real one in the app, a fake in tests.
2. **The add-on's store interface** (one trait): list variables by scope with their origin and "takes effect" text; on systems that allow editing, apply a set of changes to one scope. It returns plain data, no egui or system type.
3. **Windows store.**
   - User scope: the user's environment key in the registry, read and written with normal rights.
   - System scope: the machine environment key, read with normal rights; written through the existing protected elevated PowerShell route, so Windows asks through UAC and the app never runs elevated.
   - Value types are kept: a value stored as expandable keeps that type; a new value containing `%` references is stored as expandable (assumption: matches what the system dialog does).
   - After a write, the change is broadcast to other programs (the environment-changed setting message), so new programs started from the shell see it.
4. **Linux store.** Reads `~/.config/environment.d` (systemd user sessions), `/etc/environment` and the usual shell profile files, and explains their order. Which files apply depends on the session (assumption). Only simple assignments are parsed; anything else is shown as "set by a script". Writing depends on the open question.
5. **macOS store.** Reads the shell files (for terminals) and explains that graphical apps do not read them; there is no single persistent store for graphical apps (assumption). Writing depends on the open question.
6. **PATH as a list (pure).** One pure module splits and joins list values with the system's separator, keeps empty entries visible, flags missing folders (through an injected "exists" check) and duplicates, and keeps the order.
7. **Undo.** Edits are staged in the page with undo and redo, and written only when the user applies them. Whether a backup is written before every apply is an open question.
8. **Validation.** Names that are empty or contain `=` are refused; on Windows, values over the system limit are refused with a message (assumption on the exact limit).
9. **Inspector unchanged.** It keeps showing one process's environment; this page shows what new programs will get.

## Testing Decisions

A good test checks behaviour visible from outside: what the page lists for a given store, what changes are written and which message is shown. It does not check how the code is built inside.

**Seam: the add-on's own store interface.** Tests give the add-on a fake store with fixed variables and record the changes it is asked to apply. This is the existing add-on-owned reader pattern (Drivers and its fake listing reader). Inside the Windows store, system-scope writes go through the context's process runner, so the elevated script is checked with the recording runner, as the Drivers elevated jobs are.

1. **PATH list (pure):** split and join round-trip; missing and duplicate entries flagged; empty entries kept; `%NAME%` references preserved; the separator per system.
2. **Page through the fake store:** variables grouped by scope with origin and "takes effect" text; search; staged edits with undo and redo; apply sends exactly the staged changes; invalid names refused; a dismissed administrator prompt reports that nothing was changed.
3. **Windows store:** the elevated write script, through the recording runner, carries the name, value and type as arguments, never spliced into script text. Real registry access is covered by an ignored test on a throwaway variable, like the existing ignored real-system tests.
4. **Linux and macOS readers (pure):** parsing fixture files (`environment.d`, `/etc/environment`, profile files) into variables with origins; lines that are not simple assignments become "set by a script".
5. **Add-on contract:** the new add-on is covered by the existing contract tests through its registry line, with no new contract tests.
6. **Manual check** on each system, recorded under `docs/reviews/`: edit a user variable and a system variable on Windows and open a new terminal to see it; confirm the origins shown on a Linux desktop and a Mac.

Test scratch state stays outside the worktree (`mktemp -d`). Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

## Out of Scope

- Changing the environment of programs that are already running.
- Per-process environment (the Inspector covers it).
- Variables set by development tools for one project (direnv-style files, IDE run configurations).
- Writing shell files on Linux and macOS until the open question is answered.
- Profiles or sets of variables to switch between.

## Further Notes

- Evidence: a separate system utility exists only to edit environment variables, which shows the need (link omitted per ADR 0002); product direction "settings done right" (`docs/future-work.md`).
- No owner decision is recorded for this idea beyond the general ones (features with an elevated part are acceptable).
- Assumptions to verify before building:
  - which Linux files apply to graphical sessions and to terminals on GNOME and KDE with systemd;
  - macOS has no single persistent store for graphical apps;
  - the value-length limit and the value type the system dialog writes on Windows.
- Depends on: nothing.

Open questions (must be answered before implementation):

1. Linux and macOS: read-only explanation, or editing too? (Recorded in `ideas.md`.)
2. Back up before every write? If so, where are backups kept and how are they restored? (Recorded in `ideas.md`.)
