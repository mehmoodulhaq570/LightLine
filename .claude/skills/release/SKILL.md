---
name: release
description: Prepare and ship a LightLine release (changelog, version, speed check, Release workflow). Run as /release X.Y.Z.
disable-model-invocation: true
argument-hint: X.Y.Z
---

Release LightLine version `$ARGUMENTS`. The rules come from `CLAUDE.md` and `.claude/CLAUDE.md` ("To release" and "Releases: extra notes"); if they disagree with this file, follow them and say so.

Stop and ask if `$ARGUMENTS` is not `X.Y.Z` or is not newer than the version in `Cargo.toml`.

## 1. Branch and changelog

1. `git switch main && git pull`, then `git switch -c release/v$ARGUMENTS`.
2. In `CHANGELOG.md`, rename `## [Unreleased]` to `## [v$ARGUMENTS] - <today, YYYY-MM-DD>` and put a fresh empty `## [Unreleased]` above it.
3. Open the section with `### Highlights`: 3-4 short bullets of what users get. Keep `#### Added` / `Changed` / `Fixed`. Copy the layout of the v0.18.0 section.
4. Outside contributors only: one line `**Thanks** to @login for <what> (#PR).` just before Downloads. Take the login from their own PR (`gh pr view N -R mehmoodulhaq570/LightLine --json author`). Never mention the maintainer.
5. End with a short `**Downloads:**` line: `lightline.exe`, `lightline-arm64.exe`, `lightline-setup.exe`, `lightline-setup-arm64.exe`, a zip per architecture, `SHA256SUMS.txt`; also `scoop install lightline`.

## 2. Version

Set `version = "$ARGUMENTS"` in `Cargo.toml`, then run `cargo check` so `Cargo.lock` follows (the release workflow stops on a mismatch). `cargo check` is the only cargo build allowed on this PC.

## 3. Speed check (on GitHub)

1. Commit, push the branch, and run `gh workflow run perf.yml --ref release/v$ARGUMENTS -R mehmoodulhaq570/LightLine`.
2. When it is done, read the job summary or log for the table.
3. Put it under `#### Performance` in this version's section. Compare the two columns of one run only.
4. If anything got clearly slower, stop and show the maintainer before going on.

## 4. Stop for approval

Show the maintainer the finished `CHANGELOG.md` section and the diff. **Do not merge, push to main or run the release until they say go.**

## 5. Ship (only after go)

1. Merge the PR into `main` as the maintainer asks (squash), and pull.
2. `gh workflow run release.yml -f version=$ARGUMENTS -R mehmoodulhaq570/LightLine`, then watch it with `gh run watch`.
3. When it is green, `git pull` on `main` to get the Scoop manifest commit (`bucket/lightline.json`).
4. Report: release URL, assets present, and whether winget ran (`WINGET_ENABLED`).
