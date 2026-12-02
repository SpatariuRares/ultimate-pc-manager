# Persistent rules per program

Idea I-16 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #195.

## Problem Statement

In Processes the user can set a process's priority, its affinity (which cores it may use) and, on Windows, efficiency mode. These changes last only until the program restarts. A user who always wants a background tool at low priority, or a game kept on certain cores, must repeat the same action every time the program starts, and forgets as often as not.

## Solution

- From the process menu in Processes, the user saves a rule: "always run this program at this priority / on these cores / in efficiency mode".
- The app applies the rule whenever the program starts, and to copies already running when the rule is saved or the app starts.
- One page lists the rules with what each sets and when it was last applied, and lets the user edit, turn off or delete each rule.
- Rules keep being applied while the app runs in the resident background mode with the window closed (owner decision 2026-12-02; requires I-19).
- Per system:
  - Windows: priority, affinity, efficiency mode;
  - Linux: priority (nice) and affinity;
  - macOS: priority (nice) only; affinity and efficiency mode do not exist there.
- Raising priority above normal needs administrator rights on macOS and Linux; that is acceptable (owner decision 2026-12-02). How the app gets those rights for an automatic rule is open (see Further Notes).

## User Stories

1. As a user, I want to save "always at low priority" for a program from its menu in Processes, so that I set it once instead of after every start.
2. As a user, I want to save "only on these cores" for a program, so that it never competes with my main work for the same cores (Windows and Linux).
3. As a Windows user, I want to save "always in efficiency mode" for a program, so that a background tool always uses less power.
4. As a user, I want the rule applied when the program starts, so that I do not have to notice it starting.
5. As a user, I want the rule applied to copies of the program already running when I save it, so that the change takes effect now too.
6. As a user, I want rules applied to programs already running when the app starts, so that rules work after a reboot.
7. As a user, I want every copy of the program to get the rule, so that a program with several processes is covered. (Assumption: "program" matches every process of the same executable; see open questions.)
8. As a user, I want a page that lists my rules with what each one sets, so that I can see them all at once.
9. As a user, I want each rule to show when it was last applied and to which process, so that I can trust it is working.
10. As a user, I want to see when a rule could not be applied and why, so that I can fix it (for example, rights missing, or the process ended first).
11. As a user, I want to edit a rule, so that I can change the priority or cores without deleting it.
12. As a user, I want to turn a rule off without deleting it, so that I can test the difference.
13. As a user, I want to delete a rule, so that the program goes back to the system's defaults at its next start.
14. As a user, I want deleting a rule to leave the running process as it is, so that nothing changes behind my back.
15. As a user, I want rules saved and restored with the app, so that they survive restarts.
16. As a user with background mode on, I want rules applied while the window is closed, so that a program started later still gets its rule (I-19).
17. As a user, I want the app not to fight me: if I change a ruled process by hand in Processes, the rule does not reapply until the program starts again, so that my manual change wins for that run. (Assumption; see open questions.)
18. As a macOS user, I want the rule editor to offer only what macOS supports (priority), so that I am not offered options that cannot work.
19. As a Linux user, I want lowering priority to work without administrator rights, so that the common case needs no prompt.
20. As a Linux or macOS user, I want to be told that a rule raising priority above normal needs administrator rights, so that I know before I save it.
21. As a user, I want the app never to apply a rule to a process of another user without rights, so that the app does not report false success.
22. As a user, I want pausing alerts and rules from the background icon to pause rules too, so that I can silence everything at once (I-19).
23. As a user, I want turning the add-on off to stop applying rules and keep them saved, so that I can turn it back on later without losing them.
24. As a user, I want applying rules to cost little, so that the app stays light in the background.
25. As a maintainer, I want rule matching and application tested without touching real processes, so that tests are safe on any machine.

## Implementation Decisions

