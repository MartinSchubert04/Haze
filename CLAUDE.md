# CLAUDE.md

## Versions: commit, tag and push

Every finished fix or feature (tested, and with `cargo clean` done) gets published without waiting
to be asked: commit, tag, and push `main` and the tag. The `v*` tag triggers `desktop.yml` and
`android.yml`, which build the Release with the Windows installer and the APK.

- **Which number goes up** (semver, `MAJOR.MINOR.PATCH`, on top of the latest tag: `git tag --sort=-v:refname`):
  - `x.y.Z` (patch): fixes and small tweaks to something that already existed (a text, an icon, a bug).
  - `x.Y.0` (minor): something new that can be used (a tab, an option, syncing), without
    breaking anything.
  - `X.0.0` (major): breaks something that already exists (the `settings.json`/`userdata.json` format
    without a migration, the server API used by the TV or by syncing). Ask before bumping it.
- **The version comes from the tag**: CI writes it into `Cargo.toml`/`tauri.conf.json` at build time. The
  numbers in those files in the repo are not touched.
- **Commit**: `feat: ...` or `fix: ...` (with `(desktop)`/`(mobile)` if it only affects one app), in
  Spanish, with the body explaining the why (see `git log`). Tag `vX.Y.Z` on the last commit
  of what is being published: `git tag vX.Y.Z && git push origin main vX.Y.Z`.
- Changes that are neither a fix nor a feature (docs, this file, CI) are committed and pushed without a tag.

## Rules

- **Rust disk space.** In November 2026 `target/` reached ~30 GB and, together with other
  projects, filled up C:. So it doesn't happen again:
  - `--release` only to publish or to test the installer.
  - In a worktree (`.claude/worktrees/`) build with `CARGO_TARGET_DIR` pointing to the `target/`
    of the main repo (`$env:CARGO_TARGET_DIR="<repo>\target"`), don't create a new one. When the
    task is done, `git worktree remove` the worktree.
  - When done testing a task that compiled (before the push that publishes it), `cargo clean`
    in `target/`: it goes down to 0. Rebuilding takes a few minutes, but the disk doesn't fill up.
    Before that, close the test instance running from there (Windows won't let you delete its .exe).
