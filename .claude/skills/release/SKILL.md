---
name: release
description: "Trigger: release, rilascio, rilascia, new version, X.Y.Z, tag vX.Y.Z. Ship a version: bump on develop, PR develop→main, tag main to run the release workflow."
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
- Before the first push, show the user the plan (push develop, PR, merge, tag) and wait for one yes. That yes covers every step below; stop again only on a failure.
- Never bypass the translations hook (`.claude/hooks/require-translations.sh`): fix the cause.
- Merge the PR with a merge commit (`--merge`), so `main` stays an ancestor of `develop`.

## Execution Steps

1. **Preflight.** `git fetch origin`. Check: on `develop`, no tracked changes, `develop` not behind `origin/develop`, tag `vX.Y.Z` absent locally and on origin, X.Y.Z greater than `Cargo.toml`'s version. If `origin/main` has commits not in `develop`, merge them first: `chore(merge): bring main into develop`.
2. **Checks.** Book the PC, then `cargo test --release --locked` and `cargo clippy --release --all-targets`; release the PC. `sh scripts/long-files.sh 600 rs` must print no file. Any failure stops the release; report it.
3. **Translations.** `sh scripts/translations-status.sh`. If a language misses keys, run the `translate` skill with `commit`.
4. **Bump.** Set `version = "X.Y.Z"` in `Cargo.toml`, run `cargo update -p ultimate-pc-manager --offline` so `Cargo.lock` follows, check that the diff is those two lines, commit `chore(release): X.Y.Z`.
5. **Confirm** (rule above), then `git push origin develop`.
6. **PR.** `gh pr create --base main --head develop --title "Release X.Y.Z"`. Body: `## What` with the user-visible changes since the last tag (`git log --oneline vPREV..develop --no-merges`, grouped by area, no commit list dump), `## Merge notes` saying to tag `vX.Y.Z` on `main` after merge.
7. **CI.** `gh pr checks <n> --watch`. Red checks stop the release: report the failing job and its log tail.
8. **Merge.** `gh pr merge <n> --merge`, then `git fetch origin`.
9. **Tag.** `git tag -a vX.Y.Z origin/main -m "Release X.Y.Z"` and `git push origin vX.Y.Z`.
10. **Watch.** `gh run watch` on the Release run for the tag, then `gh release view vX.Y.Z` and check the 4 files: `UltimatePCManager.zip`, `UltimatePCManager-x86_64.AppImage`, `UltimatePCManager-linux-x86_64.tar.gz`, `UltimatePCManager-macos-arm64.dmg`.
11. **Sync develop.** `git pull origin develop` then merge `origin/main` into `develop` if it is not already an ancestor, and push.

## Output Contract

One line per step reached: done, or the exact failure. End with the release URL, or the step to resume from.

## References

- `.github/workflows/release.yml`: what the tag builds and publishes.
- `.github/workflows/ci.yml`: CI runs on PRs that touch code and on pushes to `main`.
- `.claude/skills/translate/SKILL.md`: translations before the release commit.
- `scripts/translations-status.sh`, `scripts/long-files.sh`: preflight checks.
