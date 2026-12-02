# Virtual machines and containers in Processes

Idea I-14 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #193.

## Problem Statement

The memory and CPU of WSL distributions, containers and virtual machines appear in Processes as one opaque process (on Windows, the WSL host process; on Linux, many unnamed container processes). A user cannot tell which distribution or container is consuming resources, nor stop it from the app. A common case: the WSL virtual machine still holds several gigabytes after the distribution was closed, and the user sees only one large process with no name they recognise.

Processes today has two groups, Apps and Background processes, and knows nothing of distributions or containers.

## Solution

- Processes gains a third group, **"Virtual machines and containers"**, shown only when at least one is running.
- Each running WSL distribution and each running container is one row, with its name, CPU and memory, and the processes that belong to it under it where the system lets the app know them.
- Each container row offers **Stop**. Whether a WSL row offers "Shut down WSL" is an open question.
- First engines: WSL (Windows) and any engine that answers the Docker-compatible Engine API, which covers Docker and Podman with one client (decided in `docs/product/ideas.md`). Other engines come later.
- Where nothing is running or no engine answers, the group is absent and nothing else changes.

## User Stories

1. As a Windows user with WSL, I want each running distribution listed by name in Processes, so that I know which one is running.
2. As a Windows user with WSL, I want the WSL virtual machine's CPU and memory shown on its row, so that I can see what WSL costs the PC.
3. As a Windows user, I want the opaque WSL host process placed under the WSL row, so that I recognise it instead of wondering what it is.
4. As a developer using containers, I want each running container listed by name, so that I can tell them apart.
5. As a developer, I want each container's CPU and memory, so that I can find the one consuming resources.
6. As a Linux user, I want a container's processes grouped under the container's row, so that unnamed processes have a recognisable owner.
7. As a user, I want the group "Virtual machines and containers" with its count in the header, as the other groups show, so that it reads like the rest of the page.
8. As a user, I want the group absent when nothing is running, so that the page does not show an empty heading.
9. As a user, I want to stop a container from its row, after a confirmation, so that I can reclaim its resources without a terminal.
10. As a user, I want a clear message when stopping fails (for example no permission on the engine), so that I know why.
11. As a user, I want the list to follow the app's update speed and stay still while paused, so that it behaves like the rest of Processes.
12. As a user, I want the search box of Processes to find a container or distribution by name, so that I can find it quickly.
13. As a user, I want sorting by CPU or memory to place container rows by their totals, so that the heaviest is at the top of the group.
14. As a Linux user with rootless containers, I want them found without extra setup, so that the feature works for my own user.
15. As a Linux user whose engine socket needs group membership, I want the app to say that the engine could not be reached and why, so that I know what to change.
16. As a macOS user running containers, I want them listed with figures from the engine, so that I get the same concept (ADR 0001).
17. As a user with no engine installed, I want no error and no extra cost, so that the feature is invisible when it does not apply.
18. As a user, I want reading the engine never to freeze the window, so that a slow engine costs nothing.
19. As a user, I want the app never to start an engine or a distribution just to list it, so that looking does not change the system.
20. As a maintainer, I want tests that run without WSL or a container engine, so that the suite is deterministic on every system.

## Implementation Decisions

