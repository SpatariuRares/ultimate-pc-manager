# Power mode

Idea I-03 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #182.

## Problem Statement

Power & Freq shows the power mode as a read-only row on Windows (Power Preference under CPU › General, for example "Best performance") and on macOS (Low Power Mode under This PC, On or Off). On Linux it shows nothing: the power plan reader there answers "not available yet", so a Linux user cannot even see whether the system is in power saving, balanced or performance mode.

To change the mode, users leave the app and look for a different settings panel on each system: the power settings on Windows, the battery settings on macOS, the quick settings or a command on Linux. People who switch often (unplugging a laptop, starting a game, a long build) do this many times a day.

## Solution

- Power & Freq shows the current power mode on all three systems, with that system's own words.
- On Linux and macOS the user can switch the mode from Power & Freq and from the Power & Freq tile on Summary:
  - Linux: power saving, balanced or performance, as offered by the system's power profile service; only the modes the service lists are offered.
  - macOS: Low Power Mode on or off. Changing it asks for administrator permission through the prompt the app already uses.
- On Windows the app shows the current mode and a link that opens the system's power settings, where the user changes it. The app does not change the mode on Windows.
- After a switch the app reads the mode again and shows the result; a refusal or failure is said in plain words and nothing else changes.
- On a Linux system with no power profile service the power mode row is hidden, as ADR 0001 asks for a feature with nothing to show.

## User Stories

1. As a Linux user, I want to see the current power mode in Power & Freq, so that I know whether my PC is saving power or running at full speed.
2. As a Linux user, I want to switch between power saving, balanced and performance from Power & Freq, so that I do not have to look for the setting on my desktop.
3. As a Linux user, I want to be offered only the modes my system supports, so that I never pick a mode that cannot apply (for example performance on hardware that has none).
4. As a Linux user whose system says performance is held back (for example because the laptop is too hot), I want the app to show that reason next to the mode, so that I understand why performance does not behave as expected.
5. As a Linux user, I want the switch to work without an administrator password when my desktop session is allowed to change the mode, so that a routine change is one click.
6. As a Linux user whose system refuses the change, I want a plain message saying the system did not allow it, so that I know nothing was changed.
7. As a Linux user on a system with no power profile service, I want the power mode row to be absent rather than empty or greyed, so that the page does not show a broken control.
8. As a Linux user on an older system where the power profile service is published under its earlier name, I want the mode to be read and switched just the same, so that older releases are not left out.
9. As a macOS user, I want to turn Low Power Mode on or off from Power & Freq, so that I do not need to open System Settings.
10. As a macOS user, I want the app to ask for administrator permission before changing Low Power Mode, so that I know a system setting is being changed.
11. As a macOS user who dismisses the administrator prompt, I want the app to say that nothing was changed, so that I am not left guessing.
12. As a macOS user on a Mac that does not report Low Power Mode, I want no power mode row and no switch, so that the page does not offer something the Mac cannot do.
13. As a Windows user, I want to see the current power mode in Power & Freq as today, so that nothing I rely on changes.
14. As a Windows user, I want a link next to the power mode that opens the system's power settings, so that I can change the mode in one step.
15. As a Windows user, I want the app never to change the power mode itself, so that the app relies only on documented system behaviour.
16. As a user, I want the Power & Freq tile on Summary to show the current power mode, so that I see it without opening Power & Freq.
17. As a Linux or macOS user, I want to switch the power mode from the Summary tile, so that a frequent change takes one click from the first page.
18. As a user, I want the row to show the new mode after a switch only once the system confirms it, so that the app never shows a mode that is not in effect.
19. As a user, I want a switch never to freeze the window, so that a slow system service or a waiting prompt costs nothing.
20. As a user, I want a mode changed outside the app (from the desktop or System Settings) to show in the app within a few seconds, so that the app and the system agree.
21. As a user, I want only one switch to run at a time, so that quick repeated clicks do not leave the system in an unexpected mode.
22. As a user who turned Power & Freq off, I want no power mode reads or switches to run, so that a turned-off add-on costs nothing.
23. As a user, I want the Add-ons page to say that Power & Freq may ask for administrator permission on macOS, so that the prompt does not surprise me.
24. As a Flight Recorder user, I want recordings and pins of the existing power mode rows to keep working, so that this change does not break saved data.
25. As a maintainer, I want tests to run without changing the real power mode, so that running the suite never changes the machine's settings.

