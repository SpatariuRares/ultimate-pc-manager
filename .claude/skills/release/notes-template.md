# Release notes template

English, written for people who use the app, not for developers. Say what
changed for them and where to find it (page, tab, Settings path, flag). No
commit hashes, no internal names (specs, ADRs, modules); PR and issue numbers
only in the changelog link. Omit a section that would be empty.

```markdown
## Highlights

### <Feature in a few words>
<What the user can do now, and where: page › tab, Settings › card, `--flag`.
Per-system differences as a short list when they differ.>

## Other changes

- <One line per smaller user-visible change.>
- <Internal work (refactors, tests, CI) in one line at most, saying it changes nothing in the app.>

## Fixes

- <What was wrong, in the user's words, and on which system.>

## Downloads

| System | File |
|---|---|
| Windows | `UltimatePCManager.zip` |
| Linux | `UltimatePCManager-x86_64.AppImage` or `UltimatePCManager-linux-x86_64.tar.gz` |
| macOS 13+ (Apple Silicon) | `UltimatePCManager-macos-arm64.dmg` (not signed with an Apple Developer ID: the first time, choose **Open Anyway** in System Settings › Privacy & Security) |

**Full changelog:** https://github.com/SpatariuRares/ultimate-pc-manager/compare/vPREV...vX.Y.Z
```

Example: the v0.9.0 release on GitHub (`gh release view v0.9.0`).
