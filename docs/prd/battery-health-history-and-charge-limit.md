# Battery health history and charge limit

Idea I-04 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #183.

## Problem Statement

Power & Freq shows the battery's cycle count and condition (full-charge capacity as a share of the design capacity) as of now, on Windows and macOS. Laptop owners want to know how that capacity fell over months, to judge whether the battery wears normally or needs replacing, and the app keeps no history of it.

On Linux the app shows no battery figures at all: the power status reader there answers "not available yet", so Linux laptop owners see neither the charge nor the wear.

Many owners also want to cap charging (for example at 80 %) to slow wear on a laptop that stays plugged in. Each system hides that setting in a different place, when it has one: on Linux it is a kernel file that only some laptop drivers provide and only root can write; recent macOS releases have a Charge Limit setting in System Settings; Windows has no system setting, only laptop makers' own tools.

## Solution

- Power & Freq keeps a small local history of the battery's full-charge capacity and cycle count and draws it as a trend on the battery device.
- On Linux, Power & Freq reads the battery (charge, charging, full-charge and design capacity, cycle count, condition) from the kernel's power supply interface, so the battery device and its history exist there too.
- Charge limit (owner decision 2026-12-02: Power & Freq may set it):
  - Linux, where the laptop's driver provides the threshold: the app shows the current limit and lets the user set a new one; writing asks for administrator permission through the existing pkexec route.
  - macOS: the app does not set the limit (no public interface is known, assumption) and offers a link to the battery settings instead.
  - Windows: there is no system setting, so the charge limit is hidden (ADR 0001).
- A desktop with no battery keeps showing "No battery in this PC", with no history and no charge limit.

## User Stories

1. As a laptop owner, I want to see how my battery's full-charge capacity changed over the months, so that I can tell normal wear from a failing battery.
2. As a laptop owner, I want to see the cycle count next to the capacity in the same trend, so that I can relate wear to use.
3. As a laptop owner, I want the trend to show capacity as a share of the design capacity, so that batteries of different sizes read the same.
4. As a laptop owner, I want the history to build up by itself while Power & Freq is on, so that I do not have to remember to record anything.
5. As a laptop owner, I want the history kept on my PC only, so that nothing about my hardware leaves the machine.
6. As a laptop owner, I want to clear the battery history, so that I can start again after replacing the battery.
7. As a laptop owner, I want a history file that cannot be read to be set aside with a warning instead of breaking the page, so that one bad file never hides the battery.
8. As a laptop owner who has just turned the feature on, I want the trend to say that the history will appear as it is recorded, so that an empty chart is not read as an error.
9. As a laptop owner with two batteries, I want each battery to have its own history, so that their wear is not mixed.
10. As a Linux laptop owner, I want to see the battery charge, charging state, cycle count and condition in Power & Freq, so that Linux shows what Windows and macOS already show.
11. As a Linux laptop owner whose battery does not report its cycle count, I want that row to say the battery does not report it, so that a missing figure is not shown as zero.
12. As a Linux laptop owner, I want to see the current charge limit when my laptop supports one, so that I know where charging stops.
13. As a Linux laptop owner, I want to set the charge limit from Power & Freq, so that I do not have to write a kernel file by hand.
14. As a Linux laptop owner, I want the app to ask for administrator permission before it changes the limit, so that I know a system setting is being changed.
15. As a Linux laptop owner who dismisses the permission prompt, I want the app to say nothing was changed, so that I am not left guessing.
16. As a Linux laptop owner whose driver rejects the value I chose, I want a plain message and the limit shown as it really is, so that the app never shows a limit that is not in effect.
17. As a Linux laptop owner whose laptop has no charge limit, I want no charge limit control at all, so that the page does not offer something the hardware cannot do.
18. As a macOS user on a Mac that has the Charge Limit setting, I want a link that opens the battery settings, so that I can change the limit in one step.
19. As a Windows user, I want no charge limit control, so that the app does not suggest a setting Windows does not have.
20. As a desktop user, I want to keep seeing "No battery in this PC" and no history, so that nothing changes for PCs without a battery.
21. As a user, I want setting the limit never to freeze the window, so that a waiting prompt costs nothing.
22. As a user who turned Power & Freq off, I want no battery history to be recorded, so that a turned-off add-on costs nothing.
23. As a user, I want the Add-ons page to say that Power & Freq may ask for administrator permission on Linux, so that the prompt does not surprise me.
24. As a maintainer, I want tests that never write the real charge limit or the real history file, so that the suite cannot change the machine.

## Implementation Decisions

