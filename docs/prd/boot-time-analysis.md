# Boot time analysis

Idea I-07 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #186.

## Problem Statement

Users notice that their PC starts slowly, but cannot tell whether the time goes to the firmware, the system loader, a driver, a service or the apps that start at login. They also cannot tell whether it got worse recently or has always been like this.

The Startup apps page deliberately shows no "impact" figure, because the app has no honest measurement to show there (a test pins "no blank or invented impact"). So the app today can list what starts, but not say how long starting took or what was slow.

Windows and Linux do measure boots: Windows logs a boot performance event with the boot duration, and systemd reports the time spent in each phase and in each unit. These figures are hidden in an event log channel and a command-line tool.

## Solution

An add-on, "Boot Time", with one page that shows:

- the duration of recent boots as a trend, so a slowdown is visible;
- for the last boot, the split into phases where the system reports them (for example firmware, loader, kernel, system start, user start on Linux; main boot and post-boot on Windows);
- the slowest services or units of the last boot, each linked to Services or Startup apps when the app knows the item, with a plain note that time spent by one item does not always delay the boot, because items start in parallel.

Where the system needs administrator rights to read its boot records (Windows, assumption), the page says so and offers to read them as administrator through the app's existing one-shot elevated route (owner decision 2026-12-02 accepts this). On systems with no boot data, what the add-on shows depends on the open question below.

## User Stories

1. As a user with a slow start, I want to see how long my last boot took, so that I know whether it is really slow.
2. As a user, I want to see the duration of recent boots as a trend, so that I can tell whether boots got slower after a change.
3. As a user, I want the last boot split into phases, so that I can tell whether the time goes to the firmware, the system or my login apps.
4. As a user, I want each phase named in plain words with a one-line explanation, so that I do not need to know what "initrd" or "post-boot" means.
5. As a user, I want the slowest services or units of the last boot listed with their time, so that I know which ones to look at first.
6. As a user, I want a note that one item's time does not always add to the boot time, because items start in parallel, so that I do not disable something that was not delaying anything.
7. As a user, I want a slow service to link to it in Services, so that I can see its details and its start type there.
8. As a user, I want a slow login app to link to it in Startup apps, so that I can turn it off there if I choose.
9. As a user, I want items the app cannot match to a service or startup entry to be shown without a link, so that no link leads nowhere.
10. As a user, I want the page to say when a boot was not measured (the system skipped it), so that a gap in the trend is not read as a fast boot.
11. As a Windows user, I want to be told when reading boot records needs administrator rights, so that I understand why the page is empty.
12. As a Windows user, I want a "Read as administrator" action, so that I can see the records without restarting the whole app as administrator.
13. As a Windows user who dismisses the permission prompt, I want the page to say nothing was read, so that I am not left guessing.
14. As a Windows user, I want the services, drivers and apps that the system itself reports as slowing the boot to be listed, so that I see the system's own verdict (assumption: the degradation events, see Implementation Decisions).
15. As a Linux user on systemd, I want the firmware, loader, kernel, initrd and user-space times of the last boot, so that I see the whole start.
16. As a Linux user on systemd, I want the slowest units and the critical chain of the last boot, so that I see which units really held the boot back.
17. As a Linux user, I want boots before today to appear in the trend, so that I can compare them even though the system reports only the current boot (see Implementation Decisions).
18. As a user, I want the boot history kept on my PC only, so that nothing about my machine leaves it.
19. As a user, I want reading boot data never to freeze the window, so that a slow tool costs nothing.
20. As a user, I want the add-on to read nothing while it is off, so that it costs nothing when I do not use it.
21. As a user, I want the Add-ons page to say that the add-on may need administrator rights on Windows, so that the prompt does not surprise me.
22. As a Startup apps user, I want Startup apps to keep showing no impact column, so that the honest-figure rule of that page stays.
23. As a maintainer, I want tests that never read the real event log or run the real tools, so that the suite is fast and deterministic on any machine.

## Implementation Decisions

