# Per-session elevated helper

Idea I-20 (`docs/product/ideas.md`), Next list in `docs/product/priorities.md`. Published as issue #199.

## Problem Statement

The app must not run as administrator, and today every elevated action is one job with one prompt:
- Windows: a protected PowerShell script, started through UAC, with a hash and per-job token check;
- Linux: one program started through `pkexec`;
- macOS: one command through the system administrator prompt.

Some features need privileged data again and again, not once:
- which system processes hold a file open (I-09);
- network throughput per process (I-10);
- what blocks sleep (I-05);
- crashes of all users (I-08).

With the one-job route these features would prompt the user over and over, or cannot work at all (a stream of network samples does not fit one script per job). So they are either missing or limited to the user's own processes.

## Solution

- An optional helper that runs with administrator rights for one app session:
  - it starts the first time a feature needs it during a session, after the system's administrator prompt;
  - it answers a small, fixed set of read-only questions from the app;
  - it stops when the app quits, when the app dies, or when the user turns it off.
- Nothing is installed or registered with the system (owner decision 2026-12-02), so it works with the zip, AppImage and tar.gz releases as they are, and there is no uninstall step.
- The first closed request list is read-only only (owner decision 2026-12-02):
  1. find who uses a file among system processes (I-09);
  2. per-process network throughput (I-10);
  3. what blocks sleep (I-05);
  4. crashes of all users (I-08).
  No writes and no system changes.
- The app shows when the helper is running and lets the user stop it.
- Cost accepted by the owner: at most one administrator prompt per app session that uses an elevated feature; nothing elevated survives a crash or a reboot.

**First step, before any build: a short feasibility spike per system, then an ADR** (recommended in `docs/product/priorities.md`, because this is a security boundary). The ADR fixes the start mechanism, the channel, caller verification, the executable check and exit-on-app-death for each system. The rest of this PRD describes the target behaviour the spike must confirm or correct.

## User Stories

1. As a user, I want the app to keep running without administrator rights, so that a bug in the app cannot harm the system.
2. As a user, I want an elevated feature to ask for administrator rights only the first time I use one in a session, so that I am not prompted again and again.
3. As a user, I want the prompt to come from the system (UAC, the Linux authentication dialog, the macOS administrator prompt), so that I can trust it.
4. As a user, I want to be told, before the prompt, which feature needs the helper and why, so that I can decide.
5. As a user, I want to cancel the prompt and keep using the app without the elevated part, so that the helper is truly optional.
6. As a user who cancelled, I want the feature to show the unelevated view with a clear note, so that I know what I am missing.
7. As a user, I want to see when the helper is running, so that I always know the app holds administrator rights through it.
8. As a user, I want to stop the helper from the app, so that I can drop the rights when I am done.
9. As a user, I want the helper to stop when I quit the app, so that nothing elevated stays behind.
10. As a user, I want the helper to stop if the app crashes or is killed, so that an orphan elevated process never stays running.
11. As a user, I want nothing installed or registered with the system, so that the zip, AppImage and tar.gz releases keep working as they are and removing the app leaves nothing behind.
12. As a user, I want the helper to answer only read-only questions, so that it cannot change my system.
13. As a user, I want only this app session to be able to talk to the helper, so that another program on my PC cannot use its rights.
14. As a user on a shared PC, I want another user's programs never to reach my helper, so that they cannot read system data through it.
15. As a user, I want the app to refuse to start a helper whose executable was changed, so that a swapped file in a user-writable folder never gets administrator rights.
16. As a user of the file-in-use finder, I want to rescan including system processes through the helper, so that I find what holds a file even when it is not my process (I-09).
17. As a user, I want per-process network throughput through the helper, so that I can see which program saturates the connection (I-10).
18. As a user of sleep diagnostics, I want the elevated sleep data through the helper, so that I do not get one prompt per refresh (I-05).
19. As a user of the crash history, I want crashes of all users through the helper, so that I see system-wide failures (I-08).
20. As a user, I want a request the helper cannot answer to fail with a clear message, so that the feature says what went wrong.
21. As a user, I want a slow or stuck helper never to freeze the window, so that the app stays responsive.
22. As a user, I want the helper to restart only with a new prompt if it stopped during the session, so that rights are never regained silently. (Assumption; see open questions.)
23. As a user, I want the helper to cost nothing when no feature uses it, so that it is not started without need.
24. As a feature author, I want one app-side interface for the closed list of requests, so that my feature does not deal with prompts, channels or systems.
25. As a feature author, I want my feature to work in tests without elevation, so that I can test it on any machine.
26. As a maintainer, I want adding a request to require a code change in both the app and the helper, so that the list stays closed and reviewed.
27. As a maintainer, I want the helper's request handling testable without administrator rights, so that the security-relevant parsing is covered on every run.

## Implementation Decisions

