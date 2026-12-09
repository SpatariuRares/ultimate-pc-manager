# Firmware updates on Linux

Idea I-13 (`docs/product/ideas.md`), Later in `docs/product/priorities.md`. Published as issue #192.

## Problem Statement

On Windows the Drivers add-on looks for driver updates through Windows Update and installs them. On Linux the Drivers add-on is listed but its Linux reader answers every list with "not available", and it has no update lookup at all. Many laptops, docks, SSDs and peripherals publish firmware for Linux through one system service, the firmware daemon fwupd, but a Linux user has to find and run its command-line tool by hand to learn that an update exists.

## Solution

- On Linux, the Drivers add-on lists the devices that have a firmware update available, with the current and new version, the release notes and whether a reboot is needed.
- The user installs the updates they select; the system asks for permission (polkit) when it needs to. The app itself never runs with administrator rights.
- Each install goes through the app's shared install queue.
- When fwupd is not on the PC, the page says so and names what to install.
- On macOS firmware ships with system updates, so the feature is hidden there. On Windows the Windows Update driver search already covers it and is unchanged.

## User Stories

1. As a Linux user, I want the Drivers page to list devices with a firmware update available, so that I learn about updates without a terminal.
2. As a Linux user, I want each row to show the device name, vendor, current version and new version, so that I can judge the update.
3. As a Linux user, I want to read the release notes of an update before installing it, so that I know what it fixes.
4. As a Linux user, I want each update to say whether it needs a reboot (or a shutdown) to finish, so that I can plan it.
5. As a Linux user, I want to check for firmware updates when I ask, so that the app contacts the internet only when I want.
6. As a Linux user, I want to see when the update list was last checked, so that I know how fresh it is.
7. As a Linux user, I want to select one or several updates and install them, so that I can update my devices in one go.
8. As a Linux user, I want the system to ask for permission when an install needs it, so that the app itself stays without administrator rights.
9. As a Linux user who dismisses the permission prompt, I want the app to say that nothing was installed, so that I do not think the device was damaged.
10. As a Linux user, I want to see progress while firmware installs, so that I do not unplug or close anything too early.
11. As a Linux user, I want the app to warn me not to disconnect the device or power while an update installs, so that I do not brick it (assumption: wording to be agreed).
12. As a Linux user, I want an install that cannot be interrupted to keep running when I turn the add-on off or close the app, as other uninterruptible installs already do, so that a device is never left half flashed.
13. As a Linux user, I want a failed install explained in words with the daemon's message, so that I know what went wrong.
14. As a Linux user, I want a firmware install to wait while another install, update or uninstall runs in the app, and to see who holds the queue, so that jobs never collide.
15. As a Linux user, I want the list to refresh after an install, so that installed updates disappear.
16. As a Linux user whose PC has no fwupd, I want the page to say that firmware updates need it, so that I know what to install.
17. As a Linux user whose fwupd has no metadata yet or metadata turned off, I want the page to say so, so that an empty list is not mistaken for "up to date".
18. As a Linux user with no internet, I want the check to fail with a clear message, so that I know why nothing was found.
19. As a Linux user with no updates, I want the page to say that every device is up to date, so that I know the check worked.
20. As a Linux user, I want the add-on's requirements on the Add-ons page to name what it uses on Linux (fwupd, network, permission prompts), so that I know before turning it on.
21. As a macOS user, I want no firmware section, so that the page does not show something that cannot work on my Mac.
22. As a Windows user, I want the Windows Update driver search to behave exactly as before, so that this work causes no regression.
23. As a maintainer, I want tests to run without contacting fwupd or flashing anything, so that the suite stays safe and deterministic.

## Implementation Decisions

1. **Where it lives.** The Drivers add-on, on Linux only. It is not a new add-on.
2. **Transport: `fwupdmgr` with JSON output, run through the app's process runner.** Listing devices and updates uses its machine-readable output (`--json`); refreshing metadata and installing use its own verbs, non-interactively. This keeps one test seam and adds no crate, like the macOS readers and the Linux notification route.
   - Alternative kept in reserve: the daemon's D-Bus interface (`org.freedesktop.fwupd`). The idea's evidence notes the cost of spawning the command for each call; that cost matters only for frequent calls, and this feature calls it on request. Use D-Bus only if the command proves too slow or its output unstable.
   - Exact verbs and flags (`get-devices`, `get-updates`, `refresh`, `update` or `install`, the non-interactive and no-reboot-prompt flags) are assumptions to verify on the `fwupdmgr` versions of current Ubuntu, Fedora, Debian and Arch.
