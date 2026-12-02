# Resident background mode

Idea I-19 (`docs/product/ideas.md`), Next list in `docs/product/priorities.md`. Published as issue #198.

## Problem Statement

The app does nothing once its window is closed. Power & Freq alerts, future process alerts (I-17), future per-program rules (I-16) and a Flight Recorder recording all stop exactly when the user is not looking, which is when they matter most. A user who wants to be told that the CPU is overheating, or wants a recording to keep running, must leave the window open or minimized all the time.

Today the only notification-area icon is the temporary one used to show a Windows notification, removed when the app quits. There is no "keep running when closed" setting and no start-at-login option for the app itself.

## Solution

- A new setting, off by default, "Keep running in the background when the window is closed" (owner decision 2026-12-02: opt-in; by default closing the window quits the app as today).
- With the setting on, closing the window hides it and leaves the app running with an icon in the notification area (Windows), the menu bar (macOS) or the system tray (Linux).
- The icon shows a small live reading (for example CPU), and its menu can:
  - reopen the window;
  - pause and resume alerts and rules;
  - quit the app.
- With the window closed, these keep running (owner decisions 2026-12-02):
  - Power & Freq alerts;
  - process alerts (I-17);
  - per-program rules (I-16);
  - a Flight Recorder recording in progress.
- An option starts the app at login directly in this mode.
- Quitting from the icon menu runs the same close path as quitting today: unsaved work and running operations are asked about first.

## User Stories

1. As a user, I want closing the window to quit the app by default, so that the app behaves as it always did unless I choose otherwise.
2. As a user, I want a Settings option to keep the app running when I close the window, so that alerts and rules keep working while I do other things.
3. As a user with the option on, I want closing the window to leave an icon in the notification area, menu bar or tray, so that I can see that the app is still running.
4. As a user, I want the icon to show a small live reading, so that I can glance at the system without opening the window.
5. As a user, I want to reopen the window from the icon, so that I can get back to the app in one click.
6. As a user, I want to quit the app from the icon menu, so that I can really stop it when I want.
7. As a user, I want quitting from the icon to ask about unsaved work (for example a recording) as closing does today, so that I never lose work by accident.
8. As a user, I want quitting from the icon to wait for an operation that must not be interrupted, as closing does today, so that an install is not cut in half.
9. As a user, I want to pause and resume alerts and rules from the icon menu, so that I can silence them during a game or a meeting without quitting.
10. As a user with background mode on, I want Power & Freq alerts to keep notifying me with the window closed, so that I learn about an overheating CPU at any time.
11. As a user with background mode on, I want process alerts to keep notifying me with the window closed, so that runaway programs are caught while I am away (I-17).
12. As a user with background mode on, I want my per-program rules to keep being applied with the window closed, so that a program started later still gets its rule (I-16).
13. As a user, I want a Flight Recorder recording in progress to keep recording with the window closed, so that I can capture a problem that happens later.
14. As a user, I want to save that recording when I reopen the window or quit, so that the data is not lost.
15. As a user, I want an option to start the app at login in background mode, so that alerts and rules work from the moment I sign in.
16. As a user, I want the start-at-login option to appear as a normal startup entry, so that I can see and remove it in Startup apps like any other.
17. As a user, I want the hidden app to cost little memory and CPU, so that keeping it running is not a burden.
18. As a user, I want pages that only matter on screen (Processes table, Performance graphs, Summary tiles) to stop their screen-only work while the window is closed, so that the idle cost stays low.
19. As a user, I want reopening the window to show fresh data at once, so that I do not see stale numbers.
20. As a user, I want to know when the tray icon cannot be shown on my desktop, so that I am not left with an invisible running app. (Linux desktops without a tray, assumption.)
21. As a user on a desktop without a tray, I want background mode either to be refused with a clear reason or to offer another way back to the window, so that I am never stuck.
22. As a user, I want starting the app again while it already runs in the background to bring back the existing window, so that I do not end up with two copies. (Assumption: no single-instance check exists today.)
23. As a user, I want turning the setting off to make closing quit the app again at once, so that the change is immediate.
24. As a macOS user, I want the menu bar item to behave like other menu bar items, so that it feels native.
25. As a Windows user, I want the icon in the notification area to be the same app icon the notifications use, so that I recognise it.
26. As a Linux user, I want the tray icon on GNOME and KDE Plasma, so that the mode is usable on the main desktops.
27. As an add-on author, I want a clear rule for what keeps running with the window closed, so that my add-on does not stop or keep running by surprise.
28. As a maintainer, I want the close-versus-hide decision tested without a real window or tray, so that it can be checked on any system.

## Implementation Decisions

