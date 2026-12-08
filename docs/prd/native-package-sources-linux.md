# Native package sources on Linux

Idea I-01 (`docs/product/ideas.md`), Next in `docs/product/priorities.md`. Published as issue #181.

## Problem Statement

On Linux the Installed Apps page is empty: every Linux reader of that add-on returns an empty list ("not available yet"), and the shared uninstaller has no uninstall registry there. The Package Manager add-on offers only winget, and its readiness check reports winget as missing, so a Linux user can neither search nor install anything. Both add-ons are listed on Linux but have nothing to show, which goes against ADR 0001 (a feature that has nothing to show on a system is hidden, never shown empty).

Linux users install software from two kinds of source: the distribution's own package manager (apt, dnf, pacman, zypper) and Flatpak. The app knows neither, although the glossary already names "apt, Flatpak and winget" as sources of packages.

## Solution

- Installed Apps on Linux lists what Flatpak and the distribution's package manager installed, each row marked with its source.
- Package Manager on Linux searches, installs, updates and removes packages from those same sources, and bundles keep `(source, id)` entries for them.
- The work ships in two independent slices, in this order (owner decision, 2026-12-02):
  1. **Flatpak slice (first).** Flatpak is handled on its own route: the `flatpak` command or libflatpak.
  2. **Native slice (second).** PackageKit serves the native package managers only, through one interface over apt, dnf, pacman, zypper and the others it supports.
- Every install, update and uninstall goes through the app's shared install queue, as on Windows and macOS.
- A source that is not on the PC says so in the readiness band, as winget and Homebrew already do, with what to install.
- Windows and macOS behave exactly as before.

## User Stories

Installed Apps, Flatpak slice:

1. As a Linux user, I want Installed Apps to list the Flatpak apps installed on my PC, so that the page is no longer empty.
2. As a Linux user, I want each Flatpak row to show the app's name, id, version and source, so that I can tell apps apart.
3. As a Linux user, I want each row to say whether it belongs to my user installation or to the system installation, so that I know who it affects and whether removing it asks for permission.
4. As a Linux user, I want Flatpak runtimes left out of the app list, so that I see the apps I use and not their shared parts.
5. As a Linux user, I want to see which Flatpak apps have a newer version, so that I know what to update.
6. As a Linux user, I want to update one or several Flatpak apps from Installed Apps, so that I do not need a terminal.
7. As a Linux user, I want to uninstall a Flatpak app from Installed Apps, so that I can free space and tidy my PC.
8. As a Linux user, I want the app to check, after an uninstall, that the app is really gone, so that I can trust the result.
9. As a Linux user, I want the size of each Flatpak app when Flatpak reports it, so that I can find large apps.
10. As a Linux user, I want features the system cannot provide (such as Store apps or modify and repair) to be hidden rather than shown empty, so that the page is honest.

Package Manager, Flatpak slice:

11. As a Linux user, I want Package Manager to find Flatpak apps by name or id, so that I can install them from the app.
12. As a Linux user, I want each search result marked with its source and remote, so that I know where it comes from.
13. As a Linux user, I want search results that are already installed marked as such, so that I do not install them twice.
14. As a Linux user, I want to install one or several Flatpak apps in one run, so that setting up a PC is quick.
15. As a Linux user, I want to see each package's output while it installs and keep its log, so that I can understand a failure.
16. As a Linux user, I want a failed install, update or uninstall explained in words with its exit code, so that I know what went wrong.
17. As a Linux user, I want Package Manager to list my installed Flatpak apps with their available updates, so that I can update them in bulk.
18. As a Linux user whose PC has no `flatpak` command, I want the readiness band to say Flatpak is missing and what to install, so that I know how to make the page work.
19. As a Linux user whose Flatpak has no remote configured, I want the app to say that no remote is set up, so that I understand why search finds nothing (assumption: this state exists on some distributions).
20. As a Linux user, I want to save my installed Flatpak apps to a bundle, so that I can set up another PC the same way.
21. As a Linux user, I want to open a bundle and install its Flatpak entries, so that I can restore my apps.
22. As a Linux user, I want bundle entries whose source is not available on this PC flagged, not silently dropped, so that I know what was skipped.
23. As a Linux user, I want an interrupted run to be offered again when I next open Package Manager, as on the other systems, so that a closed app does not leave my installs half done.

Native slice:

