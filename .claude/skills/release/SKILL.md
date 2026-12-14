---
name: release
description: "Trigger: release, rilascio, rilascia, new version, X.Y.Z, tag vX.Y.Z, release notes. Ship a version: bump, PR develop→main, tag, then write the release notes."
---

# Release X.Y.Z

Argument: the version (`0.9.0`). Without one, ask which version; stop and wait.
A release ships `develop` through `main`. The `v*` tag on `main` runs
`.github/workflows/release.yml`, which builds Windows, Linux and macOS and
publishes the GitHub release with generated notes.

## Hard Rules

- Work from the repo root on `develop`. Never commit to `main` directly.
- The release commit holds only `Cargo.toml` and `Cargo.lock`, message `chore(release): X.Y.Z`.
- Heavy cargo steps go through the `risorse-pc` skill (book, run, release).
- Before the first push, show the user the plan (push develop, PR, merge, tag) and wait for one yes. That yes covers steps 5–11; stop again only on a failure, and for the notes (step 12).
- Never bypass the translations hook (`.claude/hooks/require-translations.sh`): fix the cause.
- Merge the PR with a merge commit (`--merge`), so `main` stays an ancestor of `develop`.

## Execution Steps

1. **Preflight.** `git fetch origin`. Check: on `develop`, no tracked changes, `develop` not behind `origin/develop`, tag `vX.Y.Z` absent locally and on origin, X.Y.Z greater than `Cargo.toml`'s version. If `origin/main` has commits not in `develop`, merge them first: `chore(merge): bring main into develop`.
2. **Checks.** Book the PC, then `cargo test --release --locked` and `cargo clippy --release --all-targets`; release the PC. `sh scripts/long-files.sh 600 rs` must print no file. Any failure stops the release; report it.
3. **Translations.** `sh scripts/translations-status.sh`. If a language misses keys, run the `translate` skill with `commit`.
4. **Bump.** Set `version = "X.Y.Z"` in `Cargo.toml`, run `cargo update -p ultimate-pc-manager --offline` so `Cargo.lock` follows, check that the diff is those two lines, commit `chore(release): X.Y.Z`.
5. **Confirm** (rule above), then `git push origin develop`.
6. **PR.** `gh pr create --base main --head develop --title "Release X.Y.Z"`. Body: `## What` with the user-visible changes since the last tag (`git log --oneline PREV..develop --no-merges`, PREV as in step 12, grouped by area, no commit list dump), `## Merge notes` saying to tag `vX.Y.Z` on `main` after merge.
7. **CI.** `gh pr checks <n> --watch`. Red checks stop the release: report the failing job and its log tail.
8. **Merge.** `gh pr merge <n> --merge`, then `git fetch origin`.
9. **Tag.** `git tag -a vX.Y.Z origin/main -m "Release X.Y.Z"` and `git push origin vX.Y.Z`.
10. **Watch.** `gh run watch` on the Release run for the tag, then `gh release view vX.Y.Z` and check the 4 files: `UltimatePCManager.zip`, `UltimatePCManager-x86_64.AppImage`, `UltimatePCManager-linux-x86_64.tar.gz`, `UltimatePCManager-macos-arm64.dmg`.
11. **Sync develop.** `git pull origin develop` then merge `origin/main` into `develop` if it is not already an ancestor, and push.
12. **Notes.** The workflow publishes GitHub's generated notes, which list only the release PR. Write real ones in English to a scratchpad file, following `notes-template.md`:
    - Sources: `git log --format='%h %s' PREV..vX.Y.Z --no-merges`, where PREV is the previous `chore(release)` commit (a squash merge leaves the tag outside `develop`'s history), then `git log -1 --format=%b <sha>` for each `feat`, `perf` and `fix` commit worth a line.
    - Check every claim against the code or `README.md` (flags, Settings paths, languages in `src/i18n/locales/`, first-run steps). Write nothing you cannot point to.
    - Show the draft to the user and wait for a yes, then `gh release edit vX.Y.Z --notes-file <file>` and check that the 4 files are still attached.

## Output Contract

One line per step reached: done, or the exact failure. End with the release URL, or the step to resume from.

## References

- `notes-template.md`: structure of the release notes.
- `.github/workflows/release.yml`: what the tag builds and publishes.
- `.github/workflows/ci.yml`: CI runs on PRs that touch code and on pushes to `main`.
- `.claude/skills/translate/SKILL.md`: translations before the release commit.
- `scripts/translations-status.sh`, `scripts/long-files.sh`: preflight checks.
