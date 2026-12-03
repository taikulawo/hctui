# Iterations

One entry per completed iteration on `master`. Keep the commit and revert
command exact, so a change can be undone without reconstructing it.

## 2026-12-03 - the Agents panel lists Working again

- Commit: `633a062` (`feat: list working agents in the agents panel again`)
- Changed: `agents::build` stopped filtering in-space working agents out of
  the panel, so the Agents panel again has its `Working` section beside
  `Needs you`, `Done`, `Recently` and `Idle`; the same agent still also shows
  as a working tab nested under its space. Unit and window tests updated to
  the restored section.
- Also: `8544ed1` (`fix: simplify the stale sync timeout check for clippy`)
  rewrites the `is_some_and` guard in `vt::Terminal::end_stale_sync` as
  `is_none_or`, which the current clippy flags as non-minimal.
- Verified: `cargo test` — 193 lib tests pass; the pre-existing failures
  (`/etc/hostname` missing on macOS, and the sandbox-dependent
  folder/commit tests) fail identically on the previous commit.
  `cargo clippy --all-targets -- -D warnings` is clean.
- Revert: `git revert 633a062` (and `git revert 8544ed1` for the clippy fix)

## 2026-12-03 - new tabs keep the focused terminal's folder

- Commit: `733153c` (`fix: start new tabs in the focused terminal's folder`)
- Changed: `spawn_terminal` now resolves an empty folder for a new tab or
  split from the focused terminal, then the split pane, then the space
  folder. Before this, `terminal.run` was sent without `cwd`, so herdr-core
  used its own folder (often `/`).
- Verified: `cargo check --tests`; 191 unit tests pass (3 sandbox-dependent
  tests skipped); new tests cover the folder rule, the tab bar's `+`, and a
  pane split.
- Revert: `git revert 733153c`
