# Sleep and wake diagnostics

Idea I-05 (`docs/product/ideas.md`), Later list in `docs/product/priorities.md`. Published as issue #184.

## Problem Statement

"My PC won't go to sleep" and "my PC woke up in the night" are common complaints. The answers exist on every system, but they sit in command-line tools that differ on each one, print terse or localised text, and sometimes need administrator rights. Most users never find them, so they guess: they unplug devices, change settings at random, or leave the PC on.

The app has nothing for this today. Power & Freq shows the power mode and battery but not what holds sleep off, and the Processes page cannot tell which program is keeping the PC awake.

## Solution

A free add-on (owner decision 2026-12-02), "Sleep & Wake", with one page that answers three questions on all three systems:

- **Awake now:** which programs, services and drivers are holding sleep (or the display) off right now, what kind of sleep they block and, where the system says, why. Each program links to its process in Processes ("Go to process").
- **Last wake:** what woke the PC the last time, as far as the system records it.
- **Scheduled wakes:** what is set to wake the PC in the future (timers, scheduled tasks, scheduled power events).

Where a system needs administrator rights for one of these answers (Windows, per the system's own documentation), the page says so and offers to read it as administrator through the app's existing one-shot elevated route; nothing elevated runs without the user asking. Where a system does not record an answer, the page says so plainly instead of showing an empty list.

## User Stories

1. As a user whose PC will not sleep, I want to see what is keeping it awake right now, so that I can close or fix the cause.
2. As a user, I want each item to say whether it is a program, a service or a driver, so that I know where to look.
3. As a user, I want each item to say what it blocks (system sleep, display off, or both) and, where the system says, the reason it gave, so that I understand why it holds sleep off.
4. As a user, I want a program that holds sleep off to link to its process in Processes, so that I can inspect or end it there.
5. As a user, I want the "awake now" list to refresh when I ask, so that I can check again after closing a program.
6. As a user whose PC woke up by itself, I want to see what woke it last time, so that I can stop it from happening again.
7. As a user, I want to know when the last wake happened, so that I can match it with what I noticed.
8. As a user, I want to see what is scheduled to wake the PC, so that I can turn off a wake I did not ask for.
9. As a user, I want each scheduled wake to show when it will happen and who set it, so that I can recognise it.
10. As a user, I want the page to say plainly when the system does not record an answer (for example no wake reason on this hardware), so that an empty list is not read as "nothing happened".
11. As a Windows user, I want the page to tell me which answers need administrator rights, so that I understand why a list is missing.
12. As a Windows user, I want a "Read as administrator" action for those answers, so that I can see them without restarting the whole app as administrator.
13. As a Windows user who dismisses the permission prompt, I want the page to say that nothing was read, so that I am not left guessing.
14. As a Windows user with the system in another language, I want the lists to read correctly, so that localised tool output does not produce garbage.
15. As a Linux user, I want to see the programs holding a sleep or idle inhibitor, with their reason and whether they block or only delay, so that I know which ones matter.
16. As a Linux user, I want delaying inhibitors to be told apart from blocking ones, so that I do not chase a program that only delays sleep for a moment.
17. As a macOS user, I want to see the processes holding a power assertion that prevents sleep, so that I can find the app that keeps my Mac awake.
18. As a macOS user, I want to see what woke my Mac last and the power events scheduled for it, so that I understand unexpected wakes.
19. As a user, I want reading these answers never to freeze the window, so that a slow tool costs nothing.
20. As a user, I want the add-on to read nothing while it is off, so that it costs nothing when I do not use it.
21. As a user, I want the Add-ons page to say that some answers may need administrator rights on Windows, so that the prompt does not surprise me.
22. As a user, I want the page to explain in one line what each of the three sections means, so that "power request" or "inhibitor" jargon is not needed.
23. As a maintainer, I want tests that never run the real system tools, so that the suite is fast and deterministic on any machine.

## Implementation Decisions

1. **A free add-on, all three systems.** One line in the add-on registry, tier Free (owner decision 2026-12-02), designed for Windows, Linux and macOS. The contract tests then cover it without new contract tests.
2. **One model, three readers.** A shared model holds the three answers: holders (kind, name, process id or path, what is blocked, reason, blocking or delaying), the last wake (time, source, details) and scheduled wakes (time, owner, description). Each answer is either a list, "not recorded on this system" with a reason, or "needs administrator". Each system has its own reader behind the same interface, chosen at compile time as ADR 0001 asks.
3. **Windows reader.**
   - Sources: `powercfg /requests` (awake now), `/lastwake` (last wake), `/waketimers` (scheduled wakes), each run through the process runner.
   - An older Microsoft page says these need administrator rights; whether each one does is an assumption. The reader tries each unprivileged first. When the tool says it needs administrator rights, the answer becomes "needs administrator" and the page offers "Read as administrator", which runs one script through the protected elevated PowerShell route and returns all three outputs in one prompt.
   - Output is localised text. The parser relies on structure (section order, bracketed kinds such as process, driver and service) rather than translated words, wherever the format allows (assumption to verify on a second language). Prior handling of localised tool output in the app (winget) is the model.
   - A process given by path is matched to a running process to offer "Go to process"; with no match the path is shown without a link.
4. **Linux reader.**
   - Awake now: the inhibitor list of the systemd login manager, read over the system D-Bus with `gdbus` through the process runner, the route chosen for I-02 (assumption: the method is `ListInhibitors`, returning what, who, why, mode, user and process id). `systemd-inhibit --list` is the fallback if `gdbus` is missing. No privileges (assumption).
   - Last wake and scheduled wakes: from what the kernel and systemd expose without root (wakeup sources, the RTC wake alarm, timers set to wake the system). Which of these exist depends on the hardware; where none does, the answer is "not recorded on this system". The exact files and fields are an assumption to verify on real laptops before the parser is written.
   - On systems without systemd, see the open question.
5. **macOS reader.** `pmset -g assertions` for awake now (process id, assertion type, name), the wake entries of the power management log for the last wake, `pmset -g sched` for scheduled events; all through the process runner, without root (assumption).
6. **Navigation.** "Go to process" uses the existing action that opens Processes on a process id. Whether the page also offers to end the holder is the open question below; until it is answered, the page only links.
7. **Reading policy.** All three answers are read off the UI thread when the page opens and on Refresh, never on a timer, and nothing is read while the add-on is off or its page is not open. The add-on reports zero threads when off.
8. **Requirements.** Windows: administrator for some actions, program `powercfg`. Linux: programs `gdbus` (or `systemd-inhibit`). macOS: program `pmset`. No network.
9. **I-20 is a soft dependency.** The one-shot elevated route works today, at the cost of one prompt per "Read as administrator". The per-session elevated helper (I-20), whose decided first request list includes "what blocks sleep", can replace that route later without changing this page.

## Testing Decisions

A good test checks behaviour visible from outside: which program and arguments run, what each section shows, which message appears when an answer is missing. It does not check how the code is built inside.

**Seam: the process runner only.** Every reader runs its tools through the process runner, including the elevated Windows script. Tests use the existing recording runner, which returns prepared output and records each launch (an elevated PowerShell launch is recorded as such). No new seam is needed.

1. **Parsers (pure), on sample outputs kept as fixtures:**
   - Windows `/requests`, `/lastwake`, `/waketimers` in English and in at least one other language; empty sections; the "needs administrator" answer;
   - Linux inhibitor list (blocking and delaying, all "what" kinds, empty list);
   - macOS assertions, wake log entries, scheduled events.

   Prior art: the Drivers add-on's `pnputil` fixtures and parser tests, and the `pmset -g` parser tests in the macOS power plan module.
2. **Readers through the recording runner:**
   - each system runs exactly the expected programs and arguments, read-only;
   - a missing tool gives a plain message, not a crash;
   - on Windows a "needs administrator" answer runs nothing elevated until the user asks; "Read as administrator" runs one elevated script; a dismissed prompt says nothing was read.
3. **Page:** with a made-up model, the three sections, their explanations, "not recorded on this system" and "Go to process" only where a process id is known. Prior art: the page tests of existing add-ons.
4. **Add-on contract:** the registry line puts the add-on under the existing contract tests (Free tier, zero threads when off, hooks within their time limits).
5. **Manual check on real systems,** recorded under `docs/reviews/`: Windows 11 in English and one other language (with and without administrator), a GNOME or KDE laptop, a MacBook; on each, a known holder (a playing video, a running download) appears and disappears after Refresh.

Test scratch state stays outside the worktree (`mktemp -d`).

## Out of Scope

- Changing sleep settings, disabling wake timers or devices' wake ability, or editing scheduled tasks (I-06 covers scheduled tasks on its own page).
- Keeping the PC awake on request (a "stay awake" switch).
- A history of sleeps and wakes over days.
- Watching for holders in the background or notifying about them.
- Linux systems without systemd for the parts that depend on it, until the open question is answered.

## Further Notes

- References: `powercfg` options, https://learn.microsoft.com/windows-hardware/design/device-experiences/powercfg-command-line-options ; older page on administrator rights, https://learn.microsoft.com/pt-pt/previous-versions/windows/it-pro/windows-vista/cc722334(v=ws.10) ; `systemd-inhibit`, https://man7.org/linux/man-pages/man1/systemd-inhibit.1.html ; macOS assertions and the Preventing Sleep column, https://developer.apple.com/library/archive/documentation/Performance/Conceptual/power_efficiency_guidelines_osx/PrioritizeWorkAtTheAppLevel.html
- Assumptions to verify before building:
  - which `powercfg` options need administrator rights on Windows 11;
  - which parts of `powercfg` output are localised;
  - the logind inhibitor method and its fields; that listing needs no root;
  - which Linux files record the last wake and scheduled wakes without root;
  - macOS assertions, wake log and schedule are readable without root.
- Depends on: nothing hard. I-20 (soft) removes repeated prompts. I-02 shares the `gdbus` route.
- Follow the PC booking rule in `CLAUDE.md` before `cargo build`, `cargo test` or `cargo clippy`.

### Open questions (must be answered before implementation)

- Should the app offer to end the holding process, or only point to it?
- On Linux systems without systemd, hide the "awake now" part?
