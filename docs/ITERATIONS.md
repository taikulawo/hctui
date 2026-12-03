# Iterations

One entry per completed iteration on `master`. Keep the commit and revert
command exact, so a change can be undone without reconstructing it.

## 2026-12-03 - a commit on a machine with no git identity, and tests that compare real folders

- Commit: `cfd8d35` (`fix: commit on a machine with no git identity, and compare real folders in tests`)
- Changed: the Changes panel's commit read the failure from `stdout`, but git
  writes the reason to `stderr`, so a refused commit showed
  `commit failed: ` with nothing after it. `files::exec_stderr` reads the
  error stream; `files::missing_identity` recognises git's
  `Author identity unknown` and the fallback address it suggests. The reply
  names that identity in the notice and runs the commit once more with
  `-c user.name=... -c user.email=...`, so a fresh machine (a container, a new
  remote with no `~/.gitconfig`) commits instead of failing. Four tests
  compared a folder the test made as `/var/tmp/...` against the core's answer
  `/private/var/tmp/...` (macOS symlinks `/var`) and never passed; they
  compare `std::fs::canonicalize`d paths now. The two commit tests give their
  repository its own identity rather than relying on the machine having one,
  and `a_typed_folder_...` makes its own file instead of using `/etc/hostname`,
  which macOS lacks.
- Verified: `cargo test` passes every suite (202 lib, 7 cli, 9 panels, 1
  smoke, 8 terminal, 57 window, 48 workspace, 3 other); before this, two
  lib/window and two panels/workspace tests failed, all reproduced on the
  parent commit. `cargo clippy --all-targets -- -D warnings` is clean. A new
  unit test covers `missing_identity` (git's own words in, an identity out,
  and any other failure left alone).
- Revert: `git revert cfd8d35`

## 2026-12-03 - a failed machine reconnect says why, and the line is followed

- Commit: `69891ad` (`fix: say why a machine reconnect failed, and follow its line`)
- Changed: `machine.connect`'s answer is the machine's line, not a terminal
  list. It was registered as `Pending::List`, so a dial that failed matched
  no handler (the answer has no `terminals`) and the window said nothing:
  clicking the sidebar's `↻` looked dead. The answer is now
  `Pending::Connect { machine }`, which takes the machine's new state, shows
  the core's own `why` (or its error) in the notice, and refreshes
  `terminal.list` and `machine.list`. Separately, the core sends no event
  when a line drops or comes back, and `machine.list` was read only at start,
  so the sidebar kept a stale state forever; `tick()` now asks every
  `MACHINE_REFRESH` (5 s), and `next_timeout` wakes a quiet window for it.