1. **A new add-on** with its own id, settings under that id, a Settings or page view listing the rules, and `start`/`stop` per the add-on lifecycle (`docs/addons.md`). Tier: not yet decided by the owner (see open questions).
2. **Entry point from Processes.** The add-on lends a menu item to the Processes process menu through the existing capability for a Processes column and menu item (the one Connections uses), or through a sibling capability if a column is not wanted. The host keeps naming no add-on.
3. **Detecting program starts from samples.** The add-on reads the process rows of each sample through the add-on `on_sample` hook and treats a process id plus start time not seen before as a new start. No new system watcher. A start is noticed within one sample interval (assumption: acceptable delay).
4. **A pure matcher**: rules plus the current process rows plus what was already applied go in; the list of actions to apply (process id, what to set) comes out. It keeps "already applied" per process so a rule is applied once per process lifetime.
5. **Applying through the system-actions seam.** Priority, affinity and efficiency mode are already actions of the app's system-actions seam (set priority, set affinity, set efficiency mode), used by Processes. Add-ons do not reach that seam today; the add-on context gains access to it, so rules reuse the same actions and the same per-system code as the Processes menu. No second implementation of these actions.
6. **Per-system options** come from the existing availability information (what each system supports), so the rule editor offers only what works.
7. **Background.** The add-on does nothing special for the window-closed case: the resident mode (I-19) keeps samples flowing to the add-ons. It reads the app-wide pause flag that I-19 introduces.
8. **Storage**: a list of rules in the add-on's settings section: program identity (by path or by name, open), and the values to set; last-applied time and last error are kept in memory only (assumption).

## Testing Decisions

A good test checks behaviour visible from outside: which actions the system was asked to do for a series of samples, and what the rule list shows. It does not check internal fields.

**Seam: the system-actions recording adapter, one seam.** The add-on applies rules through the system-actions seam; in tests that seam is the recording adapter (`RecordingActions`), which notes each request (priority, affinity, efficiency) and acts on nothing, and can be scripted to refuse. Samples are made-up snapshots handed to the add-on's `on_sample`.

1. **Matcher (pure):** a new process matching a rule gets one action; the same process in later samples gets none; a process that ends and starts again gets the action again; a reused PID is a new process; a turned-off rule matches nothing; options not supported on the system are never produced.
2. **Add-on through the seam:** saving a rule applies it to running copies; a refused action shows the reason on the rule; turning the add-on off stops further requests; rules survive off and on.
3. **Processes regression:** the Processes menu actions still go through the same seam with the same requests (existing tests in the app module stay green).
4. **Shared add-on contract tests** from the add-on platform PRD.

Prior art: the app module tests that read `RecordingActions::requests()` (end-process and restart-as-administrator tests) and the scripted refusals with `fail`; the Processes menu tests that check the Set priority and efficiency-mode actions.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Suspending or ending programs by rule.
- Rules on services, or on processes of other users beyond what the app's rights allow.
- I/O priority, GPU preference, memory limits.
- Applying rules when the app is not running (no installed service).
- Writing through the elevated helper (I-20): its first request list is read-only only (owner decision 2026-12-02).

## Further Notes

- Depends on: I-19 (hard) for the window-closed case, which the owner decided is part of the feature. Without I-19, rules apply only while the app runs with its window open or minimized.
- Assumptions to verify: a process start is noticed within one sample interval; the sample rows carry enough to tell a reused PID from the old process; demand is an assumption (no user research).
- Open questions (must be answered before implementation):
  - Rules by executable path or by name? (from `ideas.md`)
  - How does an automatic rule raise priority above normal on Linux and macOS, where it needs administrator rights? A one-shot administrator prompt per application (prompts appear at unexpected times, even with the window closed), only while the app runs as administrator, or not offered for rules? The elevated helper (I-20) is read-only by owner decision, so it cannot do this.
  - Is the add-on free?
  - If the user changes a ruled process by hand, does the rule reapply at once, at the next start, or never for that run?
  - Should Processes show that a process is governed by a rule?
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.