1. **Setting.** A new global setting in the settings file, off by default; Settings shows it with the start-at-login option, which is only enabled while background mode is on.
2. **Close becomes hide, only with the setting on.** The app's close guard (the step that today asks the add-ons about unsaved work and running operations) gains one branch: with background mode on, a window close request is cancelled and the window is hidden instead. File › Exit and the icon's Quit take the existing quit path unchanged (unsaved-work question, "Close the app?" question, wait for uninterruptible steps). Whether Alt+F4 hides or quits follows the window close request, so it hides.
3. **A sample pump that does not depend on drawn frames.** Today samples reach the add-ons inside the frame update (the app pulls them from the sampler and hands each to the add-ons). Flight Recorder records from that hook, and process alerts (I-17) will read it. With the window hidden, frames may stop (assumption to test per system: eframe's behaviour for a hidden window). The decision is: delivery of samples to the add-ons, and the add-ons' settle step, must keep running while the window is hidden. The mechanism (keep the event loop ticking with timed repaints while hidden, or move sample delivery off the UI frame) is decided by the spike below.
4. **Background owner of sensor interests.** Interests that depend on what is on screen are already dropped when no page asks (see "Reading sensors" in `docs/addons.md`). Alerts and recordings already hold their own interest through `AddonContext::sensors()`. No change to that rule; the background owner is whoever keeps samples flowing (decision 3).
5. **Tray icon: a new system-specific module behind one seam.** A small interface (show icon, update the reading, set menu entries, report menu choices) with a real implementation per system and a recorder in tests, in the style of the notification module's `Tray` interface. Candidate library: `tray-icon` (Windows, macOS, Linux). On macOS the icon must be created on the main thread with its event loop, per the library's docs. On Linux, the choice between the library's GTK back end and its D-Bus-only back end is open.
6. **Notifications keep their own icon.** The existing Windows notification icon (added for a toast and removed after a minute idle) stays as it is; whether the resident icon should carry the notifications instead is an implementation detail for the spike, with no visible change required.
7. **Pause alerts and rules.** One app-wide flag that the alert and rule add-ons read; pausing stops notifications and rule applications, not sampling. It is not saved across restarts (assumption; see open questions).
8. **Start at login** reuses the app's own startup-entry knowledge (Run key on Windows, launch agent or login item on macOS, XDG autostart on Linux). Today the Startup apps code lists and enables or disables entries; creating a new entry for the app itself is new work (assumption: not present, from a code search). The entry starts the app with a flag that opens it hidden.
9. **Add-ons in the background.** Owner decisions fix the four kinds of work that continue. For all other add-on work started before the window closed (install batches, scans, searches, benchmarks), the behaviour is an open question; until it is answered, the safe default is that closing the window with such work running asks, as quitting does today.
10. **Windows, macOS and Linux all get the mode** (ADR 0001: same concept on the three systems).

### First step: spike

Before building, a short spike per system answers:
- whether eframe keeps calling the update step, and at what rate, while the window is hidden (decision 3);
- whether the tray library works with the app's event loop on each system, including the macOS main-thread rule;
- whether GNOME shows a tray icon without an extension, and which Linux back end to use;
- the idle memory and CPU of the hidden app, to set the product promise.

## Testing Decisions

A good test checks behaviour visible from outside: whether the window closes or hides, which questions are asked, which notifications are raised, what the icon menu offers. It does not check internal fields.

**Seam: the headless app plus one new tray seam.** The headless app (`TaskApp::headless_over` with the test UI context) already lets a test send a close request and read the viewport commands the app emits (prior art: the `closes` helper and the restart-as-administrator tests in the app module). The tray is the only new seam: a recording tray in tests, as the notification module's `Tray` recorder does.

1. **Close versus hide, headless app:**
   - setting off: a close request closes the window (today's behaviour, regression test);
   - setting on: a close request is cancelled and the window is hidden;
   - setting on, Quit from the icon with a recording running: the unsaved-work question is asked, as on File › Exit;
   - setting on, Quit with an uninterruptible operation: the "Close the app?" question and the wait, as today.
2. **Work continues while hidden, headless app:** with the window hidden, samples still reach the add-ons; a Power & Freq alert still raises its notification through the recording runner; a Flight Recorder recording still grows. Prior art: Power & Freq `a_triggered_alert_shows_one_notification`.
3. **Pause:** with alerts paused from the icon menu, a triggering alert raises no notification; resuming restores them.
4. **Tray seam:** the recording tray shows the icon only while hidden mode is active; its menu offers Open, Pause or Resume, and Quit; choosing Open shows the window.
5. **Start at login:** the entry written for each system, through the startup-entry sources tested with temporary folders, as the existing Startup apps tests do.
6. **Manual check on each system,** recorded under `docs/reviews/`: icon visible, reading updates, reopen and quit work, idle memory and CPU measured.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- An installed system service or daemon; the app runs only in the user's session.
- Running elevated work in the background: that is the elevated helper (I-20), and whether it serves this mode is open.
- Notification actions (buttons) and click-to-open on notifications.
- Showing more than one reading on the icon, or a mini dashboard in the icon menu.
- Any change to how closing behaves with the setting off.

## Further Notes

- Depends on: I-02 helps on Linux (notifications). Unblocks: I-16 (hard) and the window-closed case of I-17.
- Related: Power & Freq alerts (`docs/prd/power-and-freq.md`), Flight Recorder (`docs/prd/flight-recorder.md`), add-on lifecycle and close (`docs/addons.md`).
- Assumptions to verify (from `ideas.md` and code reading):
  - eframe's behaviour for a hidden window, per system;
  - some Linux desktops show tray icons only with an extension;
  - no single-instance check exists today, so starting the app again opens a second copy;
  - the Flight Recorder stop and save-on-quit paths work unchanged when the window is hidden (`priorities.md` asks for a check).
- Open questions (must be answered before implementation):
  - What does the icon show by default? (from `ideas.md`)
  - Does work already running in other add-ons continue with the window closed (an install or update batch in Package Manager or Installed Apps, a Disk Space scan, a Drivers search, a benchmark), or does closing the window ask first, as closing the app does today? (from `ideas.md`)
  - Does the elevated helper (I-20) also serve this mode when the window is closed? (from `ideas.md`)
  - On Linux, GTK back end or D-Bus-only back end for the tray, and what happens on a desktop with no tray?
  - Is the pause from the icon kept across restarts, and does it pause the Flight Recorder recording too or only alerts and rules?
  - Should starting the app again while it runs hidden reopen the existing window (single instance)?
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.