24. As a Linux user on a distribution with apt, dnf, pacman or zypper, I want Installed Apps to list the packages my distribution's package manager installed, each marked with its source, so that I see everything installed on my PC.
25. As a Linux user, I want Package Manager to search, install, update and remove native packages, so that I can manage system software from the app.
26. As a Linux user, I want the system to ask for permission (polkit) when a native install, update or removal needs it, so that the app itself never runs with administrator rights.
27. As a Linux user who dismisses the permission prompt, I want the app to say that nothing was changed, so that I do not think the job failed half way.
28. As a Linux user whose PC lacks PackageKit, I want the readiness band to say what is missing, so that I know how to enable native packages (assumption: PackageKit is not installed by default on minimal systems).
29. As a Linux user, I want a native job to wait while another install runs, in the app or (where the system reports it) outside it, so that two jobs never fight over the package manager's lock.

Shared:

30. As a Linux user, I want only one install, update or uninstall job at a time across the whole app, and to see who holds the queue while I wait, so that add-ons never collide.
31. As a Linux user, I want Installed Apps to refresh when Package Manager finishes a job, and the other way round, so that both pages agree.
32. As a Linux user, I want text with spaces, quotes or a leading `-` in a search to be searched as text, never read as an option, so that a search cannot change what the app runs.
33. As a Windows user, I want winget and the Store to behave as before, so that this work causes no regression.
34. As a macOS user, I want Homebrew and app bundles to behave as before, so that this work causes no regression.
35. As a maintainer, I want every source tested without installing anything real, so that the test suite stays fast, quiet and deterministic.

## Implementation Decisions

1. **Two independent slices, Flatpak first (owner decision, 2026-12-02).** PackageKit serves the native package managers only. PackageKit has no Flatpak backend (its upstream backends are alpm, apt, dnf5, dummy, eopkg, freebsd, nix, portage, spawn and zypp), so the Flatpak slice does not build or test the PackageKit route. Each slice can be merged and released alone.
2. **Flatpak transport: the `flatpak` command, run through the app's process runner.** This is the "flatpak command" option of the owner decision. It mirrors the Homebrew source on macOS (a command run through the add-on context, its output in a temporary file or the package's log), adds no crate and no C library, and keeps one test seam. libflatpak stays in reserve if the command's output proves unstable to parse.
   - Machine-readable output through `--columns=` on the list commands (assumption: the exact columns, separators and the update-listing command must be checked against the `flatpak` versions on current Ubuntu, Fedora, Debian and Arch).
   - Every value is a separate argument; no shell is involved. A search query or id starting with `-` is passed after an end-of-options marker or refused (assumption: `flatpak` honours `--`).
   - Non-interactive runs (`--noninteractive` or `-y`, assumption on which applies to each verb).