3. **Arguments, never script text.** Device ids and update ids are separate arguments; no shell is involved.
4. **Permission.** Installs are authorised by polkit through the daemon; the app does not call `pkexec` and never runs elevated.
5. **Network.** Metadata needs the network. Whether metadata is refreshed when the page opens or only on request is an open question; the Windows Update search in Drivers defaults to off when the page opens.
6. **Install queue.** Each install enters the shared install queue with items `("fwupd", <device or release id>)`, using the same queued, uninterruptible job path the Windows Update install uses. A firmware install is uninterruptible.
7. **Pure parsing.** One pure function turns the JSON of devices and updates into the add-on's update rows (device, vendor, current and new version, release notes, reboot or shutdown needed). Another maps exit codes and messages to the add-on's outcome text.
8. **Availability.** When `fwupdmgr` does not start, the firmware section says that firmware updates need fwupd. On macOS the section is hidden, per ADR 0001 ("hidden, never greyed out"). On Windows nothing changes.
9. **Requirements on Linux.** The Linux row of the Drivers requirements names fwupd instead of PowerShell, pnputil and sc, and keeps "network" and "some actions ask for permission".
10. **Other Drivers tabs on Linux** (devices, kernel drivers, store, filters) are not changed by this work.
11. **Windows and macOS unchanged.**

## Testing Decisions

A good test checks behaviour visible from outside: which command and arguments run, which rows and messages the page shows for a given daemon output, what is queued. It does not check how the code is built inside.

**Seam: the process runner only.** The real runner runs `fwupdmgr`; tests use the existing recording runner through the recording add-on context, with prepared replies (exit code and JSON output). No new seam.

1. **Pure parser** of `fwupdmgr` JSON on fixtures captured from real machines (placed beside the Drivers add-on's existing fixtures): one update, several updates for one device, no updates, a device needing a reboot, release notes with markup and non-ASCII text, missing optional fields.
2. **Check, through the recording runner:** "Check for updates" runs the expected command; a prepared reply becomes the expected rows; a non-zero exit, a missing program and an offline error each give their message; an empty list says every device is up to date. Prior art: `checking_windows_update_runs_powershell_through_the_context` and the publish-check tests in the Drivers engine.
3. **Install, through the recording runner:** selected updates enter the install queue with `("fwupd", id)`; the install command names exactly those ids; a dismissed permission prompt says nothing was installed; a failure shows the daemon's message; the list refreshes after success. Prior art: the Windows Update install outcome tests.
4. **Per-system visibility:** the firmware section shows on Linux and is hidden on macOS; Windows keeps the Windows Update search. The requirements per system are pinned, as `requirements_on` is today.
5. **Add-on contract:** the existing contract tests cover the add-on (threads stop when off, queue requests withdrawn).
6. **Manual check on a real Linux laptop with a pending update,** recorded under `docs/reviews/` next to the existing Drivers check: check, read notes, install, dismiss the prompt, offline check, PC without fwupd.

Never flash real firmware from an automated test. Test scratch state stays outside the worktree (`mktemp -d`). Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

## Out of Scope

- Firmware on macOS (ships with system updates) and on Windows (covered by the Windows Update driver search).
- Downgrading firmware, installing firmware from a local file, and managing fwupd remotes or its configuration.
- Device and kernel-driver listing on Linux (the other Drivers tabs).
- Security attributes the daemon reports (host security checks).
- Checking for firmware updates in the background or with the window closed (the resident background mode is I-19).

## Further Notes

- Evidence: `fwupdmgr` manual: https://man.archlinux.org/man/fwupdmgr.1.en ; daemon design and the cost of spawning the command per call: https://developers.redhat.com/articles/2023/10/06/use-fwupd-deploy-linux-firmware-updates-and-more ; Drivers on Linux today: `src/addons/drivers/linux.rs` (every list "not available").
- Assumptions to verify before building:
  - fwupd is installed by default on most desktop distributions;
  - the `fwupdmgr` verbs, JSON shape and non-interactive flags on current distributions;
  - how `fwupdmgr` reports a dismissed polkit prompt and a needed reboot.
- Depends on: the shared install queue (exists). Priorities place it after I-01 because both use that queue.

Open questions (must be answered before implementation):

1. Refresh firmware metadata when the page opens, or only on request? (Recorded in `ideas.md`; Drivers already defaults the Windows Update search to off.)
   - Answered by the build (#330): only on request. The check refreshes the metadata, then lists the updates; it runs when the user presses "Check for updates", or when the page opens only if the user turned that setting on (off by default). The flags were checked against `fwupdmgr --help` of fwupd 2.1.10: `get-updates`, `refresh`, `update [DEVICE-ID]`, `--json` (no interactive prompts, no reboot prompt), `--assume-yes`, `get-devices`. The JSON shape of a release (`Version`, `Description`, `Created`, `Size`, `Vendor`) and the device flags `needs-reboot` and `needs-shutdown` still need the manual check on a PC with a pending update.