1. **Spike, then ADR, then build.** The spike answers, per system:
   - Windows: start the helper through UAC (`runas`, as the app already does for its elevated PowerShell and for restart as administrator) and a channel only this user's session can open (named pipe with an access list for the user; assumption: standard pattern, not checked);
   - Linux: start through `pkexec`, as one-shot actions already do; no polkit policy file is needed for plain `pkexec` (assumption); channel and caller check;
   - macOS: start through the administrator prompt the app already uses; how the started process outlives the prompt call while the app keeps a way to know it is alive (assumption to test). A registered privileged daemon is out: it is an installed service (owner decision).
   The ADR records the choices and the threat model.
2. **The helper is the app's own executable** (or shipped beside it), started with a dedicated flag, and checked before it is started: the app verifies the file it is about to elevate, as the elevated PowerShell runner verifies its script by hash. The exact check is decided in the ADR.
3. **Channel and caller verification.** The channel accepts only the app that started it: same user, verified caller, a per-session secret handed over in a place another process cannot read (the elevated process's own command line is how the PowerShell runner already does it). Details per system in the ADR.
4. **Closed request list as a typed enum** shared by app and helper: the four read-only requests above, each with typed arguments and a typed answer. No free-form commands, no paths to programs, no scripts. Anything else is refused.
5. **Exit with the app.** The helper exits when the channel closes or the parent process ends, whichever comes first (assumption: parent watch or channel close is enough on each system). It also exits when asked by the app.
6. **App-side interface, one seam.** A single interface for "elevated reads" with the four requests, in the style of the system-actions seam (a trait with a real adapter and a recording or fake adapter in tests). Features call it; it starts the helper on first use, asks for the prompt, and reports "not running", "refused" or the answer. It never blocks the UI thread.
7. **Helper-side request handler as a pure function** from a decoded request to an answer, with the system readers injected, so it is testable without rights.
8. **Visible state.** The app shows that the helper runs (for example in the status bar or the add-ons' requirement line) with a Stop action.
9. **Relation to the background mode (I-19)** is not decided; see open questions.
10. **No writes** in this PRD. Adding a write request later needs its own decision and a review of the ADR.

## Testing Decisions

A good test checks behaviour visible from outside: which request reaches the helper, which answer or error the feature gets, which launch command is built, when the helper is told to stop. It does not check internal fields.

**Seams:**
- **App side, one new seam:** the elevated-reads interface, with a fake adapter in tests that records requests and returns scripted answers or refusals. Features (I-05, I-08, I-09, I-10) test against it only. Prior art: the system-actions seam and its recording adapter (`RecordingActions` with `fail`).
- **Launch argv, existing style:** the start command per system is built by pure functions that take the system and the launch as values, so every system is tested on any host. Prior art: the one-shot elevation module's tests (argument splitting, `pkexec` argv, macOS quoting, refusal of names starting with `-`).
- **Helper handler (pure):** decoded request in, answer out, with fake readers. Refuses unknown or malformed requests and anything outside the closed list.

Tests:
1. Wire format: every request and answer round-trips; unknown kinds, extra fields, oversized messages and malformed input are refused.
2. Caller check: a connection without the session secret is refused (with an in-process channel in tests).
3. Lifecycle through the app seam: first use starts once; a refused prompt gives the "not granted" error and no retry loop; Stop ends the helper; quitting the app ends it.
4. Executable check: a changed file is refused before any prompt (temporary folder, `mktemp -d`).
5. Manual check on each system, recorded under `docs/reviews/`: one prompt per session, helper gone after quit and after killing the app, another user cannot connect.

## Out of Scope

- An installed service, daemon or registered helper of any kind.
- Any write or system change through the helper (priority changes for I-16 included).
- Running the app itself as administrator.
- The features that use the helper (I-05, I-08, I-09, I-10): each has its own PRD; this PRD only provides the read path.
- Keeping the helper across app restarts or reboots.

## Further Notes

- Depends on: nothing. Unblocks: I-10 (hard) and the elevated parts of I-05, I-08, I-09 (soft).
- Risk: a security boundary (high-risk item for verification and review). A mistake is hard to detect and reaches beyond the change.
- Evidence: one-shot elevated PowerShell runner (per-job script hash and token checks), one-shot elevation for Linux and macOS, the existing UAC launch of PowerShell and of restart as administrator.
- Assumptions to verify in the spike: Windows named pipe secured to the user; plain `pkexec` needs no policy file; how a helper started by the macOS administrator prompt keeps running and is watched; parent-death detection per system; the exact executable check.
- Open questions (must be answered before implementation):
  - Does the helper also serve the background mode (I-19) when the window is closed? (from `ideas.md`)
  - The ADR's choices per system: start mechanism, channel, caller verification, executable check, exit on app death.
  - If the helper stops during a session (crash, user Stop), does the next use prompt again at once, or only after the user asks?
  - Where does the app show that the helper runs, and what does the pre-prompt explanation say?
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.
