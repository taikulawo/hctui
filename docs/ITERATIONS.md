# Iterations

One entry per completed iteration on `master`. Keep the commit and revert
command exact, so a change can be undone without reconstructing it.

## 2026-12-03 - tests never open a path in the system's handler

- Commit: `d30ad7c` (`fix: keep tests from opening paths in the system's handler`)
- Changed: `App` gains `open_links` (default on). A ctrl-click on a path or
  URL still counts as a link and still sets its notice, but only runs
  `open_path`/`open_url` when the switch is on. The test window
  (`tests/common/mod.rs`) and the one test that builds its own `App` turn it
  off, so `cargo test` never starts a program on the machine. Before this,
  `a_ctrl_click_on_a_file_path_opens_it` ran `open src/main.rs`, which on
  macOS launched Zed. Two unit tests cover the off case (a path is a link and
  says where it goes; a URL is taken silently).
- Verified: `cargo test --lib keys::tests::a_ctrl_click` passes;
  `cargo test --test window a_ctrl_click_on_a_file_path_opens_it` passes with
  a shimmed `open` on `PATH` that records nothing, where it previously
  recorded `open /Users/bytedance/codes/hctui/src/main.rs`. `cargo clippy
  --lib --tests -- -D warnings` is clean. The remaining failures
  (`/etc/hostname` on macOS, the sandbox folder/commit tests, and the two
  `ui` layout tests from an in-flight change) fail identically without this
  commit.
- Revert: `git revert d30ad7c`

## 2026-12-03 - the Agents panel puts Working below Recently

- Commit: `0686b99` (`fix: list the agents panel's working section below recently`)
- Changed: the priority order is now `Pinned`, `Needs you`, `Done`,
  `Recently`, `Working`, `Idle`. `agents::build` groups the `Working` bucket
  after the `Recently`/`Idle` split instead of inside the `2..=4` loop, and
  `order` (the Alt+Up/Down walk) follows the same top-to-bottom order.
  Doc comments, `docs/FEATURES.md`, and the section-order assertions in the
  unit, `keys` and `ui` tests were updated to match.
- Verified: `cargo test` — 193 lib tests pass; the one remaining lib failure
  (`a_typed_folder_is_checked_before_a_space_starts_in_it`, `/etc/hostname`
  missing on macOS) and the sandbox-dependent integration failures fail
  identically on `master`. `cargo clippy --all-targets -- -D warnings` is
  clean.
- Revert: `git revert 0686b99`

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
