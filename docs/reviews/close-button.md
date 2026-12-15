# Close button: manual check (#364)

Check, on each system, of **Settings › General › Window › Close button**. Someone needs to be in front of the PC. Record OK / KO and a note in each empty cell.

Setup for every row except the first: set **Close button** to **Minimize the window**, open Flight Recorder and start a recording (it holds unsaved work).

| Step | Expected | Windows | Linux | macOS |
|---|---|---|---|---|
| Default setting: click X with no unsaved work | The app quits | | | |
| Click X | The window goes to the taskbar / Dock, no question; the recording keeps running; one click brings it back with the history drawn | | | |
| System close shortcut (Alt+F4 / the desktop's shortcut / Cmd+W) | Same as X | | | |
| **File › Exit** | The unsaved-work question is asked; **Cancel** keeps the app open, and X then minimizes again | | | |
| **File › Exit**, then **Discard** | The app quits | | | |
| macOS only: Cmd+Q, and the Dock's Quit, with the recording unsaved | The window comes back if minimized and the unsaved-work question is asked; **Cancel** keeps the app open, **Discard** quits | n/a | n/a | |
| macOS only: Cmd+Q, and the Dock's Quit, with nothing unsaved | The app quits at once, no question | n/a | n/a | |
| Start an operation that must not be interrupted (Package Manager: install a series of packages), then **File › Exit** (and on macOS Cmd+Q) | **Close the app?** is asked; **Cancel** keeps it open and X minimizes again; **Close** quits when the current package ends | | | |
| Change the setting back to **Quit the app** and click X, without restarting | The app quits (asks first if a recording is unsaved) | | | |
| Restart the app | The chosen setting is kept | | | |
