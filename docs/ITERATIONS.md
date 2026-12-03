# Iterations

One entry per completed iteration on `master`. Keep the commit and revert
command exact, so a change can be undone without reconstructing it.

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
