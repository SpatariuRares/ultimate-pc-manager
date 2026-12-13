# Ultimate PC Manager

A manager that shows and controls what a PC is doing, on every supported system.

## Platform

**Supported system**:
An operating system on which the app must reach concept parity.
_Avoid_: platform, target, OS (when the support promise is meant)

**Concept parity**:
Every page and every add-on except system-specific ones exists on every supported system and answers the same question there, through that system's own mechanisms, looking as alike as those mechanisms allow.
_Avoid_: feature parity, port, "works on Linux"

**Native equivalent**:
The mechanism a supported system itself uses for a concept, such as its own service manager or package manager for the Services page or the Package Manager add-on.
_Avoid_: fallback, emulation

**Source**:
One of several mechanisms of the same kind on one system whose items a page shows together, each item marked with the source it came from; apt, Flatpak and winget are sources of packages.
_Avoid_: backend, provider, manager (for one of several)

## Pages

**Page**:
One entry of the sidebar, either a core page or an add-on's page; a page is never hidden on a supported system.
_Avoid_: view, tab, screen

**Scheduled task**:
Something the system runs on a schedule rather than at login, such as a user's or the system's systemd timer, a cron job, a Task Scheduler task on Windows, or a macOS launchd job that runs on a calendar or an interval (one that also runs at load or is kept alive is a startup entry instead, and is listed only there); Startup apps lists them on its Scheduled tab, each with the unit or program it starts, its trigger and its last and next run, read from **Sources** shaped like the startup sources. A task its source allows can be turned off or on, and run now (Run now starts what the task starts, without waiting for its schedule); a system timer asks for administrator permission through `pkexec` first, and a Mac-wide launchd job through the macOS administrator prompt. A cron job is view-only: it has no switch and no Run now, and the app never changes a crontab. A Task Scheduler task also shows its last result and the publisher of its program; one under the `\Microsoft\` folder is a system task, hidden until the tab's "Show system tasks" switch is on, and tasks the account cannot read are counted as not shown.
_Avoid_: job, cron entry (for every kind), timer (for one that is not a systemd timer)

**Add-on**:
An optional part of the app the user turns on or off, with its own page.
_Avoid_: plugin, extension, module, Pro page

**System-specific add-on**:
An add-on designed for some supported systems only, and shown only on those.
_Avoid_: Windows-only add-on (for the existing ones, which must reach concept parity)

**Feature**:
One part of a page, such as a column, an action or a panel; unlike a page, a feature is hidden, never greyed out, when the **System facility** behind it is missing.
_Avoid_: function, capability (a capability is what an add-on offers the host, see **Capability**), feature for something the system can do (that is a **System facility**)

**System facility**:
Something the running system can do and which may be missing, such as program launch, moving to the trash or the processor's power draw; it is named by the facility, never by the page or add-on that needs it. A **Feature** is shown only when the system facility behind it is here; a **Capability** is offered by an add-on, not by the system.
_Avoid_: feature, capability, platform support

**Capability**:
What an add-on offers the host for others to ask for, such as recording sensors, a Processes column, owning paths, unsaved work or a reason to wait before closing; it counts only while its add-on is on.
_Avoid_: feature (a part of a page), service
