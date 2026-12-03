# hctui

A terminal (TUI) client of [herdr-core](../herdr-core): the window arranges
nothing, the core runs everything.

## The rule

This is a viewer. It never starts, stops or keeps a program itself: every
program, its screen and its status come from the core over its API. If a
feature needs the core to know something new, it is an API change in
herdr-core, discussed there.

## What comes from where

- herdr-core is reached only through `hc connect` (a child process): this
  repository links none of it and changes none of it. The framed protocol is
  re-stated in `src/core.rs` from the core's `wire.rs`.
- `alacritty_terminal`, the terminal emulator, is a plain crate dependency
  (no C, no Zig, no build script). `src/vt/mod.rs` maps its grid and modes to
  the frame, keys and mouse the panes draw; a crate bump means re-checking
  that mapping (the palette and the mode flags are the parts that move).
- `ratatui` + `crossterm` draw the window and read keys and the mouse. No
  other UI library.

## Rules that aren't in the code

- Drawing stays in `ui.rs`; decisions (what is focused, what a key does) stay
  in `app.rs` and `model.rs` with no IO, so they test without a terminal.
- Every action reports what was observed: the core's word for a terminal's
  status, the core's answer to a call. Never infer.
- Keys go to the program first; only the app's own chords are taken
  (ctrl+p/b/k/n/q and ?). A chord that steals a key a shell or an editor
  wants is a bug.
- Machines are the core's (`hc machine add`), never configured here. A
  terminal on one is addressed `machine/t7`; its folder is its own space,
  never the same path here. The sidebar groups spaces under a header per
  machine once there is more than one.
- Lean: fewer files, fewer dependencies. A second real caller earns an
  abstraction; nothing else does.
- A test first for each documented behavior; one good test per behavior.

## Building

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

Nothing is compiled from source outside Cargo, so the build needs only a Rust
toolchain. Tests that start a core (`tests/`) use an isolated `HC_SESSION`
with scratch XDG paths under `/var/tmp` and hand that environment to
`hc connect`; never touch the machine's real core or its terminals.

## Running by hand

```sh
HC_SESSION=scratch XDG_RUNTIME_DIR=/var/tmp/hctui/run ... cargo run
```

or use a private tmux server (`TMUX_TMPDIR=/var/tmp/... tmux -f /dev/null`) so
nothing appears on the machine's real display. Clean up scratch data.

## Iteration workflow

Every iteration ends finished, recorded, pushed, and merged: never leave
completed work only in the working tree or on a local branch.

1. Verify the change (`cargo test`, plus `cargo clippy --all-targets -- -D warnings`).
2. Commit one logical change on a branch off `master`.
3. Record it in `docs/ITERATIONS.md`: the date, commit, what changed, how it
   was verified, and the exact revert command.
4. Push the branch, merge it back into `master`, and push `master`.
5. Use lowercase conventional commit messages: single line, no AI co-author
   lines.

The record is part of the iteration. It must let the change be undone quickly:
`git revert <commit>` for a normal commit, or `git revert -m 1 <merge>` for a
merge commit.