## Implementation Decisions

1. **Scope of writes (owner decision 2026-12-02).** Power & Freq gains write actions only to switch the power mode (the battery charge limit is a separate idea, I-04). Everything else on the page stays read-only. The Power & Freq PRD's out-of-scope line "the page only reads" and the power plan module's "read only" description are updated to say this.
2. **Windows: read plus link, no switch (owner decision 2026-12-02).** The current mode keeps coming from the documented effective overlay call already used. The app does not use the undocumented call that sets the overlay. A new link next to the mode opens the system's power settings page where the mode is changed (assumption: the Settings URI for the power page, to verify on Windows 11). The existing "Open Windows power options" link is unchanged.
3. **Linux reader and switch: the power profile D-Bus service through the process runner.**
   - Read the active profile, the list of profiles and the "performance degraded" reason from `org.freedesktop.UPower.PowerProfiles` on the system bus; when that name has no owner, try the earlier name `net.hadess.PowerProfiles`.
   - Switch by setting the active profile property on the same service.
   - Transport: the `gdbus` command run through the app's process runner, the same route chosen for Linux notifications (I-02), with every value passed as its own argument and no shell. A pure-Rust D-Bus client stays in reserve, as in I-02.
   - Profile names map to words shown in the app: power saving, balanced, performance.
   - Authorisation: the service normally lets the active session change the profile through polkit (assumption to verify on GNOME and KDE). A refusal maps to one plain message; the app does not retry with pkexec.
   - The Linux power plan provider stops reporting "not available yet" and reports available when the service answers, unavailable (row hidden) when it does not.
4. **macOS switch: `pmset` through the administrator prompt.** Turning Low Power Mode on or off runs `pmset` with administrator rights through the existing elevated route that waits for the command and returns its exit code (the one `launchctl` and `kill` already use). Assumption: `lowpowermode` needs root like other `pmset` settings. Which power source the change applies to (all, battery only) depends on the open question below; until it is answered, the switch applies to all power sources.
5. **One shared switch behaviour.** One small module owns "switch the mode": it takes the requested mode, runs the system's route off the UI thread, refuses a second switch while one runs, then forces a fresh read (bypassing the macOS ten-second reuse of the last `pmset` answer) and reports success or the error text. Power & Freq's page and its Summary tile both call it.
6. **Rows and metric ids unchanged.** The existing rows (Power Preference on Windows, Low Power Mode on macOS) keep their ids, names and values, so pins, alerts and recordings keep working. Linux adds a row for the power profile in the same place as on Windows. The switch is drawn next to the row that shows the mode.
7. **Summary tile.** The Power & Freq tile adds a "Power mode: <mode>" line when the mode is read, and, on Linux and macOS, a control to switch it. The tile stays off by default as today.
8. **Requirements.** On macOS, Power & Freq's requirements say that some actions need administrator rights. On Linux, `gdbus` is listed among the programs it uses.
9. **Error texts.** Kept short and in the style of existing errors:
   - Linux service refused: "The system did not allow changing the power mode."
   - Linux service missing during a switch: "This system has no power profile service."
   - macOS prompt dismissed: the existing "Cancelled: macOS did not get administrator permission." text.
   - Any other failure: the generic error with the exit code.

## Testing Decisions

A good test checks behaviour visible from outside: which program and arguments run, what the page and tile show, which error text comes back. It does not check how the code is built inside.

**Seam: the process runner only.** The real runner runs `gdbus` and `pmset`; tests use the existing recording runner, which records each launch (including the elevated launch on macOS) and returns prepared output. No new seam is needed. The Windows part reuses the existing pure power mode naming and adds no new system call.

1. **Linux parsing (pure):**
   - the active profile, the list of profiles and the degraded reason are read from sample `gdbus` output;
   - an empty or malformed answer gives "no mode", not a wrong mode;
   - profile names map to the shown words.

   Prior art: the `pmset -g` parser tests in the macOS power plan module.
