# System report for support

Idea I-18 (`docs/product/ideas.md`), Now list in `docs/product/priorities.md`. Published as issue #197.

## Problem Statement

When a user asks for help on a forum or from a technician, they must collect the hardware, OS version, drivers, installed apps and recent errors from several places by hand. System Info has no copy or export today. Copying by hand is slow, and it is easy to paste personal data (user names, serial numbers, MAC addresses) without noticing.

## Solution

- A free add-on, "System report" (owner decision 2026-12-02: add-on, free).
- One action saves a readable report with System Info, the main sensors, drivers with problems, installed apps and, when I-08 is on, recent crashes.
- The user picks the sections, chooses redaction options, and sees exactly what will be saved before saving.
- Sections that come from other add-ons appear only when those add-ons are on; the report says which sections were not available.

## User Stories

1. As a user asking for help, I want one action that builds a report of my system, so that I do not collect facts by hand.
2. As a user, I want to choose which sections go in the report, so that I share only what is needed.
3. As a user, I want a preview of the exact text before saving, so that I know what I am sharing.
4. As a user, I want my user name, computer name, serial numbers and MAC addresses redacted by the options I choose, so that I do not leak personal data.
5. As a user, I want the preview to update when I change a section or a redaction option, so that what I see is what I save.
6. As a user, I want the System Info facts in the report, so that the reader knows the hardware and OS version.
7. As a user, I want the main sensor readings at the time of the report, so that the reader can see temperatures and loads.
8. As a user with the Drivers add-on on, I want drivers with problems in the report, so that the reader sees device errors.
9. As a user with the Installed Apps add-on on, I want the installed apps and versions in the report, so that the reader can spot a conflicting program.
10. As a user with the crash history add-on (I-08) on, I want recent crashes in the report, so that the reader sees what failed.
11. As a user with an add-on off, I want its section listed as not available with the reason, so that I know why it is missing.
12. As a user, I want to save the report through the usual Save dialog, with a dated name, so that I can attach it to a message.
13. As a user, I want to copy the report to the clipboard, so that I can paste it into a forum post. (assumption: copy is part of "readable report"; see open questions)
14. As a user, I want the report to say when and by which app version it was made, so that the reader knows how fresh it is.
15. As a user, I want a section that failed to read to say so in the report instead of stopping the whole report, so that one failure does not cost me the rest.
16. As a user, I want building the report to run off the window's thread, so that the window stays responsive while add-ons answer.
17. As a user, I want the report in plain text readable in any editor, so that the reader needs no special tool.
18. As a user, I want the add-on to be turned on or off in Settings, Add-ons, like the others, so that it behaves consistently.
19. As a user, I want my section and redaction choices remembered, so that the next report starts from them.
20. As a user on any of the three systems, I want the same report sections where the data exists, so that the report reads the same everywhere.
21. As a maintainer, I want the report's text and redaction tested without real system data, so that the tests are deterministic.

## Implementation Decisions

1. **Add-on.** Registered in the add-on registry, tier free, no network, no admin. It reads nothing until the user opens it or asks for a report.
2. **Report sections through a new capability.** The host never names an add-on (`docs/addons.md`, "Capabilities"), so sections owned by add-ons (Drivers, Installed Apps, I-08) come through a new capability, a report-section provider: an add-on that offers it returns a titled list of fields or rows. Core sections (System Info facts, main sensors) are supplied by the report add-on itself from the same sources the pages use (System Info's field list; the sensor readings through the add-on context).
3. **Section record.** Title, rows of (label, value), and a failure text when the section could not be read. Every value carries a tag saying which redaction kind applies to it (user name, computer name, serial number, MAC address, IP address), so redaction does not depend on guessing from text.
4. **One pure report builder.** Input: chosen sections, redaction options, time and app version. Output: the report text. The preview and the saved file both come from it, so they cannot differ.
5. **Format.** Plain text. HTML is mentioned in `ideas.md` ("text or HTML"); this PRD proposes text only for the first slice (see open questions).
6. **Saving.** Through the add-on context's Save dialog with a dated default name, as Flight Recorder saves traces. A write failure shows a plain error and keeps the preview.
7. **Settings.** Chosen sections and redaction options stored under the add-on's own settings key.

## Testing Decisions

A good test checks the report the user gets: which sections and values appear, and which are redacted. It does not check internals.

**Seam: the pure report builder**, fed with sections built in the test. It is the highest seam where every rule of this feature (sections, order, failures, redaction, header) runs for real, and it needs no system data.

Supporting seams, all existing:
- **the add-on contract tests**, which every registered add-on runs (reads nothing while off, threads stop, free tier); prior art: the contract module in the add-on host;
- **the fake add-on** to offer the new report-section capability, as it does for other capabilities; prior art: the capability lookup tests (Disk Space and the owner-of-paths capability);
- **the dialogs-off add-on context**, where the Save dialog returns nothing in tests; prior art: Flight Recorder's save tests.

Tests:
1. Each redaction option removes exactly the tagged values and leaves the rest.
2. Unchosen sections are absent; a failed section shows its failure text and the others still appear.
3. A section whose add-on is off is listed as not available.
4. The preview text equals the saved text.
5. The header carries the time and app version.
6. The new capability is asked only from add-ons that are on.
7. Manual check on each system, recorded under `docs/reviews/`: a report with every section, read for personal data with all redactions on.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Uploading or sending the report anywhere.
- Including a Flight Recorder recording (see open questions).
- Collecting data the pages do not already collect.
- Crash history itself (I-08).

## Further Notes

- Evidence: System Info has no copy or export (`ideas.md`, checked by code search); Connections already offers "Copy details" per row (`docs/prd/connections.md`, story 59).
- Demand is an assumption (`ideas.md`).
- Depends on: Drivers and Installed Apps for their sections; I-08 optional. Risk named in `priorities.md`: privacy leaks if redaction defaults are wrong.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Which fields are redacted by default? (Open in `ideas.md`; this PRD lists the kinds but not the defaults.)
- One file, or a zip with the Flight Recorder recording? (Open in `ideas.md`.)
- Text only, HTML only, or both? `ideas.md` says "text or HTML".
- Is "Copy to clipboard" wanted besides saving?
- Which sensors are "the main sensors"?