3. **A new Flatpak package source** behind the existing `PackageSource` interface, with the catalog name `flatpak`. It answers name, catalogs, availability, search, list of installed packages (with available version), installed version, install, update, uninstall, exit-code classification and description, and the last useful lines of output. Its readiness uses new readiness states for Flatpak ("missing" and "ready with version"), in the same style as the Homebrew states.
4. **The Linux source list.** `sources_on(Linux)` returns Flatpak (and, after the native slice, PackageKit) instead of winget. winget leaves the Linux list, since it does not exist there. The Linux requirements of Package Manager and Installed Apps name the new programs instead of winget and PowerShell.
5. **User or system installation.** Flatpak has a per-user installation and a system installation; user installs need no polkit, system installs do. Rows carry their installation. New installs go to the user installation when one of its remotes has the app (no prompt), else to the system installation (pkexec); a bundle's `machine` or `user` scope picks it instead. Updates and uninstalls act on the installation the app is in (implemented in #322; see Further Notes, question 1).
6. **Installed Apps on Linux.** The Linux reader of Installed Apps lists Flatpak apps through the same `flatpak` listing the source uses, as `App` rows with a new Flatpak source label (as macOS added "Homebrew cask"). Runtimes are excluded. Update availability comes from the source's update listing. Uninstall and update go through the source and the install queue; the uninstaller's Linux "registry" stays empty. Modify and repair are not offered (hidden, per ADR 0001).
7. **Last opened on Linux.** Not decided (open question). Until it is, Installed Apps on Linux hides "last opened" rather than showing it empty.
8. **Install queue.** Every job enters the shared install queue with items `("flatpak", <app id>)` and `("packagekit", <package name>)` (catalog name settled in #323). Native managers hold a global lock, so the queue applies to both slices.
9. **Bundles.** Bundles keep `(source, id)` entries; Flatpak ids are the same on every distribution, so Flatpak entries need no mapping. Whether bundles carry a per-distribution package name map for native packages is an open question for the native slice.
10. **Native slice transport: PackageKit.** PackageKit handles polkit authorisation itself, so the app never calls `pkexec` for native packages. How the app talks to PackageKit (its D-Bus API through a pure-Rust D-Bus client, or its command-line client through the process runner) is decided at the start of the native slice; the process-runner route is preferred because it keeps the single test seam (assumption: the command-line client is installed wherever PackageKit is).
11. **Errors.** In the style of the existing sources: "Flatpak did not start.", "The search failed (exit code N). <output>", and a cancelled permission prompt reported as "nothing was changed" (exact Flatpak and PackageKit exit codes for a dismissed prompt are an assumption to verify).
12. **Windows and macOS unchanged.**

## Testing Decisions

A good test checks behaviour visible from outside: which command and arguments run, what the page or source returns for a given output, what is queued and which message is shown. It does not check how the code is built inside.

**Seam: the process runner only.** The real runner runs `flatpak` (and later the PackageKit client); tests use the existing recording runner through the recording add-on context, with prepared replies (exit code and output) for each command. No new seam is needed for the Flatpak slice.

1. **Pure parsers** of `flatpak` output (installed list, search, update list, version), on fixture text captured from real systems: names with spaces, non-ASCII, missing sizes, user and system rows, runtimes filtered out. Prior art: the Homebrew source's parse tests and the winget table parsers.
2. **The Flatpak source through the recording runner:** readiness when `flatpak` is missing and when it reports its version; a search builds the right arguments and marks results with the catalog; a failing search says why; installed list with available versions; install, update and uninstall name the app id and write the package log; exit codes classified and described. Prior art: the Homebrew source tests (`without_homebrew_the_source_says_it_is_needed_...`, `install_upgrade_and_uninstall_name_the_kind_and_write_the_log`).
3. **Source registry per system:** `sources_on(Linux)` lists Flatpak and no longer winget; Windows and macOS are unchanged. In the app's own tests the home system stays Windows, so each system's choice is tested through `sources_on`, as today.
4. **Installed Apps on Linux:** the Linux reader turns a prepared `flatpak` listing into rows with the Flatpak source; update and uninstall enter the install queue with `("flatpak", id)`; "packages changed" refreshes the other add-on.
5. **Bundles:** a bundle with Flatpak entries reads and writes back unchanged; an entry whose source is not on this PC is flagged.
6. **Add-on contract:** the existing contract tests cover both add-ons without new tests (threads stop when off, queue requests withdrawn).
7. **Manual check on real Linux desktops,** recorded under `docs/reviews/` next to the existing Installed Apps and Package Manager checks: search, install, update and uninstall of a user and a system Flatpak; dismissing the permission prompt; a PC without Flatpak.

Native slice: same seam if the PackageKit command-line client is chosen; if a D-Bus client is chosen instead, it needs its own seam, which is a reason to prefer the command.

Test scratch state stays outside the worktree (`mktemp -d`). Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

## Out of Scope

- Snap and AppImage as sources.
- Managing Flatpak remotes (adding, removing, enabling) beyond reporting that none is configured.
- Flatpak permissions (overrides) and runtimes as user-facing items.
- "Last opened" on Linux until its open question is answered.
- Any change to winget, the Store or Homebrew on Windows and macOS.
- Running the app as administrator; native jobs rely on polkit prompts only.

## Further Notes

- Evidence: `src/addons/installed_apps/apps/linux.rs` returns empty lists; `src/platform/uninstaller/linux.rs` ("no uninstall registry yet"); `src/addons/package_manager/catalog.rs` registers winget on Windows and Linux; PackageKit D-Bus API: https://www.freedesktop.org/software/PackageKit/doc/dbus-org.freedesktop.packagekit1.Transaction.html ; PackageKit backends: https://github.com/PackageKit/PackageKit/tree/main/backends
- Assumptions to verify before building:
  - the `flatpak` output columns and update-listing command on current distributions;
  - how `flatpak` reports a dismissed polkit prompt for system installs;
  - PackageKit is not installed by default on minimal systems;
  - desktop software centres reach Flatpak through a separate plugin rather than PackageKit (secondary sources only).
- Depends on: the shared install queue (exists). Unblocks: I-13 shares the install queue and should follow this idea.
- Priorities ask the Product Manager for a feasibility note on the Flatpak route outside PackageKit; this PRD's transport choice (decision 2) answers it in part.

Open questions (must be answered before implementation):

1. Flatpak slice: do new installs go to the user installation (no permission prompt) or the system installation, or does the user choose per install? *Answered by #322 for now: the user installation when its remotes have the app, else the system one; a bundle scope overrides. A per-install choice on the page stays open.*
2. Flatpak slice: is "last opened" possible on Linux (desktop entry access times are unreliable), or is it hidden on Linux? (Recorded in `ideas.md`.)
3. Native slice: should bundles carry a per-distribution package name map? (Recorded in `ideas.md`.)
4. Native slice: PackageKit through its command-line client (process runner) or its D-Bus API (new dependency and seam)? *Answered by #323: the D-Bus API, through zbus's blocking API (zbus was already in the lock file; it is now a direct Linux dependency), behind a small seam that the tests replace with prepared signals. `pkcon` was dropped: its `--noninteractive` turns polkit's prompt off and lets PackageKit accept keys, licences and untrusted packages, and its `--plain` output cannot be split into name and version reliably. Each transaction gets the hints `interactive=true` and `locale=C`; changes use only-trusted packages; a signing key or licence to accept is never answered and changes nothing ("needs your confirmation in the system's software tool"); a refused or dismissed permission changes nothing; a removal is simulated first, never takes other packages (`allow_deps=false`, `autoremove=false`) and names those that depend on it. Results carry the catalog `packagekit`, their repository and PackageKit's exact package id (`name;version;arch;data`); bundles keep the package name and install its newest available version. Installed packages listed and bundled are the installed applications. A PC without PackageKit has no native source (empty results, no error), and one failing source shows the other's results with a note. A version pin is not applied and is said so.*

## Linux decisions (owner, 2026-12-07, #321)

- AUR is supported as its own source when an AUR helper (`paru` or `yay`) is installed: the build runs as the user, installation goes through pkexec.
  - Implemented in `src/addons/package_manager/aur.rs` (#336), catalog name `aur`. The helper is looked for in the system's program folders only (`paru` before `yay`); without one the AUR is left out of the Linux sources, so nothing is run and nothing fails. Package names follow Arch's rules (lowercase letters, digits, `@ . _ + -`, not starting with `-` or `.`) and always come after `--`.
  - Questions run in the fixed C locale: search `<helper> -Ssa -- <query>`, a package's details `<helper> -Siia -- <name>` (version, "Last Modified", "Package Base", dependencies), installed AUR packages `pacman -Qm` (pacman's foreign packages), newer versions `<helper> -Qua`, the helper's settings `<helper> -Pg`, dependents before a removal `pacman -Qi -- <name>` ("Required By").
  - **Explicit per-package confirmation before any build (decision for #336, revised after review).** An AUR package is a build script its maintainer wrote and nobody checked. An install or update, single or in a series (bundle installs, "Update all", "Retry the failed ones"), never builds it: it ends as "needs review" with its PKGBUILD (linked by package base, so split packages work) and its AUR page, and builds nothing. Only the button under that package, "I have read the PKGBUILD — build <name> <version>", builds it; the confirmation is held by that one action alone (never stored for later or for a series) and is bound to the name, version and the AUR's "Last Modified" value, so a PKGBUILD changed without a new version needs a new confirmation. A series lists an AUR package once however often it was given. The confirmation screen says that building runs the script as the user and imports the PGP keys it names. The app never shows or checks the script itself.
  - **AUR dependencies are never built unreviewed.** Before a build, the package's Depends, MakeDepends and CheckDepends from `-Siia` are checked: `pacman -T -- <deps>` finds those nothing installed satisfies (provided names and versions included), `pacman -Si -- <name>` tells which of those the repositories have (the helper installs them with pacman). Any left (only in the AUR, not installed) refuses the build and is named: each must be installed first through its own confirmed AUR install. A dependency only another repository package provides (not by name) is refused too; it can be installed first by hand.
  - **The helper's settings.** paru adds its configured SudoFlags to the `--sudo` command, so a build is refused while `paru -Pg` shows SudoFlags set, saying to clear them in paru.conf; paru runs with `--nosudoloop`. yay has no flag to turn a configured sudo loop off (`--nosudoloop` is not an option in yay 13.1.0, checked), and its loop runs `pkexec -v`, which fails: a build is refused while `yay -Pg` shows `"sudoloop": true`; yay's `--sudoflags=` replaces its configured flags. Assumption: `paru -Pg` prints SudoFlags as `SudoFlags = …` or as `sudo_flags: […]`; an unreadable answer refuses the build.
  - Install and update (same command; `--needed` makes an up-to-date package a no-op), run as the user, never as root: `paru -S --aur --needed --skipreview --noconfirm --nosudoloop --sudo <pkexec> -- <name>` or `yay -S --aur --needed --noconfirm --answerclean None --answerdiff None --answeredit None --sudo <pkexec> --sudoflags= -- <name>`. The helper calls pkexec (its full path in the system's folders) for its pacman steps only. `--noconfirm` makes both helpers import, without asking, the PGP keys the PKGBUILD names (`validpgpkeys`); the confirmation screen says so. A bundle's version pin is not applied and is said so.
  - Remove: `pkexec /usr/bin/pacman -R --noconfirm -- <name>`, after `pacman -Qi` showed no package requires it (else nothing runs and the dependents are named); `-R` without `--cascade` or `--recursive` never takes other packages.
  - PackageKit's pacman backend lists the same foreign packages: the installed list and a new bundle keep one row for each, marked `aur`. The band shows "AUR through <helper> <version> is ready" beside the other sources, and the Linux requirements and description name Flatpak, PackageKit, Snap and the AUR through paru or yay.
- Snap is a Package Manager source when snapd is present (#324).
  - Implemented in `src/addons/package_manager/snap.rs`, catalog name `snap`, registered after Flatpak. Search runs `snap find -- <query>`, the installed list `snap list` (bases, core, snapd, kernel and gadget snaps left out, as Installed Apps does) with updates from `snap refresh --list`; these run as the user in the fixed C locale. A PC where `snap` does not start or snapd does not answer ("cannot communicate with server", or `snap --version` printing "snapd unavailable") has no Snap source: its searches and lists are empty, never an error.
  - Install, update and remove run `pkexec /usr/bin/snap install|refresh|remove -- <name>` through the install queue (items `("snap", <name>)`), pkexec and snap found by their full paths with the shared `pkexec_path`/`root_program`, and pkexec's missing authentication agent told apart with `no_authentication_agent`. `snap` is not run directly: snapd lets polkit ask a non-root caller only when `snap`'s input is a terminal (`cmd/snapd/cli/main.go` sets `Interactive: isStdinTTY`, and snapd's API defaults X-Allow-Interaction to false), so from the app it would refuse with "access denied (try with sudo)". Installed Apps' uninstaller already removes snaps this way.
  - Names are checked against snapd's own rules (2 to 40 characters, lowercase letters, digits and `-`, at least one letter, no `-` at either end nor two in a row) before anything runs, so a file name (`x.snap`), path or instance key never reaches `snap`. A bundle's version pin is not applied (a snap installs its channel's current revision) and is said so.
  - Classic confinement: refused, never confirmed in the app. The app never passes `--classic`, `--devmode`, `--dangerous` or `--jailmode`. A classic snap is marked "classic confinement" in the search results; installing it lets snapd refuse it, and the app says that it needs classic confinement and how to install it from a terminal (`snap install --classic <name>`). Chosen over an in-app confirmation because a classic snap runs outside the sandbox with full access to the system: keeping that acceptance outside the app leaves no path where a bundle or a mistaken click installs one.
  - The readiness band shows every Linux source: Flatpak's state as before, then one line per other source (Snap: "Snap <version> is ready", or "Snap is not installed" with what it would add and a "Set up Snap" button that opens how to set it up, as the first source offers its own, never styled as an error). Making a bundle no longer stops at the first failing source: the draft holds the other sources' apps and its note names each failing source and why; only when no source found anything and some failed is no bundle made. The same rule now applies to searches and the installed list: a source absent from the PC (Snap without snapd, PC without PackageKit) answers with nothing and never hides another source's failure.
- Bundle matching between systems uses a curated table in the app that links known ids across sources (for example `Mozilla.Firefox` / `org.mozilla.firefox` / `firefox`); entries not in the table are shown as having no equivalent (#325).
  - Implemented in `src/addons/package_manager/equivalents.rs`: one data line per app with its id in winget, Homebrew (`cask`), Flatpak and, where the main distributions share one name, as a native package (`packagekit`); tests check every id against its catalog's rules. A bundle entry whose catalog no source on this PC serves, but another system's sources do, is matched to the first equivalent on an active source, installs as it at the latest version and default scope, and is otherwise marked "no equivalent on this system" and left unticked. Matching works the same on Windows, macOS and Linux (spec story 50); a catalog no system serves (for example `scoop`) stays "catalog not available". The bundle file format is unchanged.