1. **A new reader behind the app's system seam.** Listing guests (distributions and containers) and stopping one go through the trait the core pages already use to read the system (`SystemLists`, with a native implementation and fakes in tests), as two new methods: list running guests, and stop one guest by its key. Each system supplies its own implementation (ADR 0001).
2. **Windows, WSL:** `wsl --list --running` through the process runner, arguments passed as is. Assumption: its output is UTF-16; the parser handles that. Assumption: the host does not expose per-distribution figures, so CPU and memory belong to the WSL virtual machine row (the WSL host process's figures), with the running distributions named under it.
3. **Containers, all systems: one Docker-compatible Engine API client.** A small blocking HTTP/1.1 client over the engine's local endpoint: a Unix socket on Linux and macOS (rootful `/run/podman/podman.sock` or `/var/run/docker.sock`, rootless under the user's runtime directory), a named pipe on Windows (assumption on the pipe name). Requests: list running containers, one stats read per container without streaming, stop one container. The existing HTTPS client is not reused (assumption: it does not speak over a local socket or pipe). Alternative kept in reserve: a crate for the engine API, if the hand-written client proves too costly.
4. **Linux: processes to containers through cgroups.** The app already reads each process's cgroup (`proc_info` on Linux). A process whose cgroup path names a container id is placed under that container's row. CPU and memory of a container may come from its cgroup v2 files, readable without root, when the engine's stats are slower (assumption).
5. **macOS:** engines run inside one virtual machine; per-container figures come only from the engine API (assumption), and no host process maps to a container.
6. **View: a third group in the process view.** The process view turns rows plus view options into the ordered lines to draw; it gains the guests as an input and a third group after Background processes. Group headers keep the pattern "Name (count)". A guest row carries its own figures; its processes, where known, are its children in the tree.
7. **Reading off the UI thread, at the update speed.** Guests are read on the sampler's schedule (or a worker of the page), never while drawing. Paused means no reads. An engine that does not answer within a short timeout counts as absent for that sample.
8. **Stop goes through confirmation.** Stopping a container uses the page's existing confirmation pattern for destructive process actions. No action starts an engine, a container or a distribution.
9. **No administrator rights.** Everything above runs as the user. When the engine's socket refuses the user, the group shows one line saying the engine could not be reached, with the system's error.

## Testing Decisions

A good test checks behaviour visible from outside: which rows and groups the page shows, which program or request is sent to stop something, what an error says. It does not check how the client builds its bytes.

**Seam: the Processes page drawn headless with a fake system reader.** The app is built with a fake `SystemLists` (prior art: the app tests that build `TaskApp` with fake system lists and actions) whose guest list and stop result the test sets. This one seam covers grouping, figures, search, sort and the stop action.

1. **Process view (pure):** with guests in the input, the third group follows Background processes with its count; a container's processes sit under it; an empty guest list gives no header. Prior art: the process view's `words(...)` tests ("# Apps (2)", "# Background processes (2)").
2. **Page, through the fake reader:** rows show names, CPU and memory; search finds a container by name; sorting by memory orders the group; Stop asks for confirmation and then calls the fake with the right key; a failed stop shows the fake's error text.
3. **Parsers (pure):**
   - `wsl --list --running` output, UTF-16 and plain, with the default marker and an empty list;
   - Engine API answers for the container list and stats, including a container that exited between the two reads;
   - a cgroup path naming a container id, for rootful and rootless engines.
   Prior art: the Linux `proc_info` cgroup tests and the `FsRoot` fixtures under `tests/fixtures/linux`.
4. **WSL listing through the recording runner:** the exact program and arguments run; a non-zero exit or a missing `wsl` gives no group, not an error. Prior art: the recording runner tests.
5. **Manual check per system,** recorded under `docs/reviews/`: WSL with two distributions; Docker and Podman, rootful and rootless; stopping a container.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Virtual machines other than WSL (hypervisor guests), and engines that do not answer the Docker-compatible Engine API.
- Starting, restarting, pausing, removing or creating containers; images, volumes, networks, logs, shells into containers.
- Per-distribution figures inside WSL, if the host does not expose them (assumption).
- Changing WSL's memory reclaim settings.
- Shutting down WSL, until the open question below is answered.

## Further Notes

- Evidence: `docs/product/ideas.md` I-14 (WSL memory reclaim, user report of 7 GB held, Podman's Docker-compatible API on a socket).
- Assumptions to verify before building:
  - `wsl --list --running` output encoding and format on current Windows 11 builds;
  - the Windows engine named pipe and the rootful socket's group requirement on Linux;
  - whether cgroup v2 files are readable unprivileged for rootful containers;
  - the Engine API version range the client must accept.
- Depends on: nothing. Effort High (`docs/product/priorities.md`); a natural slice order is Linux containers, then Windows WSL, then Windows and macOS containers.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

1. Is "shut down WSL" an action the app should offer? (open in `docs/product/ideas.md`)