1. **Scope of writes (owner decision 2026-12-02).** Power & Freq may set the battery charge limit, in addition to the power mode (I-03). Nothing else on the page is written. The write follows the same "switch off the UI thread, read back, report" pattern as the I-03 power mode switch.
2. **Linux battery reader.** The Linux power status reader stops answering "not available yet" and reads each battery under the kernel's power supply class: charge, charging, full-charge and design capacity (energy or charge figures, whichever the driver gives), cycle count, and the charge limit when the threshold file exists. It fills the same battery rows Windows and macOS already fill, with the same names and ids. A figure the driver does not give says "the battery does not report it". Reading needs no privileges.
3. **History store.** A small history module, modelled on the benchmark history: one JSON file in the app's data folder, one entry per recording with time, battery identity, full-charge capacity (absolute when the system gives it), condition and cycle count. A file that cannot be read is set aside and replaced with a one-time warning. Writes go through a temporary file and a rename. Recording frequency and retention follow the open question below; the store takes both as parameters.
4. **Battery identity.** Entries are kept per battery. Identity is built from what the system reports (name, maker, serial where given); assumption: these are stable across restarts on each system. A replaced battery starts a new line in the trend.
5. **Who records.** While Power & Freq is on and a battery is read, the add-on records when the last entry for that battery is older than the recording interval. It uses the readings the page already receives; it adds no new watcher thread and takes no sensor interest of its own.
6. **Trend view.** The battery device shows a trend of condition and cycle count over the kept period, with "Clear battery history". Empty history shows a one-line explanation.
7. **Linux charge limit write.** The value is validated (whole number, 1 to 100) before anything runs. The write runs one fixed command with administrator rights through pkexec, with the value and the battery's threshold path passed as separate arguments and never spliced into a command line. The elevated "run and wait" route, today macOS only, is extended to Linux so the exit code and error output come back. After the write the threshold is read again and shown as read. Alternative kept in reserve: starting the app's own executable elevated with a narrow flag that writes only this file.
8. **macOS and Windows.** macOS shows a link to the battery settings where the limit is changed, on Macs that have the setting (assumption: the setting's presence can be detected; otherwise the link is shown on every Mac with a battery). Windows shows no charge limit.
9. **Requirements.** On Linux, Power & Freq's requirements say that some actions need administrator rights (already true there today for some sensors).
10. **Error texts.** Prompt dismissed: the existing pkexec wording ("Administrator permission was not granted: the prompt was dismissed."). Value rejected by the driver: "The battery did not accept this limit." Missing pkexec: the existing pkexec-missing text.

## Testing Decisions

A good test checks behaviour visible from outside: which command and arguments run, what the history file holds, what the page shows, which error text comes back. It does not check how the code is built inside.

**Seams: the process runner for the write, and a folder path for reads and the history.** The charge limit write goes through the existing recording runner (it records the elevated launch). The Linux battery reader takes the power supply folder as a value, so tests point it at a made-up folder in a temporary directory; the history store takes its file path, as the benchmark history does. No other seam is needed.

1. **Linux battery reader, on made-up power supply folders:**
   - energy-based and charge-based batteries give the same rows;
   - a missing cycle count says the battery does not report it;
   - no battery gives "No battery in this PC";
   - the charge limit is read when the threshold file exists and absent otherwise.

   Prior art: the Windows and macOS battery row tests (`battery.cycle_count`, condition) and other Linux readers that read `/sys` and `/proc` through a root path.
2. **History store (pure, temporary folder):** add, read per battery, clear, retention, unreadable file set aside with a warning, two batteries kept apart. Prior art: the benchmark history tests.
3. **Recording rule:** with a made-up battery reading, an entry is written only when the last one is older than the interval; nothing is written while Power & Freq is off.
4. **Charge limit write, through the recording runner:**
   - one elevated launch with the value and the path as separate arguments;
   - values outside 1 to 100, or not whole numbers, run nothing;
   - a dismissed prompt and a rejected value give their texts;
   - the value shown after the write is the one read back.

   Prior art: the elevated `systemctl` tests of the systemd services source and the `action_elevation` tests.
5. **Per system:** the charge limit control appears on Linux with a threshold file only; macOS offers the link; Windows shows nothing.
6. **Manual check on real laptops,** recorded under `docs/reviews/`: a Linux laptop with a threshold (set, read back, restart), a Linux laptop without one, a MacBook with the Charge Limit setting, a Windows laptop.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Setting the charge limit on macOS or Windows; laptop makers' own tools and interfaces.
- A charge start threshold (where to resume charging), even where the driver provides one.
- Re-applying the limit at every login or boot; that would need the resident background mode (I-19) or a system service.
- Battery history while the app is closed; that also needs I-19.
- Long-term sensor recording; Flight Recorder covers sessions, not months.
- Exporting the history.
- Battery calibration advice or wear predictions.

## Further Notes

- References: Linux power supply ABI including `charge_control_end_threshold`, https://kernel.org/doc/Documentation/ABI/testing/sysfs-class-power ; macOS Charge Limit, https://support.apple.com/102338
- Assumptions to verify before building:
  - which Linux laptop drivers keep the threshold across a restart and which reset it;
  - which values each driver accepts (some accept only a few steps);
  - whether macOS exposes the Charge Limit setting to read;
  - battery identity fields are stable across restarts on each system.
- The Linux battery reader is included because the history needs capacity and cycle count on all three systems (ADR 0001) and the code reads none on Linux today. It can ship as the first slice, with the history and the charge limit after it.
- Depends on: I-03 for the shared write pattern on Power & Freq (soft). The existing pkexec route.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- How often to record capacity, and how long to keep it?