- Verified: reproduced in an isolated core (`HC_SESSION`, scratch XDG paths)
  with a `--via` machine whose script refused while a marker file existed:
  before the fix, bringing the line up and calling `machine.connect` left
  `state="unreachable"` and `notice=None` while `hc machine ls` already said
  `connected`; after it, `state="connected"` and `notice="flaky connected"`.
  Two unit tests cover a failed dial (state taken, the core's reason shown)
  and a refused one. `cargo test --lib` passes 200 tests; the one failure
  (`a_typed_folder_is_checked_before_a_space_starts_in_it`, which needs
  `/etc/hostname`) fails identically on the parent commit, as does
  `--test window a_new_tab_starts_in_the_focused_terminals_folder` (checked
  with a stash). `cargo clippy --all-targets -- -D warnings` is clean.
- Revert: `git revert 69891ad`

## 2026-12-03 - terminals draw on the theme's colors; graphite's tones restored

- Commit: `3c3d9eb` (`fix: draw terminals on the theme's colors, and restore graphite's measured tones`)
- Changed: the terminal grid was painted on `vt::DEFAULT_BG` (`#282c34`,
  Ghostty's), a lighter block inside the pane card, and a program's color
  query got the emulator's built-in white rather than the theme's text; the
  pane looked washed out and its text dimmer than the app's. `Theme` gains
  `terminal_foreground` (each theme's theme-file foreground: graphite
  `#d2d4d9`, ink `#cdd6e4`, moss `#cdd7ce`, paper `#25272c`, atom-one-dark
  `#abb2bf`); `App::apply_terminal_colors` hands every view
  `(terminal_foreground, background)` through `View::set_theme_colors`, called
  on attach (`view_mut`), at start, after `reload_config`, after any
  `run_action` that changed the theme, and after the settings sheet's ↑/↓;
  `draw_terminal` paints blank cells, padding and the cursor's background
  with `t.background`. Graphite's palette goes back to the app's resolved
  values (its embedded settings table and a `herdr-app shot` agree): chrome
  `#101114`, canvas `#131518`, background/surface `#17191d`, foreground
  `#eeeeef`, muted `#98999b`, dim `#696a6d`, accent `#96b2d7`, border
  `#2d2f32`, input `#38393d`, hover `#242629`, selected/pill `#2c2e31`,
  blocked `#f0705f`, done `#76a8ff` — undoing the drift `cdabc66` introduced.
  `vt::Terminal::display_colors` exposes the defaults in force.
- Verified: `cargo test --lib` 198 pass; the one failure
  (`a_typed_folder_is_checked_before_a_space_starts_in_it`, `/etc/hostname`
  on macOS) fails on `master` too. `cargo test --test window` 56 pass; its
  one failure (`a_new_tab_starts_in_the_focused_terminals_folder`) and the
  `panels`/`workspace` folder-and-commit failures fail identically on
  `master`. `cargo clippy --all-targets -- -D warnings` is clean. A
  `TestBackend` render showed the pane body's blank cells at `#17191d` and a
  theme switch (key and reload) repainting an already-made screen.
- Revert: `git revert 3c3d9eb`

## 2026-12-03 - FEATURES says where a stale "working" comes from

- Commit: `483fc03` (`docs: note nested working rows and that status is the core's last report`)
- Changed: `docs/FEATURES.md` 4.1 no longer claims the spaces section "holds
  only space rows"; it now describes the working-tab rows nested under each
  space (`src/agents.rs`'s `space_active`, added in `cee84ff`) and says those
  agents also show in the panel's `Working` section. 4.3 gains a line saying
  status is the core's last OSC 7501 report and is never guessed: a program
  that stops reporting keeps its last word, so a Claude Code session whose
  tool call never returns stays `working` in both places; `herdr.seen`/`turn`
  only choose between `done` and `idle` and do not clear a stale `working`.
  No code change — this documents what `hc get` showed for `t1c`
  (`status_ms` frozen at 14:39:25, `turn == seen == 3`).
- Verified: `docs/FEATURES.md` only; no build or test needed.
- Revert: `git revert 483fc03`

## 2026-12-03 - the throwaway render probe leaves `examples/`

- Commit: `cdbb227` (`chore: remove the throwaway render probe from examples`)
- Changed: `examples/dump.rs`, a temporary script that rendered a sample
  window to text for comparing the look, had been swept into `633a062` by
  accident. It is removed; nothing references it and `cargo` does not build
  it as part of the app.
- Verified: `cargo clippy --all-targets -- -D warnings` is clean (it builds
  examples too).
- Revert: `git revert cdbb227`

## 2026-12-03 - tests leave the machine's clipboard alone

- Commit: `5b7de3f` (`fix: keep tests from writing the machine's clipboard`)
- Changed: the upload test in `src/keys.rs` ran `terminal.upload`, and
  `keys::copy` unconditionally wrote `pbcopy` and OSC 52, so `cargo test`
  left the person's clipboard holding `http://127.0.0.1:<port>/<token>`.
  `App` now has `copy_to_clipboard` (off under `cfg!(test)` and in the
  integration `Window`); every copy call site goes through
  `keys::copy_with(text, self.copy_to_clipboard)`, split into `copy_with_to`
  so a test can assert the disabled path writes nothing.
- Verified: with a sentinel on the clipboard, `cargo test --lib` and the
  `window`/`panels`/`workspace` integration tests leave it unchanged; 196
  lib tests pass (the one failure, `a_typed_folder_is_checked_before_a_space_starts_in_it`,
  needs `/etc/hostname` and fails on `master` too). `cargo clippy
  --all-targets -- -D warnings` is clean.
- Revert: `git revert 5b7de3f`

## 2026-12-03 - the window draws as the app does: stepped tones, pane cards

- Commit: `cdabc66` (`feat: draw the window as the app does, in stepped tones with pane cards`)
- Changed: the graphite palette was re-measured from a screenshot of the
  desktop app: `chrome` #14151b, `canvas` #181b20, pane surface #1e2127, with
  `selected`/`hover`/`border`/`input`/`accent`/`blocked`/`done` following it.
  Each pane is now a rounded card (`draw_card`) floating on the canvas: its
  frame is `accent` when focused and `border` otherwise, the header sits one
  row inside the frame with its own rule, and the terminal is padded off the
  frame. A split's divider is the canvas gutter between two cards, and its
  drag hit area is that gutter. The tab bar gains a blank row above and below,
  the sidebar titles its `Spaces` and `Agents` sections with a blank row above
  each, and a machine header is its own `hover` band. `PANE_GUTTER` is the
  gutter width.
- Verified: `cargo test --lib` passes 195 tests (the one failure,
  `a_typed_folder_is_checked_before_a_space_starts_in_it`, needs
  `/etc/hostname`, which macOS lacks, and fails identically on the parent
  commit); `cargo clippy --all-targets -- -D warnings` is clean. The look was
  compared against the app's screenshot by rendering the window to PNG.
- Revert: `git revert cdabc66`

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

## 2026-12-03 - `+ New space there` indents into its machine

- Commit: `774f6b5` (`fix: indent the empty machine's new space row into its group`)
- Changed: the empty-machine row in the spaces sidebar was drawn from
  `band.x + 1`, the same column as a machine header, so a row under `devbox`
  read as an app-wide item. It now starts at `band.x + 3`, the column a
  space's name starts in, so it reads as that machine's. The label's width
  budget shrinks with the indent. The `ui` test for the row now asserts its
  indent, and `docs/FEATURES.md` says so.
- Verified: `cargo test` — the targeted `ui` test passes; the one lib failure
  (`a_typed_folder_is_checked_before_a_space_starts_in_it`, `/etc/hostname`
  missing on macOS) fails identically on `master`.
  `cargo clippy --all-targets -- -D warnings` is clean.
- Revert: `git revert 774f6b5`