2. **Linux read and switch, through the recording runner:**
   - the read tries the current bus name first and the earlier name when the first has no owner;
   - a switch runs exactly one property set with the requested profile as its own argument, then a read;
   - a refusal gives the refusal text; a missing service hides the row;
   - only profiles the service lists are offered.
3. **macOS switch, through the recording runner:**
   - turning Low Power Mode on runs one elevated `pmset` launch with the expected arguments, then a fresh read;
   - a dismissed prompt gives the cancelled text and changes nothing;
   - the existing test "read only: never changes a setting" still holds for reads.

   Prior art: the elevated `launchctl` tests of the launchd services source.
4. **Windows:** no switch is offered; the link to the power settings is offered when the mode is read. The existing power mode naming tests stay as they are.
5. **Page and tile:** with a made-up provider, Power & Freq and its Summary tile show the mode line; the switch appears on Linux and macOS only; a second click while a switch runs does nothing. Prior art: the existing Power & Freq page tests and `tile_lines` tests.
6. **Requirements:** the Power & Freq requirements tests are updated (macOS now needs administrator rights for some actions; Linux lists `gdbus`).
7. **Manual check on real systems,** recorded under `docs/reviews/`: GNOME and KDE (switch without a password, row hidden with no service), one distribution that publishes only the earlier bus name, a MacBook (prompt, on and off, change made in System Settings shows in the app), Windows 11 (link opens the right page).

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Changing the power mode on Windows, and any use of undocumented Windows calls.
- Changing the Windows power plan, its processor states or energy preference (still read-only, as the Power & Freq PRD says).
- Linux tuning daemons that do not publish the power profile D-Bus interface; on such systems the row is hidden.
- macOS High Power Mode on the Macs that have it (whether `pmset` exposes it is unverified).
- Switching the mode automatically (for example when the laptop is unplugged); see the open question.
- A power mode control outside Power & Freq (menu bar, notification area icon). The resident background mode (I-19) may add one later.
- The battery charge limit (I-04).

## Further Notes

- References: power profile service and its `ActiveProfile` property, https://freedesktop-team.pages.debian.net/power-profiles-daemon/gdbus-org.freedesktop.UPower.PowerProfiles.html ; Windows documented call sets only the plan, https://learn.microsoft.com/en-us/windows/win32/api/powersetting/nf-powersetting-powersetactivescheme ; `pmset` needs root to change settings, https://keith.github.io/xcode-man-pages/pmset.1.html
- Assumptions to verify before building:
  - polkit lets the active session change the profile without a password on mainstream desktops;
  - some distributions provide the same D-Bus interface from a different tuning daemon (unverified);
  - `pmset` `lowpowermode` needs root and accepts the same on/off values it reports;
  - the Settings URI of the Windows 11 power page;
  - `gdbus` is present wherever the profile service is (shared with I-02).
- Depends on: nothing hard. Shares the Linux `gdbus` route with I-02 and the "write on Power & Freq" pattern with I-04, which ranks after this idea so that both writes share one pattern.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Should a laptop on battery get a different default? This decides whether the macOS switch applies to all power sources or to battery only (`pmset` can set them apart), and whether the app ever changes the mode by itself when the power source changes.

## Linux, as built (#319)

- Reader and switch: `src/sensors/power_plan/linux.rs`. `gdbus call --system` (fixed C locale, each value its own argument) reads `Properties.GetAll` from `org.freedesktop.UPower.PowerProfiles`, then from `net.hadess.PowerProfiles` when the first does not answer; a switch sets `ActiveProfile` on the name that answered and reads it again there.
- Rows under CPU › General: Frequency Driver, Power Profile (`cpu.power.profile`: Power saving, Balanced, Performance, or the service's own name) and, only while the service says so, Performance Held Back with its reason ("The computer is on a lap", "The computer is too hot", or the service's words). With no service the provider is left out: no source, no row.
- The service's answer is reused for 3 seconds; a confirmed switch replaces it at once.
- The switch (`src/addons/power_freq/power_mode.rs`) runs on its own thread, one at a time, and is drawn under the Flight Recorder row on the page and under the lines of the Summary tile, which adds "Power mode: <mode>". Refused: "The system did not allow changing the power mode. Nothing was changed."
- Not done here: the macOS switch and the Windows link (Implementation Decisions 2 and 4).