1. **An add-on.** One line in the add-on registry. The owner has not set its tier; every add-on is Free today and the contract tests require it, so it ships Free unless the owner decides otherwise. Designed for the systems the open question below settles.
2. **One model, three readers.** A shared model holds boots (start time, total duration or "not measured", phases in order with names and durations, source) and, for the last boot, slow items (name, kind: service, driver, app or unit; duration; whether on the critical chain where known). Each system has its own reader behind the same interface, chosen at compile time as ADR 0001 asks.
3. **Windows reader: the boot performance events, read through PowerShell.**
   - Event 100 of the Diagnostics-Performance operational channel gives the boot duration and its main-path and post-boot parts (field names to verify).
   - The events after it in the same channel that name an app, driver or service that slowed the boot feed the slow items (assumption: their ids and fields are to be read from a real system).
   - Route: a script run through the process runner's PowerShell call, returning JSON; first unprivileged, then, when the channel refuses access, through the protected elevated PowerShell route on "Read as administrator". This keeps one seam and reuses the existing elevated route.
   - Alternative kept in reserve: the Event Log API in process, without PowerShell. It avoids starting PowerShell, but an in-process read cannot be elevated (the app does not run as administrator), so it would still need the PowerShell route for the elevated case.
   - The system does not log every boot (assumption from the idea's notes); missing boots show as "not measured".
4. **Linux reader: `systemd-analyze` through the process runner.** `systemd-analyze time` gives the phases, `blame` the time per unit, `critical-chain` the chain that held the boot back. Unprivileged. On systems without systemd, see the open question.
5. **Boot history.** Windows reads past boots from the event log. `systemd-analyze` reports only the current boot, so on Linux the add-on records the last boot's figures once per boot (keyed by the kernel's boot id) into a small JSON file in the app's data folder, modelled on the benchmark history (unreadable file set aside with a warning, written through a temporary file and a rename). The trend shows the recorded boots. Alternative kept in reserve: reading past boots' "startup finished" lines from the journal (assumption: format and permissions not verified).
6. **macOS.** No public per-phase source is known (assumption). The boot moment is already read (`kern.boottime`), but no boot duration. What the add-on shows on macOS depends on the open question.
7. **Links.** A unit or service that the Services page lists links to it; a login item or user unit that Startup apps lists links to it; matching is by name, and an item with no match has no link. Services can today be opened only on the services of a process id, and Startup apps has no "open on this entry" action, so two small navigation actions are added: open Services on a service name, open Startup apps on an entry id.
8. **Honest figures.** The page labels durations as measured by the system and repeats the parallel-start caveat next to the slow items. Startup apps stays without an impact column; this add-on adds nothing to that page except being a link target.
9. **Reading policy.** Read off the UI thread when the page opens and on Refresh. On Linux the once-per-boot record is written when the add-on first runs after a boot. Nothing runs while the add-on is off.
10. **Requirements.** Windows: administrator for some actions (reading the boot records, assumption), program PowerShell. Linux: program `systemd-analyze`. No network.

## Testing Decisions

A good test checks behaviour visible from outside: which program and arguments run, what the page shows, what the history file holds. It does not check how the code is built inside.

**Seam: the process runner only.** Windows reads through the runner's PowerShell call (elevated or not) and Linux runs `systemd-analyze` through it; tests use the existing recording runner, which returns prepared output and records each launch. The Linux history store takes its file path, as the benchmark history does. No new seam is needed.

1. **Parsers (pure), on sample outputs kept as fixtures:**
   - `systemd-analyze time` with and without firmware and loader times, with and without initrd;
   - `blame` and `critical-chain`, including units still starting;
   - the Windows script's JSON for event 100 and the slow-item events, and a boot marked not measured.

   Prior art: the Drivers add-on's `pnputil` fixtures and parser tests.
2. **Readers through the recording runner:**
   - Linux runs exactly the expected `systemd-analyze` calls, read-only;
   - Windows runs the script unprivileged first and elevated only after the user asks; a dismissed prompt says nothing was read;
   - a missing tool gives a plain message.
3. **Linux history:** one record per boot id, never two for the same boot; an unreadable file set aside with a warning. Prior art: the benchmark history tests.
4. **Links:** an item matching a service links to Services, one matching a startup entry links to Startup apps, others have no link; the new navigation actions open the right page on the right row. Prior art: the existing `GoToProcess` and `GoToServices` action tests.
5. **Startup apps unchanged:** the existing "no blank or invented impact" test still passes.
6. **Add-on contract:** the registry line puts the add-on under the existing contract tests.
7. **Manual check on real systems,** recorded under `docs/reviews/`: Windows 11 with and without administrator, a systemd distribution over at least two boots, a Mac.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- An impact column or figure in Startup apps.
- Recording a boot trace or driver-level timing beyond what the system already logs.
- Changing anything to speed up the boot (disabling services or startup entries happens on their own pages).
- Shutdown and resume-from-sleep times.
- Non-systemd Linux boot timing (OpenRC, runit) beyond what the open question decides.

## Further Notes

- References: Windows boot performance event 100, https://learn.microsoft.com/en-us/archive/technet-wiki/11559.event-id-100-windows-diagnostics-performance ; `systemd-analyze` and its caveats, https://www.man7.org/linux/man-pages/man1/systemd-analyze.1.html
- Assumptions to verify before building:
  - whether the boot performance channel is readable without administrator rights;
  - the field names of event 100 and the ids and fields of the slow-item events;
  - how often Windows skips logging a boot;
  - that no public macOS source gives the boot duration;
  - journal format and permissions, if the journal alternative is chosen.
- Depends on: Services and Startup apps as link targets (navigation actions added here).
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Hide the add-on on systems with no boot data (ADR 0001 says a feature with nothing to show is hidden), or show boot time only? This applies to macOS and to Linux without systemd.
- Which tier does the add-on ship in? (Every add-on is Free today; the idea does not record an owner decision.)
