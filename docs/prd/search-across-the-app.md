# Search across the app

Idea I-15 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #194.

## Problem Statement

The app has about twenty pages (the README lists 18 pages plus Settings and Colors) and many settings. To find "where do I turn off X" or "which page shows Y", the user has to know the app's layout. Several pages have their own Find box, but nothing searches across pages, settings and actions at once. The demand is an assumption: there is no user research yet (`docs/product/priorities.md`, "Needs info").

## Solution

- One keyboard shortcut opens a search box over the window, from any page.
- Typing finds, in one list:
  - **pages** (core pages and add-ons that are on), by name and by their other names;
  - **settings** (Settings sections and the settings of add-ons that are on);
  - **actions** (for example Run new task, Restart as administrator);
  - **items on loaded pages**: a process, a service, an installed app, a driver, from what those pages have already read.
- Choosing a result jumps to it: opens the page, selects the item, or runs the action as its menu would.
- Searching never starts a new read of the system; it only looks at what the app already holds.

## User Stories

1. As a user, I want one shortcut that opens a search box from any page, so that I can find things without knowing the layout.
2. As a user, I want the shortcut shown in the menu next to the search command, so that I can discover it.
3. As a user, I want the search box to open with the cursor in it, so that I can type at once.
4. As a user, I want Escape to close the search box without doing anything, so that opening it by mistake costs nothing.
5. As a user, I want to find a page by its name, so that I can open it in one step.
6. As a user, I want to find a page by its other names (the same aliases `--page` accepts), so that the word I think of works.
7. As a user, I want to find a setting by its label, so that I can change it without knowing which section holds it.
8. As a user, I want choosing a setting to open Settings at that section, so that I see the setting in place.
9. As a user, I want to find an add-on's setting when the add-on is on, so that add-on settings are as easy to reach as core ones.
10. As a user, I want to find actions such as Run new task and Restart as administrator, so that I can run them from the keyboard.
11. As a user, I want an action from search to behave exactly as from its menu (same confirmation, same prompt), so that search adds no new risk.
12. As a user, I want to find a running process by name or PID, so that I can jump to it in Processes.
13. As a user, I want choosing a process to open Processes with that process selected and visible, so that I can act on it.
14. As a user, I want to find a service by name, so that I can jump to it in Services.
15. As a user, I want to find an installed app or a driver when their add-on is on and their page has already loaded its list, so that I can jump to it.
16. As a user, I want results grouped by kind (Pages, Settings, Actions, then items), so that I can scan them quickly.
17. As a user, I want matching to ignore case and accept partial words, so that I do not need the exact spelling.
18. As a user, I want the best match first, so that Enter usually does what I want.
19. As a user, I want to move through results with the arrow keys and choose with Enter, so that I never need the mouse.
20. As a user, I want a clear "No results" line when nothing matches, so that I know the search ran.
21. As a user, I want the search to answer as I type with no visible delay, so that it feels instant.
22. As a user, I want searching never to start a slow read of the system, so that opening search does not slow the PC.
23. As a user, I want add-ons that are off not to add their pages, settings or items, unless the open question below decides otherwise, so that off still means off.
24. As a screen reader user, I want the search box and the selected result announced, so that I can use search without sight.
25. As a user on Windows, Linux and macOS, I want the same shortcut convention as the app's other shortcuts (Ctrl on Windows and Linux, Command on macOS), so that it feels native.
26. As an add-on author, I want to offer my add-on's searchable items through one small capability, so that the host never needs to know my add-on.
27. As a maintainer, I want search tested without drawing real pages, so that the tests stay fast and deterministic.

## Implementation Decisions

1. **A new add-on capability for searchable items.** Following "To add a capability" in `docs/addons.md`: a small trait, one line in `capabilities!`, and a host method that asks the lookup. The trait returns the add-on's searchable items (title, kind, and a target the add-on understands) and opens one target. The host uses every provider (`providers`), not only the first, and only add-ons that are on and not stopping count, as the lookup already enforces.
2. **Pages come from the registry, not from the capability.** Names and aliases already live in the registry and resolve `--page` (`AddonHost` page lookup by id, name or alias). Search reuses that list of visible pages and that matching rule; it does not keep a second list of pages.
3. **Core pages and settings.** Core pages that hold searchable items (Processes, Services) and the Settings page expose their items through the same trait shape, so the search code treats core and add-on items alike. Settings keeps a static list of its labels and sections; a setting result opens Settings at its section.
4. **Actions.** A fixed list of the app's existing commands (Run new task, Restart as administrator, Refresh, and the other menu commands), each mapped to the same `Action` the menu sends. No action is reachable from search that is not reachable from a menu.
5. **Only what is already loaded.** Items come from the current snapshot (processes) and from lists pages already hold (services, installed apps, drivers). Search never asks a page or an add-on to read the system, and never creates a sensor interest.
6. **Matching.** Case-insensitive, partial match on words; exact title first, then prefix, then contains. One pure function ranks; the UI only draws its result.
7. **Shortcut: proposed Ctrl+K (Command+K on macOS)**, declared like the Run new task shortcut and listed in a menu. Assumption: no page uses it today; Ctrl+F stays with the pages' own Find boxes.
8. **Window.** A small egui window over the page with a text field and the result list; it holds its text only while open.
9. **No system dependency.** Pure UI and in-memory data; identical on the three systems (ADR 0001).

## Testing Decisions

A good test checks behaviour visible from outside: which results a query gives and in which order, which page opens and which item is selected after a choice. It does not check how results are stored.

**Seam: the app run headless with key events.** The app tests already build `TaskApp::headless` and send key events through the app's shortcut handling (prior art: "Ctrl+N opens Run new task", "F5 still asks for a new snapshot"). The same seam opens search, types a query, presses Enter and checks the open page and selection. No new seam is needed for the UI.

1. **Ranking (pure):** exact before prefix before contains; case ignored; ties keep the kind order (Pages, Settings, Actions, items).
2. **App, headless:**
   - the shortcut opens search, Escape closes it with nothing changed;
   - a page name and a page alias open that page;
   - a setting opens Settings at its section;
   - a process name opens Processes with that process selected;
   - an action sends the same action its menu sends (for example, Run new task opens its dialog);
   - an add-on that is off gives no results.
   Prior art: the shortcut tests in the app tests; `page_requests_accept_an_addons_other_names` for aliases.
3. **Capability contract, through the add-on host:** a fake add-on offering searchable items is listed while on and not while off or stopping; opening one of its results reaches only that add-on. Prior art: the fake add-on (`addons/fake.rs`) and the existing capability tests in the add-on host.
4. **No reads:** with a fake reader that counts reads, opening search and typing makes no read. Prior art: Connections' "nothing read before the column shows" check.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Searching inside file contents, logs, help text or the web.
- Search history, saved searches, fuzzy spelling correction.
- Starting reads to search pages that have not loaded their lists.
- Natural-language questions ("why is my PC slow").
- Results for turned-off add-ons, until the open question below is answered.

## Further Notes

- Evidence: assumption, no user research; no search across pages exists (`docs/product/ideas.md` I-15).
- Assumptions to verify before building: Ctrl+K / Command+K is free in every page and in egui text fields; the full list of menu commands that should appear as actions.
- Depends on: the new add-on capability (decision 1).
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

1. Should turned-off add-ons appear in results with an "enable" action? (open in `docs/product/ideas.md`)
2. Is there evidence of demand beyond assumption? (`docs/product/priorities.md` marks I-15 "Needs info")
