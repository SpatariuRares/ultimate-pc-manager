# Ultimate PC Manager

![Ultimate PC Manager](assets/brand/banner.png)

[![GitHub](https://img.shields.io/badge/GitHub-ultimate--pc--manager-181717?logo=github)](https://github.com/SpatariuRares/ultimate-pc-manager)
[![Buy me a coffee](https://img.shields.io/badge/Buy%20me%20a%20coffee-support-FFDD00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/spatariurares)

If you find the app useful, you can support its development on
[Buy me a coffee](https://buymeacoffee.com/spatariurares). Settings has a
**GitHub** button (the repository) and a **Buy me a coffee** button too.

Task manager for Windows, Linux and macOS written in Rust with [egui](https://github.com/emilk/egui).
It includes the Summary, Performance, Processes, System Info, App history,
Startup apps, Users, Services, Power & Freq, Flight Recorder, Connections,
Installed Apps, Drivers, Disk Space, Benchmarks, Package Manager and Settings
pages (the graph colours are in Settings › Appearance), plus other features such as app and driver updates.

Open **System Info → Generate report** to choose sections, remove personal data,
and preview the English report before copying or saving it. If the button is
missing, enable **System report** in **Settings → Add-ons**.

Closing the window quits the app. To keep it running instead, set
**Settings › General › Window › Close button** to **Minimize the window**: the
close button (X) and the system's close shortcut (Alt+F4 on Windows, Cmd+W on
macOS, the desktop's shortcut on Linux) then minimize the window to the taskbar
or the Dock, and everything keeps running as when you minimize it by hand
(graphs, history, a Flight Recorder recording, Power & Freq alerts). **File ›
Exit** always quits, asking first about unsaved work as closing does; on macOS
Cmd+Q and the Dock's Quit quit too, with the same questions.

> Earlier versions were called **My Task Manager**. At the first start, the app
> renames the old `MyTaskManager` data folders to `UltimatePCManager`, so settings
> and histories are kept.

The code is licensed under either of the [MIT License](LICENSE-MIT) or the
[Apache License, Version 2.0](LICENSE-APACHE), at your option. Unless you say
otherwise, any contribution you submit for inclusion is dual-licensed the same
way, without any additional terms or conditions.

The app's fonts, Inter and Space Grotesk (`assets/`), are licensed under the
SIL Open Font License (`assets/Inter-OFL.txt`, `assets/SpaceGrotesk-OFL.txt`).

The brand assets (icon, symbol, wordmarks, banner and palette) are in
`assets/brand/`; `assets/brand/palette.md` describes them. The wordmark uses
Space Grotesk (SIL Open Font License, `assets/brand/OFL-SpaceGrotesk.txt`); the
app draws the wordmark from PNG files and does not load the font.

## Supported systems

- **Windows 11** (x86_64; ARM64 best effort).
- **Linux** with glibc 2.17+ and kernel 3.10+, on Wayland and X11 (ARM best
  effort; musl is not supported).
- **macOS 13+** on Apple Silicon.

Building on any other system stops with "supported systems: Windows, Linux,
macOS". The decision is recorded in [ADR 0001](docs/adr/0001-three-supported-systems.md).
Some pages do not have native data on Linux and macOS yet; the app lists only
what works on the system it runs on.

On macOS every page and add-on has native data, with these limits:

- **Not shown:** figures that need root or private interfaces (per-core
  clocks, CPU and GPU power, SMC temperatures and fans, per-process GPU use,
  real-time file activity), and Windows facilities with no Mac counterpart
  (efficiency mode, affinity, wait chains, dump files, UAC virtualisation,
  handle counts, commit charge, the driver store, minifilters and driver
  updates, the hardware makers' libraries and DXCore).
- **Permissions:** window titles need **Screen Recording** and Login Items
  need **Automation** (System Events). Without them the pages show what they
  can and say which permission unlocks the rest.
- **Administrator:** actions on other users' processes and Mac-wide launchd
  jobs ask through the macOS administrator prompt. Uninstalling an app that
  is not yours moves it to the Trash through the Finder, which asks for an
  administrator's password itself, so the app can be put back.
- **Optional tools:** Homebrew for the Package Manager and for casks on the
  Installed Apps page.
- Intel Macs get only what the shared code gives for free.

## Download

Each [release](https://github.com/SpatariuRares/ultimate-pc-manager/releases)
has a ready-to-run build for every supported system:

- **Windows:** `UltimatePCManager.zip`, with `Ultimate PC Manager.exe`.
- **Linux:** `UltimatePCManager-x86_64.AppImage` (make it executable and run it)
  or `UltimatePCManager-linux-x86_64.tar.gz` (the bare executable).
- **macOS:** `UltimatePCManager-macos-arm64.dmg`; drag *Ultimate PC Manager*
  into *Applications*. The app is not signed with an Apple Developer ID, so the
  first time macOS blocks it: open **System Settings › Privacy & Security** and
  choose **Open Anyway**, or run
  `xattr -dr com.apple.quarantine "/Applications/Ultimate PC Manager.app"`.
  macOS asks again for Screen Recording and Automation after each update.

## Requirements

- **Stable Rust**, installed with [rustup](https://rustup.rs). Tested with
  Rust 1.96.0.
- **Windows:** the MSVC toolchain (`stable-x86_64-pc-windows-msvc`) and
  **Visual Studio Build Tools** with the *Desktop development with C++*
  workload: this provides the MSVC linker and the Windows SDK. The rustup
  installer offers it if it is missing.
- **Linux:** the system packages the GUI build needs. On Debian and Ubuntu:

  ```bash
  sudo apt install pkg-config libxkbcommon-dev libwayland-dev libx11-dev \
    libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev libfontconfig1-dev
  ```

- **macOS:** Rust only; no extra tools or Windows SDK are needed.

Optional, only for some features:

- **winget** (App Installer, from the Microsoft Store) to search for and install
  new versions of apps on the Installed Apps page.
- **Linux, Installed Apps:** the packages are read from pacman's local
  database (where `DBPath` in `/etc/pacman.conf` puts it), dpkg's status
  file, the rpm database (through `rpm`), `snap list` when snapd is
  installed, and the Flatpak installations: the system's, your own and
  those configured in `/etc/flatpak/installations.d`, whose rows carry the
  installation's name. Each row is named the way your application menu
  names it, in your language when its desktop entry has that name, and as
  your own copy of a system entry (a menu editor's) renames it or hides
  it from the desktop apps.
  A dpkg package held with `apt-mark hold` is marked **held**.

  dpkg packages are removed and updated with `apt-get`; rpm packages with
  `dnf`, else `yum`, else `zypper`, whichever is installed in the folders
  only root writes (without any of them, rpm rows offer no Uninstall or
  Update and say why); Flatpaks with `flatpak` in their own installation;
  snaps with `snap remove` and `snap refresh`. Before a removal,
  `apt-get --simulate` or `rpm --erase --test` checks without root what it
  would take: it is refused, naming them, when other packages need the one
  removed. Updating a pacman package upgrades the whole system, so it is
  confirmed first. On image-based systems (rpm-ostree, or a read-only
  `/usr`) the image's packages are listed without Uninstall or Update, and
  so are the Flatpaks of a system installation moved with
  `FLATPAK_SYSTEM_DIR`: a command run as root would not see that variable
  and would change `/var/lib/flatpak` instead.

  Uninstalling or updating a package installed for the whole system asks
  for your password through `pkexec` (polkit); your own Flatpaks ask
  nothing. A command run as root is `pkexec` from `/usr/bin` (on NixOS
  `/run/wrappers/bin`) with its program from `/usr/bin`, `/usr/sbin`,
  `/bin`, `/sbin` or NixOS's `/run/current-system/sw/bin`, never from your
  `PATH`. Without `pkexec` (the `pkexec` package on recent Debian and
  Ubuntu, `polkit` on Fedora, openSUSE and Arch) nothing runs and the page
  says so; when no polkit authentication agent runs in your session, the
  page says that no agent could ask for the password rather than that
  permission was refused. A command that runs as root can't be stopped from
  the app. The commands whose output the page reads (lists, dry runs,
  update checks, removals and updates) run in the untranslated `C.UTF-8`
  locale whatever your own, so they are read the same in every language.

  Newer versions are shown when `checkupdates` (pacman-contrib) is
  installed (without it the page says so under the list), for dpkg from
  the package lists apt already downloaded, for rpm from the metadata the
  installed front end already downloaded (never refreshed by this app),
  for snaps from `snap refresh --list`, and for Flatpaks from the metadata
  Flatpak already fetched, per installation. "Update all" updates every
  listed app with a newer version after a confirmation that says what
  each source will do. The list shows the desktop
  apps by default; a setting lists every package. A source that could not
  be read is named under the list.

  Desktop entries no package owns (AppImages and other hand-installed
  apps, in the system's or your own application folders and their
  subfolders) are listed as **Desktop entry** rows, of your scope when
  they sit in your own folders (your home, your data folder) and of the
  machine's otherwise. Uninstalling one moves the entry, and the AppImage
  it starts, to the trash with `gio`. One you can remove (you, your group
  or everyone may write its folder) asks for no password and goes to your
  trash, even without `gio`; one only root can remove, from folders you
  can't change, goes to root's trash through `pkexec`. An entry of another
  user's, one in a read-only store such as Nix's, or one only root can
  remove from a folder you can change offers no Uninstall and says why. A
  system entry never takes an AppImage you can change.
- **Administrator rights** to install drivers, stop services and drivers, and
  scan hardware. The app should not be started as administrator: when needed,
  Windows asks for it with the UAC window.

## Build

```powershell
cargo build --release
```

On Linux and macOS the command is the same and the executable is
`target/release/ultimate-pc-manager`.

On Windows the executable is `target\release\ultimate-pc-manager.exe`. The first build downloads
the dependencies and takes a few minutes; later builds are incremental.

The debug build (`cargo build`) also opens a console window, useful for reading
messages; the release build does not.

## Launch

```powershell
cargo run --release
```

or run `target\release\ultimate-pc-manager.exe` directly.

Command-line options:

| Option | Effect |
|---|---|
| `--page "<name>"` | Opens the given page, for example `--page "Installed Apps"` or `--page "Power & Freq"`. The names are those of the side menu, plus `Settings` (`Colors`, now part of Settings › Appearance, opens Settings). Names are matched in any case; Drivers also answers to `drivers`, `kernel-modules` and `modules`. |
| `--drivers-scope <scope>` | Opens Drivers on Kernel modules with that scope (`all`, `loaded`, `not-loaded`, `third-party` or `file-system`; `--drivers-scope=<scope>` works too), without saving it. `--page` wins. An invalid value is reported in the status line as "<value> (valid scopes: all, loaded, not-loaded, third-party, file-system)" and the page opens on its saved scope. |
| `--startup-tab <tab>` | Shows Startup apps on that tab, `apps` or `scheduled` (`--startup-tab=<tab>` works too), for example `--page "Startup apps" --startup-tab scheduled`. It does not open the page by itself. An invalid value is reported in the status line as "<value> (valid tabs: apps, scheduled)" and the page opens on Apps. |
| `--screenshot <file.png>` | Waits for the first two performance samples, saves an image of the window to the given file and closes the app. It does not wait for the lists that load in the background (drivers, installed apps): on those pages the capture may show "Reading…". |
| `--theme dark\|light` | Uses the dark or light theme only for this run, without changing the saved one (useful with `--screenshot`). A theme chosen in Settings while the app is running is saved. |
| `--mcp` | Opens no window: connects an AI client to the running app over MCP (see [AI clients (MCP)](#ai-clients-mcp)). |
| `--help` | Prints the options and exits. |

Example, a capture of the Drivers page, also in the light theme:

```powershell
cargo run --release -- --page "Drivers" --screenshot shots\drivers.png
cargo run --release -- --page "Drivers" --theme light --screenshot shots\drivers-light.png
```

## AI clients (MCP)

An AI assistant that speaks the Model Context Protocol (MCP) can read what the
app shows: it calls read-only tools and can change nothing on the PC.

| Tool | What it answers |
|---|---|
| `system_summary` | The system, processor, memory, mounted disks and up time. |
| `services` | Each service with its state and start type. |
| `startup_apps` | Each startup app with its state and source. |
| `processes` | Every process with its name, PID, CPU, memory, disk and network use. |
| `top_processes` | The top N processes by CPU, memory, disk or network. |
| `performance_snapshot` | The current processor, memory, disk, network and graphics load. |
| `app_history` | The CPU time and disk traffic each program used while the app was open. |

A figure the system cannot give is reported as unavailable, with the system
facility behind it (for example `cpu_clocks`) and why; a figure the app samples
is unavailable until its first sample. Neither is ever reported as zero.

1. Open the app and turn on **Settings › General › AI clients › Answer AI
   clients (MCP)**. It is off by default. While it is on and the app is open,
   the app answers on a local endpoint only your user can open: a named pipe
   on Windows, a Unix socket on Linux and macOS (mode 0600, in a folder of
   mode 0700). There is no network listener.
2. Add the app with `--mcp` to your AI client's MCP servers, with the full
   path of the program, for example:

   ```json
   {
     "mcpServers": {
       "ultimate-pc-manager": {
         "command": "C:\\Program Files\\Ultimate PC Manager\\ultimate-pc-manager.exe",
         "args": ["--mcp"]
       }
     }
   }
   ```

`--mcp` opens no window: it forwards the client's messages to the running app
and its answers back, over standard input and output, and exits when the
client closes its input or the app stops answering. When the app is not open
or the switch is off, the client gets a JSON-RPC error (code -32000) that says
so, and `--mcp` exits with code 1. The figures reach only the client that
started `--mcp`.

## Test

```powershell
cargo test --release
```

Runs the unit tests, which do not touch the system. They include a limit on
source length: no `.rs` file may pass 600 lines (`tests/source_file_length.rs`);
split a longer one into submodules. `sh scripts/long-files.sh 600 rs` lists the
long files.

Other tests read this PC's
real data and are excluded by default:

```powershell
# List of installed apps, last launch and comparison with winget
cargo test --release apps::tests::lists_this_pc -- --ignored --nocapture

# List of device drivers and kernel drivers
cargo test --release drivers::tests::lists_this_pc -- --ignored --nocapture

# Driver search on Windows Update (10–60 seconds, requires network)
cargo test --release checks_windows_update -- --ignored --nocapture
```

The real benchmarks print their numbers, which are only valid in a release build
(`--release`):

```powershell
# CPU: 2 seconds on one core, then 2 seconds on all cores
cargo test --release cpu_test_on_this_pc -- --ignored --nocapture

# Disk: writes and reads a 256 MB file in the temporary folder, then deletes it
cargo test --release disk_test_on_this_pc -- --ignored --nocapture

# GPU (wgpu: Direct3D 12, Vulkan or Metal): lists the hardware cards and tests the high-performance one,
# timed with GPU timestamps and then with the CPU clock;
# BENCH_GPU (part of the name) chooses a different one
$env:BENCH_GPU = "Radeon"; cargo test --release gpu_test_on_this_pc -- --ignored --nocapture

# Internet: download and upload to speed.cloudflare.com (requires network)
cargo test --release measures_this_connection_against_cloudflare -- --ignored --nocapture
```

With the `APPS_DUMP` variable, the first test also writes a JSON file with all
the apps and the measured sizes of their folders:

```powershell
$env:APPS_DUMP = "$env:TEMP\apps.json"; cargo test --release apps::tests::lists_this_pc -- --ignored
```

## CI/CD

GitHub Actions on Windows, Linux and macOS (Apple Silicon), with the Rust
compiler pinned in `rust-toolchain.toml`:

| Workflow | When | What it does |
|---|---|---|
| `.github/workflows/ci.yml` | pull requests that change `src/`, `assets/`, `tests/`, `build.rs`, `Cargo.toml`/`Cargo.lock`, `rust-toolchain.toml` or the workflow; every push to `main`; manual | `cargo test --release --locked` on `windows-latest`, `ubuntu-latest` and `macos-latest` (tests that read the real PC are `#[ignore]` and skipped; Linux installs the GUI build packages first). The exception is the real-Mac lane: a small set of smoke tests (named `real_mac`, in `src/platform.rs` and `src/platform/macos.rs`) reads the real system and runs on `macos-latest`, asserting only what holds on any Mac (for example, the local time offset equals what the C library reports). Doc-only pull requests do not run it. |
| `.github/workflows/release.yml` | push of a `v*` tag; manual (builds the files, publishes nothing) | One release build per system, no tests, published as one GitHub Release: `UltimatePCManager.zip` (Windows: `Ultimate PC Manager.exe`, README, font licenses), `UltimatePCManager-x86_64.AppImage` and `UltimatePCManager-linux-x86_64.tar.gz` (Linux, built with zig against glibc 2.17 and checked for the newest glibc symbol it needs). |

CI has a 45-minute timeout per system; the release has 30 minutes for the Windows job and 45 for the Linux job. Both reuse the Cargo cache and the toolchain pinned in `rust-toolchain.toml`. To publish a version:

```powershell
git tag v0.2.0
git push origin v0.2.0
```

## Where the app writes

| Path | Content |
|---|---|
| `%APPDATA%\UltimatePCManager\settings.json` | Settings: theme, update speed, start page, colors. |
| `%APPDATA%\UltimatePCManager\benchmark-history.json` | History of completed benchmarks (not in debug builds). An unreadable file is set aside as `benchmark-history.unreadable-<seconds>.json`. |
| `%LOCALAPPDATA%\UltimatePCManager\jobs\` | Temporary PowerShell scripts for Windows Update, pnputil and the Store app list. They are deleted when the job finishes. |
| `<test folder>\.ultimate-pc-manager-disk-benchmark-<pid>` | Hidden 256 MB file used by the disk benchmark (by default in the temporary folder). It is deleted at the end of the test; files left behind by an interrupted run are deleted at the next test. |
| `Documents\flight-recording-*.csv` | Flight Recorder recordings saved by the user. |

The folders above are Windows ones. On Linux and macOS the app keeps the same
files in the system's own folders (`src/app_folders.rs` is the one place that
names them):

| What | Windows | Linux | macOS |
|---|---|---|---|
| Settings | `%APPDATA%\UltimatePCManager` | `$XDG_CONFIG_HOME/UltimatePCManager`, else `~/.config/UltimatePCManager` | `~/Library/Application Support/UltimatePCManager` |
| Saved data (histories, journals) | `%APPDATA%\UltimatePCManager` | `$XDG_DATA_HOME/UltimatePCManager`, else `~/.local/share/UltimatePCManager` | `~/Library/Application Support/UltimatePCManager` |
| Logs and scratch files | `%LOCALAPPDATA%\UltimatePCManager` | `$XDG_CACHE_HOME/UltimatePCManager`, else `~/.cache/UltimatePCManager` | `~/Library/Caches/UltimatePCManager` |
| Documents (recordings, bundles) | `%USERPROFILE%\Documents` | `$XDG_DOCUMENTS_DIR`, else `~/Documents` | `~/Documents` |

## Code structure

| File | Content |
|---|---|
| `build.rs` | Embeds `assets/brand/icon.ico` and the version details into the Windows executable. |
| `src/main.rs` | Startup, window and its icon, command-line options. |
| `src/app.rs` | App state, menu, navigation, common dialogs. |
| `src/sampler.rs`, `src/perfdata.rs` | Collection of performance data in a separate thread. |
| `src/proc_info.rs` | Per-process threads, handles, peak memory, page faults, CPU time, priority, architecture and the window (App) flag for the sampler; a process's command line, environment and open handles for the Inspector. |
| `src/process_view.rs` | The Processes view: hidden processes (the app itself, Microsoft-signed ones), filter, sort, process tree, Apps / Background groups and parent sums, as lines the page draws. |
| `src/inspector.rs` | The Process Inspector window (properties, command line, environment, open resources), read on a worker thread. |
| `src/wait_chain.rs` | Analyze wait chain: Wait Chain Traversal over a process's threads on a worker thread, and the window with the six counts. |
| `src/file_activity.rs` | The File activity window: a real-time ETW trace (Microsoft-Windows-Kernel-File) of one process's opens, reads, writes, deletes and renames, aggregated into Recent activity and Totals per file; the session never outlives the window. |
| `src/settings.rs` | Saved settings and the chart colors chosen by the user. |
| `src/path_cache.rs` | A cache of one fact per file path, read once per path on a worker thread (ask, then read what is known); the signatures and the descriptions are kept in it. |
| `src/signature.rs` | Who signed a program file (WinVerifyTrust, embedded or catalog), checked once per path on a worker thread; used by "Hide Microsoft Services and Processes" and the Publisher column. |
| `src/version_info.rs` | A program file's description from its version details, read once per path on a worker thread; used by the Description column. |
| `src/theme.rs` | Design A theme: colors by role in the dark and light themes, chart palette, fonts; the only place where colors are defined. |
| `src/page_perf.rs` | Performance page. |
| `src/core_page.rs` | The interface every core page shares (its own state, a new sample, refresh, drawing) and the order a sample reaches the pages in. |
| `src/page_summary.rs`, `src/summary_view.rs`, `src/summary_tiles.rs` | Summary. |
| `src/page_processes.rs`, `src/process_menu.rs` | Processes, and the context menu of a process row. |
| `src/page_system.rs`, `src/page_users.rs` | System Info, Users. |
| `src/page_settings.rs` | Settings (with the graph colours in Appearance), Settings › Add-ons. |
| `src/page_services.rs`, `src/page_startup.rs`, `src/page_history.rs`, `src/list_pages.rs` | Services, Startup apps, App history, and what the three share (`list_pages.rs`). |
| `src/addons.rs`, `src/addons/` | Add-on registry and their pages: Power & Freq, Flight Recorder, Connections, Installed Apps, Drivers, Disk Space, Benchmarks. |
| `src/platform.rs`, `src/sensors.rs`, `src/sensors/` | Services shared by the add-ons (actions, PowerShell, sensors). |
| `src/scheduled_tasks.rs`, `src/scheduled_tasks/` | Scheduled tasks, listed on the Scheduled tab of Startup apps: the user's and the system's systemd timers on Linux (`systemctl [--user] list-timers --all`, two sources that fail apart: one that cannot be read is named while the other still lists), with the unit each starts and its last and next run, and the cron jobs, view-only: the user's own table (`crontab -l`, never another user's) and the readable system files (`/etc/crontab`, `/etc/cron.d`, `/etc/cron.{hourly,daily,weekly,monthly}`), each line's schedule as its trigger and its command as its program. A chosen timer offers Turn off / Turn on (`systemctl [--user] disable\|enable --now <timer>`) and Run now (`systemctl [--user] start <unit it activates>`): a user timer with no password, a system timer through `pkexec` as on the Services page, a refused or dismissed prompt saying why; a key that is not a `.timer` unit, or could be read as an option, is refused without running anything. Without systemd the tab still shows the cron jobs and names the timers as unreadable. On macOS the tab lists the launchd jobs of the user's LaunchAgents, the Mac-wide LaunchAgents and the LaunchDaemons that run on a calendar or an interval (`StartCalendarInterval`, `StartInterval`), read by the Startup list's job reader, with the trigger shown as text; a job that also runs at load or is kept alive stays only in the Startup list, and Apple's own jobs in `/System` are not listed. Turn off / Turn on is the same `launchctl disable\|enable <domain>/<label>` override the Startup list sets (the property list is never edited), and Run now is `launchctl kickstart <domain>/<label>`; Mac-wide jobs ask through the administrator prompt. On Windows the tab lists Task Scheduler's tasks, read through a reader trait (`task_scheduler.rs`; the real reader calls the Task Scheduler 2.0 COM interface in `task_scheduler/windows.rs`, a fake runs in tests): each task's path, program, trigger, last and next run, last result, and the publisher of its program from the signature module. Tasks under `\Microsoft\` are system tasks, hidden until "Show system tasks" is on; Turn off / Turn on sets the task's enabled flag and Run now asks it to run, a refusal for want of rights says an administrator is needed, and tasks the account cannot read are counted as not shown. (System facility `scheduled_tasks`.) |
| `src/services.rs`, `src/startup_entries.rs`, `src/process_actions.rs`, `src/system_actions/` | Services, automatic startup entries, process actions (priority, affinity, dump, end) and the actions the menus start (open a file location, Run new task, power settings). |
| `src/cpu_topology.rs`, `src/system_lists.rs`, `src/run_open.rs`, `src/action_elevation.rs`, `src/app_folders.rs`, `src/system_info.rs`, `src/system.rs` | Cores and caches, the lists of users and sessions, opening things, starting one program with administrator rights, the app's folders, System Info's own facts, and the supported systems. Each concern keeps a `windows`, `linux` and `macos` submodule beside its shared code (see `docs/adr/0001-three-supported-systems.md`). |
| `src/widgets.rs` | Charts, icons and parts of the app frame. |
| `src/widgets/parts.rs` | Shared parts of design A: buttons, filter groups, status band, tables, side panel. |
